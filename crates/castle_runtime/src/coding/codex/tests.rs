use super::*;
use crate::coding::{Content, Item};
use std::{cell::RefCell, fs};

fn reply(server: &mut Server<'_>, method: &str, result: Value) -> Value {
    let request = server.outbox.remove(0);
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
    assert_eq!(server.outbox.remove(0), json!({"method":"initialized"}));
    reply(&mut server, "account/read", json!({"account":account}));
    server
}

fn opened(folder: &Workspace, id: &str) -> Value {
    json!({"thread":{"id":id,"cwd":folder.path(),"turns":[]}, "cwd":folder.path(),
        "model":"current","modelProvider":"openai","approvalPolicy":"on-request",
        "approvalsReviewer":"user","sandbox":{"type":"workspaceWrite","networkAccess":false}})
}

fn send(server: &mut Server<'_>, folder: &Workspace, key: Key, id: Option<&str>) {
    server.action(Action::Send {
        key,
        folder: folder.clone(),
        id: id.map(String::from),
        prompt: "Run cargo xtask check".into(),
    });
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
    assert!(server.outbox.is_empty());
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
        assert_eq!(server.outbox.len(), usize::from(id == "login"));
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
        server.outbox,
        vec![json!({"id":"approval","result":{"decision":"accept"}})]
    );
    server.outbox.clear();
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
    assert_eq!(server.outbox.remove(0)["result"]["permissions"], json!({}));
}

#[test]
fn stop_waits_for_the_turn_id_and_blocks_an_unsent_prompt() {
    let temp = tempfile::tempdir().unwrap();
    let folder = Workspace::open(temp.path()).unwrap();
    let mut server = connected(&|_| {}, json!({"type":"chatgpt"}));
    send(&mut server, &folder, 1, None);
    server.action(Action::Stop(1));
    reply(&mut server, "thread/start", opened(&folder, "one"));
    assert!(server.outbox.is_empty());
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
    assert!(server.outbox.is_empty());
    fs::rename(&path, temp.path().join("old")).unwrap();
    fs::create_dir(&path).unwrap();
    send(&mut server, &folder, 2, None);
    assert!(server.outbox.is_empty());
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
            {"id":"one","cwd":folder.path(),"modelProvider":"openai","originator":"castle","preview":"Hi"},
            {"id":"two","cwd":folder.path(),"modelProvider":"openai","originator":"other","preview":"Private"},
            {"id":"three","cwd":"/elsewhere","modelProvider":"openai","originator":"castle","preview":"Other"}
        ]}),
    );
    assert_eq!(params["currentAccountOnly"], true);
    assert!(
        matches!(events.borrow_mut().pop(),Some(Event::Recent(_, v)) if v.len()==1 && v[0].id=="one")
    );
    server.action(Action::Resume {
        key: 1,
        folder: folder.clone(),
        id: "one".into(),
    });
    let mut result = opened(&folder, "one");
    result["thread"]["turns"] = json!([{"status":"completed","items":[
        {"type":"userMessage","content":[{"type":"text","text":"Hi"}]},
        {"type":"commandExecution","id":"c","command":"cargo test","status":"completed","exitCode":0},
        {"type":"agentMessage","id":"a","text":"Passed"}
    ]}]);
    reply(&mut server, "thread/resume", result);
    assert!(server.outbox.is_empty());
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
    server.outbox.remove(0);
    let read = server.outbox.remove(0);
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
    assert!(server.outbox.is_empty());
    server.action(Action::SignIn);
    assert_eq!(server.outbox[0]["method"], "account/login/start");
}
