//! Public-client authorization for open-source apps. The listener and PKCE
//! verifier belong to one attempt. Dropping it closes the ephemeral port.
use anyhow::{Context, Result, bail, ensure};
use oauth2::{
    AuthUrl, ClientId, CsrfToken, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope,
    basic::BasicClient,
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use url::Url;

use super::{ISSUER, Profile, RESOURCE, exchange, verify_identity};

const NEW_CLIENT: &str = "dynamic_agent_client";
const CALLBACK: &str = "/auth/callback";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const INCOMPLETE: &str = "ChatGPT sign-in was incomplete. Please try again.";
const CANCELLED: &str = "ChatGPT sign-in was cancelled.";

pub struct Login {
    url: Url,
    listener: TcpListener,
    redirect: String,
    state: CsrfToken,
    nonce: CsrfToken,
    verifier: PkceCodeVerifier,
    expected: Option<(String, String)>,
}

struct Grant {
    client_id: String,
    code: String,
}

impl Login {
    pub fn start(host_id: &str, profile: Option<&Profile>) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .context("Couldn’t open a local ChatGPT sign-in callback.")?;
        listener.set_nonblocking(true)?;
        let redirect = format!("http://{}{CALLBACK}", listener.local_addr()?);
        let client_id = profile.map_or(NEW_CLIENT, |p| &p.client_id);
        let client = BasicClient::new(ClientId::new(client_id.into()))
            .set_auth_uri(AuthUrl::new(format!("{ISSUER}/api/accounts/authorize"))?)
            .set_redirect_uri(RedirectUrl::new(redirect.clone())?);
        let nonce = CsrfToken::new_random();
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let mut auth = client
            .authorize_url(CsrfToken::new_random)
            .add_scopes(SCOPES.split_whitespace().map(|s| Scope::new(s.to_owned())))
            .set_pkce_challenge(challenge)
            .add_extra_param("ext_agent_host_id", host_id)
            .add_extra_param("resource", RESOURCE)
            .add_extra_param("nonce", nonce.secret().as_str());
        if let Some(previous) = profile {
            if let Some(session) = &previous.session {
                auth = auth.add_extra_param("id_token_hint", session.id_token.as_str());
            }
            if let Some(email) = &previous.email {
                auth = auth.add_extra_param("login_hint", email.as_str());
            }
        } else {
            auth = auth.add_extra_param("agent_name_hint", "Castle");
        }
        let (url, state) = auth.url();
        Ok(Self {
            listener,
            redirect,
            url,
            state,
            nonce,
            verifier,
            expected: profile.map(|p| (p.client_id.clone(), p.subject.clone())),
        })
    }

    /// May include an identity hint. Only pass this to the system browser.
    pub fn browser_url(&self) -> &str {
        self.url.as_str()
    }

    pub fn finish(self, cancelled: &AtomicBool) -> Result<Profile> {
        let Grant { client_id, code } = self.wait(cancelled)?;
        drop(self.listener);
        ensure!(!cancelled.load(Ordering::Acquire), CANCELLED);
        let session = exchange(
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("code_verifier", self.verifier.secret()),
                ("redirect_uri", &self.redirect),
                ("resource", RESOURCE),
            ],
            None,
        )?;
        let identity = verify_identity(&session.id_token, &client_id, Some(self.nonce.secret()))?;
        if let Some((_, subject)) = self.expected {
            ensure!(
                identity.sub == subject,
                "ChatGPT returned a different account. Add it as a new account instead."
            );
        }
        let mut profile = Profile {
            client_id,
            subject: identity.sub,
            email: identity.email,
            session: Some(session),
            model: None,
        };
        ensure!(!cancelled.load(Ordering::Acquire), CANCELLED);
        profile.select_model()?;
        Ok(profile)
    }

    fn wait(&self, cancelled: &AtomicBool) -> Result<Grant> {
        let until = Instant::now() + Duration::from_secs(180);
        while Instant::now() < until {
            ensure!(!cancelled.load(Ordering::Acquire), CANCELLED);
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let grant = self.receive(&mut stream);
                    let (status, message) = match &grant {
                        Some(Ok(_)) => (
                            "200 OK",
                            "Return to Castle to finish signing in. You may close this tab.",
                        ),
                        Some(Err(_)) => (
                            "400 Bad Request",
                            "Sign-in did not finish. Return to Castle.",
                        ),
                        None => ("400 Bad Request", "Invalid callback."),
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\r\n{message}"
                    );
                    if let Some(grant) = grant {
                        return grant;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(75))
                }
                Err(_) => bail!(INCOMPLETE),
            }
        }
        bail!("ChatGPT sign-in timed out. Please try again.")
    }

    fn receive(&self, stream: &mut TcpStream) -> Option<Result<Grant>> {
        let limit = Duration::from_secs(2);
        // BSD may inherit the listener’s nonblocking flag on accept.
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(limit)).ok()?;
        stream.set_write_timeout(Some(limit)).ok()?;
        let mut buf = [0; 16384];
        let mut len = 0;
        let start = Instant::now();
        while start.elapsed() < limit {
            let count = stream.read(&mut buf[len..]).ok()?;
            if count == 0 {
                return None;
            }
            len += count;
            let mut headers = [httparse::EMPTY_HEADER; 64];
            let mut request = httparse::Request::new(&mut headers);
            if request.parse(&buf[..len]).ok()?.is_partial() {
                continue;
            }
            let mut hosts = request
                .headers
                .iter()
                .filter(|h| h.name.eq_ignore_ascii_case("host"));
            if request.method != Some("GET")
                || hosts.next()?.value != self.listener.local_addr().ok()?.to_string().as_bytes()
                || hosts.next().is_some()
            {
                return None;
            }
            return self.callback(request.path?);
        }
        None
    }

    // Ignore unrelated browser traffic or stale attempts. Validate state
    // before processing either a code or an authorization error.
    fn callback(&self, target: &str) -> Option<Result<Grant>> {
        let (path, query) = target.split_once('?')?;
        if path != CALLBACK {
            return None;
        }
        let mut params = HashMap::new();
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            if params.insert(k, v).is_some() {
                return None;
            }
        }
        if params.get("state")?.as_ref() != self.state.secret() {
            return None;
        }
        Some((|| {
            if params.contains_key("error") {
                bail!("ChatGPT plan access wasn’t authorized. Your connection is unchanged.");
            }
            ensure!(
                params.get("iss").is_none_or(|iss| iss == ISSUER),
                INCOMPLETE
            );
            let supplied = params.get("client_id").map(|s| s.as_ref());
            let client_id = if let Some((client_id, _)) = &self.expected {
                ensure!(supplied.is_none_or(|id| id == client_id), INCOMPLETE);
                client_id.clone()
            } else {
                supplied
                    .filter(|id| !id.is_empty() && *id != NEW_CLIENT)
                    .context(INCOMPLETE)?
                    .to_owned()
            };
            let code = params
                .get("code")
                .filter(|c| !c.is_empty())
                .context(INCOMPLETE)?
                .to_string();
            Ok(Grant { code, client_id })
        })())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_matching_single_use_callback_can_complete_registration() {
        let login = Login::start("host", None).unwrap();
        let args: HashMap<_, _> = login.url.query_pairs().collect();
        assert_eq!(args["code_challenge_method"], "S256");
        assert_eq!(args["agent_name_hint"], "Castle");
        assert_eq!(args["client_id"], NEW_CLIENT);
        assert!(args["redirect_uri"].starts_with("http://127.0.0.1:"));
        assert_ne!(args["nonce"], args["state"]);
        assert_eq!(args["scope"], SCOPES);
        let path = format!("{CALLBACK}?state={}", args["state"]);
        assert!(
            login
                .callback("/auth/callback?state=bad&error=access_denied")
                .is_none()
        );
        assert!(login.callback(&format!("{path}&state=duplicate")).is_none());
        for extra in [
            "&error=access_denied&code=x",
            "&code=x",
            "&code=x&client_id=dynamic_agent_client",
        ] {
            assert!(login.callback(&format!("{path}{extra}")).unwrap().is_err());
        }
        assert_eq!(
            login
                .callback(&format!("{path}&code=abc&client_id=issued"))
                .unwrap()
                .unwrap()
                .client_id,
            "issued"
        );
        assert!(login.wait(&AtomicBool::new(true)).is_err());
    }
    #[test]
    fn loopback_rejects_an_unrelated_host_and_returns_no_secrets_to_the_browser() {
        let login = Login::start("host", None).unwrap();
        let addr = login.listener.local_addr().unwrap();
        let query = format!(
            "/auth/callback?state={}&code=secret-code&client_id=issued",
            login.state.secret()
        );
        let client = thread::spawn(move || {
            for host in ["other.example".to_owned(), addr.to_string()] {
                let mut stream = TcpStream::connect(addr).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                write!(stream, "GET {query} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                assert!(response.starts_with(if host == "other.example" {
                    "HTTP/1.1 400"
                } else {
                    "HTTP/1.1 200"
                }));
                assert!(response.contains("Cache-Control: no-store"));
                assert!(!response.contains("secret-code"));
            }
        });
        let grant = login.wait(&AtomicBool::new(false)).unwrap();
        client.join().unwrap();
        assert_eq!(grant.code, "secret-code");
        assert_eq!(grant.client_id, "issued");
    }

    #[test]
    fn reconnect_is_bound_to_registration_and_host() {
        let profile = Profile {
            subject: "one".into(),
            client_id: "known".into(),
            email: Some("a@example.org".into()),
            session: None,
            model: None,
        };
        let login = Login::start("host", Some(&profile)).unwrap();
        let args: HashMap<_, _> = login.url.query_pairs().collect();
        assert_eq!(args["client_id"], "known");
        assert_eq!(args["ext_agent_host_id"], "host");
        assert!(!args.contains_key("agent_name_hint") && !args.contains_key("id_token_hint"));
        let path = format!("{CALLBACK}?state={}&code=abc", args["state"]);
        assert_eq!(login.callback(&path).unwrap().unwrap().client_id, "known");
        assert!(
            login
                .callback(&format!("{path}&client_id=other"))
                .unwrap()
                .is_err()
        );
    }
}
