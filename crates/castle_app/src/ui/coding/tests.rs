use super::*;
use crate::ui::{form_factor::FormFactor, import_test_project};
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{Modifiers, VisualTestContext, size};
use std::{fs, path::Path, time::Duration};

fn project(root: &Path) -> (SessionLauncher, LibrarySession, RuntimeEvent) {
    let source = root.join("Example");
    let cache = root.join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(source.join("notes")).unwrap();
    fs::write(source.join("notes/plan.md"), "# Plan\n").unwrap();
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
    (SessionLauncher::new(repo, cache), session, ready)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_until_parked();
    let point = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(point, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn sign_in_send_follow_up_and_approve_in_the_originating_thread(cx: &mut gpui::TestAppContext) {
    #[cfg(target_os = "macos")]
    let cx = &mut gpui::TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let layout = FormFactor::Desktop;
    let temp = tempfile::tempdir().unwrap();
    let (launcher, session, ready) = project(temp.path());
    let mut handle = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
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
    app.update(cx, |app, cx| app.coding.event(Event::SignedOut(None), cx));
    click(cx, "code-sign-in");
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::SignIn)));
        assert!(!app.chat_visible());
        app.coding.event(
            Event::Ready {
                plan: "plus".into(),
                owner: "test".into(),
            },
            cx,
        );
    });
    click(cx, "code-folder");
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
        app.ai_chat.reset(cx);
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
