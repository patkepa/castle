//! Scripted CLIs. No account files, model calls or local installations.
use super::*;
use crate::ai::{Ai, Error};
use std::time::Duration;
use tokio::process::Command;

async fn inspect_command(
    agent: Agent,
    command: tokio::process::Command,
) -> Result<Snapshot, Error> {
    match agent {
        Agent::Codex => codex::inspect(command).await,
        Agent::Claude => claude::probe(command)
            .await
            .map_err(|_| Error::Failed)?
            .map_err(|_| Error::AccountRequired),
    }
}

async fn inspect_script(agent: Agent, script: &str) -> Result<Snapshot, Error> {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new("/bin/sh");
    command
        .env_clear()
        .current_dir(dir.path())
        .arg("-c")
        .arg(format!(
            r#"
expect() {{
    IFS= read -r line || exit 1
    case "$line" in *"$1"*) ;; *) exit 2 ;; esac
}}
{script}
# Both clients should close stdin without sending any further requests.
if IFS= read -r extra; then echo "$extra" > unexpected; fi
"#
        ));
    let result = Ai::new()
        .unwrap()
        .dispatch(Duration::from_secs(5), inspect_command(agent, command))
        .await;
    assert!(!dir.path().join("unexpected").exists());
    result
}

#[tokio::test]
async fn codex_probe_matches_out_of_order_replies_without_opening_a_thread() {
    let snapshot = inspect_script(Agent::Codex, r#"
expect '"method":"initialize"'
echo '{"id":1,"result":{}}'
expect '"method":"initialized"'
expect account/read
echo '{"id":2,"result":{"userId":"a","account":{"type":"chatgpt","planType":"pro","workspaceName":"w"}}}'
expect config/read
expect account/rateLimits/read
echo '{"id":4,"result":{"rateLimits":{"primary":{"usedPercent":27}}}}'
echo '{"id":3,"result":{"config":{"model":"configured"}}}'
expect model/list
echo '{"id":5,"result":{"data":[{"model":"hidden","hidden":true},{"model":"gpt-6-luna","supportedReasoningEfforts":[{"reasoningEffort":"low"}]}]}}'
"#).await.unwrap();
    assert_eq!(snapshot.account.owner, r#"["a","w"]"#);
    assert_eq!(snapshot.account.plan, "pro");
    assert_eq!(
        snapshot.usage.groups[0]
            .primary
            .as_ref()
            .unwrap()
            .remaining_percent,
        73
    );
    assert_eq!(snapshot.models.len(), 2);
    assert!(snapshot.models[0].is_default);
    assert_eq!(snapshot.models[0].id, "configured");
    assert!(TitleModel::new(Agent::Codex, &snapshot.account.owner, &snapshot.models).is_ok());
}

#[tokio::test]
async fn claude_probe_uses_only_control_requests_and_reports_the_signed_in_plan() {
    let snapshot = inspect_script(Agent::Claude, r#"
expect '"subtype":"initialize"'
expect get_settings
expect '"skip_behaviors":true'
echo '{"type":"control_response","response":{"request_id":"settings","response":{"applied":{"model":"configured"}}}}'
echo '{"type":"control_response","response":{"request_id":"account","response":{"account":{"email":"a","organization":"w","subscriptionType":"Pro","apiProvider":"firstParty"},"models":[{"value":"haiku","resolvedModel":"claude-haiku-5-5","supportedEffortLevels":["low"]}]}}}'
echo '{"type":"control_response","response":{"request_id":"usage","response":{"rate_limits":{"five_hour":{"utilization":22}}}}}'
"#).await.unwrap();
    assert_eq!(snapshot.account.owner, r#"["claude","a","w"]"#);
    assert_eq!(snapshot.account.plan, "Pro");
    assert_eq!(
        snapshot.usage.groups[0]
            .primary
            .as_ref()
            .unwrap()
            .remaining_percent,
        78
    );
    assert_eq!(snapshot.models[0].id, "configured");
    assert!(TitleModel::new(Agent::Claude, &snapshot.account.owner, &snapshot.models).is_ok());
}

#[tokio::test]
async fn probes_refuse_api_billing_and_never_start_login() {
    let codex = inspect_script(
        Agent::Codex,
        r#"
expect initialize
echo '{"id":1,"result":{}}'
expect initialized
expect account/read
echo '{"id":2,"result":{"account":{"type":"apiKey"}}}'
"#,
    )
    .await;
    assert_eq!(codex.unwrap_err(), Error::AccountRequired);
    let claude = inspect_script(Agent::Claude, r#"
expect initialize
expect get_settings
expect get_usage
echo '{"type":"control_response","response":{"request_id":"account","response":{"account":{"apiKeySource":"key","apiProvider":"firstParty","subscriptionType":"Pro"}}}}'
echo '{"type":"control_response","response":{"request_id":"usage","response":{}}}'
"#).await;
    assert_eq!(claude.unwrap_err(), Error::AccountRequired);
}

#[tokio::test]
async fn codex_rejects_a_catalog_if_the_account_changes_during_discovery() {
    let result = inspect_script(
        Agent::Codex,
        r#"
expect initialize
echo '{"id":1,"result":{}}'
expect initialized
expect account/read
echo '{"id":2,"result":{"userId":"a","account":{"type":"chatgpt"}}}'
expect config/read
expect account/rateLimits/read
echo '{"method":"account/updated","params":{}}'
expect account/read
echo '{"id":3,"result":{}}'
expect model/list
echo '{"id":6,"result":{"data":[]}}'
echo '{"id":4,"result":{}}'
echo '{"id":5,"result":{"userId":"b","account":{"type":"chatgpt"}}}'
"#,
    )
    .await;
    assert_eq!(result.unwrap_err(), Error::Failed);
}
