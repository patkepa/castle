use super::*;
use castle_runtime::coding::StepKind;

fn step(id: &str, kind: StepKind, label: &str) -> Update {
    Update::Item(Item {
        id: id.into(),
        content: Content::Activity {
            kind,
            label: label.into(),
            detail: format!("detail of {id}"),
            diff: false,
        },
    })
}

fn say(id: &str, text: &str) -> Update {
    Update::Item(Item {
        id: id.into(),
        content: Content::Message(text.into()),
    })
}

fn update(app: &Entity<CastleApp>, cx: &mut VisualTestContext, updates: Vec<Update>) {
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        for update in updates {
            app.coding.event(Event::Thread(key, update), cx);
        }
    });
    cx.run_until_parked();
}

fn begin(app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
    cx.simulate_input("Go");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let opened = Update::Opened {
        id: "thread".into(),
        model: "test".into(),
        history: None,
    };
    update(app, cx, vec![opened]);
}

#[gpui::test]
fn work_folds_behind_the_answer_and_opens_again(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    assert!(cx.debug_bounds("code-working").is_some());
    update(
        &app,
        cx,
        vec![
            say("a", "I'll look first."),
            step("b", StepKind::Explore, "Done · Read a.rs"),
            step("c", StepKind::Command, "Running · 1.0s · cargo test"),
        ],
    );
    // The running step shows where the reply will appear, below what is done.
    let done = cx.debug_bounds("code-step-0-1").unwrap();
    let running = cx.debug_bounds("code-step-0-2").unwrap();
    let working = cx.debug_bounds("code-working").unwrap();
    assert!(working.top() >= done.bottom() && working.contains(&running.center()));

    update(
        &app,
        cx,
        vec![
            step("c", StepKind::Command, "Done · 1.0s · cargo test"),
            say("d", "All good."),
            Update::Finished(None),
        ],
    );
    assert!(cx.debug_bounds("code-working").is_none());
    assert!(cx.debug_bounds("code-step-0-1").is_none());
    click(cx, "code-work-0-0");
    assert!(cx.debug_bounds("code-step-0-1").is_some());
    click(cx, "code-step-0-2");

    // Earlier turns arrive above, and what was open stays open.
    let earlier = Turn {
        prompt: "Before".into(),
        ..Turn::default()
    };
    update(&app, cx, vec![Update::Earlier(vec![earlier])]);
    assert!(cx.debug_bounds("code-step-1-2").is_some());
    app.update(cx, |app, _| {
        let folds = &app.coding.current().folds;
        assert!(folds.contains(&(1, steps::Fold::Step(2))));
    });
    click(cx, "code-work-1-0");
    assert!(cx.debug_bounds("code-step-1-2").is_none());
    session.shutdown();
}

#[gpui::test]
fn a_follow_up_shows_at_once_and_stopping_keeps_the_draft_in_reach(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(&app, cx, vec![Update::Finished(None)]);
    app.update(cx, |app, cx| {
        let thread = app.coding.current_mut();
        thread.activity = Activity::Preparing;
        thread.recovered = Some(Message {
            prompt: "And then?".into(),
            options: Options::default(),
        });
        cx.notify();
    });
    cx.run_until_parked();
    let sending = cx.debug_bounds("code-sending").unwrap();
    assert!(
        cx.debug_bounds("code-transcript")
            .unwrap()
            .contains(&sending.center())
    );

    app.update(cx, |app, cx| {
        let thread = app.coding.current_mut();
        thread.recovered = None;
        thread.activity = Activity::Working;
        thread.started = Some(std::time::Instant::now());
        cx.notify();
    });
    click(cx, "code-stop");
    assert!(cx.debug_bounds("code-composer").is_some());
    assert!(cx.debug_bounds("code-working").is_some());
    session.shutdown();
}

#[gpui::test]
fn earlier_turns_show_their_actions_on_hover(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(&app, cx, vec![say("a", "First."), Update::Finished(None)]);
    cx.simulate_input("More");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    update(&app, cx, vec![say("b", "Second."), Update::Finished(None)]);
    // They keep their place, so hovering never moves the text.
    click(cx, "code-copy-0");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("First.".into())
    );
    click(cx, "code-copy-1");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("Second.".into())
    );
    session.shutdown();
}

#[gpui::test]
fn a_long_request_keeps_its_buttons_and_the_conversation_in_view(cx: &mut gpui::TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, root.path(), |_| {});
    cx.simulate_input("Go");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let mut heights = vec![];
    for lines in [1, 400] {
        app.update(cx, |app, cx| {
            let key = app.coding.current().key();
            let approval = Approval {
                request: lines as _,
                title: "Allow this command?",
                detail: "echo\n".repeat(lines),
                diff: false,
            };
            app.coding
                .event(Event::Thread(key, Update::Approval(approval)), cx);
        });
        cx.run_until_parked();
        let allow = cx.debug_bounds("code-allow").unwrap();
        let conversation = cx.debug_bounds("code-transcript").unwrap();
        let page = cx.debug_bounds("code-page").unwrap();
        assert!(
            allow.bottom() <= page.bottom(),
            "{lines} {allow:?} {page:?}"
        );
        assert!(conversation.size.height > px(100.), "{conversation:?}");
        heights.push(conversation.size.height);
        click(cx, "code-allow");
        app.update(cx, |app, cx| {
            let key = app.coding.current().key();
            app.coding
                .event(Event::Thread(key, Update::Resolved(lines as _)), cx);
        });
    }
    assert!(heights[0] > heights[1], "{heights:?}");
    session.shutdown();
}
