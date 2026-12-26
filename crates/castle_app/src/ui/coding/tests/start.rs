//! From opening Agents to the first message, before and after a CLI connects.
use super::projects::default_folder;
use super::*;

fn model(id: &str, is_default: bool) -> Model {
    Model {
        id: id.into(),
        efforts: vec!["low".into(), "high".into()],
        default_effort: "high".into(),
        is_default,
        is_obsolete: false,
    }
}

fn ready(app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
    let event = Event::Ready {
        owner: "test".into(),
        plan: "plus".into(),
    };
    app.update(cx, |app, cx| app.coding.event(event, cx));
    cx.run_until_parked();
}

fn models(app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
    let models = vec![model("codex-a", false), model("codex-b", true)];
    app.update(cx, |app, cx| app.coding.event(Event::Models(models), cx));
    cx.run_until_parked();
}

/// Opens Agents, connects and picks the folder that holds every project.
fn open_projects<'a>(
    cx: &'a mut gpui::TestAppContext,
    root: &Path,
) -> (
    Entity<CastleApp>,
    &'a mut VisualTestContext,
    LibrarySession,
    PathBuf,
) {
    let folder = default_folder(root);
    let (app, cx, session) = code_window(cx, root);
    ready(&app, cx);
    models(&app, cx);
    click(cx, "code-folder");
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    (app, cx, session, folder)
}

fn sent(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Vec<(PathBuf, String, Options)> {
    app.update(cx, |app, _| {
        let commands = app.coding.commands.drain(..);
        let sent = commands.filter_map(|action| match action {
            Action::Send {
                folder,
                prompt,
                options,
                ..
            } => Some((folder.path().to_owned(), prompt, options)),
            _ => None,
        });
        sent.collect()
    })
}

fn checkout(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    app.update(cx, |app, _| {
        app.coding.current().checkout().map(Path::to_owned)
    })
}

fn draft(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    app.update(cx, |app, cx| {
        app.coding.current().draft.read(cx).value().to_string()
    })
}

#[gpui::test]
fn opens_a_chat_before_the_agent_connects(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let folder = default_folder(temp.path());
    let cx = &mut native_text(cx);
    let (app, cx, session) = code_window(cx, temp.path());
    // The first visit only asks where the projects are.
    assert!(cx.debug_bounds("code-composer").is_none());
    click(cx, "code-folder");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![folder.clone()])
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-folder").is_none());
    // The chat takes its place, ready to type in.
    assert!(cx.debug_bounds("code-composer").is_some());
    cx.simulate_input("Fix the parser");
    let saved = fs::read_to_string(temp.path().join("cache/code/projects.json")).unwrap();
    assert!(saved.contains(folder.to_str().unwrap()));

    click(cx, "code-send");
    assert!(sent(&app, cx).is_empty());
    assert!(cx.debug_bounds("code-sending").is_some());
    ready(&app, cx);
    // Which model it uses is still unknown.
    assert!(sent(&app, cx).is_empty());
    models(&app, cx);
    let messages = sent(&app, cx);
    assert_eq!(messages.len(), 1);
    let (path, prompt, options) = &messages[0];
    assert_eq!((path, &**prompt), (&folder, "Fix the parser"));
    assert_eq!(options.model.as_deref(), Some("codex-b"));
    assert!(cx.debug_bounds("code-sending").is_none());
    assert!(cx.debug_bounds("code-transcript").is_some());
    session.shutdown();
}

#[gpui::test]
fn an_early_message_returns_when_the_agent_cannot_run(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let folder = default_folder(temp.path());
    let cx = &mut native_text(cx);
    let (app, cx, session) = code_window(cx, temp.path());
    click(cx, "code-folder");
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    cx.simulate_input("Fix the parser");
    click(cx, "code-send");
    click(cx, "code-stop");
    assert_eq!(draft(&app, cx), "Fix the parser");
    for event in [
        Event::MissingCli,
        Event::SignedOut(None),
        Event::Disconnected("Gone".into()),
    ] {
        app.update(cx, |app, cx| {
            app.coding.codex.connection = Connection::Checking;
            cx.notify();
        });
        click(cx, "code-send");
        assert_eq!(draft(&app, cx), "");
        app.update(cx, |app, cx| app.coding.event(event, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("code-composer").is_none());
        assert_eq!(draft(&app, cx), "Fix the parser");
    }
    // It was never sent, and it doesn't go out by itself later.
    ready(&app, cx);
    models(&app, cx);
    assert!(sent(&app, cx).is_empty());
    assert_eq!(draft(&app, cx), "Fix the parser");
    session.shutdown();
}

#[gpui::test]
fn command_n_opens_a_new_chat_in_the_selected_project(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());
    cx.update(|_, cx| crate::ui::app_menu::install(cx));
    choose_menu_item(cx, "code-project-menu", "repo");
    cx.simulate_input("Unsent draft");
    let first = app.read_with(cx, |app, _| app.coding.current().key());
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.library_creation.is_none());
        assert_eq!(app.coding.threads.len(), 2);
        assert_ne!(app.coding.current().key(), first);
    });
    assert_eq!(checkout(&app, cx), Some(folder.join("repo")));
    assert_eq!(draft(&app, cx), "");
    session.shutdown();
}

#[gpui::test]
fn new_threads_follow_the_selected_chat_project(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());
    assert_eq!(checkout(&app, cx).as_ref(), Some(&folder));
    choose_menu_item(cx, "code-project-menu", "repo");
    assert_eq!(checkout(&app, cx), Some(folder.join("repo")));
    projects::finish_turn(cx, &app, "one");
    // The project is settled now, so the header names it instead.
    assert!(cx.debug_bounds("code-project-menu").is_none());
    assert!(cx.debug_bounds("code-project").is_some());
    click(cx, "code-new");
    assert_eq!(checkout(&app, cx), Some(folder.join("repo")));
    check_menu_selection(cx, "code-project-menu", "repo");

    // Choosing another project doesn't change where the first chat starts a thread.
    choose_menu_item(cx, "code-project-menu", "other");
    cx.simulate_input("Stay here");
    click(cx, "code-thread-0");
    cx.simulate_keystrokes("cmd-shift-n");
    cx.run_until_parked();
    assert_eq!(checkout(&app, cx), Some(folder.join("repo")));
    cx.simulate_input("Review my changes");
    click(cx, "code-send");
    let messages = sent(&app, cx);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].0, folder.join("repo"));
    session.shutdown();
}

#[gpui::test]
fn a_missing_default_folder_can_be_reopened(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());

    // A disk can be missing. The chat stays and asks for another folder.
    fs::rename(&folder, temp.path().join("moved")).unwrap();
    click(cx, "code-new");
    assert_eq!(checkout(&app, cx), None);
    assert!(cx.debug_bounds("code-folder").is_some());
    assert!(cx.debug_bounds("code-folder-error").is_some());
    assert!(cx.debug_bounds("code-composer").is_some());
    // It is used again once it is back.
    fs::rename(temp.path().join("moved"), &folder).unwrap();
    app.update(cx, |app, cx| {
        app.load_code_projects();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(checkout(&app, cx).as_ref(), Some(&folder));
    session.shutdown();
}

#[gpui::test]
fn changing_project_keeps_the_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());
    choose_menu_item(cx, "code-project-menu", "repo");
    cx.simulate_input("Fix the parser");
    choose_menu_item(cx, "code-model", "codex-a");
    let image = Attachment::Image(temp.path().join("screen.png"));
    app.update(cx, |app, _| {
        let attachments = &mut app.coding.current_mut().options.attachments;
        attachments.push(Attachment::Path(folder.join("repo/file")));
        attachments.push(image.clone());
    });
    choose_menu_item(cx, "code-project-menu", "other");
    app.update(cx, |app, _| {
        let coding = &app.coding;
        assert_eq!(coding.threads.len(), 1);
        let t = coding.current();
        assert_eq!(t.checkout(), Some(&*folder.join("other")));
        assert_eq!(t.options.model.as_deref(), Some("codex-a"));
        assert_eq!(t.options.attachments, std::slice::from_ref(&image));
    });
    assert_eq!(draft(&app, cx), "Fix the parser");

    // Any other folder works too.
    let outside = temp.path().join("Example").canonicalize().unwrap();
    choose_menu_item(cx, "code-project-menu", "Other folder…");
    cx.simulate_path_prompt_response(|_| Some(vec![outside.clone()]));
    cx.run_until_parked();
    assert_eq!(checkout(&app, cx), Some(outside));
    assert_eq!(draft(&app, cx), "Fix the parser");
    session.shutdown();
}

#[gpui::test]
fn a_project_chosen_while_connecting_stays_among_the_recent_ones(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());
    choose_menu_item(cx, "code-project-menu", "repo");
    app.update(cx, |app, cx| {
        app.flush_code(cx);
        // The next launch reads this account's file after connecting.
        app.coding.codex = Backend::default();
        cx.notify();
    });
    choose_menu_item(cx, "code-project-menu", "other");
    ready(&app, cx);
    app.update(cx, |app, _| {
        let recent = [folder.join("other"), folder.join("repo")];
        assert_eq!(app.coding.projects(), recent);
    });
    session.shutdown();
}

#[gpui::test]
fn the_default_folder_and_its_projects_work_at_once(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());
    for project in [None, None, Some("repo"), Some("other")] {
        if let Some(project) = project {
            choose_menu_item(cx, "code-project-menu", project);
        }
        cx.simulate_input("Fix the parser");
        click(cx, "code-send");
        let path = project.map_or(folder.clone(), |name| folder.join(name));
        let messages = sent(&app, cx);
        assert_eq!(messages.len(), 1, "{project:?}");
        assert_eq!(messages[0].0, path);
        click(cx, "code-new");
    }
    // Two agents in one Git checkout would overwrite each other.
    choose_menu_item(cx, "code-project-menu", "repo");
    cx.simulate_input("Fix it differently");
    click(cx, "code-send");
    assert!(sent(&app, cx).is_empty());
    assert_eq!(draft(&app, cx), "Fix it differently");
    app.update(cx, |app, _| {
        let notice = app.coding.current().notice.clone().unwrap();
        assert!(notice.contains("Another thread is editing this checkout"));
    });
    session.shutdown();
}

#[gpui::test]
fn menus_name_an_exact_model_and_never_a_default(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, _) = open_projects(cx, temp.path());
    let chosen = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        app.update(cx, |app, _| {
            let options = &app.coding.current().options;
            (options.model.clone(), options.effort.clone())
        })
    };
    // Nobody has chosen, so it is the one the CLI is set up to use.
    let default = (Some("codex-b".into()), Some("high".into()));
    assert_eq!(chosen(&app, cx), default);
    check_menu_selection(cx, "code-model", "codex-b");
    for missing in ["Codex default", "Refresh models"] {
        assert!(!menu_lists(cx, "code-model", missing), "{missing}");
    }
    open_settings(cx);
    check_menu_selection(cx, "code-default-model", "codex-b");
    assert!(!menu_lists(cx, "code-default-model", "Codex default"));
    choose_menu_item(cx, "code-default-model", "codex-a");
    click(cx, "code-panel-close");
    // A saved choice applies to the next thread, not to this one.
    assert_eq!(chosen(&app, cx), default);
    click(cx, "code-new");
    assert_eq!(chosen(&app, cx).0.as_deref(), Some("codex-a"));
    session.shutdown();
}

#[gpui::test]
fn the_composer_hint_shows_only_before_the_first_message(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, _) = open_projects(cx, temp.path());
    let hint = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            let draft = app.coding.current().draft.read(cx);
            draft.presentation().placeholder().to_string()
        })
    };
    let first = "Ask Codex to make a change or explain the code…";
    assert_eq!(hint(cx), first);
    // Git work on an empty chat isn't a message.
    app.update(cx, |app, cx| {
        app.coding.current_mut().repo.action = true;
        cx.notify();
    });
    assert_eq!(hint(cx), first);
    app.update(cx, |app, cx| {
        app.coding.current_mut().repo.action = false;
        cx.notify();
    });

    cx.simulate_input("Fix the parser");
    click(cx, "code-send");
    assert_eq!(sent(&app, cx).len(), 1);
    assert_eq!(hint(cx), "");
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let finished = Event::Thread(key, Update::Finished(None));
        app.coding.event(finished, cx);
        cx.notify();
    });
    assert_eq!(hint(cx), "");

    // Another chat starts with the hint, and the first one stays without it.
    cx.update(|window, cx| app.update(cx, |app, cx| app.new_thread(window, cx)));
    assert_eq!(hint(cx), first);
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_thread(0, window, cx)));
    assert_eq!(hint(cx), "");
    session.shutdown();
}

#[gpui::test]
fn a_missing_default_folder_does_not_displace_the_selected_project(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_projects(cx, temp.path());
    let outside = temp.path().join("Example").canonicalize().unwrap();
    choose_menu_item(cx, "code-project-menu", "Other folder…");
    cx.simulate_path_prompt_response(|_| Some(vec![outside.clone()]));
    cx.run_until_parked();
    cx.simulate_input("Fix the parser");
    click(cx, "code-send");
    assert_eq!(checkout(&app, cx).as_ref(), Some(&outside));

    fs::rename(&folder, temp.path().join("moved")).unwrap();
    click(cx, "code-new");
    assert_eq!(checkout(&app, cx), Some(outside));
    assert!(cx.debug_bounds("code-folder").is_none());
    session.shutdown();
}

#[gpui::test]
fn dictation_previews_then_replaces_the_selection_without_sending(cx: &mut gpui::TestAppContext) {
    use crate::ui::dictation::TestEvent;
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, _) = open_projects(cx, temp.path());
    cx.simulate_input("Fix this");
    cx.simulate_keystrokes("shift-left shift-left shift-left shift-left");
    click(cx, "code-dictate");
    let speech = app.read_with(cx, |app, _| app.speech_events());
    speech
        .try_send(TestEvent::Preview("the par".into()))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("dictation-preview").is_some());
    assert_eq!(draft(&app, cx), "Fix this");
    cx.simulate_keystrokes("enter");
    speech
        .try_send(TestEvent::Final("the parser".into()))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "Fix the parser");
    assert!(sent(&app, cx).is_empty());
    assert!(cx.debug_bounds("dictation-preview").is_none());
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(draft(&app, cx), "Fix this");

    click(cx, "code-dictate");
    let denied = app.read_with(cx, |app, _| app.speech_events());
    denied
        .try_send(TestEvent::Error("Microphone unavailable".into()))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("dictation-preview").is_none());
    assert_eq!(draft(&app, cx), "Fix this");

    // A new thread must never receive the first thread's late final event.
    click(cx, "code-dictate");
    let old = app.read_with(cx, |app, _| app.speech_events());
    click(cx, "dictation-insert");
    click(cx, "code-new");
    let _ = old.try_send(TestEvent::Final("stale".into()));
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "");
    assert!(sent(&app, cx).is_empty());
    session.shutdown();
}
