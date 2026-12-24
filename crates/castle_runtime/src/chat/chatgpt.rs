//! Sign in with ChatGPT for public, open-source clients.
//! https://developers.openai.com/siwc/token-sharing-open-source/sign-in
//! All blocking operations here run on Castle's background executor.
mod login;
pub use login::Login;

use super::RigProvider;
use anyhow::{Context, Result, bail, ensure};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ISSUER: &str = "https://auth.openai.com";
const RESOURCE: &str = "https://api.openai.com/v1";
const NETWORK: &str = "Couldn’t reach ChatGPT. Check your connection and try again.";
const INVALID: &str = "Couldn’t verify ChatGPT sign-in. Please reconnect in AI settings.";
const RECONNECT: &str = "Reconnect your ChatGPT account in AI settings.";
const PERMISSION: &str =
    "ChatGPT plan usage isn’t enabled. Enable it when you reconnect in AI settings.";

pub fn new_host_id() -> String {
    uuid::Uuid::new_v4().urn().to_string()
}

// Persist only in the platform credential store. Intentionally no Debug.
#[derive(Serialize, Deserialize)]
pub struct Profile {
    client_id: String,
    subject: String,
    email: Option<String>,
    session: Option<Session>,
    model: Option<Model>,
}

#[derive(Serialize, Deserialize)]
struct Session {
    access_token: String,
    refresh_token: String,
    id_token: String,
    scope: String,
    expires_at: u64,
    earliest_refresh_at: u64,
}

#[derive(Serialize, Deserialize)]
struct Model {
    slug: String,
    display_name: String,
    visibility: String,
}

impl Profile {
    pub fn id(&self) -> &str {
        &self.client_id
    }
    pub fn same_registration(&self, other: &Self) -> bool {
        self.client_id == other.client_id && self.subject == other.subject
    }
    pub fn email(&self) -> Option<&str> {
        self.email.as_deref()
    }
    pub fn model(&self) -> Option<&str> {
        self.model.as_ref().map(|m| m.display_name.as_str())
    }
    pub fn provider(&self) -> Result<RigProvider> {
        let session = self.session.as_ref().context(RECONNECT)?;
        ensure!(session.expires_at > now()?, RECONNECT);
        Ok(RigProvider::chatgpt(
            &session.access_token,
            &self.model.as_ref().context(RECONNECT)?.slug,
        ))
    }

    /// The caller serializes access across processes and persists a rotated
    /// session before using it, even when subsequent model discovery fails.
    pub fn refresh_if_needed(&mut self) -> Result<bool> {
        let current = self.session.as_ref().context(RECONNECT)?;
        let time = now()?;
        if time.saturating_add(120) < current.expires_at || time < current.earliest_refresh_at {
            ensure!(time < current.expires_at, RECONNECT);
            return Ok(false);
        }
        let next = exchange(
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &self.client_id),
                ("refresh_token", &current.refresh_token),
                ("resource", RESOURCE),
            ],
            Some(current),
        )?;
        if next.id_token != current.id_token {
            let identity = verify_identity(&next.id_token, &self.client_id, None)?;
            ensure!(identity.sub == self.subject, INVALID);
        }
        self.session = Some(next);
        Ok(true)
    }

    pub fn select_model(&mut self) -> Result<()> {
        let session = self.session.as_ref().context(RECONNECT)?;
        let response = http()
            .get("https://api.openai.com/v1/models")
            .header("Authorization", format!("Bearer {}", session.access_token))
            .call()
            .map_err(|_| anyhow::anyhow!(NETWORK))?;
        let catalog: Catalog = read_json(response)?;
        self.model = Some(catalog.select()?);
        Ok(())
    }

    /// Clear local tokens even if revocation could not be confirmed.
    pub fn sign_out(&mut self) -> bool {
        self.model = None;
        let Some(session) = self.session.take() else {
            return true;
        };
        let revoke = || -> Result<bool> {
            let config: Value =
                get_json("https://auth.openai.com/.well-known/openid-configuration")?;
            let endpoint = config["revocation_endpoint"].as_str().context(INVALID)?;
            ensure!(
                config["issuer"] == ISSUER && endpoint.starts_with("https://auth.openai.com/"),
                INVALID
            );
            let response = http()
                .post(endpoint)
                .send_form([
                    ("token", session.refresh_token.as_str()),
                    ("token_type_hint", "refresh_token"),
                    ("client_id", self.client_id.as_str()),
                ])
                .map_err(|_| anyhow::anyhow!(NETWORK))?;
            ensure!(!response.status().is_server_error(), NETWORK);
            Ok(response.status().as_u16() == 200)
        };
        revoke().unwrap_or_else(|_| {
            thread::sleep(Duration::from_millis(500));
            revoke().unwrap_or(false)
        })
    }
}

#[derive(Deserialize)]
struct Catalog {
    models: Vec<Model>,
}
impl Catalog {
    fn select(self) -> Result<Model> {
        self.models
            .into_iter()
            .find(|m| m.visibility == "list" && !m.slug.is_empty() && !m.display_name.is_empty())
            .context("This account has no models available for ChatGPT plan usage.")
    }
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context(INVALID)?
        .as_secs())
}

fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into()
}

// Never surface OAuth responses, credentials or URLs in error chains.
fn read_json<T: DeserializeOwned>(mut response: ureq::http::Response<ureq::Body>) -> Result<T> {
    match response.status().as_u16() {
        200 => {}
        400 | 401 => bail!(RECONNECT),
        403 => bail!(PERMISSION),
        429 => bail!("ChatGPT usage limit reached. Manage usage in ChatGPT or try again later."),
        _ => bail!(NETWORK),
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| anyhow::anyhow!(NETWORK))?;
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!(INVALID))
}

fn get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    read_json(
        http()
            .get(url)
            .call()
            .map_err(|_| anyhow::anyhow!(NETWORK))?,
    )
}

#[derive(Deserialize)]
struct GrantResponse {
    token_type: String,
    access_token: String,
    refresh_token: String,
    id_token: Option<String>,
    scope: Option<String>,
    expires_in: u64,
    #[serde(default)]
    earliest_refresh_at: Option<u64>,
}

impl GrantResponse {
    fn session(self, time: u64, current: Option<&Session>) -> Result<Session> {
        // A refresh may omit an unchanged scope or ID token. Only carry them
        // over from the same verified registration, never from another login.
        let scope = self
            .scope
            .or_else(|| current.map(|s| s.scope.clone()))
            .context(PERMISSION)?;
        let id_token = self
            .id_token
            .or_else(|| current.map(|s| s.id_token.clone()))
            .context(INVALID)?;
        let granted = |name| scope.split_ascii_whitespace().any(|s| s == name);
        ensure!(
            granted("chatgpt.tokens.use.direct") && granted("resource.invoke"),
            PERMISSION
        );
        ensure!(
            self.token_type.eq_ignore_ascii_case("bearer")
                && !self.access_token.is_empty()
                && self.access_token.bytes().all(|b| b.is_ascii_graphic())
                && !self.refresh_token.is_empty()
                && !id_token.is_empty()
                && self.expires_in > 0,
            INVALID
        );
        Ok(Session {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            id_token,
            scope,
            expires_at: time.checked_add(self.expires_in).context(INVALID)?,
            earliest_refresh_at: self.earliest_refresh_at.unwrap_or_default(),
        })
    }
}

fn exchange(fields: &[(&str, &str)], current: Option<&Session>) -> Result<Session> {
    let time = now()?;
    let response = http()
        .post("https://auth.openai.com/api/accounts/oauth/token")
        .send_form(fields.iter().copied())
        .map_err(|_| anyhow::anyhow!(NETWORK))?;
    read_json::<GrantResponse>(response)?.session(time, current)
}

#[derive(Deserialize)]
struct Identity {
    sub: String,
    email: Option<String>,
    nonce: Option<String>,
    azp: Option<String>,
    aud: Value,
    iat: u64,
}

fn verify_identity(token: &str, client_id: &str, nonce: Option<&str>) -> Result<Identity> {
    let header = decode_header(token).map_err(|_| anyhow::anyhow!(INVALID))?;
    ensure!(header.alg == Algorithm::RS256, INVALID);
    let kid = header.kid.context(INVALID)?;
    let jwks: Value = get_json("https://auth.openai.com/.well-known/jwks.json")?;
    let key = jwks["keys"]
        .as_array()
        .context(INVALID)?
        .iter()
        .find(|k| {
            k["kid"] == kid
                && k["kty"] == "RSA"
                && (k["use"].is_null() || k["use"] == "sig")
                && (k["alg"].is_null() || k["alg"] == "RS256")
        })
        .context(INVALID)?;
    let key = DecodingKey::from_rsa_components(
        key["n"].as_str().context(INVALID)?,
        key["e"].as_str().context(INVALID)?,
    )
    .map_err(|_| anyhow::anyhow!(INVALID))?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_audience(&[client_id]);
    validation.set_issuer(&[ISSUER]);
    validation.set_required_spec_claims(&["sub", "exp", "iss", "aud"]);
    validation.validate_nbf = true;
    validation.leeway = 0;
    let identity = decode::<Identity>(token, &key, &validation)
        .map_err(|_| anyhow::anyhow!(INVALID))?
        .claims;
    ensure!(
        !identity.sub.is_empty() && identity.iat <= now()? + 60,
        INVALID
    );
    ensure!(
        nonce.is_none() || identity.nonce.as_deref() == nonce,
        INVALID
    );
    if identity.azp.is_some() || identity.aud.as_array().is_some_and(|a| a.len() > 1) {
        ensure!(identity.azp.as_deref() == Some(client_id), INVALID);
    }
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn identity_alone_never_enables_plan_usage() {
        let mut grant = json!({"access_token":"sensitive","id_token":"id","refresh_token":"refresh","token_type":"Bearer","expires_in":3600,"scope":"openid resource.invoke"});
        let parse = |value: &Value| {
            serde_json::from_value::<GrantResponse>(value.clone())
                .unwrap()
                .session(100, None)
        };
        assert!(parse(&grant).is_err());
        grant["scope"] = json!("resource.invoke chatgpt.tokens.use.direct");
        assert_eq!(parse(&grant).unwrap().expires_at, 3700);
        grant["expires_in"] = json!(0);
        assert!(parse(&grant).is_err());
        assert_eq!(
            verify_identity("sensitive", "client", Some("nonce"))
                .err()
                .unwrap()
                .to_string(),
            INVALID
        );
    }

    #[test]
    fn refresh_replaces_tokens_together_and_checks_any_new_scope() {
        let previous = Session {
            access_token: "old".into(),
            refresh_token: "previous".into(),
            id_token: "hint".into(),
            scope: "resource.invoke chatgpt.tokens.use.direct".into(),
            expires_at: 50,
            earliest_refresh_at: 0,
        };
        let mut grant = json!({"access_token":"new","refresh_token":"rotated","token_type":"Bearer","expires_in":300});
        let parse = |value: &Value| serde_json::from_value::<GrantResponse>(value.clone()).unwrap();
        assert!(parse(&grant).session(100, None).is_err());
        let next = parse(&grant).session(100, Some(&previous)).unwrap();
        assert_eq!(next.refresh_token, "rotated");
        assert_eq!(next.access_token, "new");
        assert_eq!(next.expires_at, 400);
        assert_eq!(next.id_token, "hint");
        grant["scope"] = json!("openid");
        assert!(parse(&grant).session(100, Some(&previous)).is_err());
    }

    #[test]
    fn use_first_visible_model_from_this_accounts_catalog() {
        let catalog: Catalog = serde_json::from_value(json!({"models":[
            {"slug":"hidden","visibility":"hide","display_name":"Hidden"},
            {"slug":"allowed","visibility":"list","display_name":"Allowed"}
        ]}))
        .unwrap();
        assert_eq!(catalog.select().unwrap().slug, "allowed");
        assert!(Catalog { models: vec![] }.select().is_err());
    }
}
