use super::super::{
    coding::tests::{click, project},
    form_factor::FormFactor,
    phone::PhoneTab,
};
use super::*;
use castle_runtime::agents::{Line, Summary};

fn simulated_mac(_: &str, request: Request) -> Result<Reply, Connection> {
    let Request::Watch {
        thread, changes, ..
    } = request
    else {
        return Ok(Reply::Accepted {
            thread: "work".into(),
        });
    };
    Ok(Reply::Snapshot(Box::new(Snapshot {
        revision: 1,
        grant: "one".into(),
        ticket: "ticket".into(),
        access: Access::Approve,
        accepted: None,
        folder: "Example".into(),
        agents: vec!["Codex".into(), "Claude".into()],
        threads: vec![Summary {
            id: "work".into(),
            title: "Check changes".into(),
            agent: "Codex".into(),
            status: "Needs input".into(),
        }],
        selected: thread.map(|id| Conversation {
            id,
            turn: "turn".into(),
            can_send: false,
            can_stop: true,
            messages: vec![
                Line::User("What changed?".into()),
                Line::Agent("Running checks now".into()),
            ],
            truncated: false,
            has_changes: true,
            diff: if changes {
                "diff --git a/a b/a\n@@ -1 +1 @@\n-a\n+b".into()
            } else {
                String::new()
            },
            pending: Some(Pending::Approval {
                request: 1,
                title: "Allow command?".into(),
                detail: "cargo test".into(),
            }),
        }),
    })))
}

#[gpui::test]
fn remote_agents_on_phone_and_tablet_never_start_local_threads(cx: &mut gpui::TestAppContext) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (layout, width) in [(FormFactor::Phone, 375.), (FormFactor::Tablet, 820.)] {
        let temp = tempfile::tempdir().unwrap();
        let (launcher, session, ready, _events) = project(temp.path());
        let dir = launcher.cache_root().join("desktop-state");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("cloud-server"),
            "iroh://5866666666666666666666666666666666666666666666666666666666666666",
        )
        .unwrap();
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| {
                let mut app = CastleApp::with_layout(launcher, Ok(vec![]), Ok(None), layout, cx);
                app.library_chooser_visible = false;
                app.library_state.activate(session.epoch());
                app.library_state.apply(ready);
                app.remote_agents.transport = Transport(simulated_mac);
                app
            });
            handle = Some(app.clone());
            gpui_kit::base::Root::new(app, window, cx)
        });
        let app = handle.unwrap();
        cx.simulate_resize(gpui::size(px(width), px(812.)));
        cx.update(|window, _| window.activate_window());
        app.update(cx, |app, cx| app.navigate(Route::Code, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("remote-agents").is_some());
        app.update(cx, |app, _| {
            assert!(app.coding.selected_thread_key().is_none());
            if let Some(phone) = &app.phone {
                assert_eq!(phone.active, PhoneTab::Agents);
            }
        });
        app.update(cx, |app, cx| app.navigate(Route::Tasks, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("inbox-badge").is_some());
        click(cx, "top-bar-inbox");
        click(cx, "inbox-review-remote");
        assert!(cx.debug_bounds("remote-allow").is_some());
        assert!(app.read_with(cx, |app, _| !app.remote_agents.in_thread()));
        click(cx, "inbox-close");
        app.read_with(cx, |app, _| {
            assert!(app.route.is_tasks());
            assert!(
                app.remote_agents
                    .snapshot
                    .as_ref()
                    .unwrap()
                    .selected
                    .is_none()
            );
        });
        app.update(cx, |app, cx| app.navigate(Route::Code, cx));
        cx.run_until_parked();
        click(cx, "remote-thread-0");
        for name in [
            "remote-stop",
            "remote-allow",
            "remote-deny",
            "remote-changes",
        ] {
            let rect = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert!(
                rect.left() >= px(0.) && rect.right() <= px(width) && rect.bottom() <= px(812.),
                "{name} {rect:?}"
            );
        }
        click(cx, "remote-changes");
        assert!(cx.debug_bounds("remote-allow").is_none());
        click(cx, "remote-changes");
        cx.deactivate_window();
        cx.run_until_parked();
        app.update(cx, |app, _| {
            assert!(app.remote_agents.snapshot.is_none());
            assert!(app.remote_agents.watch.is_none());
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(cx.debug_bounds("remote-allow").is_some());
        app.update(cx, |app, cx| app.remote_back(cx));
        click(cx, "remote-new");
        assert!(cx.debug_bounds("remote-send").is_some());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let key = app.remote_agents.draft_key().unwrap();
                app.remote_agents.drafts[&key].update(cx, |input, cx| {
                    input.set_value("Please check the diff", window, cx)
                });
            })
        });
        click(cx, "remote-send");
        app.update(cx, |app, _| {
            assert_eq!(app.remote_agents.selected().unwrap().id, "work");
            assert!(app.coding.selected_thread_key().is_none());
        });
        session.shutdown();
    }
}

#[gpui::test]
fn remote_agents_reconcile_lost_receipts_and_forget_revoked_threads(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let (app, cx) = cx.add_window_view(|_, cx| {
        CastleApp::with_layout(
            SessionLauncher::new(temp.path(), temp.path()),
            Ok(vec![]),
            Ok(None),
            FormFactor::Phone,
            cx,
        )
    });
    app.update(cx, |app, cx| {
        let remote = &mut app.remote_agents;
        remote.page = Page::New("Codex".into());
        remote.uncertain = Some(Submission {
            started: true,
            ticket: "original".into(),
            draft: None,
        });
        let Ok(Reply::Snapshot(mut view)) = simulated_mac(
            "",
            Request::Watch {
                changes: false,
                thread: None,
                after: None,
            },
        ) else {
            panic!()
        };
        view.accepted = Some(("original".into(), "work".into()));
        remote.receive(Ok(Reply::Snapshot(view)), cx);
        assert!(matches!(&remote.page, Page::Thread(id) if id == "work"));
        assert!(remote.notice.is_none() && remote.command.is_none());
        remote.receive(Ok(Reply::NoAccess), cx);
        assert!(remote.snapshot.is_none() && !remote.in_thread() && remote.grant.is_none());
    });
}
