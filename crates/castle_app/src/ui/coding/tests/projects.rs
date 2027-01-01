//! Grouping chats by project and removing worktrees, on real repositories.
use super::*;
use std::{path::PathBuf, process::Command};

pub(super) fn git(folder: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.org"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn repository(path: &Path) {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-b", "main"]);
    fs::write(path.join("file"), "base").unwrap();
    git(path, &["add", "."]);
    git(path, &["commit", "-m", "base"]);
}

/// A folder with `repo`, its worktree `repo-next`, and an unused `other`.
pub(super) fn default_folder(root: &Path) -> PathBuf {
    let folder = root.canonicalize().unwrap().join("work");
    repository(&folder.join("repo"));
    repository(&folder.join("other"));
    git(
        &folder.join("repo"),
        &["worktree", "add", "-b", "next", "../repo-next"],
    );
    folder
}

pub(super) fn open_work<'a>(
    cx: &'a mut gpui::TestAppContext,
    root: &Path,
) -> (
    Entity<CastleApp>,
    &'a mut VisualTestContext,
    LibrarySession,
    PathBuf,
) {
    let folder = default_folder(root);
    let (app, cx, session) = open_example(cx, root, |_| {});
    app.update(cx, |app, cx| {
        app.set_default_folder(Some(folder.clone()), cx)
    });
    cx.run_until_parked();
    (app, cx, session, folder)
}

/// Opens a chat right in a folder, as its recent projects do.
pub(super) fn open_chat(cx: &mut VisualTestContext, app: &Entity<CastleApp>, path: &Path) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_project(path.to_owned(), None, window, cx);
        });
    });
    cx.run_until_parked();
}

/// Sends a first message and lets the turn end.
pub(super) fn finish_turn(cx: &mut VisualTestContext, app: &Entity<CastleApp>, id: &str) -> Key {
    cx.simulate_input("Fix the parser");
    click(cx, "code-send");
    let key = app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let opened = Update::Opened {
            id: id.into(),
            model: "test".into(),
            history: None,
        };
        for update in [opened, Update::Finished(None)] {
            app.coding.event(Event::Thread(key, update), cx);
        }
        key
    });
    cx.run_until_parked();
    key
}

pub(super) fn notice(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    app.update(cx, |app, _| {
        app.coding.current().notice.clone().unwrap_or_default()
    })
}

#[gpui::test]
fn agent_status_distinguishes_requests_work_and_unread_results(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    app.update(cx, |app, cx| {
        let thread = app.coding.current_mut();
        thread.activity = Activity::Working;
        thread.update(Update::Approval(Approval {
            request: 1,
            title: "Allow this command?",
            detail: "make".into(),
            diff: false,
        }));
        assert_eq!(thread.status(cx), ("Approve", StatusTone::Waiting));
        assert_eq!(thread.going_on(cx).as_deref(), Some("Needs your approval"));
        assert_eq!(
            app.code_activity(),
            Some(("Input needed", StatusTone::Waiting))
        );
        app.coding.current_mut().update(Update::Resolved(1));
        assert_eq!(app.code_activity(), Some(("Working", StatusTone::Progress)));
        for (error, tone, label) in [
            (
                Some("Error".into()),
                StatusTone::Danger,
                "Failed, not read yet",
            ),
            (None, StatusTone::Success, "Finished, not read yet"),
        ] {
            let thread = app.coding.current_mut();
            thread.update(Update::Finished(error));
            thread.unread = true;
            assert_eq!(thread.status(cx), ("Unread", tone));
            assert_eq!(thread.going_on(cx).as_deref(), Some(label));
            assert_eq!(app.code_activity(), Some(("New result", tone)));
        }
    });
    session.shutdown();
}

#[gpui::test]
fn worktrees_and_their_agents_share_one_project_that_collapses(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    choose_menu_item(cx, "code-project-menu", "repo");
    let first = finish_turn(cx, &app, "one");
    open_chat(cx, &app, &folder.join("repo-next"));
    cx.simulate_input("Try another way");
    click(cx, "code-send");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert_eq!(
            coding.current().checkout(),
            Some(&*folder.join("repo-next"))
        );
        let groups = coding.groups().projects;
        let repo = groups
            .iter()
            .find(|group| group.path == folder.join("repo"))
            .unwrap();
        assert_eq!(repo.threads.len(), 2);
        let key = coding.current().key();
        let approval = Update::Approval(Approval {
            request: 1,
            title: "Allow this command?",
            detail: "make".into(),
            diff: false,
        });
        coding.event(Event::Thread(key, approval), cx);
        assert_ne!(key, first);
    });
    assert!(cx.debug_bounds("code-project-repo-next").is_none());
    let rows = ["code-thread-0", "code-thread-1"];
    assert!(cx.debug_bounds("code-project-status").is_none());
    click(cx, "code-project-repo");
    assert!(rows.iter().all(|row| cx.debug_bounds(row).is_none()));
    // The hidden agent can still ask for approval.
    assert!(cx.debug_bounds("code-project-status").is_some());
    // The choice survives a restart.
    app.update(cx, |app, cx| {
        app.coding.projects = Default::default();
        app.load_code_projects();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(rows.iter().all(|row| cx.debug_bounds(row).is_none()));
    click(cx, "code-project-repo");
    assert!(rows.iter().all(|row| cx.debug_bounds(row).is_some()));
    session.shutdown();
}

#[gpui::test]
fn leaving_a_blank_thread_closes_it_and_keeps_the_selected_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.simulate_input("Keep this draft");
    let draft = app.update(cx, |app, _| app.coding.current().key());
    cx.simulate_keystrokes("cmd-shift-n");
    let blank = app.update(cx, |app, _| app.coding.current().key());
    assert_ne!(blank, draft);
    cx.simulate_keystrokes("shift-down");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let coding = &app.coding;
        assert_eq!(coding.threads.len(), 1);
        assert_eq!(coding.current().key(), draft);
        assert_eq!(coding.current().draft.read(cx).value(), "Keep this draft");
        assert!(
            coding
                .commands
                .iter()
                .any(|a| matches!(a, Action::Close(key) if *key == blank))
        );
    });
    cx.simulate_keystrokes("cmd-shift-n cmd-shift-n");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(app.coding.threads.len(), 2);
        assert_eq!(app.coding.selected, 1);
    });
    click(cx, "code-thread-0");
    app.update(cx, |app, _| assert_eq!(app.coding.threads.len(), 1));
    session.shutdown();
}

#[gpui::test]
fn shift_arrows_cycle_open_chats_in_sidebar_order(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    finish_turn(cx, &app, "pinned");
    click(cx, "code-pin");
    open_chat(cx, &app, &folder.join("repo"));
    cx.simulate_input("Keep this draft");
    open_chat(cx, &app, &folder.join("other"));
    cx.simulate_input("Another draft");
    open_chat(cx, &app, &folder.join("repo-next"));

    cx.simulate_input("Newest draft");

    // Pinned (0), other (2), then repo with its newest chat first (3, 1).
    let step = |cx: &mut VisualTestContext, keys: &str, expected: usize| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        cx.update(|window, cx| {
            let coding = &app.read(cx).coding;
            assert_eq!(coding.selected, expected, "{keys}");
            assert!(coding.current().draft.focus_handle(cx).is_focused(window));
        });
    };
    click(cx, "code-page");
    step(cx, "shift-down", 1);
    step(cx, "shift-right", 0);
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    step(cx, "shift-up", 1);
    step(cx, "shift-up", 3);
    step(cx, "f6 shift-up", 2);
    step(cx, "shift-up", 0);
    step(cx, "f6 shift-right", 2);
    step(cx, "shift-down", 3);

    click(cx, "code-pinned");
    assert!(cx.debug_bounds("code-thread-0").is_none());
    click(cx, "code-thread-1");
    step(cx, "shift-down", 2);
    click(cx, "code-pinned");
    click(cx, "code-project-other");
    click(cx, "code-thread-0");
    step(cx, "shift-down", 3);
    step(cx, "shift-right", 1);
    step(cx, "shift-up", 3);
    step(cx, "shift-up", 0);
    step(cx, "shift-up", 1);
    // Shift+arrows still select text inside a draft.
    step(cx, "left shift-right", 1);
    app.update(cx, |app, cx| {
        let draft = app.coding.current().draft.read(cx);
        assert_eq!(draft.value(), "Keep this draft");
        assert_eq!(draft.selected_range(), 14..15);
    });
    step(cx, "shift-down", 1);

    // A selected project header takes the place of its hidden chat.
    click(cx, "code-project-repo");
    step(cx, "f6 shift-down", 0);
    session.shutdown();
}

#[gpui::test]
fn cycling_chats_reveals_the_selected_sidebar_row(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let scroll = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            for _ in 0..30 {
                app.coding
                    .current_mut()
                    .set_draft("Draft".into(), window, cx);
                app.new_thread_here(window, cx);
            }
            app.coding
                .current_mut()
                .set_draft("Draft".into(), window, cx);
            app.select_thread(1, window, cx);
            app.focus_regions.sidebar_scroll.clone()
        })
    });
    cx.run_until_parked();
    assert!(scroll.max_offset().y > px(0.));
    for (keys, row) in [
        ("shift-down", "code-thread-0"),
        ("shift-right", "code-thread-30"),
        ("shift-up", "code-thread-0"),
    ] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        let bounds = cx.debug_bounds(row).unwrap();
        assert!(bounds.top() >= scroll.bounds().top(), "{row}");
        assert!(bounds.bottom() <= scroll.bounds().bottom(), "{row}");
    }
    session.shutdown();
}

#[gpui::test]
fn the_sidebar_lists_only_chats(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    // Git knows two more projects and a worktree, but no chat is in them.
    app.update(cx, |app, _| {
        assert_eq!(app.coding.projects.list.len(), 3);
        assert_eq!(app.coding.groups().projects.len(), 1);
    });
    assert!(cx.debug_bounds("code-project-Example").is_some());
    assert!(cx.debug_bounds("code-project-repo").is_none());

    choose_menu_item(cx, "code-project-menu", "repo");
    finish_turn(cx, &app, "one");
    let shown = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        app.update(cx, |app, _| {
            let groups = app.coding.groups().projects;
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].path, folder.join("repo"));
            assert_eq!(groups[0].threads, [0]);
            app.coding.branch(app.coding.current()).unwrap()
        })
    };
    assert_eq!(shown(&app, cx), "main");
    assert!(cx.debug_bounds("code-thread-worktree-0").is_none());
    assert!(cx.debug_bounds("code-worktree").is_none());

    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let place = Workspace::open(&folder.join("repo-next")).unwrap();
        let update = Update::Worktree(Some(place));
        app.coding.event(Event::Thread(key, update), cx);
    });
    cx.run_until_parked();
    assert_eq!(shown(&app, cx), "next");
    assert!(cx.debug_bounds("code-thread-worktree-0").is_some());
    assert!(cx.debug_bounds("code-worktree").is_some());
    session.shutdown();
}

#[gpui::test]
fn removing_a_worktree_keeps_the_chat_that_moved_there(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    let worktree = folder.join("repo-next");
    choose_menu_item(cx, "code-project-menu", "repo");
    let key = finish_turn(cx, &app, "one");
    app.update(cx, |app, cx| {
        let update = Update::Worktree(Some(Workspace::open(&worktree).unwrap()));
        app.coding.event(Event::Thread(key, update), cx);
        app.coding.commands.clear();
    });
    cx.run_until_parked();
    choose_menu_item(cx, "code-thread-menu-0", "Remove worktree…");
    cx.simulate_prompt_answer("Remove worktree");
    cx.run_until_parked();
    assert!(!worktree.exists());
    app.update(cx, |app, _| {
        let thread = app.coding.current();
        assert_eq!((thread.key(), thread.id.as_deref()), (key, Some("one")));
        assert_eq!(thread.turns.len(), 1);
        assert_eq!(thread.checkout(), Some(&*folder.join("repo")));
        assert!(!thread.repo.action);
        // The next message starts the CLI again, outside the deleted folder.
        let closed = |action: &Action| matches!(action, Action::Close(k) if *k == key);
        assert!(app.coding.commands.iter().any(closed));
    });
    session.shutdown();
}

#[gpui::test]
fn a_worktree_stays_while_a_chat_that_started_there_works_elsewhere(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    let worktree = folder.join("repo-next");
    open_chat(cx, &app, &worktree);
    finish_turn(cx, &app, "one");
    cx.simulate_input("Go on");
    click(cx, "code-send");
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let update = Update::Worktree(Some(Workspace::open(&folder.join("repo")).unwrap()));
        app.coding.event(Event::Thread(key, update), cx);
        assert_eq!(app.coding.current().checkout(), Some(&*folder.join("repo")));
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.remove_checkout(worktree.clone(), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(notice(&app, cx).contains("Stop it first"));
    session.shutdown();
}

#[gpui::test]
fn old_archived_worktrees_are_ignored(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    let file = temp.path().join("cache/code/projects.json");
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    saved["archived"] = serde_json::json!([folder.join("repo-next")]);
    fs::write(&file, saved.to_string()).unwrap();
    app.update(cx, |app, cx| {
        app.coding.projects = Default::default();
        app.load_code_projects();
        cx.notify();
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(app.coding.projects.saved.folder.as_ref(), Some(&folder));
        assert!(app.coding.projects.error.is_none());
    });
    assert!(cx.debug_bounds("code-archived").is_none());
    session.shutdown();
}

#[gpui::test]
fn removing_a_worktree_asks_before_losing_work_and_keeps_the_branch(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    let worktree = folder.join("repo-next");
    open_chat(cx, &app, &worktree);
    cx.simulate_input("Fix the parser");
    click(cx, "code-send");
    choose_menu_item(cx, "code-thread-menu-0", "Remove worktree…");
    assert!(!cx.has_pending_prompt());
    assert!(notice(&app, cx).contains("Stop it first"));
    let key = app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
        key
    });
    fs::write(worktree.join("new"), "work").unwrap();

    choose_menu_item(cx, "code-thread-menu-0", "Remove worktree…");
    let (title, detail) = cx.pending_prompt().unwrap();
    assert_eq!(title, "Remove the worktree repo-next?");
    assert!(detail.starts_with("1 uncommitted change will be lost."));
    assert!(detail.contains("The branch next stays."));
    app.update(cx, |app, _| {
        let thread = app.coding.threads.iter().find(|t| t.key() == key).unwrap();
        assert!(thread.repo.action, "nothing can start while it is removed");
    });
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(worktree.join("new").exists());

    // Work that arrives after the question is not covered by the answer.
    choose_menu_item(cx, "code-thread-menu-0", "Remove worktree…");
    fs::write(worktree.join("later"), "work").unwrap();
    cx.simulate_prompt_answer("Discard work and remove");
    cx.run_until_parked();
    assert!(worktree.join("later").exists());
    assert!(notice(&app, cx).contains("Nothing was removed"));

    choose_menu_item(cx, "code-thread-menu-0", "Remove worktree…");
    cx.simulate_prompt_answer("Discard work and remove");
    cx.run_until_parked();
    assert!(!worktree.exists());
    assert!(folder.join("repo/file").exists());
    assert!(git(&folder.join("repo"), &["branch", "--list", "next"]).contains("next"));
    app.update(cx, |app, _| {
        assert!(app.coding.threads.iter().all(|t| t.key() != key));
        assert!(!app.coding.projects().contains(&worktree));
        assert!(app.coding.projects.removing.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn only_linked_worktrees_offer_removal(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    choose_menu_item(cx, "code-project-menu", "repo");
    finish_turn(cx, &app, "one");
    open_chat(cx, &app, &folder.join("repo-next"));
    finish_turn(cx, &app, "two");
    for (menu, linked) in [("code-thread-menu-0", false), ("code-thread-menu-1", true)] {
        click(cx, menu);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("Archive thread").is_some());
            assert!(menu.try_find_by_label("Archive worktree").is_none());
            let remove = menu.try_find_by_label("Remove worktree…");
            assert_eq!(remove.is_some(), linked);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
    session.shutdown();
}

#[gpui::test]
fn command_w_archives_the_selected_thread_and_protects_drafts(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    cx.update(|_, cx| crate::ui::app_menu::install(cx));
    choose_menu_item(cx, "code-project-menu", "repo");
    finish_turn(cx, &app, "first");
    open_chat(cx, &app, &folder.join("other"));
    finish_turn(cx, &app, "second");
    open_chat(cx, &app, &folder.join("repo-next"));
    let key = finish_turn(cx, &app, "one");
    cx.simulate_input("Unsent draft");
    cx.simulate_keystrokes("cmd-w");
    cx.run_until_parked();
    app.read_with(cx, |app, cx| {
        let thread = app.coding.current();
        assert_eq!(thread.draft.read(cx).value().to_string(), "Unsent draft");
        assert!(!thread.busy());
    });
    cx.simulate_keystrokes("cmd-a backspace cmd-w");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Archive(k)) if k == key));
        app.coding.event(Event::Thread(key, Update::Archived), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let coding = &app.read(cx).coding;
        assert_eq!(coding.selected, 0);
        assert!(coding.current().draft.focus_handle(cx).is_focused(window));
    });
    cx.simulate_keystrokes("shift-down");
    cx.run_until_parked();
    app.read_with(cx, |app, _| assert_eq!(app.coding.selected, 1));
    session.shutdown();
}

#[gpui::test]
fn hover_archive_targets_the_done_thread_without_selecting_it(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    choose_menu_item(cx, "code-project-menu", "repo");
    let key = finish_turn(cx, &app, "one");
    // Read the result even when the test window is inactive.
    click(cx, "code-thread-0");
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().status(cx).0, "Done")
    });
    open_chat(cx, &app, &folder.join("repo-next"));
    app.update(cx, |app, _| assert_eq!(app.coding.selected, 1));
    assert!(cx.debug_bounds("code-thread-archive-1").is_none());
    let row = cx.debug_bounds("code-thread-0").unwrap();
    cx.simulate_mouse_move(row.center(), None, Modifiers::default());
    click(cx, "code-thread-archive-0");
    app.update(cx, |app, _| {
        assert_eq!(app.coding.selected, 1);
        assert!(matches!(app.coding.commands.pop(), Some(Action::Archive(k)) if k == key));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-thread-archive-0").is_none());
    session.shutdown();
}

#[gpui::test]
fn an_archived_thread_can_be_restored_and_opens_again(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, _) = open_work(cx, temp.path());
    choose_menu_item(cx, "code-project-menu", "repo");
    let key = finish_turn(cx, &app, "one");
    choose_menu_item(cx, "code-thread-menu-0", "Archive thread");
    app.update(cx, |app, cx| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Archive(k)) if k == key));
        app.coding.event(Event::Thread(key, Update::Archived), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.coding.threads.iter().all(|t| t.key() != key));
        let archived = &app.coding.codex.preferences.archived;
        assert_eq!(archived[0].title, "Fix the parser");
    });
    click(cx, "code-archived");
    click(cx, "code-archived-thread-0");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        let restores =
            |action: &Action| matches!(action, Action::Unarchive { id, .. } if id == "one");
        assert!(coding.commands.iter().any(restores));
        // It stays archived until the CLI has it back.
        assert_eq!(coding.codex.preferences.archived.len(), 1);
        coding.event(Event::Unarchived("one".into()), cx);
        assert!(coding.codex.preferences.archived.is_empty());
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let thread = app.coding.current();
        assert_eq!(thread.id.as_deref(), Some("one"));
        assert_eq!(thread.title(), "Fix the parser");
        assert!(matches!(
            app.coding.commands.last(),
            Some(Action::Resume { id, .. }) if id == "one"
        ));
    });
    session.shutdown();
}

#[gpui::test]
fn settings_choose_the_default_folder_and_list_its_projects(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let folder = default_folder(temp.path());
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let listed = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        app.update(cx, |app, _| {
            let projects = app.coding.projects.list.iter();
            projects
                .map(|project| project.path.clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(!listed(&app, cx).contains(&folder.join("repo")));
    cx.simulate_resize(size(px(1150.), px(1400.)));
    open_settings(cx);
    click(cx, "code-choose-default-folder");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![folder.clone()])
    });
    cx.run_until_parked();
    assert!(listed(&app, cx).contains(&folder.join("repo")));
    let saved = fs::read_to_string(temp.path().join("cache/code/projects.json")).unwrap();
    assert!(saved.contains(folder.to_str().unwrap()));
    click(cx, "code-panel-close");

    // Neither repository has been opened here yet, so the list offers both.
    choose_menu_item(cx, "code-thread-menu-0", "Projects…");
    click(cx, "code-default-folder-project-0");
    app.update(cx, |app, _| {
        let thread = app.coding.current();
        assert_eq!(thread.checkout(), Some(&*folder.join("other")));
    });
    assert!(cx.debug_bounds("code-project-other").is_some());

    open_settings(cx);
    click(cx, "code-clear-default-folder");
    assert!(!listed(&app, cx).contains(&folder.join("repo")));
    assert!(cx.debug_bounds("code-project-other").is_some());
    session.shutdown();
}

#[gpui::test]
fn project_title_browses_the_selected_checkout_without_collapsing_chats(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    open_chat(cx, &app, &folder.join("repo-next"));
    let src = folder.join("repo-next/src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("main.rs"), "fn main() {}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(temp.path(), src.join("outside")).unwrap();
    click(cx, "browse-project-repo");
    assert!(cx.debug_bounds("project-file-.git").is_none());
    click(cx, "project-file-src");
    assert!(cx.debug_bounds("project-file-src/outside").is_none());
    click(cx, "project-file-src/main.rs");
    assert!(cx.debug_bounds("code-source").is_some());
    click(cx, "project-parent");
    assert!(cx.debug_bounds("project-file-src").is_some());
    click(cx, "project-files-close");
    assert!(cx.debug_bounds("project-file-src").is_none());
    session.shutdown();
}
