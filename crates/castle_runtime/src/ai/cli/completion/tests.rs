use super::*;
use crate::ai::{Task, ThreadTitle};

const CODEX: &str = r#"
expect '"experimentalApi":true'
echo '{"id":1,"result":{}}'
expect initialized
expect account/read
echo '{"id":2,"result":{"userId":"a","account":{"type":"chatgpt","workspaceName":"w"}}}'
expect '"isolatedDynamicTools":true'
case "$line" in *'private prompt'*) exit 2 ;; esac
echo '{"id":3,"result":{"isolatedDynamicTools":true,"thread":{"id":"title","cwd":"'"$PWD"'","ephemeral":true,"environments":[]},"model":"'"$model"'","modelProvider":"openai","cwd":"'"$PWD"'","approvalPolicy":"never","sandbox":{"type":"readOnly","networkAccess":false}}}'
"#;

const CLAUDE: &str = r#"
expect '"subtype":"initialize"'
echo '{"type":"control_response","response":{"request_id":"account","subtype":"success","response":{"current_permission_mode":"dontAsk","account":{"apiProvider":"firstParty","email":"a","organization":"w","subscriptionType":"Pro"},"models":[{"value":"'"$model"'","supportedEffortLevels":["'"$effort"'"]}]}}}'
"#;

async fn run(agent: Agent, script: &str, sends_input: bool) -> Result<String, Error> {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let (owner, target) = match agent {
        Agent::Codex => (r#"["a","w"]"#, Provider::OpenAi.defaults().fast),
        Agent::Claude => (r#"["claude","a","w"]"#, Provider::Anthropic.defaults().fast),
    };
    let catalog = [Model {
        id: target.id.into(),
        efforts: vec![target.effort.into()],
        ..Default::default()
    }];
    let model = TaskModel::new(Profile::Fast, agent, owner, &catalog).unwrap();
    let mut command = Command::new("/bin/sh");
    command
        .env_clear()
        .env("model", target.id)
        .env("effort", target.effort)
        .current_dir(&cwd)
        .arg("-c")
        .arg(format!(
            r#"
expect() {{
    IFS= read -r line || exit 1
    printf '%s\n' "$line" >> sent
    case "$line" in *"$1"*) ;; *) exit 2 ;; esac
}}
{script}
"#
        ));
    let request = Request {
        input: r#"{"prompt":"private prompt"}"#.into(),
        instructions: ThreadTitle::INSTRUCTIONS,
        max_output_tokens: ThreadTitle::MAX_OUTPUT_TOKENS,
    };
    let result = tokio::time::timeout(Duration::from_secs(3), model.run(command, &cwd, request))
        .await
        .unwrap();
    let sent = std::fs::read_to_string(cwd.join("sent")).unwrap();
    assert_eq!(
        sent.matches("private prompt").count(),
        usize::from(sends_input)
    );
    result
}

#[tokio::test]
async fn codex_uses_only_the_final_text_from_the_temporary_thread() {
    let reply = r#"
expect 'private prompt'
echo '{"method":"turn/started","params":{"threadId":"title","turn":{"id":"t"}}}'
echo '{"id":4,"result":{"turn":{"id":"t"}}}'
echo '{"method":"item/completed","params":{"threadId":"title","turnId":"t","item":{"type":"agentMessage","phase":"commentary","text":"Thinking"}}}'
echo '{"method":"item/completed","params":{"threadId":"title","turnId":"t","item":{"type":"agentMessage","phase":"final_answer","text":"Improve sidebar search"}}}'
echo '{"method":"turn/completed","params":{"threadId":"title","turn":{"id":"t","status":"completed"}}}'
"#;
    let result = run(Agent::Codex, &[CODEX, reply].concat(), true).await;
    assert_eq!(result.unwrap(), "Improve sidebar search");
}

#[tokio::test]
async fn claude_waits_for_a_verified_account_and_a_complete_reply() {
    let reply = r#"
expect 'private prompt'
echo '{"type":"system","subtype":"init","cwd":"'"$PWD"'","model":"'"$model"'","permissionMode":"dontAsk","apiKeySource":"none","tools":[]}'
echo '{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Improve sidebar search"}'
"#;
    let result = run(Agent::Claude, &[CLAUDE, reply].concat(), true).await;
    assert_eq!(result.unwrap(), "Improve sidebar search");
}

#[tokio::test]
async fn never_sends_the_prompt_if_the_account_or_isolation_is_wrong() {
    for (agent, setup, error) in [
        (
            Agent::Codex,
            CODEX.replace(
                "\"isolatedDynamicTools\":true,\"thread\"",
                "\"isolatedDynamicTools\":false,\"thread\"",
            ),
            Error::ModelUnavailable,
        ),
        (
            Agent::Codex,
            CODEX.replace("\"userId\":\"a\"", "\"userId\":\"b\""),
            Error::AccountRequired,
        ),
        (
            Agent::Claude,
            CLAUDE.replace("\"email\":\"a\"", "\"email\":\"b\""),
            Error::AccountRequired,
        ),
        (
            Agent::Claude,
            CLAUDE.replace("dontAsk", "auto"),
            Error::ModelUnavailable,
        ),
    ] {
        assert_eq!(
            run(agent, &format!("{setup}\nexpect 'private prompt'"), false).await,
            Err(error)
        );
    }
}

#[tokio::test]
async fn rejects_tools_and_incomplete_output() {
    let codex = r#"
expect 'private prompt'
echo '{"id":4,"result":{"turn":{"id":"t"}}}'
echo '{"method":"item/started","params":{"threadId":"title","turnId":"t","item":{"type":"commandExecution"}}}'
"#;
    assert_eq!(
        run(Agent::Codex, &[CODEX, codex].concat(), true).await,
        Err(Error::InvalidOutput)
    );
    let claude = r#"
expect 'private prompt'
echo '{"type":"system","subtype":"init","cwd":"'"$PWD"'","model":"'"$model"'","permissionMode":"dontAsk","apiKeySource":"none","tools":[]}'
echo '{"type":"result","subtype":"success","is_error":false,"stop_reason":"max_tokens","result":"Incomplete"}'
"#;
    assert_eq!(
        run(Agent::Claude, &[CLAUDE, claude].concat(), true).await,
        Err(Error::Failed)
    );
}
