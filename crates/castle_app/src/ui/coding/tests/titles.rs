use super::super::review::{Comment, Target};
use super::*;
use castle_runtime::ai::Provider;

fn models(provider: Provider) -> Event {
    let fast = provider.defaults().fast;
    Event::Models(vec![
        Model {
            id: "main".into(),
            is_default: true,
            ..Default::default()
        },
        Model {
            id: fast.id.into(),
            efforts: vec![fast.effort.into()],
            ..Default::default()
        },
    ])
}

fn start(app: &Entity<CastleApp>, cx: &mut VisualTestContext, id: &str) -> Key {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let thread = app.coding.current_mut();
            thread.set_draft("Can you fix this?".into(), window, cx);
            thread.review.comments.push(Comment {
                target: Target {
                    path: "src/example.rs".into(),
                    lines: None,
                },
                text: "Private review note".into(),
            });
            thread
                .options
                .attachments
                .push(Attachment::Path("private.md".into()));
            cx.notify();
        });
    });
    click(cx, "code-send");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let key = coding.current().key();
        assert!(
            coding.current().turns[0]
                .prompt
                .contains("Private review note")
        );
        let opened = Update::Opened {
            id: id.into(),
            model: "main".into(),
            history: None,
        };
        coding.receive(coding.agent(), Event::Thread(key, opened), cx);
        assert!(coding.title_requests.is_empty());
        key
    })
}

#[gpui::test]
fn names_the_right_thread_once_and_keeps_the_title_across_reopens(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    app.update(cx, |app, cx| app.coding.event(models(Provider::OpenAi), cx));
    let key = start(&app, cx, "one");
    cx.simulate_keystrokes("cmd-shift-n");
    cx.run_until_parked();
    let title = "Fix sidebar search";
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert_ne!(coding.current().key(), key);
        for (id, content) in [
            ("step", Content::Progress("Internal progress".into())),
            (
                "reply",
                Content::Message("I fixed search in the sidebar.".into()),
            ),
            (
                "tool",
                Content::Inspection {
                    label: "Read a file".into(),
                    detail: "private".into(),
                },
            ),
        ] {
            let item = Item {
                id: id.into(),
                content,
            };
            coding.event(Event::Thread(key, Update::Item(item)), cx);
        }
        assert!(coding.title_requests.is_empty());
        coding.event(Event::Thread(key, Update::Finished(None)), cx);
        assert_eq!(coding.chat_title(key, cx), "Can you fix this?");
        let request = coding.title_requests.pop().unwrap();
        assert_eq!(request.prompt, "Can you fix this?");
        assert_eq!(
            request.response.as_deref(),
            Some("I fixed search in the sidebar.")
        );
        coding.finish_title(request, Some(title.into()), cx);
        assert_eq!(coding.chat_title(key, cx), title);
        assert_eq!(coding.current().title(), "New thread");
        assert!(
            !coding
                .commands
                .iter()
                .any(|a| matches!(a, Action::Rename { .. }))
        );
        app.flush_code(cx);
        let path = app.coding.codex.cache.as_ref().unwrap();
        let saved = fs::read_to_string(path).unwrap();
        assert!(!saved.contains("I fixed search"));
        let prefs: recovery::Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(prefs.names["one"], title);
    });
    // The CLI still lists the conversation by its original first line.
    app.update(cx, |app, cx| {
        app.coding.event(Event::SignedOut(None), cx);
        app.coding.event(
            Event::Ready {
                owner: "test".into(),
                plan: "plus".into(),
            },
            cx,
        );
        app.coding.event(models(Provider::OpenAi), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let path = temp.path().join("Example");
            app.open_code_project(path.clone(), None, window, cx);
            let recent = Recent {
                id: "one".into(),
                title: "Can you fix this?".into(),
            };
            app.coding
                .event(Event::Recent(path.clone(), vec![recent]), cx);
            assert_eq!(app.coding.codex.recent[&path][0].title, title);
            app.resume_thread(Agent::Codex, "one", window, cx);
            assert_eq!(app.coding.current().title(), title);
            assert!(app.coding.title_requests.is_empty());
        });
    });
    session.shutdown();
}

#[gpui::test]
fn drops_the_result_after_switching_accounts(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    app.update(cx, |app, cx| app.coding.event(models(Provider::OpenAi), cx));
    let key = start(&app, cx, "one");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        coding.event(Event::Thread(key, Update::Finished(None)), cx);
        let request = coding.title_requests.pop().unwrap();
        coding.event(
            Event::Ready {
                owner: "another".into(),
                plan: "plus".into(),
            },
            cx,
        );
        coding.finish_title(request, Some("Old account title".into()), cx);
        assert!(coding.codex.preferences.names.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn a_manual_claude_name_wins_over_a_late_title(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    app.update(cx, |app, cx| {
        let ready = Event::Ready {
            owner: "claude".into(),
            plan: "Claude Pro".into(),
        };
        app.coding.receive(Agent::Claude, ready, cx);
        app.coding
            .receive(Agent::Claude, models(Provider::Anthropic), cx);
    });
    choose_menu_item(cx, "code-model", "main");
    let key = start(&app, cx, "one");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert_eq!(coding.agent(), Agent::Claude);
        let event = |update| Event::Thread(key, update);
        coding.receive(Agent::Claude, event(Update::Finished(None)), cx);
        let request = coding.title_requests.pop().unwrap();
        assert!(request.response.is_none());
        coding.receive(Agent::Claude, event(Update::Renamed("My title".into())), cx);
        coding.finish_title(request, Some("Too late".into()), cx);
        assert_eq!(coding.chat_title(key, cx), "My title");
        assert_eq!(coding.claude.preferences.threads[0].title, "My title");
        assert!(coding.codex.preferences.names.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn skips_unavailable_models_failed_turns_and_followups(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    for (id, error) in [
        ("no-model", None),
        ("failed", Some("Stopped".into())),
        ("ok", None),
    ] {
        let key = start(&app, cx, id);
        app.update(cx, |app, cx| {
            let coding = &mut app.coding;
            coding.event(Event::Thread(key, Update::Finished(error)), cx);
            if id == "ok" {
                let request = coding.title_requests.pop().unwrap();
                coding.finish_title(request, None, cx);
            }
            assert!(coding.title_requests.is_empty());
            assert_eq!(coding.chat_title(key, cx), "Can you fix this?");
            coding.event(models(Provider::OpenAi), cx);
        });
        if id != "ok" {
            cx.simulate_keystrokes("cmd-shift-n");
            cx.run_until_parked();
        }
    }
    cx.simulate_input("And another change");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let key = coding.current().key();
        assert_eq!(coding.current().turns.len(), 2);
        coding.event(Event::Thread(key, Update::Finished(None)), cx);
        assert!(coding.title_requests.is_empty());
        assert_eq!(coding.chat_title(key, cx), "Can you fix this?");
    });
    session.shutdown();
}
