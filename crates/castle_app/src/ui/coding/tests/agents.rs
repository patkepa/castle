//! Codex and Claude side by side. Neither CLI is started here.
use super::*;

fn ready(owner: &str, plan: &str) -> Event {
    Event::Ready {
        owner: owner.into(),
        plan: plan.into(),
    }
}

fn opened(id: &str) -> Update {
    Update::Opened {
        id: id.into(),
        model: "claude-opus-5-6".into(),
        history: None,
    }
}

fn claude(app: &Entity<CastleApp>, cx: &mut VisualTestContext, event: Event) {
    app.update(cx, |app, cx| app.coding.receive(Agent::Claude, event, cx));
    cx.run_until_parked();
}

fn write(cx: &mut VisualTestContext, app: &Entity<CastleApp>, text: &str) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.coding.current_mut().set_draft(text.into(), window, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn claude_works_without_codex_and_signs_in_through_its_own_cli(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = code_window(cx, temp.path());
    app.update(cx, |app, cx| app.coding.event(Event::MissingCli, cx));
    click(cx, "code-use-claude");
    let refused = "Castle only uses a Claude subscription here.";
    claude(&app, cx, Event::SignedOut(Some(refused.into())));
    assert!(cx.debug_bounds("code-sign-in").is_none());
    app.update(cx, |app, _| {
        assert_eq!(app.coding.active().notice.as_deref(), Some(refused));
    });
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.click("code-copy-login", cx);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("claude auth login"));
    });
    claude(&app, cx, ready("a", "Claude Pro"));
    claude(&app, cx, models(["claude-a", "claude-b"]));
    pick_project(&app, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![temp.path().join("Example")]));
    cx.run_until_parked();
    write(cx, &app, "Update the parser");
    click(cx, "code-send");
    app.update(cx, |app, cx| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send { .. })
        ));
        assert_eq!(app.coding.current().agent, Agent::Claude);
        assert_eq!(app.coding.plan_label(), "Claude Pro");
        app.flush_code(cx);
        let saved = fs::read_to_string(temp.path().join("cache/code/agent.json")).unwrap();
        assert_eq!(saved, "\"Claude\"");
    });
    session.shutdown();
}

#[gpui::test]
fn offers_the_only_installed_agent_until_someone_chooses(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = code_window(cx, temp.path());
    claude(&app, cx, ready("a", "Claude Pro"));
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.agent(), Agent::Codex);
        app.coding.event(Event::MissingCli, cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.agent(), Agent::Claude);
        app.flush_code(cx);
        assert!(!temp.path().join("cache/code/agent.json").exists());
    });
    // Nothing to set up, so only the folder is left to choose.
    assert!(cx.debug_bounds("code-use-codex").is_none());
    pick_project(&app, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![temp.path().join("Example")]));
    cx.run_until_parked();
    choose_menu_item(cx, "code-model", "Install Codex…");
    assert!(cx.debug_bounds("code-install").is_some());
    app.update(cx, |app, _| {
        assert_eq!(app.coding.agent(), Agent::Codex);
    });
    click(cx, "code-use-claude");
    assert!(cx.debug_bounds("code-composer").is_some());
    session.shutdown();
}

#[gpui::test]
fn both_agents_work_at_once_and_an_account_change_affects_only_its_own(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    claude(&app, cx, ready("a", "Claude Pro"));
    claude(&app, cx, models(["claude-a", "claude-b"]));
    write(cx, &app, "Codex task");
    click(cx, "code-send");
    let codex_key = app.update(cx, |app, _| app.coding.current().key());
    cx.simulate_keystrokes("cmd-shift-n");
    cx.run_until_parked();
    write(cx, &app, "Claude task");
    app.update(cx, |app, _| {
        // A skill belongs to one agent. A file does not.
        app.coding.current_mut().options.attachments = vec![
            Attachment::Skill {
                name: "review".into(),
                path: "review".into(),
            },
            Attachment::Path("notes/plan.md".into()),
        ];
        app.coding.commands.clear();
    });
    choose_menu_item(cx, "code-model", "claude-a");
    let claude_key = app.update(cx, |app, cx| {
        let t = app.coding.current();
        assert_eq!((t.agent, t.options.attachments.len()), (Agent::Claude, 1));
        assert_eq!(t.draft.read(cx).value(), "Claude task");
        assert!(matches!(app.coding.commands[0], Action::Close(key) if key == t.key()));
        // An answer the previous agent was still preparing.
        let key = t.key();
        let skills = vec![("old".into(), "old".into())];
        app.coding.event(
            Event::Thread(key, Update::Skills(temp.path().into(), skills)),
            cx,
        );
        assert!(app.coding.current().skills.is_empty());
        key
    });
    click(cx, "code-send");
    claude(&app, cx, Event::Thread(claude_key, opened("claude-1")));
    app.update(cx, |app, cx| {
        assert!(app.coding.threads.iter().all(Thread::busy));
        app.coding
            .receive(Agent::Claude, ready("b", "Claude Max"), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let coding = &app.coding;
        let codex = coding
            .threads
            .iter()
            .find(|t| t.key() == codex_key)
            .unwrap();
        assert!(codex.busy() && coding.codex.ready());
        assert!(coding.threads.iter().all(|t| t.key() != claude_key));
        // The page stays with the agent whose account changed.
        assert_eq!(coding.agent(), Agent::Claude);
        assert!(coding.current().turns.is_empty());
        assert!(coding.claude.preferences.threads.is_empty());
        app.coding
            .receive(Agent::Claude, Event::Disconnected("Gone".into()), cx);
        assert!(app.coding.threads[0].busy());
        assert!(!app.coding.ready());
    });
    session.shutdown();
}

#[gpui::test]
fn lists_claude_threads_started_here_and_drops_missing_ones(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    claude(&app, cx, ready("a", "Claude Pro"));
    claude(&app, cx, models(["claude-a", "claude-b"]));
    choose_menu_item(cx, "code-model", "claude-a");
    write(cx, &app, "Fix the parser");
    click(cx, "code-send");
    let key = app.update(cx, |app, _| app.coding.current().key());
    for update in [
        opened("claude-1"),
        Update::Finished(None),
        Update::Renamed("Parser".into()),
    ] {
        claude(&app, cx, Event::Thread(key, update));
    }
    // Another account sees nothing, and the first one gets its list back.
    claude(&app, cx, ready("b", "Claude Pro"));
    claude(&app, cx, ready("a", "Claude Pro"));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_project(temp.path().join("Example"), None, window, cx);
        });
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let folder = app.coding.current().folder.clone().unwrap();
        let recent = app.coding.recent_threads(&folder);
        assert_eq!(recent.len(), 1);
        assert_eq!(
            (recent[0].0, &*recent[0].1.title),
            (Agent::Claude, "Parser")
        );
    });
    click(cx, "code-recent-0");
    let key = app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Resume { id, .. }) if id == "claude-1"
        ));
        app.coding.current().key()
    });
    claude(
        &app,
        cx,
        Event::Thread(key, Update::Missing("Claude no longer has it.".into())),
    );
    app.update(cx, |app, _| {
        let t = app.coding.current();
        assert!(t.unsent() && t.notice.is_some());
        let folder = t.folder.clone().unwrap();
        assert!(app.coding.recent_threads(&folder).is_empty());
        assert!(app.coding.claude.preferences.threads.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn full_access_requires_confirmation_and_follows_only_the_original_chat(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    check_menu_selection(cx, "code-permissions", "Default permissions");
    open_settings(cx);
    choose_menu_item(cx, "code-thread-permissions", "Full access");
    assert!(
        cx.pending_prompt()
            .unwrap()
            .1
            .contains("outside the project")
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    check_menu_selection(cx, "code-thread-permissions", "Default permissions");
    choose_menu_item(cx, "code-thread-permissions", "Full access");
    cx.simulate_prompt_answer("Allow full access");
    cx.run_until_parked();
    click(cx, "code-panel-close");
    check_menu_selection(cx, "code-permissions", "Full access");

    write(cx, &app, "Build the project");
    click(cx, "code-send");
    let key = app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let Some(Action::Send {
            key, permissions, ..
        }) = coding.commands.pop()
        else {
            panic!()
        };
        assert_eq!(permissions, Permissions::FullAccess);
        assert!(coding.codex.preferences.full_access.is_empty());
        coding.event(Event::Thread(key, opened("original")), cx);
        coding.event(Event::Thread(key, Update::Finished(None)), cx);
        key
    });
    click(cx, "code-new");
    check_menu_selection(cx, "code-permissions", "Default permissions");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_thread(app.coding.chat_index(key).unwrap(), window, cx);
            app.fork_code(None, window, cx);
            assert_eq!(app.coding.current().permissions, Permissions::Workspace);
        })
    });

    // Load the device preferences again, as on restart.
    app.update(cx, |app, cx| app.coding.event(ready("other", "plus"), cx));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(app.coding.codex.preferences.full_access.is_empty());
        app.coding.event(ready("test", "plus"), cx);
        app.coding.event(test_models(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_project(temp.path().join("Example"), None, window, cx);
            app.resume_thread(Agent::Codex, "original", window, cx);
            let Some(Action::Resume {
                key, permissions, ..
            }) = app.coding.commands.pop()
            else {
                panic!()
            };
            assert_eq!(permissions, Permissions::FullAccess);
            app.coding.event(
                Event::Thread(
                    key,
                    Update::Opened {
                        id: "original".into(),
                        model: "test".into(),
                        history: Some(vec![]),
                    },
                ),
                cx,
            );
        })
    });
    check_menu_selection(cx, "code-permissions", "Full access");
    // A follow-up held after an error must respect a later revocation.
    write(cx, &app, "Run the tests");
    click(cx, "code-send");
    write(cx, &app, "Check the changes");
    click(cx, "code-queue");
    app.update(cx, |app, cx| {
        let Some(Action::Send {
            key, permissions, ..
        }) = app.coding.commands.pop()
        else {
            panic!("expected a follow-up on the reopened thread")
        };
        assert_eq!(permissions, Permissions::FullAccess);
        app.coding.event(
            Event::Thread(key, Update::Finished(Some("Failed".into()))),
            cx,
        );
    });
    choose_menu_item(cx, "code-permissions", "Default permissions");
    assert!(!cx.has_pending_prompt());
    click(cx, "code-restart-queue");
    app.update(cx, |app, _| {
        assert!(app.coding.codex.preferences.full_access.is_empty());
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send {
                prompt,
                permissions: Permissions::Workspace,
                ..
            }) if prompt == "Check the changes"
        ));
    });
    session.shutdown();
}

#[gpui::test]
fn a_failed_full_access_resume_can_be_retried_with_default_permissions(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let folder = app
                .coding
                .current()
                .folder
                .as_ref()
                .unwrap()
                .path()
                .to_owned();
            app.coding
                .codex
                .preferences
                .full_access
                .insert("previous".into(), folder);
            app.resume_thread(Agent::Codex, "previous", window, cx);
            let t = app.coding.current();
            assert_eq!(t.permissions, Permissions::FullAccess);
            let failure = Update::Finished(Some("Permission mode unavailable.".into()));
            app.coding.event(Event::Thread(t.key(), failure), cx);
            assert!(
                app.coding
                    .current()
                    .notice
                    .as_deref()
                    .unwrap()
                    .contains("Full access was reset")
            );
            app.resume_thread(Agent::Codex, "previous", window, cx);
            assert!(matches!(
                app.coding.commands.pop(),
                Some(Action::Resume {
                    permissions: Permissions::Workspace,
                    ..
                })
            ));
        });
    });
    session.shutdown();
}

#[gpui::test]
fn a_confirmation_cannot_grant_access_to_a_different_agent_or_project(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    claude(&app, cx, ready("a", "Claude Pro"));
    claude(&app, cx, models(["claude-a", "claude-b"]));
    choose_menu_item(cx, "code-permissions", "Full access");
    cx.update(|window, cx| app.update(cx, |app, cx| app.choose_agent(Agent::Claude, window, cx)));
    cx.simulate_prompt_answer("Allow full access");
    cx.run_until_parked();
    check_menu_selection(cx, "code-permissions", "Default permissions");
    choose_menu_item(cx, "code-permissions", "Full access");
    assert!(cx.pending_prompt().unwrap().0.contains("Claude"));
    cx.simulate_prompt_answer("Allow full access");
    cx.run_until_parked();
    check_menu_selection(cx, "code-permissions", "Full access");
    let other = temp.path().join("Other");
    fs::create_dir(&other).unwrap();
    choose_menu_item(cx, "code-project-menu", "Other folder…");
    cx.simulate_path_prompt_response(|_| Some(vec![other]));
    cx.run_until_parked();
    check_menu_selection(cx, "code-permissions", "Default permissions");
    session.shutdown();
}

#[gpui::test]
fn typing_and_project_settings_do_not_depend_on_the_agent(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    claude(&app, cx, ready("a", "Claude Pro"));
    claude(&app, cx, models(["claude-a", "claude-b"]));
    open_settings(cx);
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.click("code-send-on-enter", cx);
    });
    app.update(cx, |app, _| {
        let path = temp.path().join("Example").canonicalize().unwrap();
        app.coding
            .set_project_context(&path, Some("Use tabs".into()));
        app.coding.toggle_favorite(&path);
    });
    click(cx, "code-panel-close");
    choose_menu_item(cx, "code-model", "claude-a");
    app.update(cx, |app, _| {
        let path = temp.path().join("Example").canonicalize().unwrap();
        let coding = &mut app.coding;
        assert_eq!(coding.agent(), Agent::Claude);
        assert!(coding.claude.preferences.newline_on_enter && coding.newline_on_enter());
        assert_eq!(coding.project_context(&path).unwrap(), "Use tabs");
        assert_eq!(coding.projects(), std::slice::from_ref(&path));
        coding.toggle_favorite(&path);
        assert!(!coding.favorite_project(&path));
        coding.set_project_context(&path, None);
        assert!(coding.project_context(&path).is_none());
    });
    session.shutdown();
}

fn models(names: [&str; 2]) -> Event {
    Event::Models(
        names
            .map(|id| Model {
                id: id.into(),
                efforts: vec!["low".into(), "high".into()],
                default_effort: "low".into(),
                is_default: id == names[0],
                is_obsolete: id == names[1],
            })
            .into(),
    )
}

#[gpui::test]
fn one_menu_offers_every_model_until_the_first_message(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    app.update(cx, |app, cx| {
        app.coding.event(models(["codex-a", "codex-b"]), cx);
    });
    claude(&app, cx, Event::SignedOut(None));
    write(cx, &app, "Fix the parser");

    // An agent that isn't ready leads to its own setup, and back.
    choose_menu_item(cx, "code-model", "Sign in to Claude…");
    assert!(cx.debug_bounds("code-copy-login").is_some());
    click(cx, "code-use-codex");
    claude(&app, cx, ready("a", "Claude Pro"));
    claude(&app, cx, models(["claude-a", "claude-b"]));

    // Both agents' current models come before either agent's obsolete ones.
    click(cx, "code-model");
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.render_frame(cx);
        let menu = window.within("popup-menu");
        let rows =
            ["codex-a", "claude-a", "Obsolete"].map(|id| menu.find_by_label(id).bounds().origin.y);
        assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Choosing a model also chooses its agent.
    choose_obsolete(cx, "code-model", "claude-b");
    open_obsolete(cx, "code-model", "claude-b");
    cx.update(|window, _| {
        use gpui_kit::test::TestQueryExt;
        assert_eq!(window.find_by_label("claude-b").checked(), Some(true));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        let t = app.read(cx).coding.current();
        assert_eq!(t.agent, Agent::Claude);
        assert_eq!(t.options.model.as_deref(), Some("claude-b"));
        assert_eq!(t.options.effort.as_deref(), Some("low"));
        assert_eq!(t.draft.read(cx).value(), "Fix the parser");
        assert!(t.draft.focus_handle(cx).is_focused(window));
    });
    choose_menu_item(cx, "code-model", "codex-a");
    app.update(cx, |app, _| {
        let t = app.coding.current();
        assert_eq!(t.agent, Agent::Codex);
        assert_eq!(t.options.model.as_deref(), Some("codex-a"));
    });

    // Settings has the same menu and stays open. Defaults belong to one agent.
    open_settings(cx);
    choose_menu_item(cx, "code-thread-model", "claude-a");
    assert!(!menu_lists(cx, "code-default-model", "codex-a"));
    choose_obsolete(cx, "code-default-model", "claude-b");
    choose_menu_item(cx, "code-default-effort", "High");
    choose_obsolete(cx, "code-thread-model", "codex-b");
    click(cx, "code-panel-close");

    // The effort saved for a model comes with it.
    choose_obsolete(cx, "code-model", "claude-b");
    app.update(cx, |app, _| {
        let t = app.coding.current();
        assert_eq!(t.options.effort.as_deref(), Some("high"));
        assert!(
            app.coding
                .codex
                .preferences
                .defaults
                .options()
                .model
                .is_none()
        );
    });
    assert!(menu_lists(cx, "code-model", "codex-a"));

    // The agent stays with the thread once it has work.
    click(cx, "code-send");
    let key = app.update(cx, |app, _| app.coding.current().key());
    claude(&app, cx, Event::Thread(key, opened("claude-1")));
    claude(&app, cx, Event::Thread(key, Update::Finished(None)));
    assert!(menu_lists(cx, "code-model", "claude-a"));
    assert!(!menu_lists(cx, "code-model", "codex-a"));
    session.shutdown();
}

fn turn(id: Option<&str>, prompt: &str) -> Turn {
    Turn {
        id: id.map(Into::into),
        prompt: prompt.into(),
        ..Default::default()
    }
}

/// Shows a stored thread. `older` is where its earlier messages continue.
fn reopen(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    turns: Vec<Turn>,
    older: Option<&str>,
) -> Key {
    let key = app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let opened = Update::Opened {
            id: "stored".into(),
            model: "test".into(),
            history: Some(turns),
        };
        for update in [opened, Update::OlderCursor(older.map(Into::into))] {
            app.coding.event(Event::Thread(key, update), cx);
        }
        app.coding.commands.clear();
        cx.notify();
        key
    });
    cx.run_until_parked();
    key
}

/// Edits a message in a fork. Returns the turns that forks were asked to keep.
fn edit_in_fork(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    index: usize,
) -> Vec<Option<String>> {
    cx.update(|window, cx| app.update(cx, |app, cx| app.fork_code(Some(index), window, cx)));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let commands = app.coding.commands.drain(..);
        let forks = commands.filter_map(|action| match action {
            Action::Fork { last_turn, .. } => Some(last_turn),
            _ => None,
        });
        forks.collect()
    })
}

#[gpui::test]
fn a_fork_keeps_the_conversation_before_a_turn_that_never_started(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let turns = vec![
        turn(Some("a"), "Fix the parser"),
        turn(None, "Lost with the connection"),
        turn(Some("c"), "Now the lexer"),
    ];
    reopen(&app, cx, turns, None);
    assert_eq!(edit_in_fork(&app, cx, 2), [Some("a".into())]);
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let opened = Update::Opened {
            id: "fork".into(),
            model: "test".into(),
            history: Some(vec![turn(Some("a"), "Fix the parser")]),
        };
        app.coding.event(Event::Thread(key, opened), cx);
        let thread = app.coding.current();
        assert_eq!(thread.draft.read(cx).value(), "Now the lexer");
        let notice = thread.notice.as_deref().unwrap();
        assert!(notice.contains("leaves out"), "{notice}");
    });
    session.shutdown();
}

#[gpui::test]
fn a_fork_waits_for_earlier_messages_instead_of_dropping_them(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let key = reopen(&app, cx, vec![turn(Some("b"), "Now the lexer")], Some("b"));
    let refused = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        assert!(edit_in_fork(app, cx, 0).is_empty());
        app.update(cx, |app, _| {
            assert_eq!(app.coding.threads.len(), 1);
            let notice = app.coding.current_mut().notice.take().unwrap();
            assert!(notice.contains("Load"), "{notice}");
        });
    };
    refused(&app, cx);
    // They are still missing while they load.
    app.update(cx, |app, _| app.coding.current_mut().older = None);
    refused(&app, cx);

    app.update(cx, |app, cx| {
        let earlier = Update::Earlier(vec![turn(Some("a"), "Fix the parser")]);
        for update in [earlier, Update::OlderCursor(None)] {
            app.coding.event(Event::Thread(key, update), cx);
        }
    });
    assert_eq!(edit_in_fork(&app, cx, 1), [Some("a".into())]);

    // Nothing comes before the first message, so there is nothing to keep.
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_thread(0, window, cx)));
    assert!(edit_in_fork(&app, cx, 0).is_empty());
    app.update(cx, |app, cx| {
        let thread = app.coding.current();
        assert_eq!(app.coding.threads.len(), 3);
        assert_eq!(thread.draft.read(cx).value(), "Fix the parser");
        assert_eq!(thread.notice, None);
    });
    session.shutdown();
}

#[gpui::test]
fn permission_changes_during_work_apply_to_the_next_turn_only(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    write(cx, &app, "First");
    click(cx, "code-send");
    let key = app.update(cx, |app, cx| {
        let Some(Action::Send {
            key,
            permissions: Permissions::Workspace,
            ..
        }) = app.coding.commands.pop()
        else {
            panic!()
        };
        app.coding.event(Event::Thread(key, opened("working")), cx);
        key
    });
    choose_menu_item(cx, "code-permissions", "Full access");
    cx.simulate_prompt_answer("Allow full access");
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(app.coding.current().permissions, Permissions::FullAccess);
        assert!(app.coding.current().busy());
        assert!(app.coding.commands.is_empty());
    });
    write(cx, &app, "Next");
    click(cx, "code-queue");
    app.update(cx, |app, cx| {
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx)
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.coding.commands.iter().any(|a| matches!(a,
        Action::Send { permissions: Permissions::FullAccess, prompt, .. } if prompt == "Next")))
    });
    choose_menu_item(cx, "code-permissions", "Default permissions");
    assert!(!cx.has_pending_prompt());
    app.read_with(cx, |app, _| {
        assert_eq!(app.coding.current().permissions, Permissions::Workspace)
    });
    session.shutdown();
}
