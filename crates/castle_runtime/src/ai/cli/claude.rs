//! Who the CLI is signed in as, what it can run and how much of the plan is
//! left. Castle reads what the CLI reports and never sees its credentials.
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use chrono::DateTime;
use serde_json::{Value, json};
use tokio::{process::Command, time::timeout};

use super::{
    Account, AccountUsage, Agent, Model, Process, Snapshot, UsageLimit, UsageWindow, mark_default,
};

pub(crate) struct Cli {
    pub(crate) executable: PathBuf,
    pub(crate) path: OsString,
    pub(crate) home: PathBuf,
    pub(crate) projects: PathBuf,
}

impl Cli {
    pub(crate) fn find() -> Result<Option<Self>> {
        let Some((executable, path)) = super::process::find("claude")? else {
            return Ok(None);
        };
        let home = env::home_dir().context("Could not locate your home folder.")?;
        let config =
            env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.join(".claude"), Into::into);
        Ok(Some(Self {
            executable,
            path,
            projects: config.join("projects"),
            home,
        }))
    }

    pub(crate) fn command(&self, folder: &Path) -> Command {
        let mut command = Command::new(&self.executable);
        command
            .args(["--print", "--verbose"])
            .args(["--input-format", "stream-json"])
            .args(["--output-format", "stream-json"])
            .current_dir(folder);
        // A key or another provider in Castle's own environment must not pay
        // for a turn. Keep only where the CLI looks for its sign-in.
        for (name, _) in env::vars_os() {
            let text = name.to_string_lossy();
            if (text.starts_with("ANTHROPIC_") || text.starts_with("CLAUDE"))
                && !matches!(&*text, "CLAUDE_CONFIG_DIR" | "CLAUDE_CODE_OAUTH_TOKEN")
            {
                command.env_remove(&name);
            }
        }
        command
            .env("PATH", &self.path)
            // Either could start a turn after Castle shows the last one ended.
            .env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1")
            .env("CLAUDE_CODE_DISABLE_CRON", "1");
        command
    }

    pub(crate) fn probe(&self) -> Command {
        let mut command = self.command(&self.home);
        command.args(["--safe-mode", "--no-session-persistence"]);
        command
    }
}

pub(crate) fn control(id: &str, request: Value) -> Value {
    json!({"type":"control_request","request_id":id,"request":request})
}

#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    SignedOut,
    /// An API key or a cloud provider would pay for the turn.
    NotSubscription,
}

pub(crate) fn read(account: &Value) -> Result<Account, Refused> {
    let text = |key: &str| account[key].as_str().filter(|s| !s.is_empty());
    if account["apiProvider"] != "firstParty" || text("apiKeySource").is_some_and(|s| s != "none") {
        return Err(Refused::NotSubscription);
    }
    let Some(plan) = text("subscriptionType") else {
        return Err(if text("tokenSource").is_none_or(|s| s == "none") {
            Refused::SignedOut
        } else {
            Refused::NotSubscription
        });
    };
    Ok(Account {
        plan: plan.into(),
        owner: json!(["claude", account["email"], account["organization"]]).to_string(),
    })
}

/// `settings` is the `get_settings` reply, which knows the user's own choice.
pub(super) fn models(initialized: &Value, settings: &Value) -> Vec<Model> {
    let mut models: Vec<Model> = vec![];
    for m in initialized["models"].as_array().into_iter().flatten() {
        let is_default = m["value"] == "default";
        // Aliases such as "default" name a model that is also listed.
        let Some(id) = m["resolvedModel"].as_str().or_else(|| m["value"].as_str()) else {
            continue;
        };
        let is_obsolete = ["description", "displayName"].iter().any(|key| {
            m[*key].as_str().is_some_and(|text| {
                text.split(['·', '('])
                    .any(|part| Model::described_as_obsolete(Some(part)))
            })
        });
        if let Some(known) = models.iter_mut().find(|known| known.id == id) {
            known.is_default |= is_default;
            known.is_obsolete |= is_obsolete;
            continue;
        }
        if id == "default" {
            continue;
        }
        models.push(Model {
            id: id.into(),
            efforts: m["supportedEffortLevels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e.as_str().map(String::from))
                .collect(),
            default_effort: String::new(),
            is_default,
            is_obsolete,
        });
    }
    // A configured model may be absent from the CLI catalog. Compare it
    // against the advertised releases without letting it supersede them.
    let mut latest = std::collections::HashMap::new();
    for model in &models {
        if let Some((family, version)) = release(&model.id) {
            let current = latest.entry(family.to_owned()).or_default();
            *current = version.max(*current);
        }
    }
    if let Some(id) = settings["applied"]["model"].as_str() {
        mark_default(&mut models, id);
    }
    for model in &mut models {
        if let Some((family, version)) = release(&model.id) {
            model.is_obsolete |= latest.get(family).is_some_and(|current| version < *current);
        }
    }
    models
}

fn release(id: &str) -> Option<(&str, (u16, u16))> {
    let id = id.strip_prefix("claude-")?;
    // Dated snapshots of the same release share a version.
    let id = match id.rsplit_once('-') {
        Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => id,
    };
    // Older IDs put the family last, e.g. claude-3-5-sonnet.
    let (first, rest) = id.split_once('-')?;
    let (family, version) = if first.parse::<u16>().is_ok() {
        let (version, family) = id.rsplit_once('-')?;
        (family, version)
    } else {
        (first, rest)
    };
    if !matches!(family, "opus" | "sonnet" | "haiku" | "fable") {
        return None;
    }
    let (major, minor) = version.split_once('-').unwrap_or((version, "0"));
    Some((family, (major.parse().ok()?, minor.parse().ok()?)))
}

fn window(label: &str, used: f64, resets_at: Option<i64>) -> UsageWindow {
    UsageWindow {
        label: label.into(),
        remaining_percent: (100. - used).clamp(0., 100.).round() as u8,
        resets_at,
    }
}

/// Plan limits from the `get_usage` reply. Empty when the CLI has none.
fn limits(usage: &Value) -> Vec<UsageLimit> {
    let limits = &usage["rate_limits"];
    let read = |label: &str, value: &Value| {
        let resets = value["resets_at"]
            .as_str()
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.timestamp());
        Some(window(label, value["utilization"].as_f64()?, resets))
    };
    let mut groups = vec![UsageLimit {
        name: "Claude".into(),
        primary: read("5h", &limits["five_hour"]),
        secondary: read("7d", &limits["seven_day"]),
    }];
    let scoped = limits["model_scoped"].as_array().into_iter().flatten();
    groups.extend(scoped.filter_map(|model| {
        Some(UsageLimit {
            name: model["display_name"].as_str()?.into(),
            primary: None,
            secondary: read("7d", model),
        })
    }));
    groups.retain(|group| group.windows().next().is_some());
    groups
}

/// Applies the limits that come with each turn. Returns whether any changed.
pub(crate) fn update_limits(groups: &mut Vec<UsageLimit>, info: &Value) -> bool {
    let windows = &info["unifiedWindows"];
    let read = |label: &str, kind: &str| {
        let value = &windows[kind];
        // A rejection can identify just the blocked window, without utilization.
        if info["status"] == "rejected" && info["rateLimitType"] == kind {
            let reset = info["resetsAt"]
                .as_i64()
                .or_else(|| value["resetsAt"].as_i64());
            return Some(window(label, 100., reset));
        }
        let used = value["utilization"].as_f64()? * 100.;
        Some(window(label, used, value["resetsAt"].as_i64()))
    };
    let primary = read("5h", "five_hour");
    let secondary = read("7d", "seven_day");
    if primary.is_none() && secondary.is_none() {
        return false;
    }
    if groups.first().is_none_or(|group| group.name != "Claude") {
        groups.insert(
            0,
            UsageLimit {
                name: "Claude".into(),
                ..Default::default()
            },
        );
    }
    let group = &mut groups[0];
    group.primary = primary.or(group.primary.take());
    group.secondary = secondary.or(group.secondary.take());
    true
}

/// Transport failures are distinct from a CLI that reported no subscription.
pub(crate) type Status = Result<Snapshot, Refused>;

pub(crate) async fn probe(command: Command) -> Result<Status> {
    let mut process =
        Process::spawn(command, Stdio::null()).context("Could not launch the Claude CLI.")?;
    for (id, request) in [
        ("account", json!({"subtype":"initialize"})),
        ("settings", json!({"subtype":"get_settings"})),
        // Leave out the report that reads a week of local conversations.
        (
            "usage",
            json!({"subtype":"get_usage","skip_behaviors":true}),
        ),
    ] {
        process.send(&control(id, request)).await?;
    }
    let (mut account, mut usage) = (None, None);
    let mut settings = Value::Null;
    let limit = Duration::from_secs(30);
    // Usage needs the network. Signing in must not depend on it. Settings
    // come before usage, and an older CLI may not know them.
    while account.is_none() || usage.is_none() {
        let wait = if account.is_none() {
            limit
        } else {
            Duration::from_secs(10)
        };
        let Ok(line) = timeout(wait, process.next_line()).await else {
            break;
        };
        let Some(line) = line? else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let response = &message["response"];
        match response["request_id"].as_str() {
            Some("account") if message["type"] == "control_response" => {
                if let Some(error) = response["error"].as_str() {
                    bail!("Claude reported an error. {error}");
                }
                account = Some(response["response"].clone());
            }
            Some("settings") if message["type"] == "control_response" => {
                settings = response["response"].clone();
            }
            Some("usage") if message["type"] == "control_response" => {
                usage = Some(response["response"].clone());
            }
            _ => {}
        }
    }
    process.close_input();
    let _ = timeout(Duration::from_secs(2), process.child.wait()).await;
    let initialized = account
        .context("Claude did not answer. Check that `claude` works in Terminal, then try again.")?;
    Ok(read(&initialized["account"]).map(|account| Snapshot {
        agent: Agent::Claude,
        account,
        models: models(&initialized, &settings),
        usage: AccountUsage {
            groups: limits(&usage.unwrap_or_default()),
            resets: None,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_subscription_and_refuses_everything_else() {
        let plan = json!({"email":"a@example.org","organization":"Org",
            "subscriptionType":"Claude Pro","apiProvider":"firstParty"});
        let account = read(&plan).unwrap();
        assert_eq!(account.plan, "Claude Pro");
        let mut other = plan.clone();
        other["organization"] = json!("Work");
        assert_ne!(read(&other).unwrap().owner, account.owner);

        let signed_out = json!({"tokenSource":"none","apiProvider":"firstParty"});
        assert_eq!(read(&signed_out), Err(Refused::SignedOut));
        for account in [
            json!({"tokenSource":"claude.ai","apiKeySource":"ANTHROPIC_API_KEY","apiProvider":"firstParty"}),
            // A key in Claude's settings wins even while a plan is signed in.
            json!({"subscriptionType":"Claude Pro","apiKeySource":"apiKeyHelper","apiProvider":"firstParty"}),
            json!({"apiProvider":"bedrock"}),
            json!({"subscriptionType":"Claude Pro","apiProvider":"gateway"}),
            json!({}),
        ] {
            assert_eq!(read(&account), Err(Refused::NotSubscription), "{account}");
        }
    }

    #[test]
    fn lists_each_model_once_by_the_name_the_cli_reports_back() {
        let reply = json!({"models":[
            {"value":"default","resolvedModel":"claude-opus-5-6","supportedEffortLevels":["low","high"]},
            {"value":"opus","resolvedModel":"claude-opus-5-6","description":"Legacy model"},
            {"value":"custom"}
        ]});
        let list = models(&reply, &Value::Null);
        let ids: Vec<_> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["claude-opus-5-6", "custom"]);
        assert_eq!(list[0].efforts, ["low", "high"]);
        assert!(list[0].is_obsolete);
        assert!(!list[1].is_obsolete);
        // An older CLI doesn't say which model its default is.
        let unnamed = json!({"models":[{"value":"default"},{"value":"opus"}]});
        let ids: Vec<_> = models(&unnamed, &Value::Null)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["opus"]);
    }

    #[test]
    fn groups_older_claude_releases_even_when_selected_in_settings() {
        let reply = json!({"models":[
            {"value":"opus","resolvedModel":"claude-opus-5-10"},
            {"value":"claude-opus-5-9"},
            {"value":"claude-haiku-5-5"},
            {"value":"claude-3-5-haiku-20241022"},
            {"value":"claude-sonnet-5-6","description":"Sonnet 5.6 · Previous generation"},
            {"value":"custom","displayName":"Custom (Legacy)"}
        ]});
        let settings = json!({"applied":{"model":"claude-opus-4-20250514"}});
        let list = models(&reply, &settings);
        assert!(list[0].is_default);
        let obsolete: Vec<_> = list
            .iter()
            .filter(|m| m.is_obsolete)
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(
            obsolete,
            [
                "claude-opus-4-20250514",
                "claude-opus-5-9",
                "claude-3-5-haiku-20241022",
                "claude-sonnet-5-6",
                "custom"
            ]
        );
    }

    #[test]
    fn marks_the_model_chosen_in_claude_settings_as_the_default() {
        let reply = json!({"models":[
            {"value":"default","resolvedModel":"claude-opus-5-6"},
            {"value":"sonnet","resolvedModel":"claude-sonnet-5-6"}
        ]});
        let default = |settings| {
            let list = models(&reply, &settings);
            let mut found = list.iter().filter(|m| m.is_default).map(|m| m.id.clone());
            let id = found.next().unwrap();
            assert!(found.next().is_none());
            (id, list.len())
        };
        assert_eq!(default(Value::Null), ("claude-opus-5-6".into(), 2));
        let sonnet = json!({"applied":{"model":"claude-sonnet-5-6"}});
        assert_eq!(default(sonnet), ("claude-sonnet-5-6".into(), 2));
        // One the list leaves out still has to be offered.
        let other = json!({"applied":{"model":"claude-other"}});
        assert_eq!(default(other), ("claude-other".into(), 3));
    }

    #[test]
    fn reads_plan_limits_and_keeps_them_current_during_a_turn() {
        assert!(limits(&json!({"rate_limits":null})).is_empty());
        let mut groups = limits(&json!({"rate_limits":{
            "five_hour":{"utilization":5,"resets_at":"2026-12-25T06:10:00+00:00"},
            "seven_day":{"utilization":27,"resets_at":null},
            "model_scoped":[{"display_name":"Fable","utilization":90,"resets_at":null}]
        }}));
        let first = groups[0].primary.as_ref().unwrap();
        assert_eq!(
            (first.remaining_percent, first.resets_at),
            (95, Some(1798179000))
        );
        assert_eq!(groups[1].name, "Fable");
        assert!(update_limits(
            &mut groups,
            &json!({"unifiedWindows":{"five_hour":{"utilization":0.5,"resetsAt":1798179000}}})
        ));
        assert_eq!(groups[0].primary.as_ref().unwrap().remaining_percent, 50);
        assert_eq!(groups[0].secondary.as_ref().unwrap().remaining_percent, 73);
        assert!(!update_limits(&mut groups, &json!({"status":"allowed"})));
        assert!(update_limits(
            &mut groups,
            &json!({
                "status":"rejected", "rateLimitType":"seven_day", "resetsAt":1798179010
            })
        ));
        let blocked = groups[0].secondary.as_ref().unwrap();
        assert_eq!(
            (blocked.remaining_percent, blocked.resets_at),
            (0, Some(1798179010))
        );
    }
}
