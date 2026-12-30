//! Use a real preferences directory but never start an agent or send a prompt.
use super::*;
use projects::{finish_turn, open_chat, open_work};

fn relaunch(app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
    app.update(cx, |app, cx| {
        app.flush_code(cx);
        drop(app.coding.close());
        cx.notify();
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(app.coding.threads.len(), 1);
        assert!(app.coding.current().unsent());
    });
}

fn connect(app: &Entity<CastleApp>, cx: &mut VisualTestContext, agent: Agent, owner: &str) {
    app.update(cx, |app, cx| {
        let ready = Event::Ready {
            owner: owner.to_owned(),
            plan: "test".into(),
        };
        app.coding.receive(agent, ready, cx);
        app.coding.receive(agent, test_models(), cx);
    });
    cx.run_until_parked();
}

fn opened(id: &str) -> Update {
    Update::Opened {
        id: id.into(),
        model: "test".into(),
        history: Some(vec![Turn {
            prompt: format!("Stored prompt for {id}"),
            ..Default::default()
        }]),
    }
}

#[gpui::test]
fn restores_open_chats_and_selection_but_leaves_closed_and_archived_chats_out(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session, work) = open_work(cx, temp.path());
    let repo = work.join("repo");
    let other = work.join("other");
    let checkout = work.join("repo-next");
    open_chat(cx, &app, &repo);
    let key = finish_turn(cx, &app, "first");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        coding.event(Event::Thread(key, Update::Renamed("Fix parser".into())), cx);
        let moved = Update::Worktree(Some(Workspace::open(&checkout).unwrap()));
        coding.event(Event::Thread(key, moved), cx);
        coding.codex.preferences.pins.insert("first".into());
        coding.current_mut().permissions = Permissions::FullAccess;
        coding.remember_settings(0);
    });
    click(cx, "code-new");
    finish_turn(cx, &app, "closed");
    choose_menu_item(cx, "code-thread-menu-1", "Close thread");
    click(cx, "code-new");
    let key = finish_turn(cx, &app, "archived");
    app.update(cx, |app, cx| {
        app.archive_thread(key, cx);
        app.coding.event(Event::Thread(key, Update::Archived), cx);
    });
    cx.run_until_parked();
    open_chat(cx, &app, &other);
    finish_turn(cx, &app, "second");
    click(cx, "code-thread-0");
    relaunch(&app, cx);
    connect(&app, cx, Agent::Codex, "test");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert_eq!(coding.threads.len(), 2);
        assert_eq!(coding.selected, 0);
        assert_eq!(coding.current().title(), "Fix parser");
        assert_eq!(coding.current().checkout(), Some(checkout.as_path()));
        assert_eq!(coding.groups().pinned, [0]);
        assert_eq!(coding.codex.preferences.archived[0].id, "archived");
        let requests: Vec<_> = coding
            .commands
            .iter()
            .filter_map(|action| match action {
                Action::Resume {
                    folder,
                    id,
                    permissions,
                    ..
                } => Some((id.as_str(), folder.path(), *permissions)),
                _ => None,
            })
            .collect();
        assert_eq!(
            requests,
            [
                ("first", repo.as_path(), Permissions::FullAccess),
                ("second", other.as_path(), Permissions::Workspace),
            ]
        );
        for i in [1, 0] {
            let t = &coding.threads[i];
            coding.event(Event::Thread(t.key(), opened(t.id.as_ref().unwrap())), cx);
        }
        let recent = ["first", "closed"].map(|id| Recent {
            id: id.into(),
            title: id.into(),
        });
        coding.event(Event::Recent(repo.clone(), recent.into()), cx);
        let recent = coding.recent_threads(coding.current().folder.as_ref().unwrap());
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].1.id, "closed");
        assert_eq!(coding.current().turns[0].prompt, "Stored prompt for first");
        app.flush_code(cx);
        let file = app.coding.codex.cache.as_ref().unwrap();
        assert!(!fs::read_to_string(file).unwrap().contains("Stored prompt"));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-thread-1").is_some());
    assert!(cx.debug_bounds("code-thread-2").is_none());
    assert!(cx.debug_bounds("code-recent-0").is_some());
    assert!(cx.debug_bounds("code-recent-1").is_none());
    cx.simulate_input("One more thing");
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "One more thing"
        );
    });
    session.shutdown();
}

#[gpui::test]
fn merges_accounts_in_sidebar_order_and_restores_drafts_without_sending(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    connect(&app, cx, Agent::Claude, "claude");
    finish_turn(cx, &app, "first");
    click(cx, "code-new");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_agent(Agent::Claude, window, cx);
            let key = app.coding.current().key();
            let event = Event::Thread(
                key,
                Update::Opened {
                    id: "middle".into(),
                    model: "test".into(),
                    history: None,
                },
            );
            app.coding.receive(Agent::Claude, event, cx);
            app.coding
                .current_mut()
                .set_draft("Follow up".into(), window, cx);
            app.coding.current_mut().queue.push_back(Message {
                prompt: "Wait for me".into(),
                options: Options::default(),
                command: None,
                remote: None,
            });
        })
    });
    click(cx, "code-new");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_agent(Agent::Codex, window, cx);
        })
    });
    cx.simulate_input("Unsent draft");
    click(cx, "code-thread-1");

    for order in [Agent::ALL, [Agent::Claude, Agent::Codex]] {
        relaunch(&app, cx);
        for agent in order {
            let owner = if agent == Agent::Codex {
                "test"
            } else {
                "claude"
            };
            connect(&app, cx, agent, owner);
            connect(&app, cx, agent, owner);
        }
        app.update(cx, |app, cx| {
            let coding = &mut app.coding;
            assert_eq!(coding.threads.len(), 3);
            assert_eq!(coding.threads[0].id.as_deref(), Some("first"));
            assert_eq!(coding.selected, 1);
            assert_eq!(coding.current().agent, Agent::Claude);
            assert_eq!(coding.current().id.as_deref(), Some("middle"));
            assert_eq!(coding.threads[2].draft.read(cx).value(), "Unsent draft");
            for i in [0, 1] {
                let t = &coding.threads[i];
                let event = Event::Thread(t.key(), opened(t.id.as_ref().unwrap()));
                coding.receive(t.agent, event, cx);
            }
        });
        cx.run_until_parked();
        app.read_with(cx, |app, cx| {
            let coding = &app.coding;
            let t = coding.current();
            assert_eq!(t.draft.read(cx).value(), "Follow up");
            assert!(t.queue_paused);
            assert_eq!(t.queue.len(), 1);
            assert_eq!(t.queue[0].prompt, "Wait for me");
            assert!(coding.claude.preferences.drafts.is_empty());
            assert!(coding.codex.preferences.drafts.is_empty());
            assert_eq!(
                coding
                    .commands
                    .iter()
                    .filter(|a| matches!(a, Action::Resume { .. }))
                    .count(),
                2
            );
            assert!(
                !coding
                    .commands
                    .iter()
                    .any(|a| matches!(a, Action::Send { .. }))
            );
        });
    }
    session.shutdown();
}

#[gpui::test]
fn preserves_work_started_before_sign_in_and_skips_unavailable_projects(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session, work) = open_work(cx, temp.path());
    finish_turn(cx, &app, "available");
    open_chat(cx, &app, &work.join("other"));
    finish_turn(cx, &app, "unavailable");
    relaunch(&app, cx);
    fs::rename(work.join("other"), work.join("moved")).unwrap();
    cx.simulate_input("New work");
    connect(&app, cx, Agent::Codex, "test");
    app.read_with(cx, |app, cx| {
        assert_eq!(app.coding.threads.len(), 2);
        assert_eq!(app.coding.threads[0].id.as_deref(), Some("available"));
        assert_eq!(app.coding.selected, 1);
        assert_eq!(app.coding.current().draft.read(cx).value(), "New work");
    });
    relaunch(&app, cx);
    connect(&app, cx, Agent::Codex, "different");
    app.read_with(cx, |app, cx| {
        assert_eq!(app.coding.threads.len(), 1);
        assert!(!app.coding.current().has_draft(cx));
        assert!(
            !app.coding
                .commands
                .iter()
                .any(|a| matches!(a, Action::Resume { .. }))
        );
    });
    session.shutdown();
}

#[gpui::test]
fn remote_agents_never_relaunch_queued_work_as_a_mac_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session, work) = open_work(cx, temp.path());
    open_chat(cx, &app, &work.join("repo"));
    finish_turn(cx, &app, "shared");
    app.update(cx, |app, cx| {
        let message = |prompt: &str, remote| Message {
            prompt: prompt.into(),
            options: Options::default(),
            command: None,
            remote,
        };
        let t = app.coding.current_mut();
        t.queue.push_back(message(
            "Device follow-up",
            Some(("grant".into(), "item".into())),
        ));
        t.queue.push_back(message("Mac follow-up", None));
        // Flush while both entries still exist, before checking for revoked grants.
        app.flush_code(cx);
        let saved = fs::read_to_string(app.coding.codex.cache.as_ref().unwrap()).unwrap();
        assert!(saved.contains("Mac follow-up"));
        assert!(!saved.contains("Device follow-up"));
    });
    session.shutdown();
}
