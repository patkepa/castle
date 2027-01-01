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
    use gpui_kit::test::TestWindowExt;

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
            step("c", StepKind::Command, "Failed · 1.0s · cargo test"),
            say("d", "All good."),
            Update::Finished(None),
        ],
    );
    assert!(cx.debug_bounds("code-working").is_none());
    assert!(cx.debug_bounds("code-step-0-1").is_none());
    cx.update(|window, _| {
        let summary = window.find("code-work-0-0");
        assert!(!summary.label().unwrap().contains("failed"));
    });
    click(cx, "code-work-0-0");
    assert!(cx.debug_bounds("code-step-0-1").is_some());
    cx.update(|window, _| {
        assert_eq!(window.find("code-step-0-2").label(), Some("Ran cargo test"));
    });
    click(cx, "code-message-0-0-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("I'll look first.".into())
    );
    click(cx, "code-step-0-2");

    // Earlier turns arrive above, and what was open stays open.
    let earlier = Turn {
        prompt: "Before".into(),
        ..Turn::default()
    };
    update(&app, cx, vec![Update::Earlier(vec![earlier])]);
    assert!(cx.debug_bounds("code-step-1-2").is_some());
    app.update(cx, |app, _| {
        let folds = &app.coding.current().transcript.folds;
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
            remote: None,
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
    click(cx, "code-pending-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("And then?".into())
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
fn prompts_and_answers_highlight_and_copy_independently(cx: &mut gpui::TestAppContext) {
    use crate::ui::brick::POINTED;

    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(&app, cx, vec![say("a", "First."), Update::Finished(None)]);
    cx.simulate_input("More");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    update(&app, cx, vec![say("b", "Second."), Update::Finished(None)]);
    let prompt = cx.debug_bounds("code-prompt-0").unwrap();
    let answer = cx.debug_bounds("code-message-0-0").unwrap();
    assert_eq!(prompt.size, answer.size);
    assert_eq!(prompt.size.height, px(50.));
    assert_eq!(answer.top() - prompt.bottom(), px(15.));
    let gap = gpui::point(prompt.center().x, (prompt.bottom() + answer.top()) / 2.);
    for (position, hovered) in [
        (prompt.center(), Some(prompt)),
        (gap, None),
        (answer.center(), Some(answer)),
    ] {
        cx.simulate_mouse_move(position, None, Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, _| {
            let quads = window.painted_quads();
            for bounds in [prompt, answer] {
                let area = bounds.scale(window.scale_factor());
                let pointed = quads
                    .iter()
                    .any(|q| q.bounds == area && q.background == gpui::rgba(POINTED).into());
                assert_eq!(pointed, hovered == Some(bounds));
            }
        });
        assert_eq!(cx.debug_bounds("code-prompt-0"), Some(prompt));
        assert_eq!(cx.debug_bounds("code-message-0-0"), Some(answer));
    }
    for (bounds, copy, text) in [
        (prompt, "code-prompt-0-copy", "Go"),
        (answer, "code-message-0-0-copy", "First."),
    ] {
        let button = cx.debug_bounds(copy).unwrap();
        assert!(bounds.contains(&button.center()));
        assert_eq!(button.center().y, bounds.center().y);
        click(cx, copy);
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some(text)
        );
    }
    click(cx, "code-message-1-0-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("Second.".into())
    );
    session.shutdown();
}

#[gpui::test]
fn copy_is_named_and_reachable_from_the_keyboard(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    cx.simulate_accessibility_activation();
    update(
        &app,
        cx,
        vec![say("answer", "Ready."), Update::Finished(None)],
    );
    cx.update(|window, _| {
        let tree = window.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Copy your message"));
        assert!(tree.contains("Copy message from Codex"));
    });
    let focused = (0..20).any(|_| {
        cx.simulate_keystrokes("shift-tab");
        cx.update(|window, _| {
            window.find_all("copy-message").iter().any(|button| {
                button.label() == Some("Copy message from Codex") && button.focused() == Some(true)
            })
        })
    });
    assert!(focused, "Copy was unreachable from the composer");
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("Ready.".into())
    );
    session.shutdown();
}

#[gpui::test]
fn copy_uses_the_current_message_including_edits_and_markdown(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    let correction = "Use the café example.\n\nKeep the indentation.";
    update(
        &app,
        cx,
        vec![
            Update::Item(Item {
                id: "p".into(),
                content: Content::Progress("Checking…".into()),
            }),
            Update::Steered(correction.into()),
            say("a", "Here is **one**"),
        ],
    );
    for (copy, text) in [
        ("code-message-0-0-copy", "Checking…"),
        ("code-message-0-1-copy", correction),
        ("code-message-0-2-copy", "Here is **one**"),
    ] {
        click(cx, copy);
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some(text)
        );
    }
    update(
        &app,
        cx,
        vec![
            Update::Text {
                id: "a".into(),
                delta: " `example`.".into(),
            },
            say("b", "Another reply."),
            Update::Finished(None),
        ],
    );
    click(cx, "code-message-0-2-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("Here is **one** `example`.".into())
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
fn a_paused_queue_can_be_edited_and_resumed_in_order(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    let attachment = Attachment::Path(temp.path().join("Example/notes/plan.md"));
    for text in ["First", "Remove me", "Edit me", "Second", "Last"] {
        if text == "Edit me" {
            app.update(cx, |app, _| {
                app.coding
                    .current_mut()
                    .options
                    .attachments
                    .push(attachment.clone());
            });
        }
        cx.simulate_input(text);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("code-clear-queued-1").is_none());
    cx.simulate_resize(size(px(640.), px(480.)));
    cx.run_until_parked();
    let model = cx.debug_bounds("code-model").unwrap();
    let queue = cx.debug_bounds("code-queue").unwrap();
    assert!(model.top() <= queue.center().y && queue.center().y <= model.bottom());
    click(cx, "code-stop");
    update(&app, cx, vec![Update::Finished(Some("Stopped".into()))]);
    let list = cx.debug_bounds("code-queued").unwrap();
    assert!(list.size.height <= px(56.));
    assert!(list.contains(&cx.debug_bounds("code-restore-queued-1").unwrap().center()));
    click(cx, "code-clear-queued-1");
    click(cx, "code-restore-queued-1");
    assert_eq!(draft(&app, cx), "Edit me");
    click(cx, "code-restore-queued");
    assert_eq!(draft(&app, cx), "Edit me");
    app.update(cx, |app, _| {
        let t = app.coding.current();
        assert!(t.queue_paused);
        assert_eq!(t.options.attachments, [attachment]);
        assert_eq!(t.queue.len(), 3);
        assert_eq!(t.queue[0].prompt, "First");
        assert_eq!(t.queue[1].prompt, "Second");
        assert_eq!(t.queue[2].prompt, "Last");
        app.coding.commands.clear();
    });
    click(cx, "code-restart-queue");
    for prompt in ["First", "Second", "Last"] {
        app.update(cx, |app, _| {
            assert!(matches!(app.coding.commands.pop(), Some(Action::Send { prompt: sent, .. }) if sent == prompt));
        });
        update(&app, cx, vec![Update::Finished(None)]);
    }
    assert_eq!(draft(&app, cx), "Edit me");
    assert!(cx.debug_bounds("code-restart-queue").is_none());
    session.shutdown();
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
fn return_in_an_interrupted_draft_waits_for_an_explicit_choice(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    cx.simulate_input("Wait for me");
    update(&app, cx, vec![request(42)]);
    assert!(cx.debug_bounds("code-approval-draft").is_some());
    app.update(cx, |app, _| app.coding.commands.clear());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    assert_eq!(draft(&app, cx), "Wait for me");

    let focused = (0..30).any(|_| {
        cx.simulate_keystrokes("tab");
        cx.update(|window, _| window.find("code-decline").focused() == Some(true))
    });
    assert!(focused, "Decline was unreachable from the keyboard");
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands[..],
            [Action::Decide {
                request: 42,
                allow: false,
                ..
            }]
        ));
    });
    cx.simulate_input(" to finish");
    assert_eq!(draft(&app, cx), "Wait for me to finish");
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
    assert!(cx.debug_bounds("code-message-99-0-copy").is_some());
    assert!(cx.debug_bounds("code-message-0-0-copy").is_none());
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("#40.");
    click(cx, "code-hit-40");
    let scroll = app.update(cx, |app, _| app.coding.current().transcript.list.clone());
    let anchor = scroll.logical_scroll_top();
    assert_eq!(anchor.item_ix, 41);
    assert!(cx.debug_bounds("code-message-40-0-copy").is_some());
    assert!(cx.debug_bounds("code-message-99-0-copy").is_none());
    update(
        &app,
        cx,
        vec![say("answer", &"Long answer.\n\n".repeat(60))],
    );
    assert_eq!(scroll.logical_scroll_top(), anchor);
    click(cx, "code-latest");
    assert!(cx.debug_bounds("code-message-99-0-copy").is_some());
    assert!(cx.debug_bounds("code-latest").is_none());
    update(
        &app,
        cx,
        vec![Update::Text {
            id: "answer".into(),
            delta: "More.\n\n".repeat(12),
        }],
    );
    let copy = cx.debug_bounds("code-message-99-0-copy").unwrap();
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
    assert!(last.bottom() < cx.debug_bounds("code-note-0").unwrap().top());
    session.shutdown();
}

fn click_answer_link(cx: &mut VisualTestContext) {
    let answer = cx.debug_bounds("code-answer-0-0").unwrap();
    let line = gpui::point(answer.left() + px(30.), answer.center().y);
    cx.simulate_click(line, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn an_image_opens_beside_the_chat_and_keeps_the_draft(cx: &mut gpui::TestAppContext) {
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
    for width in [1150., 1600.] {
        cx.simulate_resize(size(px(width), px(740.)));
        cx.run_until_parked();
        let panel = cx.debug_bounds("chat-media").unwrap();
        assert!(cx.debug_bounds("code-transcript").unwrap().right() <= panel.left());
        assert!(cx.debug_bounds("code-composer").unwrap().right() <= panel.left());
        assert!(panel.right() <= cx.debug_bounds("code-page").unwrap().right());
        assert!(panel.contains(&cx.debug_bounds("chat-media-close").unwrap().center()));
    }
    cx.simulate_input(" please");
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
            "One more change please"
        );
    });
    click_answer_link(cx);
    click(cx, "code-new");
    assert!(cx.debug_bounds("chat-media").is_none());
    session.shutdown();
}

#[gpui::test]
fn a_local_html_link_shares_the_file_inspector_with_changes(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        fs::write(
            root.join("Build results.HTML"),
            "<h1 id='summary'>Passed</h1>",
        )
        .unwrap();
    });
    begin(&app, cx);
    let url = url::Url::from_file_path(temp.path().join("Example/Build results.HTML")).unwrap();
    let answer = format!("[Build results]({url}?v=2#summary)");
    update(&app, cx, vec![say("a", &answer), Update::Finished(None)]);
    click(cx, "code-changes");
    click_answer_link(cx);
    assert!(cx.opened_url().is_none());
    assert!(cx.debug_bounds("code-panel").is_none());
    let right = cx.debug_bounds("chat-media").unwrap();
    assert!(right.left() >= cx.debug_bounds("code-transcript").unwrap().right());
    // Test windows have no native web view. The toolbar remains usable even
    // when the platform cannot present the HTML.
    click(cx, "chat-html-reload");
    click(cx, "chat-html-source");
    assert!(cx.debug_bounds("chat-media").is_none());
    assert!(cx.debug_bounds("code-source").is_some());
    app.read_with(cx, |app, cx| {
        let source = app.coding.current().repo.source.as_ref().unwrap();
        assert_eq!(
            source.editor.read(cx).value(),
            "<h1 id='summary'>Passed</h1>"
        );
    });
    click_answer_link(cx);
    click(cx, "code-changes");
    assert!(cx.debug_bounds("chat-media").is_none());
    assert!(cx.debug_bounds("code-panel").is_some());
    session.shutdown();
}

#[gpui::test]
fn a_bare_file_url_opens_a_preview_and_copy_keeps_the_original(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        fs::write(root.join("report.htm"), "<h1>Review</h1>").unwrap();
    });
    begin(&app, cx);
    let answer = url::Url::from_file_path(temp.path().join("Example/report.htm"))
        .unwrap()
        .to_string();
    update(&app, cx, vec![say("a", &answer), Update::Finished(None)]);
    click_answer_link(cx);
    assert!(cx.debug_bounds("chat-html-reload").is_some());
    click(cx, "code-message-0-0-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(answer)
    );
    session.shutdown();
}

#[gpui::test]
fn a_preview_replaces_only_the_transcript_in_a_narrow_window(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(
        &app,
        cx,
        vec![say("a", "[Listen](take.wav)"), Update::Finished(None)],
    );
    cx.simulate_resize(size(px(540.), px(650.)));
    click_answer_link(cx);
    assert!(cx.debug_bounds("code-transcript").is_none());
    let preview = cx.debug_bounds("chat-media").unwrap();
    assert!(preview.bottom() <= cx.debug_bounds("code-composer").unwrap().top());
    assert!(preview.contains(&cx.debug_bounds("chat-media-close").unwrap().center()));
    assert!(cx.debug_bounds("chat-media-error").is_some());
    click(cx, "chat-media-close");
    assert!(cx.debug_bounds("code-transcript").is_some());
    session.shutdown();
}

#[gpui::test]
fn attached_images_open_in_the_inspector_without_changing_the_message(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    let image = temp.path().join("attached.png");
    image::RgbaImage::new(32, 32).save(&image).unwrap();
    app.update(cx, |app, cx| {
        app.attach_code_paths(app.coding.current().key(), vec![image.clone()], cx);
    });
    click(cx, "code-preview-attachment-0");
    assert!(cx.debug_bounds("chat-media-image").is_some());
    assert!(cx.debug_bounds("code-attachment-preview").is_none());
    click(cx, "code-preview-attachment-0");
    assert!(cx.debug_bounds("chat-media").is_none());
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.coding.current().options.attachments,
            [Attachment::Image(image)]
        );
    });
    click(cx, "code-preview-attachment-0");
    click(cx, "code-remove-attachment-0");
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

#[gpui::test]
fn markdown_links_offer_a_selectable_preview_and_exact_source(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let raw = "# Plan\n\nOne **small** step.\n\n\tlet café = 1;\n";
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        fs::write(root.join("notes/Next.MARKDOWN"), raw).unwrap();
    });
    begin(&app, cx);
    update(
        &app,
        cx,
        vec![
            say("answer", "[Read the plan](notes/Next.MARKDOWN)"),
            Update::Finished(None),
        ],
    );
    cx.simulate_input("Keep this");
    click_answer_link(cx);
    assert!(cx.debug_bounds("code-markdown").is_some());
    click(cx, "code-show-source");
    assert!(cx.debug_bounds("code-markdown").is_none());
    cx.simulate_keystrokes("cmd-a cmd-c");
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), raw);
    cx.simulate_resize(size(px(640.), px(720.)));
    click(cx, "code-show-preview");
    assert!(cx.debug_bounds("code-transcript").is_none());
    cx.simulate_keystrokes("cmd-a cmd-c");
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert!(copied.contains("One small step."), "{copied:?}");
    assert!(!copied.contains("# Plan"));
    assert_eq!(draft(&app, cx), "Keep this");
    click(cx, "code-back-files");
    assert!(cx.debug_bounds("code-show-preview").is_none());
    session.shutdown();
}

#[gpui::test]
fn attached_markdown_toggles_and_links_to_its_neighbors(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        fs::write(root.join("notes/index.md"), "[Read the plan](plan.md#L2)").unwrap();
    });
    let path = temp
        .path()
        .join("Example/notes/index.md")
        .canonicalize()
        .unwrap();
    app.update(cx, |app, cx| {
        app.attach_code_paths(app.coding.current().key(), vec![path], cx);
    });
    click(cx, "code-preview-attachment-0");
    assert!(cx.debug_bounds("code-markdown").is_some());
    click(cx, "code-preview-attachment-0");
    assert!(cx.debug_bounds("code-panel").is_none());
    click(cx, "code-preview-attachment-0");
    let panel = cx.debug_bounds("code-markdown").unwrap();
    cx.simulate_click(
        panel.origin + gpui::point(px(44.), px(22.)),
        Modifiers::default(),
    );
    cx.run_until_parked();
    app.read_with(cx, |app, cx| {
        let source = app.coding.current().repo.source.as_ref().unwrap();
        assert!(source.path.ends_with("notes/plan.md"), "{}", source.path);
        assert_eq!(source.editor.read(cx).selected_range(), 7..7);
    });
    click(cx, "code-preview-attachment-0");
    click(cx, "code-remove-attachment-0");
    assert!(cx.debug_bounds("code-panel").is_none());
    session.shutdown();
}

#[gpui::test]
fn a_markdown_line_link_starts_in_source(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(
        &app,
        cx,
        vec![
            say("answer", "[Second line](notes/plan.md#L2)"),
            Update::Finished(None),
        ],
    );
    click_answer_link(cx);
    assert!(cx.debug_bounds("code-source").is_some());
    assert!(cx.debug_bounds("code-markdown").is_none());
    app.read_with(cx, |app, cx| {
        let source = app.coding.current().repo.source.as_ref().unwrap();
        assert_eq!(source.editor.read(cx).selected_range(), 7..7);
    });
    click(cx, "code-show-preview");
    assert!(cx.debug_bounds("code-markdown").is_some());
    session.shutdown();
}

#[gpui::test]
fn inline_patch_text_can_be_selected_across_lines(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    update(
        &app,
        cx,
        vec![
            say("answer", "Done."),
            Update::Diff("add main.rs\nfirst value\nsecond value\n".into()),
            Update::Finished(None),
        ],
    );
    click(cx, "code-diff-0");
    let first = cx.debug_bounds("code-patch-line-0").unwrap();
    let second = cx.debug_bounds("code-patch-line-1").unwrap();
    let copied = drag_copy(
        cx,
        gpui::point(first.left() + px(44.), first.center().y),
        gpui::point(second.right() - px(5.), second.center().y),
    );
    assert_eq!(copied, "first value\nsecond value");
    session.shutdown();
}

#[gpui::test]
fn numbered_questions_keep_typed_answers_and_send_the_complete_set(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    begin(&app, cx);
    let questions = ["storage", "port"].map(|id| Question {
        id: id.into(),
        text: id.into(),
        options: vec![
            ("First".into(), String::new()),
            ("Second".into(), String::new()),
        ],
    });
    update(
        &app,
        cx,
        vec![Update::Question {
            request: 17,
            questions: questions.into(),
        }],
    );
    app.update(cx, |app, _| app.coding.commands.clear());
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    assert!(app.read_with(cx, |app, _| app.coding.commands.is_empty()));
    cx.simulate_keystrokes("0");
    cx.simulate_input("1234");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        let [
            Action::Answer {
                request: 17,
                answers,
                ..
            },
        ] = app.coding.commands.as_slice()
        else {
            panic!("expected one reply")
        };
        assert_eq!(
            answers,
            &[
                ("storage".into(), "Second".into()),
                ("port".into(), "1234".into())
            ]
        );
    });
    session.shutdown();
}
