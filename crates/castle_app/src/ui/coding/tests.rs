use super::*;
use crate::ui::{form_factor::FormFactor, import_test_project};
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{Modifiers, VisualTestContext, size};
use std::{fs, path::Path, time::Duration};

mod agents;
mod header;
mod projects;
mod relaunch;
mod review;
mod start;
mod suggestions;
#[cfg(all(unix, not(target_os = "ios")))]
mod terminal;
mod titles;
mod transcript;
mod worktrees;

pub(in crate::ui) fn project(
    root: &Path,
) -> (
    SessionLauncher,
    LibrarySession,
    RuntimeEvent,
    std::sync::mpsc::Receiver<RuntimeEvent>,
) {
    let source = root.join("Example");
    let cache = root.join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(source.join("notes")).unwrap();
    fs::write(
        source.join("notes/plan.md"),
        "# Plan\n\nCheck sidebar search with an empty query and with a pinned thread.\n",
    )
    .unwrap();
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
        import_test_project(&source),
        &repo,
        &cache,
    ));
    let ready = loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        if let RuntimeEvent::ServiceStatus { status, .. } = &event {
            assert_ne!(
                status.kind,
                castle_runtime::ServiceStatusKind::Unavailable,
                "{}",
                status.message
            );
        }
        if matches!(event, RuntimeEvent::LibraryReady { .. }) {
            break event;
        }
    };
    (SessionLauncher::new(repo, cache), session, ready, events)
}

pub(in crate::ui) fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_until_parked();
    let point = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(point, Modifiers::default());
    cx.run_until_parked();
}

fn code_window<'a>(
    cx: &'a mut gpui::TestAppContext,
    root: &Path,
) -> (Entity<CastleApp>, &'a mut VisualTestContext, LibrarySession) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let layout = FormFactor::Desktop;
    let (launcher, session, ready, events) = project(root);
    let mut handle = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            // Keep the receiver alive. Otherwise the worker stops as soon as
            // it acknowledges the first sidebar toggle or other setting.
            cx.on_release(move |_, _| drop(events)).detach();
            let mut app = CastleApp::with_layout(launcher, Ok(vec![]), Ok(None), layout, cx);
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app
        });
        handle = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = handle.unwrap();
    cx.simulate_resize(size(px(1150.), px(820.)));
    app.update(cx, |app, cx| app.navigate(Route::Code, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-page").is_some());
    (app, cx, session)
}

/// Real text shaping, so clicks land where they would in the app.
pub(in crate::ui) fn native_text(cx: &mut gpui::TestAppContext) -> gpui::TestAppContext {
    #[cfg(target_os = "macos")]
    return gpui::TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    #[cfg(not(target_os = "macos"))]
    cx.clone()
}

fn test_models() -> Event {
    Event::Models(vec![Model {
        id: "test".into(),
        is_default: true,
        ..Default::default()
    }])
}

/// Opens the picker for a single project. The first screen only offers the one
/// for the default folder.
fn pick_project(app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| app.update(cx, |app, cx| app.choose_code_folder(window, cx)));
}

/// Signs in and opens the example project after `prepare` has set it up.
pub(super) fn open_example<'a>(
    cx: &'a mut gpui::TestAppContext,
    root: &Path,
    prepare: impl FnOnce(&Path),
) -> (Entity<CastleApp>, &'a mut VisualTestContext, LibrarySession) {
    let (app, cx, session) = code_window(cx, root);
    prepare(&root.join("Example"));
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Ready {
                owner: "test".into(),
                plan: "plus".into(),
            },
            cx,
        );
        app.coding.event(test_models(), cx);
    });
    pick_project(&app, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![root.join("Example")]));
    cx.run_until_parked();
    app.update(cx, |app, _| app.coding.commands.clear());
    (app, cx, session)
}

#[gpui::test]
fn usage_stays_below_scrolling_threads_and_updates_while_hovered(cx: &mut gpui::TestAppContext) {
    use castle_runtime::coding::{ResetCredits, UsageLimit, UsageWindow};
    use gpui_kit::test::TestWindowExt;

    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let limits = |left, resets| {
        Event::Limits(AccountUsage {
            groups: vec![UsageLimit {
                name: "Codex".into(),
                primary: Some(UsageWindow {
                    label: "5h".into(),
                    remaining_percent: left,
                    resets_at: Some(1800000000),
                }),
                secondary: Some(UsageWindow {
                    label: "7d".into(),
                    remaining_percent: 36,
                    resets_at: None,
                }),
            }],
            resets,
        })
    };
    let scroll = app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        coding.event(Event::Models(vec![]), cx);
        assert_eq!(coding.usage_summary(), "Checking usage…");
        coding.event(Event::Limits(AccountUsage::default()), cx);
        assert_eq!(coding.usage_remaining(), "—");
        coding.event(limits(83, None), cx);
        assert_eq!(coding.usage_remaining(), "36%");
        assert_eq!(coding.usage_summary(), "5h · 83% left    7d · 36% left");
        let path = coding.current().folder.as_ref().unwrap().path().to_owned();
        let recent = (0..60)
            .map(|i| Recent {
                id: i.to_string(),
                title: format!("Thread {i}"),
            })
            .collect();
        coding.event(Event::Recent(path, recent), cx);
        app.focus_regions.sidebar_scroll.clone()
    });
    cx.run_until_parked();
    let sidebar = cx.debug_bounds("castle-sidebar").unwrap();
    let search = cx.debug_bounds("code-search").unwrap();
    let new = cx.debug_bounds("code-new").unwrap();
    assert!(search.left() >= sidebar.left() && new.right() <= sidebar.right());
    assert!(new.bottom() <= search.top() && new.left() == search.left());
    assert!(search.bottom() <= cx.debug_bounds("code-thread-0").unwrap().top());
    let usage = cx.debug_bounds("code-usage").unwrap();
    assert!(sidebar.bottom() - usage.bottom() < px(16.));
    assert!(scroll.max_offset().y > px(0.));
    scroll.scroll_to_bottom();
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(scroll.offset().y < px(0.));
    assert_eq!(cx.debug_bounds("code-search"), Some(search));
    assert_eq!(cx.debug_bounds("code-new"), Some(new));
    assert_eq!(cx.debug_bounds("code-usage"), Some(usage));
    assert!(cx.debug_bounds("code-usage-details").is_none());
    cx.simulate_mouse_move(usage.center(), None, Modifiers::default());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let details = cx.debug_bounds("code-usage-details").unwrap();
    assert!(details.top() >= px(0.) && details.bottom() < usage.center().y);
    cx.update(|window, _| {
        let primary = window.find(("code-usage-bar", 0_usize));
        assert_eq!(primary.label(), Some("Codex 5h remaining"));
        assert_eq!(primary.numeric_value(), Some(83.));
        assert_eq!(
            window.find(("code-usage-bar", 1_usize)).numeric_value(),
            Some(36.)
        );
    });
    assert!(cx.debug_bounds("code-usage-resets").is_none());
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Limits)));
        let resets = ResetCredits {
            available: 2,
            expirations: vec![Some(chrono::Local::now().timestamp() + 3600), None],
        };
        app.coding.event(limits(0, Some(resets)), cx);
        assert_eq!(app.coding.usage_remaining(), "0%");
        assert!(
            app.coding
                .usage_summary()
                .contains("2 resets available\n1 expires ")
        );
    });
    cx.run_until_parked();
    let resets = cx.debug_bounds("code-usage-resets").unwrap();
    assert!(resets.bottom() < usage.center().y);
    cx.update(|window, _| {
        assert!(window.find(("code-usage-bar", 1_usize)).bounds().bottom() < resets.top());
        assert_eq!(
            window.find(("code-usage-bar", 0_usize)).numeric_value(),
            Some(0.)
        );
    });
    app.update(cx, |app, cx| app.coding.event(Event::SignedOut(None), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-usage").is_none());
    assert!(cx.debug_bounds("code-usage-details").is_none());
    assert!(cx.debug_bounds("code-usage-resets").is_none());
    session.shutdown();
}

#[gpui::test]
fn sign_in_send_follow_up_and_approve_in_the_originating_thread(cx: &mut gpui::TestAppContext) {
    #[cfg(target_os = "macos")]
    let cx = &mut gpui::TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = code_window(cx, temp.path());
    app.update(cx, |app, cx| app.coding.event(Event::SignedOut(None), cx));
    click(cx, "code-sign-in");
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::SignIn)));
        app.coding.event(
            Event::Ready {
                plan: "plus".into(),
                owner: "test".into(),
            },
            cx,
        );
        app.coding.event(test_models(), cx);
    });
    pick_project(&app, cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![temp.path().join("Example")])
    });
    cx.run_until_parked();
    for width in [540., 1150.] {
        cx.simulate_resize(size(px(width), px(740.)));
        cx.run_until_parked();
        let page = cx.debug_bounds("code-page").unwrap();
        let composer = cx.debug_bounds("code-composer").unwrap();
        let send = cx.debug_bounds("code-send").unwrap();
        assert!(composer.left() >= page.left() && composer.right() <= page.right());
        assert!(send.left() >= composer.left() && send.right() <= composer.right());
        assert!(send.bottom() <= page.bottom());
    }
    cx.simulate_input("Review my code");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("Focus on tests");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let key = app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let key = coding.current().key();
        let Some(Action::Send {
            id, prompt, folder, ..
        }) = coding.commands.pop()
        else {
            panic!("Return should send directly");
        };
        assert_eq!(id, None);
        assert_eq!(prompt, "Review my code\nFocus on tests");
        assert_eq!(
            folder.path(),
            temp.path().join("Example").canonicalize().unwrap()
        );
        let opened = Update::Opened {
            id: "one".into(),
            model: "test".into(),
            history: None,
        };
        coding.event(Event::Thread(key, opened), cx);
        key
    });
    click(cx, "code-new");
    cx.simulate_input("Separate draft");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        coding.event(
            Event::Thread(
                key,
                Update::Text {
                    id: "a".into(),
                    delta: "Checking the tests.".into(),
                },
            ),
            cx,
        );
        coding.event(
            Event::Thread(
                key,
                Update::Approval(Approval {
                    request: 42,
                    title: "Allow this command?",
                    detail: "cargo xtask check".into(),
                    diff: false,
                }),
            ),
            cx,
        );
        assert!(coding.current().turns.is_empty());
        assert_eq!(coding.current().draft.read(cx).value(), "Separate draft");
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-allow").is_none());
    click(cx, "code-thread-0");
    let approve = cx.debug_bounds("code-allow").unwrap();
    let decline = cx.debug_bounds("code-decline").unwrap();
    assert!(approve.left() >= decline.right() && approve.bottom() <= px(740.));
    click(cx, "code-allow");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let Some(Action::Decide {
            key: target,
            request,
            allow,
        }) = coding.commands.pop()
        else {
            panic!("Missing approval reply");
        };
        assert_eq!((target, request, allow), (key, 42, true));
        coding.event(Event::Thread(key, Update::Resolved(42)), cx);
        let diff = Update::Diff("@@ -1 +1 @@\n- old\n+ new".into());
        coding.event(Event::Thread(key, diff), cx);
        coding.event(Event::Thread(key, Update::Finished(None)), cx);
        assert_eq!(app.coding.current().id.as_deref(), Some("one"));
    });
    click(cx, "code-thread-0");
    cx.simulate_input("Fix it");
    click(cx, "code-send");
    click(cx, "code-stop");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert!(matches!(coding.commands.pop(),Some(Action::Stop(k)) if k==key));
        assert!(
            matches!(coding.commands.pop(),Some(Action::Send {id:Some(id), prompt,..})
            if id=="one" && prompt=="Fix it")
        );
        coding.event(
            Event::Thread(key, Update::Finished(Some("Stopped".into()))),
            cx,
        );
        coding.event(
            Event::Recent(
                temp.path().join("Example").canonicalize().unwrap(),
                vec![Recent {
                    id: "previous".into(),
                    title: "An earlier change".into(),
                }],
            ),
            cx,
        );
    });
    click(cx, "code-recent");
    assert!(cx.debug_bounds("code-recent-0").is_none());
    click(cx, "code-recent");
    click(cx, "code-recent-0");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert!(matches!(coding.commands.pop(),Some(Action::Resume {id,..}) if id=="previous"));
        let key = coding.current().key();
        coding.event(
            Event::Thread(
                key,
                Update::Opened {
                    id: "previous".into(),
                    model: "test".into(),
                    history: Some(vec![Turn {
                        prompt: "An earlier change".into(),
                        ..Turn::default()
                    }]),
                },
            ),
            cx,
        );
        assert_eq!(coding.current().title(), "An earlier change");
    });
    session.shutdown();
}

#[gpui::test]
fn steers_queues_and_recovers_without_replaying_work(cx: &mut gpui::TestAppContext) {
    #[cfg(target_os = "macos")]
    let cx = &mut gpui::TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = code_window(cx, temp.path());
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Ready {
                owner: "owner".into(),
                plan: "plus".into(),
            },
            cx,
        );
        app.coding.event(test_models(), cx);
    });
    pick_project(&app, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![temp.path().join("Example")]));
    cx.run_until_parked();
    cx.simulate_input("Propose improvements");
    assert!(cx.debug_bounds("code-plan").is_none());
    assert!(cx.debug_bounds("code-review").is_none());
    click(cx, "code-send");
    let key = app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let Some(Action::Send { prompt, .. }) = app.coding.commands.pop() else {
            panic!()
        };
        assert_eq!(prompt, "Propose improvements");
        let opened = Update::Opened {
            id: "thread".into(),
            model: "chosen".into(),
            history: None,
        };
        app.coding.event(Event::Thread(key, opened), cx);
        let plan = Update::Plan(vec![("Check imports".into(), "inProgress".into())]);
        app.coding.event(Event::Thread(key, plan), cx);
        key
    });
    click(cx, "code-thread-0");
    cx.simulate_input("Only review the parser");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let Some(Action::Steer { key: k, prompt, .. }) = app.coding.commands.pop() else {
            panic!()
        };
        assert_eq!(k, key);
        assert_eq!(prompt, "Only review the parser");
        assert_eq!(app.coding.current().turns[0].plan[0].0, "Check imports");
        app.coding
            .event(Event::Thread(key, Update::Steered(prompt)), cx);
    });
    click(cx, "code-thread-0");
    cx.simulate_input("Describe missing tests");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().queue.len(), 1);
        app.coding.event(
            Event::Thread(
                key,
                Update::Question {
                    request: 55,
                    questions: vec![Question {
                        id: "db".into(),
                        text: "Which database?".into(),
                        options: vec![("SQLite".into(), "Local".into())],
                    }],
                },
            ),
            cx,
        );
    });
    click(cx, "code-skip");
    app.update(cx, |app, cx| {
        let Some(Action::Answer {
            request, answers, ..
        }) = app.coding.commands.pop()
        else {
            panic!()
        };
        assert_eq!(request, 55);
        assert!(answers.is_empty());
        app.coding
            .event(Event::Thread(key, Update::Resolved(55)), cx);
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let Some(Action::Send { prompt, id, .. }) = app.coding.commands.pop() else {
            panic!()
        };
        assert_eq!(prompt, "Describe missing tests");
        assert_eq!(id.as_deref(), Some("thread"));
        assert_eq!(app.coding.current().turns.len(), 2);
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    for width in [640., 1150.] {
        cx.simulate_resize(size(px(width), px(720.)));
        click(cx, "code-changes");
        assert!(cx.debug_bounds("code-panel-close").is_some());
        click(cx, "code-panel-close");
        if width == 640. {
            click(cx, "sidebar-toggle");
        }
        click(cx, "code-search");
        assert!(cx.debug_bounds("sidebar-backdrop").is_none());
        cx.simulate_input("Review");
        app.read_with(cx, |app, cx| {
            let thread = app.coding.current();
            assert!(thread.panel == Panel::Find);
            assert_eq!(thread.field.read(cx).value(), "Review");
        });
        click(cx, "code-panel-close");
        open_settings(cx);
        assert!(cx.debug_bounds("code-panel-close").is_some());
        click(cx, "code-panel-close");
    }
    click(cx, "code-thread-0");
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-panel-close").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-panel-close").is_none());
    click(cx, "code-thread-0");
    cx.simulate_input("Update the parser");
    click(cx, "code-send");
    cx.simulate_keystrokes("cmd-shift-n");
    cx.run_until_parked();
    app.update(cx, |app, _| assert_eq!(app.coding.threads.len(), 2));
    cx.simulate_input("A second change");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "A second change"
        );
        app.flush_code(cx);
        let path = app.coding.codex.cache.clone().unwrap();
        let data = fs::read_to_string(path).unwrap();
        assert!(data.contains("A second change"));
        assert!(!data.contains("Only review the parser"));
        app.coding.event(
            Event::Thread(key, Update::Finished(Some("Stopped".into()))),
            cx,
        );
        assert!(app.coding.threads[0].unread);
    });
    click(cx, "code-thread-0");
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "Update the parser"
        );
        assert!(!app.coding.current().unread);
    });
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(app.coding.current().draft.read(cx).value().is_empty());
        app.coding
            .current_mut()
            .turns
            .last_mut()
            .unwrap()
            .items
            .push(Item {
                id: "answer".into(),
                content: Content::Message(
                    "See [source](notes/plan.md:1)\n\n```rust\nlet n = 2;\n```".into(),
                ),
            });
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_input("/review inspect");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let Some(Action::Send { prompt, .. }) = app.coding.commands.pop() else {
            panic!()
        };
        assert_eq!(prompt, "/review inspect");
        let question = Question {
            id: "db".into(),
            text: "Which database?".into(),
            options: vec![("SQLite".into(), "Local".into())],
        };
        let request = Update::Question {
            request: 56,
            questions: vec![question],
        };
        app.coding.event(Event::Thread(key, request), cx);
    });
    click(cx, "code-question-option-0");
    app.update(cx, |app, cx| {
        let Some(Action::Answer {
            request, answers, ..
        }) = app.coding.commands.pop()
        else {
            panic!()
        };
        assert_eq!(request, 56);
        assert_eq!(answers[0].1, "SQLite");
        app.coding
            .event(Event::Thread(key, Update::Resolved(56)), cx);
    });
    click(cx, "code-thread-0");
    cx.simulate_input("Review again");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-.");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.coding.current().activity == Activity::Stopping)
    });
    app.update(cx, |app, cx| {
        // A natural completion can race an interrupt. Keep the queue paused.
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.coding.current().queue_paused);
        assert_eq!(app.coding.current().queue.len(), 1);
        assert!(!app.coding.current().busy());
    });
    click(cx, "code-clear-queued");
    choose_thread_action(cx, "Close thread");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.resume_thread(Agent::Codex, "thread", window, cx);
            assert!(matches!(
                app.coding.commands.pop(),
                Some(Action::Resume { id, .. }) if id == "thread"
            ));
            assert!(app.coding.current().activity == Activity::Resuming);
        });
    });
    session.shutdown();
}

fn choose_menu_item(cx: &mut VisualTestContext, button: &'static str, label: &str) {
    click(cx, button);
    choose_open_item(cx, label);
}

fn choose_thread_action(cx: &mut VisualTestContext, label: &str) {
    cx.run_until_parked();
    let point = cx.debug_bounds("code-header").unwrap().center();
    cx.simulate_mouse_down(point, gpui::MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(point, gpui::MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    choose_open_item(cx, label);
}

fn choose_open_item(cx: &mut VisualTestContext, label: &str) {
    use gpui_kit::test::TestWindowExt;
    let point = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .within("popup-menu")
            .find_by_label(label)
            .bounds()
            .center()
    });
    cx.simulate_click(point, Modifiers::default());
    cx.run_until_parked();
}

fn open_obsolete(cx: &mut VisualTestContext, button: &'static str, label: &str) {
    use gpui_kit::test::TestWindowExt;
    click(cx, button);
    let point = cx.update(|window, cx| {
        window.render_frame(cx);
        let menu = window.within("popup-menu");
        assert!(menu.try_find_by_label(label).is_none());
        menu.find_by_label("Obsolete").bounds().center()
    });
    cx.simulate_mouse_move(point, None, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn choose_obsolete(cx: &mut VisualTestContext, button: &'static str, label: &str) {
    use gpui_kit::test::TestQueryExt;
    open_obsolete(cx, button, label);
    let point = cx.update(|window, _| window.find_by_label(label).bounds().center());
    cx.simulate_click(point, Modifiers::default());
    cx.run_until_parked();
}

fn open_settings(cx: &mut VisualTestContext) {
    choose_thread_action(cx, "Agent settings…");
}

fn check_menu_selection(cx: &mut VisualTestContext, button: &'static str, label: &str) {
    use gpui_kit::test::TestWindowExt;
    click(cx, button);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.within("popup-menu").find_by_label(label).checked(),
            Some(true)
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
    });
}

fn menu_lists(cx: &mut VisualTestContext, button: &'static str, label: &str) -> bool {
    use gpui_kit::test::TestWindowExt;
    click(cx, button);
    let listed = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .within("popup-menu")
            .try_find_by_label(label)
            .is_some()
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    listed
}

#[gpui::test]
fn separates_thread_options_from_defaults_and_keeps_drafts_when_switching(
    cx: &mut gpui::TestAppContext,
) {
    #[cfg(target_os = "macos")]
    let cx = &mut gpui::TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = code_window(cx, temp.path());
    cx.simulate_resize(size(px(540.), px(740.)));
    let ready = |owner: &str| Event::Ready {
        owner: owner.to_string(),
        plan: "plus".into(),
    };
    app.update(cx, |app, cx| {
        app.coding.event(ready("one"), cx);
        assert!(matches!(app.coding.commands.pop(), Some(Action::Models)));
        app.coding
            .event(Event::ModelsFailed("Try again".into()), cx);
    });
    open_settings(cx);
    click(cx, "code-refresh-models");
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Models)));
        app.coding.event(
            Event::Models(vec![
                Model {
                    id: "model-a".into(),
                    efforts: vec!["medium".into(), "xhigh".into()],
                    default_effort: "medium".into(),
                    is_default: true,
                    is_obsolete: false,
                },
                Model {
                    id: "model-b".into(),
                    efforts: vec![],
                    default_effort: String::new(),
                    is_default: false,
                    is_obsolete: true,
                },
            ]),
            cx,
        );
        assert!(app.coding.codex.model_error.is_none());
    });
    choose_menu_item(cx, "code-default-model", "model-a");
    choose_menu_item(cx, "code-default-effort", "Extra high");
    check_menu_selection(cx, "code-default-effort", "Extra high");
    assert!(cx.debug_bounds("code-panel-close").is_some());
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.click("code-send-on-enter", cx);
    });
    click(cx, "code-panel-close");
    // New defaults leave the open thread alone and apply to the next one.
    app.update(cx, |app, _| {
        let options = &app.coding.current().options;
        assert_eq!(options.model.as_deref(), Some("model-a"));
        assert_eq!(options.effort.as_deref(), Some("medium"));
    });
    click(cx, "sidebar-toggle");
    click(cx, "code-new");
    app.update(cx, |app, cx| {
        app.coding.threads.remove(0);
        app.coding.selected = 0;
        cx.notify();
    });
    pick_project(&app, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![temp.path().join("Example")]));
    cx.run_until_parked();
    cx.simulate_input("Original draft");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let t = app.coding.current();
        assert_eq!(t.options.model.as_deref(), Some("model-a"));
        assert_eq!(t.options.effort.as_deref(), Some("xhigh"));
        assert_eq!(t.draft.read(cx).value(), "Original draft\n");
    });
    choose_obsolete(cx, "code-model", "model-b");
    assert!(cx.debug_bounds("code-effort").is_none());
    cx.update(|window, cx| {
        assert!(
            app.read(cx)
                .coding
                .current()
                .draft
                .focus_handle(cx)
                .is_focused(window)
        );
    });
    choose_menu_item(cx, "code-project-menu", "Other folder…");
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.threads.len(), 1);
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "Original draft\n"
        );
    });
    click(cx, "sidebar-toggle");
    click(cx, "code-new");
    choose_menu_item(cx, "code-project-menu", "Other folder…");
    let other = temp.path().join("Other");
    fs::create_dir(&other).unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![other]));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.threads.len(), 2);
        let t = app.coding.current();
        assert!(t.draft.read(cx).value().is_empty());
        assert_eq!(t.options.model.as_deref(), Some("model-a"));
        assert_eq!(t.options.effort.as_deref(), Some("xhigh"));
    });
    cx.simulate_input("Second draft");
    // A narrow window hides the sidebar but still has a way back to a draft.
    choose_thread_action(cx, "Projects…");
    click(cx, "code-active-0");
    cx.simulate_keystrokes("cmd-shift-]");
    cx.run_until_parked();
    app.update(cx, |app, _| assert_eq!(app.coding.selected, 1));
    cx.simulate_keystrokes("cmd-shift-[");
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let Some(Action::Send {
            key,
            prompt,
            options,
            ..
        }) = coding.commands.pop()
        else {
            panic!("⌘Return should send the original draft")
        };
        assert_eq!(prompt, "Original draft");
        assert_eq!(options.model.as_deref(), Some("model-b"));
        assert!(options.effort.is_none());
        coding.event(
            Event::Thread(
                key,
                Update::Opened {
                    id: "saved".into(),
                    model: "model-b".into(),
                    history: None,
                },
            ),
            cx,
        );
        coding.event(Event::Thread(key, Update::Finished(None)), cx);
    });
    app.update(cx, |app, cx| {
        app.coding.current_mut().repo.status = Some(castle_runtime::coding::git::Status {
            head: "abc".into(),
            branch: "feature".into(),
            branches: vec!["main".into(), "feature".into()],
            ..Default::default()
        });
        cx.notify();
    });
    click(cx, "sidebar-toggle");
    assert!(menu_lists(cx, "code-thread-menu-0", "New worktree from"));
    click(cx, "sidebar-toggle");
    click(cx, "code-title");
    cx.simulate_input("Renamed");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(
            matches!(app.coding.commands.pop(), Some(Action::Rename {name,..}) if name == "Renamed")
        );
        app.coding.event(ready("two"), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(app.coding.codex.preferences.selections.is_empty());
        assert!(
            app.coding
                .codex
                .preferences
                .defaults
                .options()
                .model
                .is_none()
        );
        assert!(!app.coding.codex.preferences.newline_on_enter);
        assert!(app.coding.codex.models.is_empty());
        assert!(matches!(app.coding.commands.pop(), Some(Action::Models)));
        app.coding.event(ready("one"), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.coding.codex.preferences.newline_on_enter);
            app.open_code_project(temp.path().join("Example"), None, window, cx);
            assert_eq!(
                app.coding.current().options.effort.as_deref(),
                Some("xhigh")
            );
            app.resume_thread(Agent::Codex, "saved", window, cx);
            assert_eq!(
                app.coding.current().options.model.as_deref(),
                Some("model-b")
            );
            assert!(app.coding.current().options.effort.is_none());
        });
    });
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        app.coding.event(
            Event::Thread(
                key,
                Update::Opened {
                    id: "saved".into(),
                    model: "model-b".into(),
                    history: Some(vec![]),
                },
            ),
            cx,
        );
    });
    // A refresh may remove the previously chosen effort. Selecting the
    // same model should repair the default without changing this thread.
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Models(vec![Model {
                id: "model-a".into(),
                efforts: vec!["low".into()],
                default_effort: "low".into(),
                is_default: true,
                is_obsolete: false,
            }]),
            cx,
        );
    });
    open_settings(cx);
    choose_menu_item(cx, "code-default-model", "model-a");
    check_menu_selection(cx, "code-default-effort", "Low");
    app.update(cx, |app, _| {
        assert_eq!(
            app.coding.current().options.model.as_deref(),
            Some("model-b")
        );
        assert_eq!(
            app.coding
                .codex
                .preferences
                .defaults
                .options()
                .effort
                .as_deref(),
            Some("low")
        );
    });
    session.shutdown();
}

#[gpui::test]
fn attachments_and_saved_context_stay_with_the_project(cx: &mut gpui::TestAppContext) {
    #[cfg(target_os = "macos")]
    let cx = &mut gpui::TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = code_window(cx, temp.path());
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Ready {
                owner: "test".into(),
                plan: "plus".into(),
            },
            cx,
        );
    });
    pick_project(&app, cx);
    let folder = temp.path().join("Example").canonicalize().unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    cx.simulate_input("Run the formatter first.");
    choose_menu_item(cx, "code-attach", "Project folder…");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![folder.join("notes")])
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-remove-attachment-0").is_some());
    open_settings(cx);
    click(cx, "code-memorize");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-panel-close").is_none());
    assert!(cx.debug_bounds("code-remove-attachment-0").is_some());
    click(cx, "code-new");
    assert!(cx.debug_bounds("code-remove-attachment-0").is_none());
    choose_menu_item(cx, "code-attach", "Insert project context");
    app.update(cx, |app, cx| {
        let t = app.coding.current();
        assert_eq!(t.draft.read(cx).value(), "Run the formatter first.");
        assert!(t.options.attachments.is_empty());
    });
    click(cx, "code-thread-0");
    click(cx, "code-remove-attachment-0");
    app.update(cx, |app, _| {
        assert!(app.coding.current().options.attachments.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn resumes_only_the_interrupted_chat_after_all_exhausted_windows_reset(
    cx: &mut gpui::TestAppContext,
) {
    use castle_runtime::coding::{UsageLimit, UsageWindow};
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let reset = chrono::Local::now().timestamp() + 3600;
    let exhausted = |at| {
        Some(UsageWindow {
            label: "window".into(),
            remaining_percent: 0,
            resets_at: Some(at),
        })
    };
    cx.update(|window, cx| app.update(cx, |app, cx| {
        let t = app.coding.current_mut();
        let key = t.key();
        t.id = Some("original".into());
        t.set_draft("Do the work".into(), window, cx);
        app.send_code(window, cx);
        assert!(matches!(app.coding.commands.pop(), Some(Action::Send { .. })));
        app.coding.current_mut().set_draft("private draft".into(), window, cx);
        app.coding.event(Event::Thread(key, Update::Finished(Some("You've hit your usage limit".into()))), cx);
        assert!(matches!(app.coding.commands.pop(), Some(Action::Limits)));
        app.coding.event(Event::Limits(AccountUsage {
            groups: vec![UsageLimit {
                name: "Codex".into(), primary: exhausted(reset - 600), secondary: exhausted(reset),
            }], resets: None,
        }), cx);
        app.new_thread_here(window, cx);
        let selected = app.coding.current().key();
        assert_ne!(key, selected);
        app.coding.commands.clear();
        app.resume_limited_chats(reset - 1, window, cx);
        assert!(app.coding.commands.is_empty());
        app.resume_limited_chats(reset, window, cx);
        app.resume_limited_chats(reset + 1, window, cx);
        assert_eq!(app.coding.current().key(), selected);
        assert!(matches!(app.coding.commands.as_slice(), [Action::Send {key: k, id: Some(id), prompt, options, ..}]
            if *k == key && id == "original" && prompt.starts_with("Continue") && options.attachments.is_empty()));
        let t = &app.coding.threads[app.coding.chat_index(key).unwrap()];
        assert_eq!(t.draft.read(cx).value(), "private draft");
    }));
    session.shutdown();
}

#[gpui::test]
fn canceling_auto_resume_keeps_the_chat_idle(cx: &mut gpui::TestAppContext) {
    use castle_runtime::coding::{UsageLimit, UsageWindow};
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let reset = chrono::Local::now().timestamp() + 3600;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.coding.event(
                Event::Limits(AccountUsage {
                    groups: vec![UsageLimit {
                        name: "Codex".into(),
                        primary: Some(UsageWindow {
                            label: "5h".into(),
                            remaining_percent: 0,
                            resets_at: Some(reset),
                        }),
                        secondary: None,
                    }],
                    resets: None,
                }),
                cx,
            );
            for error in [
                "Connection lost",
                "You've hit your 5-hour limit · resets 5am (Europe/Warsaw)",
            ] {
                let t = app.coding.current_mut();
                let key = t.key();
                t.id = Some("original".into());
                t.set_draft("Do the work".into(), window, cx);
                app.send_code(window, cx);
                app.coding
                    .event(Event::Thread(key, Update::Finished(Some(error.into()))), cx);
                assert_eq!(
                    app.coding.current().resume.is_some(),
                    error.contains("limit")
                );
            }
            app.coding.commands.clear();
        })
    });
    cx.run_until_parked();
    click(cx, "code-cancel-resume");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.resume_limited_chats(reset, window, cx);
            assert!(app.coding.current().resume.is_none());
            assert!(
                !app.coding
                    .commands
                    .iter()
                    .any(|a| matches!(a, Action::Send { .. }))
            );
        })
    });
    session.shutdown();
}

fn drag_copy(
    cx: &mut VisualTestContext,
    start: gpui::Point<gpui::Pixels>,
    end: gpui::Point<gpui::Pixels>,
) -> String {
    use gpui::MouseButton::Left;
    cx.simulate_mouse_move(start, None, Modifiers::default());
    cx.simulate_mouse_down(start, Left, Modifiers::default());
    cx.simulate_mouse_move(end, Left, Modifiers::default());
    cx.simulate_mouse_up(end, Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-c");
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}
