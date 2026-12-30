use super::*;
use crate::ui::inbox::ChatId;
use gpui_kit::test::TestWindowExt;

#[gpui::test]
fn inbox_decisions_stay_with_the_request_while_another_chat_has_a_draft(
    cx: &mut gpui::TestAppContext,
) {
    let cx = &mut native_text(cx);
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, _| window.activate_window());
    let key = app.update(cx, |app, _| {
        let t = app.coding.current_mut();
        t.id = Some("one".into());
        t.started_turn("Review the project".into(), None);
        t.key()
    });
    click(cx, "code-new");
    cx.simulate_input("Keep this draft");
    let request = |request| {
        Event::Thread(
            key,
            Update::Approval(Approval {
                request,
                title: "Allow this command?",
                detail: "cargo test".into(),
                diff: false,
            }),
        )
    };
    app.update(cx, |app, cx| {
        app.coding.event(request(31), cx);
        app.coding.event(request(32), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-badge").is_some());
    click(cx, "top-bar-inbox");
    // Opening the panel or hitting Return must never authorize a request.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-panel").is_some());
    app.read_with(cx, |app, _| {
        assert!(
            !app.coding
                .commands
                .iter()
                .any(|a| matches!(a, Action::Decide { .. }))
        );
    });
    cx.update(|window, cx| {
        window.click(
            gpui::SharedString::from(format!("inbox-allow-chat-{key}-31")),
            cx,
        )
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Decide { key: k, request: 31, allow: true }) if k == key));
        app.coding.commands.clear();
        // Replaying the old click must never accept the following request.
        app.decide_inbox_request(&ChatId::Local { key, request: Some(31) }, true, cx);
        assert!(app.coding.commands.is_empty());
        assert_eq!(app.coding.threads[0].approvals.front().unwrap().request, 32);
        assert_ne!(app.coding.current().key(), key);
        assert_eq!(app.coding.current().draft.read(cx).value(), "Keep this draft");
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.click(
            gpui::SharedString::from(format!("inbox-decline-chat-{key}-32")),
            cx,
        )
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Decide { key: k, request: 32, allow: false }) if k == key));
        app.coding.event(Event::Thread(key, Update::Finished(None)), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.click(
            gpui::SharedString::from(format!("inbox-chat-chat-{key}-0")),
            cx,
        )
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(app.coding.current().key(), key);
        assert!(!app.inbox.open);
    });
    assert!(cx.debug_bounds("inbox-badge").is_none());
    session.shutdown();
}
