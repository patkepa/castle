use super::*;
use crate::coding::{Content, Item};
use std::{cell::RefCell, fs, time::Duration};

fn reply(server: &mut Server<'_>, method: &str, result: Value) -> Value {
    let request = server.connection.outbox.remove(0);
    assert_eq!(request["method"], method);
    server
        .message(json!({"id":request["id"], "result":result}))
        .unwrap();
    request["params"].clone()
}

fn connected(emit: &dyn Fn(Event), account: Value) -> Server<'_> {
    let mut server = Server::new(emit);
    assert_eq!(
        reply(&mut server, "initialize", json!({}))["clientInfo"]["name"],
        "castle"
    );
    assert_eq!(
        server.connection.outbox.remove(0),
        json!({"method":"initialized"})
    );
    reply(&mut server, "account/read", json!({"account":account}));
    server
}

fn opened(folder: &Workspace, id: &str) -> Value {
    json!({"thread":{"id":id,"cwd":folder.path(),"turns":[]}, "cwd":folder.path(),
        "model":"current","modelProvider":"openai","approvalPolicy":"on-request",
        "approvalsReviewer":"user","sandbox":{"type":"workspaceWrite","networkAccess":false}})
}

fn send(server: &mut Server<'_>, folder: &Workspace, key: Key, id: Option<&str>) {
    send_with_permissions(server, folder, key, id, Permissions::Workspace);
}

fn send_with_permissions(
    server: &mut Server<'_>,
    folder: &Workspace,
    key: Key,
    id: Option<&str>,
    permissions: Permissions,
) {
    server.action(Action::Send {
        key,
        folder: folder.clone(),
        id: id.map(String::from),
        prompt: "Run cargo xtask check".into(),
        permissions,
        options: Default::default(),
    });
}

fn full_access(folder: &Workspace, id: &str) -> Value {
    let mut result = opened(folder, id);
    result["sandbox"] = json!({"type":"dangerFullAccess"});
    result["approvalPolicy"] = json!("never");
    result
}

#[test]
fn full_access_is_scoped_to_one_thread_and_checked_before_sending() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    send_with_permissions(&mut server, &folder, 1, None, Permissions::FullAccess);
    let params = reply(&mut server, "thread/start", full_access(&folder, "one"));
    assert_eq!(params["sandbox"], "danger-full-access");
    assert_eq!(params["approvalPolicy"], "never");
    let turn = reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
    assert_eq!(turn["sandboxPolicy"], json!({"type":"dangerFullAccess"}));
    assert_eq!(turn["approvalPolicy"], "never");

    send(&mut server, &folder, 2, None);
    let params = reply(&mut server, "thread/start", opened(&folder, "two"));
    assert_eq!(params["sandbox"], "workspace-write");
    let turn = reply(&mut server, "turn/start", json!({"turn":{"id":"b"}}));
    assert_eq!(turn["approvalPolicy"], "on-request");
    assert_eq!(turn["sandboxPolicy"]["networkAccess"], false);

    for field in ["sandbox", "approvalPolicy"] {
        send_with_permissions(
            &mut server,
            &folder,
            3,
            Some("three"),
            Permissions::FullAccess,
        );
        let mut mismatch = full_access(&folder, "three");
        mismatch[field] = opened(&folder, "three")[field].clone();
        let params = reply(&mut server, "thread/resume", mismatch);
        assert_eq!(params["approvalPolicy"], "never");
        assert!(server.connection.outbox.is_empty() && !server.runs.contains_key(&3));
    }
}

#[test]
fn changes_permissions_before_a_review_and_restores_the_sandbox_on_revocation() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    reply(&mut server, "thread/start", opened(&folder, "one"));
    reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
    server.message(json!({"method":"turn/completed","params":{"threadId":"one","turn":{"id":"a","status":"completed"}}})).unwrap();

    server.action(Action::Review {
        key: 1,
        folder: folder.clone(),
        id: Some("one".into()),
        target: BranchReview {
            branch: "main".into(),
            checkout: folder.clone(),
        },
        options: Options::default(),
        permissions: Permissions::FullAccess,
    });
    let unsubscribe = reply(
        &mut server,
        "thread/unsubscribe",
        json!({"status":"unsubscribed"}),
    );
    assert_eq!(unsubscribe["threadId"], "one");
    let resume = reply(&mut server, "thread/resume", full_access(&folder, "one"));
    assert_eq!(resume["sandbox"], "danger-full-access");
    assert_eq!(resume["approvalPolicy"], "never");
    reply(&mut server, "review/start", json!({"turn":{"id":"b"}}));
    server.message(json!({"method":"turn/completed","params":{"threadId":"one","turn":{"id":"b","status":"completed"}}})).unwrap();

    send(&mut server, &folder, 1, Some("one"));
    reply(
        &mut server,
        "thread/unsubscribe",
        json!({"status":"unsubscribed"}),
    );
    let resume = reply(&mut server, "thread/resume", opened(&folder, "one"));
    assert_eq!(resume["sandbox"], "workspace-write");
    let turn = reply(&mut server, "turn/start", json!({"turn":{"id":"c"}}));
    assert_eq!(turn["approvalPolicy"], "on-request");
    assert_eq!(turn["sandboxPolicy"]["type"], "workspaceWrite");
}

#[test]
fn castle_snapshots_ride_with_the_turn_and_stay_out_of_recalled_text() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    let attachments = crate::coding::context::example_attachments();
    server.action(Action::Send {
        key: 1,
        folder: folder.clone(),
        id: None,
        prompt: "Plan".into(),
        permissions: Permissions::Workspace,
        options: Options {
            attachments: attachments.clone(),
            ..Default::default()
        },
    });
    reply(&mut server, "thread/start", opened(&folder, "one"));
    let params = reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
    let input = &params["input"];
    let text = input[0]["text"].as_str().unwrap();
    assert_eq!(text.matches("- [ ]").count(), 4);
    assert!(text.contains("HTTP → DB") && !text.contains("local-"));
    assert_eq!(input[1]["url"], "data:image/png;base64,cG5n");
    let turn = Turn::read(&json!({"items":[{"type":"userMessage","content":input}]}));
    assert_eq!(turn.prompt, "Plan");
    server.action(Action::Steer {
        key: 1,
        prompt: "Plan".into(),
        attachments,
    });
    assert_eq!(server.connection.outbox[0]["params"]["input"], *input);
}

#[test]
fn rejects_api_billing_and_requires_a_confirmed_chatgpt_session() {
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"apiKey"}));
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(Event::SignedOut(None))
    ));
    let temp = tempfile::tempdir().unwrap();
    send(&mut server, &Workspace::open(temp.path()).unwrap(), 1, None);
    assert!(server.connection.outbox.is_empty());
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(Event::Thread(1, Update::Finished(Some(_))))
    ));
    server.action(Action::SignIn);
    assert_eq!(
        reply(
            &mut server,
            "account/login/start",
            json!({"type":"chatgpt","loginId":"login","authUrl":"https://auth.openai.com/authorize"})
        ),
        json!({"type":"chatgpt"})
    );
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(Event::OpenBrowser(_))
    ));
    for id in ["old", "login"] {
        server
            .message(
                json!({"method":"account/login/completed","params":{"loginId":id,"success":true}}),
            )
            .unwrap();
        assert_eq!(server.connection.outbox.len(), usize::from(id == "login"));
    }
    reply(
        &mut server,
        "account/read",
        json!({"account":{"type":"chatgpt","planType":"pro"}}),
    );
    assert!(matches!(events.borrow_mut().pop(),Some(Event::Ready {plan,..}) if plan=="pro"));
}

#[test]
fn follows_up_on_the_same_thread_and_scopes_concurrent_approvals() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    for (key, id) in [(1, "one"), (2, "two")] {
        send(&mut server, &folder, key, None);
        let params = reply(&mut server, "thread/start", opened(&folder, id));
        assert_eq!(params["cwd"], json!(folder.path()));
        assert_eq!(params["approvalPolicy"], "on-request");
        assert_eq!(params["approvalsReviewer"], "user");
        assert_eq!(params["sandbox"], "workspace-write");
        assert_eq!(params["modelProvider"], "openai");
        assert!(params.get("model").is_none());
        let params = reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
        assert_eq!(params["threadId"], id);
        assert_eq!(params["input"][0]["text"], "Run cargo xtask check");
    }
    let params =
        json!({"threadId":"one","turnId":"a","itemId":"command","command":"cargo xtask check"});
    server.message(json!({"method":"item/commandExecution/requestApproval","params":params,"id":"approval"})).unwrap();
    let Some(Event::Thread(1, Update::Approval(approval))) = events.borrow_mut().pop() else {
        panic!()
    };
    assert!(approval.detail.contains("cargo xtask check"));
    for key in [2, 1, 1] {
        server.action(Action::Decide {
            key,
            request: approval.request,
            allow: true,
        });
    }
    assert_eq!(
        server.connection.outbox,
        vec![json!({"id":"approval","result":{"decision":"accept"}})]
    );
    server.connection.outbox.clear();
    server.message(json!({"method":"turn/completed","params":{"threadId":"one","turn":{"id":"a","status":"completed"}}})).unwrap();
    send(&mut server, &folder, 1, Some("one"));
    let params = reply(&mut server, "turn/start", json!({"turn":{"id":"b"}}));
    assert_eq!(params["input"].as_array().unwrap().len(), 1);
    assert_eq!(params["threadId"], "one");
    events.borrow_mut().clear();
    for id in ["a", "b"] {
        server.message(json!({"method":"item/agentMessage/delta","params":{"threadId":"one","turnId":id,"itemId":"m","delta":"Hi"}})).unwrap();
    }
    assert!(matches!(
        events.borrow().as_slice(),
        [Event::Thread(1, Update::Text { .. })]
    ));
    server.action(Action::Stop(2));
    assert_eq!(
        reply(&mut server, "turn/interrupt", json!({})),
        json!({"threadId":"two","turnId":"a"})
    );
    server.message(json!({"method":"item/permissions/requestApproval","id":43,"params":{"threadId":"one","turnId":"b"}})).unwrap();
    assert_eq!(
        server.connection.outbox.remove(0)["result"]["permissions"],
        json!({})
    );
}

#[test]
fn stop_waits_for_the_turn_id_and_blocks_an_unsent_prompt() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    server.action(Action::Stop(1));
    reply(&mut server, "thread/start", opened(&folder, "one"));
    assert!(server.connection.outbox.is_empty());
    send(&mut server, &folder, 2, None);
    reply(&mut server, "thread/start", opened(&folder, "two"));
    server.action(Action::Stop(2));
    reply(&mut server, "turn/start", json!({"turn":{"id":"pending"}}));
    assert_eq!(
        reply(&mut server, "turn/interrupt", json!({}))["turnId"],
        "pending"
    );
}

#[test]
fn refuses_weaker_permissions_and_replaced_folders_before_sending() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("work");
    fs::create_dir(&path).unwrap();
    let folder = Workspace::open(&path).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    let mut result = opened(&folder, "one");
    result["sandbox"]["type"] = json!("dangerFullAccess");
    reply(&mut server, "thread/start", result);
    assert!(server.connection.outbox.is_empty());
    fs::rename(&path, temp.path().join("old")).unwrap();
    fs::create_dir(&path).unwrap();
    send(&mut server, &folder, 2, None);
    assert!(server.connection.outbox.is_empty());
}

#[test]
fn resumes_only_castle_history_in_the_selected_project_and_reconciles_items() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    server.action(Action::List(folder.clone()));
    let params = reply(
        &mut server,
        "thread/list",
        json!({"data":[
            {"id":"one","cwd":folder.path(),"modelProvider":"openai","source":"vscode","originator":"castle","preview":"Hi"},
            {"id":"two","cwd":folder.path(),"modelProvider":"openai","source":"vscode","originator":"other","preview":"Private"},
            {"id":"three","cwd":"/elsewhere","modelProvider":"openai","originator":"castle","preview":"Other"}
        ]}),
    );
    assert_eq!(params["currentAccountOnly"], true);
    assert_eq!(params["sourceKinds"], json!(["appServer", "vscode"]));
    assert!(
        matches!(events.borrow_mut().pop(),Some(Event::Recent(_, v)) if v.len()==1 && v[0].id=="one")
    );
    server.action(Action::Resume {
        key: 1,
        folder: folder.clone(),
        id: "one".into(),
        permissions: Permissions::Workspace,
    });
    let mut result = opened(&folder, "one");
    result["thread"]["turns"] = json!([{"status":"completed","items":[
        {"type":"userMessage","content":[{"type":"text","text":"Hi"}]},
        {"type":"commandExecution","id":"c","command":"cargo test","status":"completed","exitCode":0},
        {"type":"agentMessage","id":"a","text":"Passed"}
    ]}]);
    reply(&mut server, "thread/resume", result);
    assert!(server.connection.outbox.is_empty());
    let Some(Event::Thread(
        1,
        Update::Opened {
            history: Some(mut turns),
            ..
        },
    )) = events.borrow_mut().pop()
    else {
        panic!()
    };
    let turn = &mut turns[0];
    assert_eq!(turn.prompt, "Hi");
    turn.text("a".into(), "!".into());
    turn.put(Item::read(&json!({"id":"a","type":"agentMessage","text":"Passed!"})).unwrap());
    assert_eq!(turn.items.len(), 2);
    assert!(matches!(&turn.items[1].content,Content::Message(s) if s=="Passed!"));
}

#[test]
fn allows_browser_login_after_an_initial_account_error_but_never_sends_a_turn() {
    let events = RefCell::new(Vec::new());
    let emit = |event| events.borrow_mut().push(event);
    let mut server = Server::new(&emit);
    reply(&mut server, "initialize", json!({}));
    server.connection.outbox.remove(0);
    let read = server.connection.outbox.remove(0);
    server
        .message(json!({
            "id": read["id"],
            "error":{"code":-32603,"message":"Could not read the account"}
        }))
        .unwrap();
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(Event::SignedOut(Some(_)))
    ));
    let temp = tempfile::tempdir().unwrap();
    send(&mut server, &Workspace::open(temp.path()).unwrap(), 1, None);
    assert!(server.connection.outbox.is_empty());
    server.action(Action::SignIn);
    assert_eq!(server.connection.outbox[0]["method"], "account/login/start");
}

#[test]
fn branch_reviews_start_inline_and_deliver_findings_to_the_originating_thread() {
    let temp = tempfile::tempdir().unwrap();
    let (folder, linked) = crate::coding::git::project_with_worktree(temp.path());
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    for (i, checkout) in [&folder, &linked].into_iter().enumerate() {
        server.action(Action::Review {
            key: 7,
            folder: folder.clone(),
            id: (i > 0).then(|| "thread".into()),
            target: BranchReview {
                branch: "main".into(),
                checkout: checkout.clone(),
            },
            options: Default::default(),
            permissions: Permissions::Workspace,
        });
        if i == 0 {
            reply(&mut server, "thread/start", opened(&folder, "thread"));
        }
        let params = reply(&mut server, "review/start", json!({"turn":{"id":"review"}}));
        assert_eq!(params["threadId"], "thread");
        assert_eq!(params["delivery"], "inline");
        if i == 0 {
            assert_eq!(
                params["target"],
                json!({"type":"baseBranch", "branch":"main"})
            );
        } else {
            assert_eq!(params["target"]["type"], "custom");
            let instructions = params["target"]["instructions"].as_str().unwrap();
            assert!(instructions.contains(linked.path().to_str().unwrap()));
            assert!(instructions.contains("main"));
        }
        server
            .message(json!({"method":"item/completed","params":{
                "threadId":"thread","turnId":"review",
                "item":{"type":"exitedReviewMode","id":"r","review":"Check the edge case."}
            }}))
            .unwrap();
        assert!(matches!(events.borrow_mut().pop(),
            Some(Event::Thread(7, Update::Item(Item { content: Content::Message(text), .. })))
            if text == "Check the edge case."
        ));
        server
            .message(json!({"method":"turn/completed","params":{
                "threadId":"thread","turn":{"id":"review","status":"completed"}
            }}))
            .unwrap();
        assert!(matches!(
            events.borrow_mut().pop(),
            Some(Event::Thread(7, Update::Finished(None)))
        ));
    }
}

#[test]
fn sends_prompts_verbatim_with_the_same_workspace_permissions_on_followups() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    for (i, prompt) in ["Plan the change", "Review the patch", "Implement it"]
        .into_iter()
        .enumerate()
    {
        server.action(Action::Send {
            key: 1,
            folder: folder.clone(),
            id: (i > 0).then(|| "thread".into()),
            prompt: prompt.into(),
            permissions: Permissions::Workspace,
            options: Options {
                model: Some("chosen".into()),
                effort: Some("high".into()),
                ..Default::default()
            },
        });
        if i == 0 {
            let start = reply(&mut server, "thread/start", opened(&folder, "thread"));
            assert_eq!(start["sandbox"], "workspace-write");
            assert_eq!(start["approvalPolicy"], "on-request");
        }
        let params = reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
        assert_eq!(params["input"][0]["text"], prompt);
        assert_eq!(params["sandboxPolicy"]["type"], "workspaceWrite");
        assert_eq!(params["sandboxPolicy"]["networkAccess"], false);
        assert_eq!(params["approvalPolicy"], "on-request");
        assert_eq!(params["approvalsReviewer"], "user");
        assert_eq!(params["model"], "chosen");
        assert_eq!(params["effort"], "high");
        server
            .message(json!({
                "method": "turn/completed",
                "params": {"threadId": "thread", "turn": {"id": "a", "status": "completed"}}
            }))
            .unwrap();
    }
}

#[test]
fn stop_failure_keeps_both_turns_connected_and_steering_uses_the_active_id() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    for (key, id) in [(1, "one"), (2, "two")] {
        send(&mut server, &folder, key, None);
        reply(&mut server, "thread/start", opened(&folder, id));
        reply(&mut server, "turn/start", json!({"turn":{"id":"live"}}));
    }
    server.action(Action::Stop(1));
    let rpc = server.connection.outbox.remove(0);
    server
        .message(json!({"id":rpc["id"],"error":{"message":"Stop failed"}}))
        .unwrap();
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(Event::Thread(1, Update::StopFailed(_)))
    ));
    assert!(!server.runs[&1].stopping);
    server.action(Action::Steer {
        key: 2,
        prompt: "Start with tests".into(),
        attachments: vec![],
    });
    let params = reply(&mut server, "turn/steer", json!({"turnId":"live"}));
    assert_eq!(params["threadId"], "two");
    assert_eq!(params["expectedTurnId"], "live");
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(Event::Thread(2, Update::Steered(_)))
    ));
    server.action(Action::Models);
    server
        .check_timeout(Instant::now() + Duration::from_secs(65))
        .unwrap();
    assert_eq!(server.runs.len(), 2);
}

#[test]
fn refreshes_visible_models_and_reports_model_failures_separately_from_usage() {
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type": "chatgpt"}));
    server.action(Action::Models);
    reply(&mut server, "config/read", json!({"config":{}}));
    let request = server.connection.outbox.remove(1);
    assert_eq!(request["method"], "model/list");
    server
        .message(json!({"id":request["id"], "error":{"message":"Offline"}}))
        .unwrap();
    assert!(
        matches!(events.borrow_mut().pop(), Some(Event::ModelsFailed(error)) if error == "Offline")
    );
    reply(
        &mut server,
        "account/rateLimits/read",
        json!({
            "rateLimits":{"primary":{"usedPercent":17,"windowDurationMins":300}}
        }),
    );
    let Some(Event::Limits(limits)) = events.borrow_mut().pop() else {
        panic!("expected usage even though model/list failed");
    };
    let primary = limits.groups[0].primary.as_ref().unwrap();
    assert_eq!(primary.label, "5h");
    assert_eq!(primary.remaining_percent, 83);
    server.action(Action::Models);
    reply(&mut server, "config/read", json!({"config":{}}));
    server.connection.outbox.remove(0);
    reply(
        &mut server,
        "model/list",
        json!({"data":[
            {"model":"internal", "hidden":true},
            {"model":"older","description":"Previous generation model for coding."},
            {"model":"oldest","upgrade":"example"},
            {"model":"example","defaultReasoningEffort":"high",
             "supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}]}
        ]}),
    );
    let Some(Event::Models(models)) = events.borrow_mut().pop() else {
        panic!("expected refreshed models");
    };
    assert_eq!(models.len(), 3);
    assert!(models[0].is_obsolete);
    assert!(models[1].is_obsolete);
    assert!(!models[2].is_obsolete);
    assert_eq!(models[2].id, "example");
    assert_eq!(models[2].efforts, ["low", "high"]);
    assert_eq!(models[2].default_effort, "high");
}

#[test]
fn marks_the_model_set_in_codex_config_as_the_default() {
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type": "chatgpt"}));
    let mut default = |config: Value| {
        server.action(Action::Models);
        let request = server.connection.outbox.remove(0);
        assert_eq!(request["method"], "config/read");
        // Usage is asked for at the same time and doesn't matter here.
        server.connection.outbox.clear();
        let mut answer = config;
        answer["id"] = request["id"].clone();
        server.message(answer).unwrap();
        reply(
            &mut server,
            "model/list",
            json!({"data":[
                {"model":"first","defaultReasoningEffort":"low",
                 "supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}]},
                {"model":"second","isDefault":true,"defaultReasoningEffort":"low",
                 "supportedReasoningEfforts":[{"reasoningEffort":"low"}]}
            ]}),
        );
        let Some(Event::Models(models)) = events.borrow_mut().pop() else {
            panic!("expected models");
        };
        let mut found = models.iter().filter(|m| m.is_default);
        let model = found.next().unwrap();
        assert!(found.next().is_none());
        (model.id.clone(), model.default_effort.clone(), models.len())
    };
    let expect = |id: &str, effort: &str, count| (id.to_string(), effort.to_string(), count);
    let set =
        |model: &str| json!({"result":{"config":{"model":model,"model_reasoning_effort":"high"}}});
    assert_eq!(default(set("first")), expect("first", "high", 2));
    // One the list leaves out still has to be offered.
    assert_eq!(default(set("other")), expect("other", "", 3));
    let unset = json!({"result":{"config":{"model":null}}});
    assert_eq!(default(unset), expect("second", "low", 2));
    let failed = json!({"error":{"message":"Unknown method"}});
    assert_eq!(default(failed), expect("second", "low", 2));
}

#[test]
fn merges_rolling_usage_without_losing_other_windows_or_counting_codex_twice() {
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    server.action(Action::Limits);
    let codex = json!({
        "primary":{"usedPercent":17,"windowDurationMins":300,"resetsAt":1799990000},
        "secondary":{"usedPercent":85,"windowDurationMins":10080,"resetsAt":1800000000}
    });
    reply(
        &mut server,
        "account/rateLimits/read",
        json!({
            "rateLimits":codex,
            "rateLimitResetCredits":{"availableCount":3,"credits":[
                {"status":"redeemed","expiresAt":1799980000},
                {"status":"available","expiresAt":1800000001},
                {"status":"available","expiresAt":null}
            ]},
            "rateLimitsByLimitId":{
                "codex":codex,
                "other":{"limitName":"Other model","primary":{"usedPercent":0,"windowDurationMins":45}}
            }
        }),
    );
    server.message(json!({
        "method":"account/rateLimits/updated",
        "params":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":105},"secondary":null}}
    })).unwrap();
    let Some(Event::Limits(usage)) = events.borrow_mut().pop() else {
        panic!("expected updated usage");
    };
    let resets = usage.resets.unwrap();
    assert_eq!(resets.available, 3);
    assert_eq!(resets.expirations, [Some(1800000001), None]);
    let limits = usage.groups;
    assert_eq!(limits.len(), 2);
    assert_eq!(limits[0].name, "Codex");
    let windows: Vec<_> = limits
        .iter()
        .flat_map(|group| group.windows())
        .map(|w| (w.label.as_str(), w.remaining_percent, w.resets_at))
        .collect();
    assert_eq!(
        windows,
        [
            ("5h", 0, Some(1799990000)),
            ("7d", 15, Some(1800000000)),
            ("45 min", 100, None)
        ]
    );
    assert_eq!(limits[1].name, "Other model");
}

#[test]
fn replaces_reset_details_on_full_reads_and_distinguishes_zero_from_unknown() {
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    for (summary, expected) in [
        (json!({"availableCount":2,"credits":null}), Some(2)),
        (json!({"availableCount":0,"credits":[]}), Some(0)),
        (Value::Null, None),
    ] {
        server.action(Action::Models);
        reply(&mut server, "config/read", json!({"config":{}}));
        let params = reply(
            &mut server,
            "account/rateLimits/read",
            json!({"rateLimitResetCredits":summary}),
        );
        assert_ne!(params["excludeResetCreditDetails"], true);
        server.connection.outbox.clear();
        let Some(Event::Limits(usage)) = events.borrow_mut().pop() else {
            panic!("expected account usage");
        };
        assert_eq!(usage.resets.map(|r| r.available), expected);
    }
}

#[test]
fn hovering_reuses_recent_limits_and_a_failed_read_does_not_invent_a_balance() {
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    server.action(Action::Limits);
    server.action(Action::Limits);
    let request = server.connection.outbox.remove(0);
    assert_eq!(request["method"], "account/rateLimits/read");
    server
        .message(json!({"id":request["id"], "error":{"message":"Offline"}}))
        .unwrap();
    assert!(
        matches!(events.borrow_mut().pop(), Some(Event::Limits(usage)) if usage.groups.is_empty() && usage.resets.is_none())
    );
    server.action(Action::Limits);
    assert!(server.connection.outbox.is_empty());
    server.action(Action::Models);
    assert_eq!(
        server.connection.outbox[1]["method"],
        "account/rateLimits/read"
    );
}

#[test]
fn streams_plan_and_routes_questions_only_to_their_original_turn() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    reply(&mut server, "thread/start", opened(&folder, "one"));
    reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
    server.message(json!({"method":"turn/plan/updated","params":{"threadId":"one","turnId":"a","plan":[{"step":"Run tests","status":"inProgress"}]}})).unwrap();
    assert!(
        matches!(events.borrow_mut().pop(),Some(Event::Thread(1,Update::Plan(plan))) if plan[0].0=="Run tests")
    );
    let question = json!({"id":"req","method":"item/tool/requestUserInput","params":{"threadId":"one","turnId":"a",
        "questions":[{"id":"db","question":"Which database?","options":[{"label":"SQLite","description":"Local"}]}]}});
    server.message(question.clone()).unwrap();
    let Some(Event::Thread(1, Update::Question { request, questions })) = events.borrow_mut().pop()
    else {
        panic!()
    };
    assert_eq!(questions[0].options[0].0, "SQLite");
    for key in [2, 1, 1] {
        server.action(Action::Answer {
            key,
            request,
            answers: vec![("db".into(), "SQLite".into())],
        });
    }
    assert_eq!(
        server.connection.outbox,
        vec![json!({"id":"req","result":{"answers":{"db":{"answers":["SQLite"]}}}})]
    );
    server.connection.outbox.clear();
    let mut secret = question;
    secret["params"]["questions"][0]["isSecret"] = json!(true);
    server.message(secret).unwrap();
    assert_eq!(server.connection.outbox[0]["result"]["answers"], json!({}));
}

#[test]
fn reconnect_reconciles_paginated_history_before_followup_and_restores_patches() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, Some("one"));
    let mut result = opened(&folder, "one");
    result["thread"]["historyMode"] = json!("paginated");
    result["turnsBackwardsCursor"] = json!("newest");
    reply(&mut server, "thread/resume", result);
    let params = reply(
        &mut server,
        "thread/turns/list",
        json!({"nextCursor":"older","data":[{"id":"first","status":"completed","items":[
            {"type":"userMessage","content":[{"type":"text","text":"Earlier"}]},
            {"type":"fileChange","id":"patch","status":"completed","changes":[{"path":"one.txt","diff":"+added"}]}
        ]}]}),
    );
    assert_eq!(params["cursor"], "newest");
    assert_eq!(params["itemsView"], "full");
    let events = events.borrow();
    assert!(events.iter().any(|e|matches!(e,Event::Thread(1,Update::Restored(turns)) if turns[0].diff.contains("+added")&&turns[0].prompt=="Earlier")));
    assert_eq!(server.connection.outbox[0]["method"], "turn/start");
}

#[test]
fn unarchiving_lists_the_folder_again_only_after_codex_confirms() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    let restore = || Action::Unarchive {
        folder: folder.clone(),
        id: "one".into(),
    };
    server.action(restore());
    let request = server.connection.outbox.remove(0);
    assert_eq!(request["method"], "thread/unarchive");
    events.borrow_mut().clear();
    server
        .message(json!({"id":request["id"],"error":{"message":"No such thread"}}))
        .unwrap();
    assert!(matches!(&events.borrow()[..], [Event::Notice(_)]));
    assert!(server.connection.outbox.is_empty());

    server.action(restore());
    let params = reply(&mut server, "thread/unarchive", json!({"thread":{}}));
    assert_eq!(params["threadId"], "one");
    assert!(matches!(events.borrow_mut().pop(), Some(Event::Unarchived(id)) if id == "one"));
    reply(&mut server, "thread/list", json!({"data":[]}));
}

#[test]
fn follows_codex_by_its_edits_and_commands() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (folder, linked) = crate::coding::git::project_with_worktree(&root);
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    reply(&mut server, "thread/start", opened(&folder, "one"));
    reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
    events.borrow_mut().clear();
    let mut run = |item: Value| {
        server
            .message(json!({"method":"item/completed",
                "params":{"threadId":"one","turnId":"a","item":item}}))
            .unwrap();
        let events: Vec<_> = events.borrow_mut().drain(..).collect();
        let places = events.into_iter().filter_map(|event| match event {
            Event::Thread(1, Update::Worktree(place)) => {
                Some(place.map(|place| place.path().to_owned()))
            }
            _ => None,
        });
        places.collect::<Vec<_>>()
    };
    let command = |cwd: &Workspace, status: &str, actions: Value| {
        json!({"type":"commandExecution","id":"c","command":"make","cwd":cwd.path(),
            "status":status,"commandActions":actions})
    };
    let nothing: [Option<std::path::PathBuf>; 0] = [];
    let there = [Some(linked.path().to_owned())];
    for status in ["declined", "failed"] {
        assert_eq!(run(command(&linked, status, json!([]))), nothing);
    }
    let read = json!([{"type":"read"}]);
    assert_eq!(run(command(&linked, "completed", read)), nothing);
    assert_eq!(run(command(&linked, "completed", json!([]))), there);
    assert_eq!(run(command(&folder, "completed", json!([]))), nothing);
    let edit = |path: Value, status: &str| {
        json!({"type":"fileChange","id":"f","status":status,
            "changes":[{"path":path,"diff":"+added"}]})
    };
    assert_eq!(run(edit(json!("file"), "failed")), nothing);
    // Codex can name a file by its path in the project.
    assert_eq!(run(edit(json!("file"), "completed")), [None]);
    let path = json!(linked.path().join("file"));
    assert_eq!(run(edit(path, "completed")), there);

    // Codex can work in a worktree through `cd`, which it doesn't report.
    let made = crate::coding::git::worktree(&folder, None).unwrap();
    let name = made.path().file_name().unwrap().to_str().unwrap();
    let mut add = command(&folder, "declined", json!([]));
    add["command"] = json!(format!(
        "git worktree add ../{name} && cd ../{name} && make"
    ));
    // Someone else made one by that name.
    assert_eq!(run(add.clone()), nothing);
    add["status"] = json!("failed");
    assert_eq!(run(add), [Some(made.path().to_owned())]);
}

#[test]
fn a_turns_diff_names_files_by_their_path_in_the_worktree() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (folder, linked) = crate::coding::git::project_with_worktree(&root);
    let events = RefCell::new(Vec::new());
    let emit = |e| events.borrow_mut().push(e);
    let mut server = connected(&emit, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    reply(&mut server, "thread/start", opened(&folder, "one"));
    reply(&mut server, "turn/start", json!({"turn":{"id":"a"}}));
    let file = linked.path().join("file");
    // Codex names a file outside its own folder by the whole path.
    let diff = |path: &str| {
        format!(
            "diff --git a/{path} b/{path}\nindex 1..2\n--- a/{path}\n+++ b/{path}\n\
             @@ -1 +1 @@\n-base\n+see a/{path}\n"
        )
    };
    let path = file.to_str().unwrap();
    let item = json!({"type":"fileChange","id":"f","status":"completed",
        "changes":[{"path":path,"diff":"+added"}]});
    for (method, key, value) in [
        ("item/completed", "item", item),
        ("turn/diff/updated", "diff", json!(diff(path))),
    ] {
        let mut params = json!({"threadId":"one","turnId":"a"});
        params[key] = value;
        server
            .message(json!({"method":method,"params":params}))
            .unwrap();
    }
    let Some(Event::Thread(1, Update::Diff(shown))) = events.borrow_mut().pop() else {
        panic!("expected a diff");
    };
    // Only the names change, never the text of a file.
    let text = format!("+see a/{path}\n");
    assert_eq!(shown, diff("file").replace("+see a/file\n", &text));
}
