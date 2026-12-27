use super::super::tests::open_example;
use super::*;

fn grant(app: &CastleApp, access: Access) -> Grant {
    let t = app.coding.current();
    Grant {
        id: id(),
        ticket: id(),
        accepted: None,
        access,
        folder: t.folder.clone().unwrap(),
        owners: [(t.agent, app.coding.backend(t.agent).owner.clone().unwrap())].into(),
    }
}

fn action(g: &Grant, action: Command) -> Request {
    Request::Act {
        ticket: g.ticket.clone(),
        action,
    }
}

#[gpui::test]
fn remote_agents_share_live_turns_without_replaying_or_using_the_mac_draft(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| app.update(cx, |app, cx| {
        let mut phone = grant(app, Access::Control);
        let mut tablet = grant(app, Access::Approve);
        let mut viewer = grant(app, Access::View);
        app.coding.current_mut().set_draft("Private draft".into(), window, cx);
        let start = Command::Start { agent: "Codex".into(), prompt: "Check the tests".into() };
        assert!(matches!(viewer.handle(app, action(&viewer, start.clone()), 1, None, window, cx), Reply::Rejected(_)));
        let request = action(&phone, start);
        let Reply::Accepted { thread } = phone.handle(app, request.clone(), 1, None, window, cx) else { panic!("Start failed") };
        assert!(matches!(phone.handle(app, request, 1, None, window, cx), Reply::Rejected(_)));
        assert_eq!(app.coding.current().draft.read(cx).value(), "Private draft");
        assert!(matches!(app.coding.commands.as_slice(), [Action::Send { options, .. }] if options.attachments.is_empty()));
        let t = app.coding.threads.last_mut().unwrap();
        let key = t.key();
        let turn = t.remote_turn.clone();
        t.update(Update::Text { id: "1".into(), delta: "Here is the result.".into() });
        t.update(Update::Diff("-old\n+new".into()));
        t.update(Update::Approval(Approval {
            request: 123, title: "Run tests?", detail: "cargo test".into(), diff: false,
        }));
        let Reply::Snapshot(chat) = viewer.snapshot(&app.coding, Some(thread.clone()), 2, false) else { panic!() };
        let summary = chat.selected.unwrap();
        assert!(summary.has_changes && summary.diff.is_empty());
        let Reply::Snapshot(view) = viewer.snapshot(&app.coding, Some(thread.clone()), 2, true) else { panic!() };
        assert_eq!(view.threads.len(), 1);
        let selected = view.selected.unwrap();
        assert_eq!(selected.diff, "-old\n+new");
        assert!(matches!(&selected.messages[1], agents::Line::Agent(s) if s == "Here is the result."));
        assert!(matches!(selected.pending, Some(Pending::Approval { request: 123, .. })));
        let decide = Command::Decide { thread: thread.clone(), turn: turn.clone(), request: 123, allow: true };
        assert!(matches!(phone.handle(app, action(&phone, decide.clone()), 2, None, window, cx), Reply::Rejected(_)));
        assert!(matches!(tablet.handle(app, action(&tablet, decide.clone()), 2, None, window, cx), Reply::Accepted {..}));
        assert!(matches!(tablet.handle(app, action(&tablet, decide), 3, None, window, cx), Reply::Rejected(_)));
        app.coding.selected = app.coding.threads.len() - 1;
        app.decide_code(key, 123, true);
        assert!(matches!(app.coding.commands.as_slice(), [_, Action::Decide { allow: true, .. }]));
        app.coding.current_mut().update(Update::Question {request: 124, questions: vec![Question {
            id: "task".into(), text: "Which test?".into(), options: vec![],
        }]});
        let answer = Command::Answer { thread: thread.clone(), turn: turn.clone(), request: 124, index: 0, text: "Unit tests".into() };
        assert!(matches!(phone.handle(app, action(&phone, answer.clone()), 3, None, window, cx), Reply::Accepted { .. }));
        assert!(matches!(tablet.handle(app, action(&tablet, answer), 3, None, window, cx), Reply::Rejected(_)));
        assert!(matches!(app.coding.commands.last(), Some(Action::Answer { request: 124, .. })));
        app.coding.current_mut().update(Update::Finished(None));
        app.coding.current_mut().permissions = Permissions::FullAccess;
        let send = Command::Send { thread: thread.clone(), turn: turn.clone(), prompt: "Fix it".into() };
        assert!(matches!(phone.handle(app, action(&phone, send), 4, None, window, cx), Reply::Accepted { .. }));
        assert!(matches!(app.coding.commands.last(), Some(Action::Send { permissions: Permissions::Workspace, .. })));
        assert_eq!(app.coding.current().permissions, Permissions::FullAccess);
        let stop = Command::Stop { thread: thread.clone(), turn };
        assert!(matches!(tablet.handle(app, action(&tablet, stop), 4, None, window, cx), Reply::Rejected(_)));
        let stop = Command::Stop { thread, turn: app.coding.current().remote_turn.clone() };
        assert!(matches!(tablet.handle(app, action(&tablet, stop), 5, None, window, cx), Reply::Accepted { .. }));
        assert!(matches!(app.coding.commands.last(), Some(Action::Stop(k)) if *k == key));
    }));
    session.shutdown();
}

#[gpui::test]
fn remote_agents_hide_other_accounts_and_checkouts_and_require_complete_previews(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut access = grant(app, Access::Approve);
            let t = app.coding.current_mut();
            t.started_turn("Review".into(), None);
            t.update(Update::Approval(Approval {
                request: 1,
                title: "Edit?",
                detail: "a".repeat(50 * 1024),
                diff: true,
            }));
            let decision = Command::Decide {
                thread: t.remote_id.clone(),
                turn: t.remote_turn.clone(),
                request: 1,
                allow: true,
            };
            assert!(matches!(pending(t), Some(Pending::OnMac)));
            assert!(matches!(
                access.handle(app, action(&access, decision), 1, None, window, cx),
                Reply::Rejected(_)
            ));
            let t = app.coding.current_mut();
            t.worktree = Some(Workspace::open(temp.path()).unwrap());
            assert!(!access.contains(&app.coding, app.coding.current()));
            app.coding.current_mut().worktree = None;
            app.coding.codex.owner = Some("different".into());
            assert!(!access.contains(&app.coding, app.coding.current()));
            std::fs::rename(temp.path().join("Example"), temp.path().join("Moved")).unwrap();
            std::fs::create_dir(temp.path().join("Example")).unwrap();
            assert!(matches!(
                access.handle(
                    app,
                    Request::Watch {
                        changes: false,
                        thread: None,
                        after: None
                    },
                    2,
                    None,
                    window,
                    cx
                ),
                Reply::NoAccess
            ));
        })
    });
    session.shutdown();
}
