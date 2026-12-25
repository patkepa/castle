use super::*;

fn type_query(app: &Entity<CastleApp>, cx: &mut VisualTestContext, text: &str, query: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert!(matches!(
            coding.commands.pop(),
            Some(Action::Files { query: q, .. }) if q == query
        ));
        coding.commands.clear();
        let key = coding.current().key();
        let root = coding.current().folder.as_ref().unwrap().path().to_owned();
        let files = vec![root.join("src/lib.rs"), root.join("src/library.rs")];
        coding.event(Event::Thread(key, Update::Files(query.into(), files)), cx);
    });
    cx.run_until_parked();
}

fn attached(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Vec<String> {
    app.update(cx, |app, _| {
        let attachments = &app.coding.current().options.attachments;
        attachments.iter().map(actions::attachment_label).collect()
    })
}

fn draft(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    app.update(cx, |app, cx| {
        app.coding.current().draft.read(cx).value().to_string()
    })
}

#[gpui::test]
fn return_attaches_the_highlighted_file_instead_of_sending(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    type_query(&app, cx, "Explain @lib", "lib");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["library.rs"]);
    assert_eq!(draft(&app, cx), "Explain ");
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));

    // The list has closed, so Return sends again.
    cx.simulate_input("briefly");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send { prompt, .. }) if prompt == "Explain briefly"
        ));
    });
    session.shutdown();
}

#[gpui::test]
fn tab_completes_the_word_at_the_cursor(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input(" before the tests");
    cx.simulate_keystrokes("cmd-left");
    type_query(&app, cx, "Read @lib", "lib");
    // Up from the first choice wraps to the last.
    cx.simulate_keystrokes("up tab");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["library.rs"]);
    assert_eq!(draft(&app, cx), "Read  before the tests");
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().draft.read(cx).cursor(), "Read ".len());
    });
    session.shutdown();
}

#[gpui::test]
fn escape_closes_suggestions_before_the_panel(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    type_query(&app, cx, "Ask @lib", "lib");
    assert!(cx.debug_bounds("code-suggestions").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(attached(&app, cx).is_empty());
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send { prompt, .. }) if prompt == "Ask @lib"
        ));
    });
    session.shutdown();
}

#[gpui::test]
fn return_attaches_a_skill(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, _| {
        app.coding.current_mut().skills = vec![
            ("format".into(), "/skills/format".into()),
            ("review".into(), "/skills/review".into()),
        ];
    });
    cx.simulate_input("Use $rev");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["$review"]);
    assert_eq!(draft(&app, cx), "Use ");
    session.shutdown();
}

#[gpui::test]
fn recalling_a_prompt_does_not_reopen_suggestions(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, _| {
        let t = app.coding.current_mut();
        t.skills = vec![("review".into(), "/skills/review/SKILL.md".into())];
        for prompt in ["First", "Run $rev"] {
            t.turns.push(Turn {
                prompt: prompt.into(),
                ..Default::default()
            });
        }
    });
    cx.simulate_input("a");
    cx.simulate_keystrokes("backspace up");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "Run $rev");
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "First");
    session.shutdown();
}
