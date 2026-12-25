use super::*;

fn renamed(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    app.update(cx, |app, _| match app.coding.commands.pop() {
        Some(Action::Rename { name, .. }) => Some(name),
        _ => None,
    })
}

#[gpui::test]
fn a_thread_is_renamed_where_its_title_is(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    // There is nothing to name before the first message.
    assert!(cx.debug_bounds("code-title").is_none());
    cx.simulate_input("Fix the parser");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let opened = Update::Opened {
            id: "thread".into(),
            model: "test".into(),
            history: None,
        };
        for update in [opened, Update::Finished(None)] {
            app.coding.event(Event::Thread(key, update), cx);
        }
        app.coding.commands.clear();
    });

    click(cx, "code-title");
    cx.simulate_input("Parser");
    cx.simulate_keystrokes("escape");
    assert_eq!(renamed(&app, cx), None);
    assert!(cx.debug_bounds("code-title-field").is_none());

    click(cx, "code-title");
    cx.simulate_input("Parser");
    cx.simulate_keystrokes("enter");
    assert_eq!(renamed(&app, cx).as_deref(), Some("Parser"));

    // A press elsewhere keeps what was typed, as on a canvas.
    choose_menu_item(cx, "code-menu", "Rename…");
    cx.simulate_input("Tokens");
    click(cx, "code-composer");
    assert_eq!(renamed(&app, cx).as_deref(), Some("Tokens"));

    // Typing goes back to the message.
    cx.simulate_input("Next");
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().draft.read(cx).value(), "Next");
    });
    session.shutdown();
}
