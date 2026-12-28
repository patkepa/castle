use super::*;
use castle_runtime::coding::StepKind;

#[gpui::test]
#[ignore = "measures GPUI redraws for long conversations and inline patches"]
fn measure_agent_redraws(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    for (count, lines, expand) in [
        (1, 10, false),
        (100, 500, false),
        (1, 3000, false),
        (1, 3000, true),
    ] {
        let diff = format!(
            "add src/main.rs\n{}",
            "let x = 1; // checking\n".repeat(lines)
        );
        let turns = (0..count)
            .map(|id| Turn {
                id: Some(format!("turn-{id}")),
                prompt: format!("Please update file {id}"),
                items: vec![Item {
                    id: "answer".into(),
                    content: Content::Message(
                        "Finished the **requested** changes.\n\n```rust\nlet x = 1;\n```".into(),
                    ),
                }],
                diff: diff.clone(),
                ..Turn::default()
            })
            .collect();
        let now = std::time::Instant::now();
        update(
            &app,
            cx,
            vec![Update::Opened {
                id: "thread".into(),
                model: "test".into(),
                history: Some(turns),
            }],
        );
        let open = now.elapsed();
        if expand {
            click(cx, "code-diff-0");
            assert!(cx.debug_bounds("code-patch-line-0").is_some());
        }
        let mut times = Vec::new();
        for _ in 0..7 {
            let now = std::time::Instant::now();
            app.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            times.push(now.elapsed());
        }
        times.sort_unstable();
        eprintln!(
            "{count} turns x {lines} lines, expanded={expand}, open {open:?}, median redraw {:?}",
            times[times.len() / 2]
        );
    }
    session.shutdown();
}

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
            command: None,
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

fn request(id: u64) -> Update {
    Update::Approval(Approval {
        request: id,
        title: "Allow this command?",
        detail: "make".into(),
        diff: false,
    })
}

fn question(id: u64) -> Update {
    Update::Question {
        request: id,
        questions: vec![Question {
            id: "db".into(),
            text: "Which database?".into(),
            options: vec![("SQLite".into(), "Local".into())],
        }],
    }
}

fn draft(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    app.update(cx, |app, cx| {
        app.coding.current().draft.read(cx).value().to_string()
    })
}

#[gpui::test]
fn plain_enter_allows_the_visible_request_once(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(&app, cx, vec![request(42)]);
    app.update(cx, |app, _| app.coding.commands.clear());
    cx.simulate_keystrokes("shift-enter");
    cx.run_until_parked();
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(matches!(app.coding.commands.as_slice(),
            [Action::Decide { key, request: 42, allow: true }] if *key == app.coding.current().key()));
    });
    session.shutdown();
}

#[gpui::test]
fn the_keyboard_works_while_an_agent_waits_and_after_the_answer(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    for waiting in [request(1), question(1)] {
        update(&app, cx, vec![waiting]);
        assert!(cx.debug_bounds("code-composer").is_none());
        // An answer can be typed instead of picked.
        cx.update(|window, cx| {
            let thread = app.read(cx).coding.current();
            if !thread.questions.is_empty() {
                let answer = thread.answer.focus_handle(cx);
                window.focus(&answer, cx);
            }
        });
        update(&app, cx, vec![Update::Resolved(1)]);
        cx.simulate_input("More ");
        cx.run_until_parked();
    }
    // Typing carries on in the message once the request is gone.
    assert_eq!(draft(&app, cx), "More More ");

    for waiting in [request(2), question(2)] {
        update(&app, cx, vec![waiting]);
        app.update(cx, |app, _| app.coding.commands.clear());
        cx.simulate_keystrokes("cmd-.");
        cx.run_until_parked();
        app.update(cx, |app, _| {
            assert!(matches!(app.coding.commands[..], [Action::Stop(_)]));
            let thread = app.coding.current_mut();
            assert!(thread.activity == Activity::Stopping);
            thread.activity = Activity::Working;
            thread.approvals.clear();
        });
    }
    session.shutdown();
}

#[gpui::test]
fn a_request_leaves_the_focus_alone_outside_the_message(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    let elsewhere = cx.update(|window, cx| {
        let handle = cx.focus_handle();
        window.focus(&handle, cx);
        handle
    });
    for change in [request(1), Update::Resolved(1)] {
        update(&app, cx, vec![change]);
        cx.update(|window, _| assert!(elsewhere.is_focused(window)));
    }
    session.shutdown();
}

#[gpui::test]
fn earlier_messages_load_above_what_is_being_read(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    let turns = |ids: std::ops::Range<usize>| -> Vec<Turn> {
        let turn = |id: usize| {
            let mut turn = Turn {
                id: Some(format!("turn-{id}")),
                prompt: format!("Message {id}"),
                ..Turn::default()
            };
            turn.put(Item {
                id: "answer".into(),
                content: Content::Message("A paragraph.\n\n".repeat(20)),
            });
            turn
        };
        ids.map(turn).collect()
    };
    let opened = Update::Opened {
        id: "thread".into(),
        model: "test".into(),
        history: Some(turns(20..30)),
    };
    update(&app, cx, vec![opened]);
    let scroll = app.update(cx, |app, _| app.coding.current().transcript.list.clone());
    // At the very top, and in the middle of an answer. Even earlier messages
    // bring their button back above the text.
    for (turn, offset, earlier, more) in [
        (0, 0., 16..20, Some("16")),
        (1, 250., 10..16, Some("10")),
        (1, 250., 0..10, None),
    ] {
        app.update(cx, |app, cx| {
            // Pressing the button removes it.
            app.coding.current_mut().older = None;
            cx.notify();
        });
        cx.run_until_parked();
        scroll.scroll_to(gpui::ListOffset {
            item_ix: turn,
            offset_in_item: px(offset),
        });
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let before = scroll.logical_scroll_top();
        assert_eq!(before.item_ix, turn);
        assert_eq!(before.offset_in_item, px(offset));
        let top = scroll.bounds_for_item(before.item_ix).unwrap().top();
        let added = earlier.len();
        let cursor = Update::OlderCursor(more.map(Into::into));
        update(&app, cx, vec![Update::Earlier(turns(earlier)), cursor]);
        let row = added + before.item_ix + usize::from(more.is_some());
        assert_eq!(scroll.logical_scroll_top().item_ix, row);
        let moved = (scroll.bounds_for_item(row).unwrap().top() - top).abs();
        assert!(moved < px(1.), "moved by {moved:?} from {offset}");
    }
    session.shutdown();
}

#[gpui::test]
fn long_chats_render_near_the_viewport_and_follow_only_at_the_end(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    let history = (0..100)
        .map(|id| Turn {
            prompt: format!("Turn {id}"),
            items: vec![Item {
                id: "answer".into(),
                content: Content::Message(format!("Answer for request #{id}.")),
            }],
            ..Turn::default()
        })
        .collect();
    update(
        &app,
        cx,
        vec![
            Update::Opened {
                id: "thread".into(),
                model: "test".into(),
                history: Some(history),
            },
            Update::OlderCursor(Some("previous".into())),
        ],
    );
    assert!(cx.debug_bounds("code-copy-99").is_some());
    assert!(cx.debug_bounds("code-copy-0").is_none());
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("#40.");
    click(cx, "code-hit-40");
    let scroll = app.update(cx, |app, _| app.coding.current().transcript.list.clone());
    let anchor = scroll.logical_scroll_top();
    assert_eq!(anchor.item_ix, 41);
    assert!(cx.debug_bounds("code-copy-40").is_some());
    assert!(cx.debug_bounds("code-copy-99").is_none());
    update(
        &app,
        cx,
        vec![say("answer", &"Long answer.\n\n".repeat(60))],
    );
    assert_eq!(scroll.logical_scroll_top(), anchor);
    click(cx, "code-latest");
    assert!(cx.debug_bounds("code-copy-99").is_some());
    assert!(cx.debug_bounds("code-latest").is_none());
    update(
        &app,
        cx,
        vec![Update::Text {
            id: "answer".into(),
            delta: "More.\n\n".repeat(12),
        }],
    );
    let copy = cx.debug_bounds("code-copy-99").unwrap();
    assert!(
        scroll.viewport_bounds().contains(&copy.center()),
        "{copy:?} {:?}",
        scroll.viewport_bounds()
    );
    session.shutdown();
}

#[gpui::test]
fn an_expanded_patch_scrolls_with_the_chat_and_reflows_when_resized(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    let long = "let word = \"café\"; ".repeat(9);
    let patch = format!("add main.rs\n{long}\n{}", "let x = 1;\n".repeat(999));
    update(
        &app,
        cx,
        vec![
            say("answer", "Done."),
            Update::Diff(patch),
            Update::Finished(None),
        ],
    );
    click(cx, "code-diff-0");
    let first = cx.debug_bounds("code-patch-line-0").unwrap();
    assert!(cx.debug_bounds("code-patch-line-999").is_none());
    cx.simulate_resize(size(px(700.), px(820.)));
    cx.run_until_parked();
    let wrapped = cx.debug_bounds("code-patch-line-0").unwrap();
    let next = cx.debug_bounds("code-patch-line-1").unwrap();
    assert!(
        wrapped.size.height > first.size.height,
        "{first:?} {wrapped:?}"
    );
    assert_eq!(wrapped.bottom(), next.top());
    let scroll = app.update(cx, |app, _| app.coding.current().transcript.list.clone());
    // The first line wraps, so this is a little above line 490.
    scroll.scroll_by(patch::LINE_HEIGHT * 490.);
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-patch-line-0").is_none());
    assert!(cx.debug_bounds("code-patch-line-500").is_some());
    click(cx, "code-latest");
    let last = cx.debug_bounds("code-patch-line-999").unwrap();
    assert!(scroll.viewport_bounds().contains(&last.center()));
    assert!(last.bottom() < cx.debug_bounds("code-copy-0").unwrap().top());
    session.shutdown();
}

fn click_answer_link(cx: &mut VisualTestContext) {
    let answer = cx.debug_bounds("code-answer-0-0").unwrap();
    let line = gpui::point(answer.left() + px(30.), answer.center().y);
    cx.simulate_click(line, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn an_image_link_previews_over_the_chat_and_keeps_the_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        image::RgbaImage::new(1200, 800)
            .save(root.join("Mac preview.png"))
            .unwrap();
    });
    begin(&app, cx);
    let path = temp.path().join("Example/Mac preview.png");
    let answer = format!("[Mac preview](<{}>)", path.display());
    update(&app, cx, vec![say("a", &answer), Update::Finished(None)]);
    cx.simulate_input("One more change");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chat-media").is_none());
    click_answer_link(cx);
    let fit = cx.debug_bounds("chat-media-image").unwrap();
    assert!(cx.opened_url().is_none());
    click(cx, "chat-media-zoom");
    let zoom = cx.debug_bounds("chat-media-image").unwrap();
    assert!(zoom.size.width > fit.size.width);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chat-media").is_none());
    assert!(cx.debug_bounds("code-answer-0-0").is_some());
    app.update(cx, |app, cx| {
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "One more change"
        );
    });
    click_answer_link(cx);
    click(cx, "code-new");
    assert!(cx.debug_bounds("chat-media").is_none());
    session.shutdown();
}

#[gpui::test]
fn a_missing_video_shows_a_dismissible_error_in_chat(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(
        &app,
        cx,
        vec![
            say("a", "[Watch demo](demo%20clip.MP4)"),
            Update::Finished(None),
        ],
    );
    click_answer_link(cx);
    assert!(cx.debug_bounds("chat-media-error").is_some());
    click(cx, "chat-media-close");
    assert!(cx.debug_bounds("chat-media").is_none());
    session.shutdown();
}

#[gpui::test]
fn web_links_in_an_answer_open_in_the_browser(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    let answer = "[The Rust reference on tokens](https://doc.rust-lang.org/reference/tokens.html)";
    update(&app, cx, vec![say("a", answer), Update::Finished(None)]);
    click_answer_link(cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://doc.rust-lang.org/reference/tokens.html")
    );
    session.shutdown();
}
