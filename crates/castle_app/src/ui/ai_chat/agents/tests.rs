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
fn threads_preserve_drafts_and_isolate_consent_and_background_runs(cx: &mut gpui::TestAppContext) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    for layout in [FormFactor::Desktop, FormFactor::Phone] {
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
        cx.simulate_resize(size(
            px(if layout.is_phone() { 390. } else { 1150. }),
            px(820.),
        ));
        app.update(cx, |app, cx| app.navigate(Route::Agents, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("agents-page").is_some());
        click(cx, "agents-connect");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.ai_chat
                    .account
                    .input
                    .as_ref()
                    .unwrap()
                    .update(cx, |input, cx| {
                        input.set_value("sk-fake-test-key", window, cx);
                    });
            });
        });
        click(cx, "ai-save-key");
        click(cx, "close-ai-chat");
        assert_eq!(app.read_with(cx, |app, _| app.route.clone()), Route::Agents);
        click(cx, "agents-folder");
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files && !options.multiple);
            Some(vec![temp.path().join("Example")])
        });
        click(cx, "agents-choice-1");
        cx.simulate_input("Review my code");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("Focus on tests");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            let (request, _) = app.ai_chat.agents.current().review.as_ref().unwrap();
            assert_eq!(request.question, "Review my code\nFocus on tests");
            assert_eq!(request.role, Role::Reviewer);
            assert!(request.workspace.is_some() && !request.can_edit());
            assert!(app.ai_chat.audit.entries().is_empty());
        });
        click(cx, "agents-back");
        click(cx, "agents-new");
        click(cx, "agents-choice-2");
        cx.simulate_input("Separate draft");
        if layout.is_phone() {
            click(cx, "agents-threads");
        }
        click(cx, "agent-thread-0");
        let run = app.update(cx, |app, cx| {
            let agent = app.ai_chat.agents.current_mut();
            assert_eq!(
                agent.draft.read(cx).value(),
                "Review my code\nFocus on tests"
            );
            let run = app.ai_chat.audit.begin(ChatProviderKind::Rig);
            agent.start("First message".into(), ChatProviderKind::Rig, run.clone());
            cx.notify();
            run
        });
        if layout.is_phone() {
            click(cx, "agents-threads");
        }
        click(cx, "agent-thread-1");
        app.update(cx, |app, cx| {
            let agents = &mut app.ai_chat.agents;
            agents
                .running(&run)
                .unwrap()
                .update(Update::Text("Partial".into()));
            assert!(agents.current().turns.is_empty());
            assert_eq!(agents.current().draft.read(cx).value(), "Separate draft");
            assert_eq!(agents.current().request("Next".into()).history_len(), 0);
            agents.running(&run).unwrap().finish(Ok("Complete".into()));
            assert_eq!(agents.threads[0].request("Next".into()).history_len(), 1);
            let active = app.ai_chat.audit.begin(ChatProviderKind::Rig);
            agents
                .current_mut()
                .start("Second".into(), ChatProviderKind::Rig, active.clone());
            app.ai_chat.reset(cx);
            assert!(active.is_cancelled() && app.ai_chat.agents.running(&active).is_none());
        });
        session.shutdown();
    }
}
