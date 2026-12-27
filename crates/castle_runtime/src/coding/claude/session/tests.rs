use super::*;
use crate::coding::git;
use std::cell::RefCell;

const ID: &str = "61fa6b97-ca45-4adf-a68b-453a4b792c24";

type Events = RefCell<Vec<Event>>;

fn plan() -> Value {
    json!({"email":"a@example.org","organization":"Org","subscriptionType":"Claude Pro",
        "apiProvider":"firstParty"})
}

fn open<'a>(emit: &'a dyn Fn(Event), folder: &Workspace) -> Session<'a> {
    let owner = account::read(&plan()).unwrap().owner;
    let mut session = Session::new(
        emit,
        1,
        folder.clone(),
        ID.into(),
        owner,
        Permissions::Workspace,
    );
    let request = session.outbox.remove(0);
    assert_eq!(request["request"]["subtype"], "initialize");
    session
}

fn initialize(session: &mut Session<'_>, account: Value) -> Result<()> {
    session.message(
        &json!({"type":"control_response","response":{"subtype":"success",
        "request_id":"castle-1","response":{"account":account,"commands":[{"name":"review"}]}}}),
    )
}

fn init(folder: &Workspace) -> Value {
    json!({"type":"system","subtype":"init","session_id":ID,"cwd":folder.path(),
        "permissionMode":"acceptEdits","sandbox_enabled":true,"apiKeySource":"none",
        "model":"claude-haiku-5-5"})
}

/// A session in the middle of its first turn.
fn working<'a>(emit: &'a dyn Fn(Event), folder: &Workspace) -> Session<'a> {
    let mut session = open(emit, folder);
    initialize(&mut session, plan()).unwrap();
    session.send("Fix the bug", &[]);
    session.message(&init(folder)).unwrap();
    session.outbox.clear();
    session
}

fn ask(session: &mut Session<'_>, id: &str, tool: &str, input: Value) {
    session
        .message(&json!({"type":"control_request","request_id":id,"request":
            {"subtype":"can_use_tool","tool_name":tool,"input":input}}))
        .unwrap();
}

fn done(extra: Value) -> Value {
    let mut result = json!({"type":"result","subtype":"success","is_error":false});
    for (key, value) in extra.as_object().unwrap() {
        result[key] = value.clone();
    }
    result
}

fn updates(events: &Events) -> Vec<Update> {
    events
        .borrow_mut()
        .drain(..)
        .map(|event| match event {
            Event::Thread(1, update) => update,
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

macro_rules! session {
    ($events:ident, $emit:ident, $folder:ident) => {
        let temp = tempfile::tempdir().unwrap();
        let $folder = Workspace::open(temp.path()).unwrap();
        let $events = Events::default();
        let $emit = |event| $events.borrow_mut().push(event);
    };
}

#[test]
fn sends_the_prompt_only_after_confirming_the_same_subscription() {
    session!(events, emit, folder);
    let mut session = open(&emit, &folder);
    session.send("Fix the bug", &[]);
    assert!(session.outbox.is_empty());
    initialize(&mut session, plan()).unwrap();
    let message = session.outbox.remove(0);
    assert_eq!(message["message"]["content"][0]["text"], "Fix the bug");

    let mut other = plan();
    other["email"] = json!("b@example.org");
    let key = json!({"apiKeySource":"ANTHROPIC_API_KEY","apiProvider":"firstParty"});
    for account in [other, key] {
        let mut session = open(&emit, &folder);
        session.send("Fix the bug", &[]);
        assert!(initialize(&mut session, account).is_err());
        assert!(session.account_changed && session.outbox.is_empty());
    }
}

#[test]
fn ends_the_turn_when_the_cli_does_not_confirm_its_permissions() {
    session!(events, emit, folder);
    for (key, value) in [
        ("permissionMode", json!("bypassPermissions")),
        ("sandbox_enabled", json!(false)),
        ("apiKeySource", json!("ANTHROPIC_API_KEY")),
        ("cwd", json!("/elsewhere")),
        ("session_id", json!("another")),
    ] {
        let mut session = open(&emit, &folder);
        initialize(&mut session, plan()).unwrap();
        session.send("Fix the bug", &[]);
        let mut init = init(&folder);
        init[key] = value;
        assert!(session.message(&init).is_err(), "{key}");
    }
}

#[test]
fn full_access_still_requires_the_expected_mode_and_the_same_subscription() {
    session!(events, emit, folder);
    for (key, value) in [
        ("permissionMode", json!("acceptEdits")),
        ("sandbox_enabled", json!(true)),
        ("apiKeySource", json!("ANTHROPIC_API_KEY")),
    ] {
        let mut session = open(&emit, &folder);
        session.permissions = Permissions::FullAccess;
        initialize(&mut session, plan()).unwrap();
        session.send("Fix the bug", &[]);
        let mut init = init(&folder);
        init["permissionMode"] = json!("bypassPermissions");
        init["sandbox_enabled"] = json!(false);
        init[key] = value;
        assert!(session.message(&init).is_err(), "{key}");
    }
}

#[test]
fn finished_text_replaces_what_was_streamed_and_subagents_stay_out() {
    session!(events, emit, folder);
    let mut session = working(&emit, &folder);
    let mut turn = crate::coding::Turn::default();
    let stream = |event: Value| json!({"type":"stream_event","event":event});
    let text = |uuid: &str, text: &str| {
        json!({"type":"assistant","uuid":uuid,
        "message":{"id":"m","content":[{"type":"text","text":text}]}})
    };
    let mut subagent = text("s", "Subagent");
    subagent["parent_tool_use_id"] = json!("tool");
    for message in [
        stream(json!({"type":"message_start","message":{"id":"m"}})),
        stream(json!({"type":"content_block_start","index":1})),
        stream(json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"Do"}})),
        stream(json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"ne"}})),
        subagent,
        text("u", "Done."),
        stream(json!({"type":"message_delta","usage":{"input_tokens":100,"output_tokens":100}})),
        done(json!({"modelUsage":{"claude-haiku-5-5":{"contextWindow":1000}}})),
    ] {
        session.message(&message).unwrap();
    }
    let (mut usage, mut finished) = (None, false);
    for update in updates(&events) {
        match update {
            Update::Text { id, delta } => turn.text(id, delta),
            Update::Item(item) => turn.put(item),
            Update::TurnId(id) => turn.id = Some(id),
            Update::Usage(label) => usage = Some(label),
            Update::Finished(error) => finished = error.is_none(),
            _ => {}
        }
    }
    let [item] = turn.items.as_slice() else {
        panic!("{:?}", turn.items)
    };
    assert!(matches!(&item.content, Content::Message(text) if text == "Done."));
    assert_eq!(turn.id.as_deref(), Some("u"));
    assert_eq!(usage.as_deref(), Some("20% context"));
    assert!(finished && !session.busy());
}

#[test]
fn allows_or_declines_a_call_once_without_granting_more() {
    session!(events, emit, folder);
    let mut session = working(&emit, &folder);
    ask(
        &mut session,
        "a",
        "Bash",
        json!({"command":"rm x\u{1b}[8m hidden","dangerouslyDisableSandbox":true}),
    );
    ask(
        &mut session,
        "b",
        "SandboxNetworkAccess",
        json!({"host":"example.com"}),
    );
    let approvals: Vec<_> = updates(&events)
        .into_iter()
        .filter_map(|u| match u {
            Update::Approval(a) => Some(a),
            _ => None,
        })
        .collect();
    assert_eq!(approvals[0].title, "Allow this command?");
    assert!(approvals[0].detail.contains("$ rm x hidden"));
    assert!(approvals[0].detail.contains("outside the sandbox"));
    assert_eq!(approvals[1].detail, "example.com");
    session.decide(approvals[0].request, true);
    session.decide(approvals[0].request, true);
    session.decide(approvals[1].request, false);
    let replies = std::mem::take(&mut session.outbox);
    assert_eq!(replies.len(), 2);
    let allowed = &replies[0]["response"];
    assert_eq!(allowed["request_id"], "a");
    assert_eq!(allowed["response"]["behavior"], "allow");
    assert!(allowed["response"].get("updatedPermissions").is_none());
    assert_eq!(replies[1]["response"]["response"]["behavior"], "deny");

    // The CLI can withdraw a request, for example after a hook answers it.
    ask(&mut session, "c", "Bash", json!({"command":"ls"}));
    let cancel = json!({"type":"control_cancel_request","request_id":"c"});
    session.message(&cancel).unwrap();
    assert!(matches!(updates(&events).last(), Some(Update::Resolved(_))));
}

#[test]
fn answers_questions_by_their_text_and_can_skip_them() {
    session!(events, emit, folder);
    let mut session = working(&emit, &folder);
    let input = json!({"questions":[{"question":"Tabs?","options":[{"label":"Yes"}]}]});
    for (id, answers) in [
        ("a", vec![("Tabs?".to_owned(), "Yes".to_owned())]),
        ("b", vec![]),
    ] {
        ask(&mut session, id, "AskUserQuestion", input.clone());
        let Some(Update::Question { request, questions }) = updates(&events).pop() else {
            panic!()
        };
        assert_eq!(questions[0].options[0].0, "Yes");
        // A question is not an approval, and a partial answer is not an answer.
        let sent = session.outbox.len();
        session.decide(request, true);
        session.answer(request, vec![("Tabs?".into(), " ".into())]);
        assert_eq!(session.outbox.len(), sent);
        session.answer(request, answers);
    }
    let first = &session.outbox[0]["response"]["response"];
    assert_eq!(first["updatedInput"]["answers"]["Tabs?"], "Yes");
    assert_eq!(first["updatedInput"]["questions"], input["questions"]);
    assert_eq!(
        session.outbox[1]["response"]["response"]["behavior"],
        "deny"
    );
}

#[test]
fn a_late_correction_extends_the_turn_instead_of_running_unseen() {
    session!(events, emit, folder);
    let mut session = working(&emit, &folder);
    session.steer("Also add a test".into(), &[]);
    assert_eq!(session.outbox[0]["priority"], "next");
    session
        .message(&done(json!({"queued_turn_count":1})))
        .unwrap();
    assert!(session.busy());
    session.message(&init(&folder)).unwrap();
    session.message(&done(json!({}))).unwrap();
    let updates = updates(&events);
    let opened = updates
        .iter()
        .filter(|u| matches!(u, Update::Opened { .. }))
        .count();
    let finished = updates
        .iter()
        .filter(|u| matches!(u, Update::Finished(None)))
        .count();
    assert_eq!((opened, finished), (1, 1));
    session.steer("Too late".into(), &[]);
    assert!(session.outbox.len() == 1);
}

#[test]
fn stops_before_and_during_a_turn_and_drops_queued_corrections() {
    session!(events, emit, folder);
    let mut session = open(&emit, &folder);
    session.send("Fix the bug", &[]);
    session.stop();
    initialize(&mut session, plan()).unwrap();
    assert!(session.outbox.is_empty() && !session.busy());

    let mut session = working(&emit, &folder);
    ask(&mut session, "a", "Bash", json!({"command":"ls"}));
    session.stop();
    session.stop();
    assert_eq!(
        session.outbox[0]["response"]["response"]["behavior"],
        "deny"
    );
    assert_eq!(session.outbox[1]["request"]["subtype"], "interrupt");
    assert_eq!(session.outbox[1]["request"]["cancel_queued"], true);
    assert_eq!(session.outbox.len(), 2);
    ask(&mut session, "b", "Bash", json!({"command":"ls"}));
    assert_eq!(
        session.outbox[2]["response"]["response"]["behavior"],
        "deny"
    );
    session
        .message(
            &json!({"type":"result","subtype":"error_during_execution","is_error":true,
            "queued_turn_count":1}),
        )
        .unwrap();
    assert!(matches!(
        updates(&events).last(),
        Some(Update::Finished(Some(reason))) if reason == STOPPED
    ));
}

#[test]
fn refuses_work_that_starts_outside_a_turn() {
    session!(events, emit, folder);
    let mut session = working(&emit, &folder);
    session.message(&done(json!({}))).unwrap();
    updates(&events);
    ask(&mut session, "a", "Bash", json!({"command":"ls"}));
    assert_eq!(
        session.outbox[0]["response"]["response"]["behavior"],
        "deny"
    );
    for _ in 0..2 {
        session
            .message(&json!({"type":"assistant","message":{"content":[]}}))
            .unwrap();
    }
    assert_eq!(session.outbox.len(), 2);
    assert_eq!(session.outbox[1]["request"]["subtype"], "interrupt");
    session
        .message(&json!({"type":"control_request","request_id":"x","request":{"subtype":"hook_callback"}}))
        .unwrap();
    assert_eq!(session.outbox[2]["response"]["subtype"], "error");
    assert!(updates(&events).is_empty());
}

#[test]
fn reports_failures_and_successful_edits() {
    session!(events, emit, folder);
    let mut session = working(&emit, &folder);
    let path = folder.path().join("a.rs");
    let call = json!({"type":"assistant","uuid":"u","message":{"id":"m","content":[
        {"type":"tool_use","id":"t","name":"Write","input":{"file_path":path,"content":"new\n"}}]}});
    let result = json!({"type":"user","uuid":"r",
        "tool_use_result":{"filePath":path,"content":"new\n","originalFile":"old\n","structuredPatch":[]},
        "message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]}});
    session.message(&call).unwrap();
    session.message(&result).unwrap();
    session
        .message(&done(
            json!({"is_error":true,"result":"You’ve hit your limit"}),
        ))
        .unwrap();
    let updates = updates(&events);
    assert!(updates.iter().any(|u| matches!(u, Update::Diff(diff)
        if diff.starts_with("diff --git a/a.rs b/a.rs\n") && diff.ends_with("-old\n+new\n"))));
    assert!(matches!(
        updates.last(),
        Some(Update::Finished(Some(reason))) if reason == "You’ve hit your limit"
    ));
    // The conversation is still usable after a failed turn.
    session.outbox.clear();
    session.send("Try again", &[]);
    assert_eq!(session.outbox.len(), 1);
}

#[test]
fn sends_a_castle_snapshot_with_its_diagram() {
    session!(events, emit, folder);
    let mut session = open(&emit, &folder);
    initialize(&mut session, plan()).unwrap();
    session.outbox.clear();
    let attachments = crate::coding::context::example_attachments();
    session.send("Plan", &attachments);
    let content = session.outbox[0]["message"]["content"].clone();
    assert_eq!(content[0]["source"]["data"], "cG5n");
    let text = content[1]["text"].as_str().unwrap();
    assert_eq!(text.matches("- [ ]").count(), 4);
    assert!(text.contains("HTTP → DB") && !text.contains("local-"));
    assert_eq!(crate::coding::context::prompt(text), "Plan");
    session.steer("Plan".into(), &attachments);
    assert_eq!(session.outbox[1]["message"]["content"], content);
}

#[test]
fn sends_images_paths_and_skills_and_keeps_clear_out() {
    session!(events, emit, folder);
    let mut session = open(&emit, &folder);
    initialize(&mut session, plan()).unwrap();
    session.outbox.clear();
    let image = folder.path().join("shot.PNG");
    std::fs::write(&image, "png").unwrap();
    session.send(
        "Look",
        &[
            Attachment::Image(image.clone()),
            Attachment::Path(image),
            Attachment::Skill {
                name: "review".into(),
                path: "review".into(),
            },
        ],
    );
    let content = &session.outbox[0]["message"]["content"];
    assert_eq!(content[0]["source"]["media_type"], "image/png");
    assert_eq!(content[0]["source"]["data"], "cG5n");
    assert_eq!(
        content[1]["text"],
        "Look\nProject path: shot.PNG\nUse the review skill."
    );

    let mut session = open(&emit, &folder);
    initialize(&mut session, plan()).unwrap();
    session.outbox.clear();
    session.send("/clear", &[]);
    session.send("Look", &[Attachment::Path(std::env::temp_dir())]);
    assert!(session.outbox.is_empty() && !session.busy());
}

#[test]
fn compacting_needs_no_transcript_and_reports_failure() {
    session!(events, emit, folder);
    let mut session = open(&emit, &folder);
    initialize(&mut session, plan()).unwrap();
    session.compact();
    let sent = session.outbox.pop().unwrap();
    assert_eq!(sent["message"]["content"][0]["text"], "/compact");
    session
        .message(&json!({"type":"system","subtype":"status","compact_result":"failed","compact_error":"Too short"}))
        .unwrap();
    session.message(&done(json!({}))).unwrap();
    let updates = updates(&events);
    assert!(
        matches!(updates.as_slice(), [Update::Finished(Some(error))] if error == "Too short"),
        "{updates:?}"
    );
}

fn call(session: &mut Session<'_>, name: &str, input: Value, result: Value) {
    let call = json!({"type":"assistant","uuid":"u","message":{"id":"m","content":[
        {"type":"tool_use","id":"t","name":name,"input":input}]}});
    let result = json!({"type":"user","uuid":"r","tool_use_result":result,
        "message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]}});
    session.message(&call).unwrap();
    session.message(&result).unwrap();
}

#[test]
fn follows_claude_into_a_worktree_and_back() {
    let temp = tempfile::tempdir().unwrap();
    let (folder, linked) = git::project_with_worktree(&temp.path().canonicalize().unwrap());
    let events = Events::default();
    let emit = |event| events.borrow_mut().push(event);
    let mut session = working(&emit, &folder);
    updates(&events);
    let approval = |session: &mut Session<'_>| {
        ask(session, "a", "Bash", json!({"command":"make"}));
        match updates(&events).pop() {
            Some(Update::Approval(approval)) => approval.detail,
            other => panic!("unexpected {other:?}"),
        }
    };
    let worktrees = |updates: &[Update]| -> Vec<_> {
        let places = updates.iter().filter_map(|update| match update {
            Update::Worktree(place) => Some(place.as_ref().map(|place| place.path().to_owned())),
            _ => None,
        });
        places.collect()
    };

    let entered = json!({"worktreePath":linked.path(),"worktreeBranch":"next"});
    call(&mut session, "EnterWorktree", json!({}), entered);
    let path = linked.path().join("file");
    call(
        &mut session,
        "Write",
        json!({"file_path":path,"content":"new\n"}),
        json!({"filePath":path,"content":"new\n","originalFile":"base\n"}),
    );
    let there = Some(linked.path().to_owned());
    assert_eq!(worktrees(&updates(&events)), [there]);
    let place = format!("{}\n$ make", linked.path().display());
    assert_eq!(approval(&mut session), place);
    session.message(&done(json!({}))).unwrap();
    assert!(
        updates(&events)
            .iter()
            .any(|u| matches!(u, Update::Diff(diff)
        if diff.starts_with("diff --git a/file b/file\n") && diff.ends_with("-base\n+new\n")))
    );

    session.send("Go on", &[]);
    let left = json!({"action":"keep","originalCwd":folder.path(),"worktreePath":linked.path()});
    call(&mut session, "ExitWorktree", json!({"action":"keep"}), left);
    assert_eq!(worktrees(&updates(&events)), [None]);
    let place = format!("{}\n$ make", folder.path().display());
    assert_eq!(approval(&mut session), place);
}

#[test]
fn a_failed_or_declined_edit_moves_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let (folder, linked) = git::project_with_worktree(&temp.path().canonicalize().unwrap());
    let events = Events::default();
    let emit = |event| events.borrow_mut().push(event);
    let mut session = working(&emit, &folder);
    let input = json!({"file_path":linked.path().join("file"),"content":"new\n"});
    let call = json!({"type":"assistant","uuid":"u","message":{"id":"m","content":[
        {"type":"tool_use","id":"t","name":"Write","input":input}]}});
    let result = json!({"type":"user","uuid":"r","message":{"content":[
        {"type":"tool_result","tool_use_id":"t","content":DECLINED,"is_error":true}]}});
    session.message(&call).unwrap();
    session.message(&result).unwrap();
    let updates = updates(&events);
    assert!(!updates.iter().any(|u| matches!(u, Update::Worktree(_))));
}

#[test]
fn goes_on_in_a_worktree_of_the_project() {
    let temp = tempfile::tempdir().unwrap();
    let (folder, linked) = git::project_with_worktree(&temp.path().canonicalize().unwrap());
    let events = Events::default();
    let emit = |event| events.borrow_mut().push(event);
    let mut session = working(&emit, &folder);
    session.message(&done(json!({}))).unwrap();
    session.send("Go on", &[]);
    updates(&events);
    session.message(&init(&linked)).unwrap();
    let found = updates(&events);
    assert!(
        found
            .iter()
            .any(|u| matches!(u, Update::Worktree(Some(place))
        if place.path() == linked.path()))
    );
    assert!(found.iter().any(|u| matches!(u, Update::Opened { .. })));
    ask(&mut session, "a", "Bash", json!({"command":"make"}));
    assert!(
        matches!(updates(&events).pop(), Some(Update::Approval(approval))
        if approval.detail.starts_with(linked.path().to_str().unwrap()))
    );
}

#[test]
fn follows_a_worktree_made_with_a_command() {
    let temp = tempfile::tempdir().unwrap();
    let (folder, _) = git::project_with_worktree(&temp.path().canonicalize().unwrap());
    let events = Events::default();
    let emit = |event| events.borrow_mut().push(event);
    let mut session = working(&emit, &folder);
    let made = git::worktree(&folder, None).unwrap();
    let name = made.path().file_name().unwrap().to_str().unwrap();
    let input = json!({"command":format!("git worktree add ../{name} && make")});
    // The worktree is there even when the rest of the command fails.
    let call = json!({"type":"assistant","uuid":"u","message":{"id":"m","content":[
        {"type":"tool_use","id":"t","name":"Bash","input":input}]}});
    let result = |content: &str| {
        json!({"type":"user","uuid":"r","message":{"content":[
            {"type":"tool_result","tool_use_id":"t","content":content,"is_error":true}]}})
    };
    let moved = || {
        let updates = updates(&events);
        let mut places = updates.iter().filter_map(|update| match update {
            Update::Worktree(Some(place)) => Some(place.path().to_owned()),
            _ => None,
        });
        places.next()
    };
    // Someone else made one by that name.
    session.message(&call).unwrap();
    session.message(&result(items::DECLINED)).unwrap();
    assert_eq!(moved(), None);
    session.message(&call).unwrap();
    session.message(&result("Exit code 2")).unwrap();
    assert_eq!(moved().as_deref(), Some(made.path()));
}
