//! Scripted children over real pipes. They never start the real CLI, load a
//! sign-in or contact a model.
use super::*;
use crate::coding::{Attachment, Options};
use std::{env, fs, os::unix::fs::PermissionsExt, path::Path};

const STORED: &str = "61fa6b97-ca45-4adf-a68b-453a4b792c24";

/// Answers the account check, then behaves as `thread` for a conversation.
/// Each start is logged with its arguments.
fn cli(root: &Path, thread: &str) -> Cli {
    let script = format!(
        r##"#!/bin/sh
expect() {{
    IFS= read -r line || exit 1
    case "$line" in *"$1"*) ;; *) echo "expected $1" >&2; exit 2 ;; esac
}}
account='{{"account":{{"email":"a","organization":"o","subscriptionType":"Claude Pro","apiProvider":"firstParty"}},"models":[{{"value":"opus","resolvedModel":"claude-opus-5-6"}}]}}'
case "$*" in *--safe-mode*)
    expect initialize
    echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"account","response":'"$account"'}}}}'
    expect get_settings
    echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"settings","response":{{"applied":{{"model":"claude-opus-5-6"}}}}}}}}'
    expect get_usage
    echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"usage","response":{{"rate_limits":{{"five_hour":{{"utilization":10}}}}}}}}}}'
    cat >/dev/null; exit ;;
esac
echo "$*" >> '{log}'
test -z "$ANTHROPIC_API_KEY" || exit 3
id= mode= sandbox=true
while [ $# -gt 0 ]; do
    case "$1" in
        --session-id) id=$2 ;;
        --resume) [ -n "$id" ] || id=$2 ;;
        --permission-mode) mode=$2 ;;
        --settings) case "$2" in *'"enabled":false'*) sandbox=false ;; esac ;;
    esac
    shift
done
ready() {{
    expect initialize
    echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"castle-1","response":'"$account"'}}}}'
}}
init() {{
    echo '{{"type":"system","subtype":"init","session_id":"'"$id"'","cwd":"'"$(pwd -P)"'","permissionMode":"'"$mode"'","sandbox_enabled":'"$sandbox"',"apiKeySource":"none","model":"claude-opus-5-6"}}'
}}
say() {{ echo '{{"type":"assistant","uuid":"'"$1"'","message":{{"id":"m","content":[{{"type":"text","text":"'"$2"'"}}]}}}}'; }}
finish() {{ echo '{{"type":"result","subtype":"success","is_error":false}}'; }}
{thread}
"##,
        log = root.join("starts").display(),
    );
    let executable = root.join("claude");
    fs::write(&executable, script).unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
    Cli {
        executable,
        path: env::var_os("PATH").unwrap(),
        home: root.to_owned(),
        projects: root.join("projects"),
    }
}

/// Runs a host, letting `step` react to each event. It ends when `step`
/// returns true.
async fn host(cli: Cli, mut step: impl FnMut(Event, &UnboundedSender<Action>) -> bool) {
    let (send, receive) = unbounded_channel();
    let (post, mut events) = unbounded_channel();
    let emit = move |event| {
        let _ = post.send(event);
    };
    let drive = async {
        let send = send;
        while let Some(event) = events.recv().await {
            if step(event, &send) {
                return;
            }
        }
    };
    let result = timeout(Duration::from_secs(20), async {
        tokio::join!(Host::new(cli, &emit).serve(receive), drive)
    })
    .await
    .expect("the host should finish");
    result.0.unwrap();
}

fn message(key: Key, folder: &Workspace, id: Option<String>, model: Option<&str>) -> Action {
    Action::Send {
        key,
        folder: folder.clone(),
        id,
        prompt: "Edit the library\nthen test it".into(),
        permissions: Permissions::Workspace,
        options: Options {
            model: model.map(String::from),
            ..Default::default()
        },
    }
}

fn project(root: &Path) -> Workspace {
    fs::create_dir(root.join("work")).unwrap();
    Workspace::open(&root.join("work")).unwrap()
}

fn starts(root: &Path) -> Vec<String> {
    let log = fs::read_to_string(root.join("starts")).unwrap_or_default();
    log.lines().map(String::from).collect()
}

#[tokio::test]
async fn reviews_the_requested_base_in_the_active_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let (folder, checkout) = crate::coding::git::project_with_worktree(temp.path());
    let child = cli(
        temp.path(),
        r#"
ready
expect 'merge base of HEAD'
printf '%s' "$line" > ../review-request
init; say a Done; finish
cat >/dev/null
"#,
    );
    host(child, |event, send| {
        match event {
            Event::Ready { .. } => send
                .send(Action::Review {
                    key: 7,
                    folder: folder.clone(),
                    id: None,
                    target: crate::coding::BranchReview {
                        branch: "main".into(),
                        checkout: checkout.clone(),
                    },
                    options: Options::default(),
                    permissions: Permissions::Workspace,
                })
                .unwrap(),
            Event::Thread(7, Update::Finished(error)) => {
                assert_eq!(error, None);
                return true;
            }
            _ => {}
        }
        false
    })
    .await;
    let request = fs::read_to_string(temp.path().join("review-request")).unwrap();
    assert!(request.contains(checkout.path().to_str().unwrap()));
    assert!(request.contains("main"));
    assert!(request.contains("Do not modify"));
}

#[tokio::test]
async fn drives_a_turn_with_an_approval_and_a_follow_up_in_one_process() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        r#"
ready
expect 'Edit the library\nthen test it'
init
echo '{"type":"control_request","request_id":"net","request":{"subtype":"can_use_tool","tool_name":"SandboxNetworkAccess","input":{"host":"example.com"}}}'
expect '"behavior":"allow"'
echo '{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.5}}}}'
say a Done; finish
expect 'Edit the library'
init; say b Again; finish
cat >/dev/null
"#,
    );
    let (mut texts, mut finished, mut left) = (vec![], 0, vec![]);
    host(cli, |event, send| {
        match event {
            Event::Ready { plan, .. } => {
                assert_eq!(plan, "Claude Pro");
                send.send(message(7, &folder, None, None)).unwrap();
            }
            Event::Limits(usage) => {
                let first = usage.groups[0].primary.as_ref().unwrap();
                left.push(first.remaining_percent);
            }
            Event::Thread(7, Update::Approval(approval)) => {
                let request = approval.request;
                send.send(Action::Decide {
                    key: 7,
                    request,
                    allow: true,
                })
                .unwrap();
            }
            Event::Thread(7, Update::Item(item)) => texts.push(item.content),
            Event::Thread(7, Update::Finished(error)) => {
                assert_eq!(error, None);
                finished += 1;
                if finished == 2 {
                    return true;
                }
                send.send(message(7, &folder, Some("any".into()), None))
                    .unwrap();
            }
            _ => {}
        }
        false
    })
    .await;
    assert_eq!(texts.len(), 2);
    assert_eq!(left, [90, 50]);
    let starts = starts(temp.path());
    assert_eq!(starts.len(), 1);
    for flag in [
        "--permission-mode acceptEdits",
        "--permission-prompt-tool stdio",
        "failIfUnavailable",
        "--session-id",
    ] {
        assert!(starts[0].contains(flag), "{flag}");
    }
}

#[tokio::test]
async fn changing_permissions_restarts_claude_in_the_same_conversation() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        "ready; expect Edit; init; finish; cat >/dev/null",
    );
    let mut id = None;
    let mut modes = [
        Permissions::Workspace,
        Permissions::FullAccess,
        Permissions::Workspace,
    ]
    .into_iter();
    host(cli, |event, send| {
        match event {
            Event::Ready { .. } | Event::Thread(1, Update::Finished(None)) => {
                let Some(next) = modes.next() else {
                    return true;
                };
                let mut action = message(1, &folder, id.clone(), None);
                if let Action::Send { permissions, .. } = &mut action {
                    *permissions = next;
                }
                send.send(action).unwrap();
            }
            Event::Thread(1, Update::Opened { id: opened, .. }) => {
                assert!(id.replace(opened.clone()).is_none_or(|old| old == opened));
            }
            Event::Thread(1, Update::Finished(Some(reason))) => panic!("{reason}"),
            _ => {}
        }
        false
    })
    .await;
    let starts = starts(temp.path());
    assert_eq!(starts.len(), 3);
    let resume = format!("--resume {}", id.unwrap());
    assert!(starts[1].contains(&resume) && starts[2].contains(&resume));
    assert!(starts[1].contains("--permission-mode bypassPermissions"));
    assert!(starts[1].contains(r#""sandbox":{"enabled":false}"#));
    assert!(starts[2].contains("--permission-mode acceptEdits"));
    assert!(starts[2].contains("failIfUnavailable"));
}

#[tokio::test]
async fn a_model_change_resumes_the_conversation_after_the_old_process_exits() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        r#"
test ! -e ../running || { echo "still running" >&2; exit 4; }
touch ../running
ready; expect Edit; init; say a Done; finish
cat >/dev/null
sleep 0.2
rm ../running
"#,
    );
    let mut id = None;
    host(cli, |event, send| {
        match event {
            Event::Ready { .. } => send.send(message(1, &folder, None, None)).unwrap(),
            Event::Thread(1, Update::Opened { id: opened, .. }) => {
                assert!(id.replace(opened.clone()).is_none_or(|old| old == opened));
            }
            Event::Thread(1, Update::Finished(error)) => {
                assert_eq!(error, None);
                if starts(temp.path()).len() == 2 {
                    return true;
                }
                send.send(message(1, &folder, id.clone(), Some("claude-opus-5-6")))
                    .unwrap();
            }
            _ => {}
        }
        false
    })
    .await;
    let second = &starts(temp.path())[1];
    assert!(second.contains(&format!("--resume {}", id.unwrap())));
    assert!(second.contains("--model claude-opus-5-6"));
}

#[tokio::test]
async fn a_crash_ends_only_its_own_turn_and_reports_the_reason() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        r#"
ready; expect Edit; init
case $(wc -l < ../starts) in
    *1) echo "Out of memory" >&2; exit 1 ;;
    *) sleep 0.5; say a Done; finish; cat >/dev/null ;;
esac
"#,
    );
    let mut results = HashMap::new();
    host(cli, |event, send| {
        match event {
            Event::Ready { .. } => send.send(message(1, &folder, None, None)).unwrap(),
            Event::Thread(key, Update::Finished(error)) => {
                results.insert(key, error);
                if key == 1 {
                    send.send(message(2, &folder, None, None)).unwrap();
                }
            }
            _ => {}
        }
        results.len() == 2
    })
    .await;
    assert!(results[&1].as_ref().unwrap().contains("Out of memory"));
    assert_eq!(results[&2], None);
}

#[tokio::test]
async fn closing_castle_interrupts_a_running_turn_before_the_process_ends() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        "ready; expect Edit; init; expect interrupt; touch ../interrupted; cat >/dev/null",
    );
    host(cli, |event, send| {
        if let Event::Ready { .. } = event {
            send.send(message(1, &folder, None, None)).unwrap();
        }
        matches!(event, Event::Thread(1, Update::Opened { .. }))
    })
    .await;
    assert!(temp.path().join("interrupted").exists());
}

#[tokio::test]
async fn reopens_and_forks_stored_conversations_without_starting_the_cli() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        "ready; expect Edit; init; say z Done; finish; cat >/dev/null",
    );
    let store = cli.projects.join("-work");
    fs::create_dir_all(&store).unwrap();
    let turns: String = (0..40)
        .map(|i| {
            format!(
                "{{\"type\":\"user\",\"uuid\":\"u{i}\",\"message\":{{\"content\":\"Prompt {i}\"}}}}\n{{\"type\":\"assistant\",\"uuid\":\"a{i}\",\"message\":{{\"model\":\"claude-opus-5-6\",\"content\":[]}}}}\n"
            )
        })
        .collect();
    fs::write(store.join(format!("{STORED}.jsonl")), turns).unwrap();
    let mut fork = None;
    let mut missing = false;
    host(cli, |event, send| {
        match event {
            Event::Ready { .. } => {
                for (key, id) in [(1, STORED), (3, "93f85489-0000-4000-8000-000000000000")] {
                    send.send(Action::Resume {
                        key,
                        folder: folder.clone(),
                        id: id.into(),
                        permissions: Permissions::Workspace,
                    })
                    .unwrap();
                }
            }
            Event::Thread(3, Update::Missing(_)) => missing = true,
            Event::Thread(1, Update::OlderCursor(Some(before))) => {
                send.send(Action::Older { key: 1, before }).unwrap();
            }
            Event::Thread(1, Update::Opened { history, model, .. }) => {
                let history = history.unwrap();
                assert_eq!((history.len(), model.as_str()), (30, "claude-opus-5-6"));
                assert_eq!(history[0].prompt, "Prompt 10");
            }
            Event::Thread(1, Update::Earlier(turns)) => {
                assert_eq!(turns.len(), 10);
                assert!(starts(temp.path()).is_empty());
                send.send(Action::Fork {
                    key: 2,
                    folder: folder.clone(),
                    id: STORED.into(),
                    last_turn: Some("a4".into()),
                })
                .unwrap();
            }
            Event::Thread(2, Update::Opened { id, history, .. }) => {
                if let Some(history) = history {
                    assert_eq!(history.last().unwrap().prompt, "Prompt 4");
                    fork = Some(id.clone());
                    send.send(message(2, &folder, Some(id), None)).unwrap();
                } else {
                    assert_eq!(Some(id), fork);
                }
            }
            Event::Thread(2, Update::Finished(error)) => {
                assert_eq!(error, None);
                return true;
            }
            _ => {}
        }
        false
    })
    .await;
    assert!(missing);
    let start = &starts(temp.path())[0];
    assert!(start.contains(&format!(
        "--resume {STORED} --fork-session --session-id {} --resume-session-at a4",
        fork.unwrap()
    )));
}

#[tokio::test]
async fn never_starts_a_thread_when_signed_out_or_using_an_api_key() {
    for (account, reason) in [
        (
            r#"{"tokenSource":"none","apiProvider":"firstParty"}"#,
            false,
        ),
        (r#"{"apiKeySource":"key","apiProvider":"firstParty"}"#, true),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let folder = project(temp.path());
        let mut cli = cli(temp.path(), "exit 9");
        let script = fs::read_to_string(&cli.executable).unwrap();
        let accepted = r#"{"email":"a","organization":"o","subscriptionType":"Claude Pro","apiProvider":"firstParty"}"#;
        fs::write(&cli.executable, script.replace(accepted, account)).unwrap();
        cli.projects = temp.path().join("none");
        host(cli, |event, send| {
            match event {
                Event::SignedOut(message) => {
                    assert_eq!(message.is_some(), reason);
                    let mut action = message_with_image(&folder);
                    if let Action::Send { key, .. } = &mut action {
                        *key = 5;
                    }
                    send.send(action).unwrap();
                }
                Event::Thread(5, Update::Finished(Some(error))) => {
                    assert!(error.starts_with("Sign in to Claude"));
                    return true;
                }
                Event::Ready { .. } => panic!("must not be ready"),
                _ => {}
            }
            false
        })
        .await;
        assert!(starts(temp.path()).is_empty());
    }
}

fn message_with_image(folder: &Workspace) -> Action {
    let mut action = message(1, folder, None, None);
    if let Action::Send { options, .. } = &mut action {
        options.attachments = vec![Attachment::Image("missing.png".into())];
    }
    action
}

#[tokio::test]
async fn first_follow_up_after_a_limit_reopens_the_same_conversation_once() {
    let temp = tempfile::tempdir().unwrap();
    let folder = project(temp.path());
    let cli = cli(
        temp.path(),
        r#"
ready
expect 'Edit the library'
init
if [ ! -f ../limited ]; then
    touch ../limited
    echo '{"type":"result","is_error":true,"result":"You’ve hit your 5-hour limit · resets 5am (Europe/Warsaw)"}'
    # The stale process would fail confirmation on another prompt.
    expect 'Edit the library'
    mode=wrong
    init
else
    say b Continued
    finish
fi
cat >/dev/null
"#,
    );
    let mut id = None;
    let mut limited = false;
    host(cli, |event, send| {
        match event {
            Event::Ready { .. } => send.send(message(7, &folder, None, None)).unwrap(),
            Event::Thread(7, Update::Opened { id: opened, .. }) => {
                if let Some(original) = &id {
                    assert_eq!(original, &opened);
                }
                id = Some(opened);
            }
            Event::Thread(7, Update::Finished(Some(error))) => {
                assert!(!limited && error.contains("5-hour limit"), "{error}");
                limited = true;
                send.send(message(7, &folder, id.clone(), None)).unwrap();
            }
            Event::Thread(7, Update::Finished(None)) => return true,
            _ => {}
        }
        false
    })
    .await;
    assert!(limited);
    let starts = starts(temp.path());
    assert_eq!(starts.len(), 2);
    assert!(starts[1].contains(&format!("--resume {}", id.unwrap())));
}
