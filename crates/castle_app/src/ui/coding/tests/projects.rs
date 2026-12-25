//! Grouping, archiving and removing worktrees, on real repositories.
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
fn worktrees_and_their_agents_share_one_project_that_collapses(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    // A repository without worktrees or threads waits in the project list.
    assert!(cx.debug_bounds("code-project-repo").is_some());
    assert!(cx.debug_bounds("code-project-other").is_none());
    assert!(cx.debug_bounds("code-project-repo-next").is_none());
    click(cx, "code-checkout-repo");
    let first = finish_turn(cx, &app, "one");
    click(cx, "code-checkout-repo-next");
    cx.simulate_input("Try another way");
    click(cx, "code-send");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert_eq!(
            coding.current().checkout(),
            Some(&*folder.join("repo-next"))
        );
        let groups = coding.groups();
        let repo = groups
            .iter()
            .find(|group| group.path == folder.join("repo"))
            .unwrap();
        assert_eq!(repo.entries.len(), 2);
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
    assert!(cx.debug_bounds("code-checkout-repo-next").is_none());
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
fn an_archived_worktree_stays_on_disk_and_can_come_back(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    let worktree = folder.join("repo-next");
    click(cx, "code-checkout-repo-next");
    let key = finish_turn(cx, &app, "one");
    cx.simulate_input("Unsent");
    choose_menu_item(cx, "code-thread-menu-0", "Archive worktree");
    assert!(notice(&app, cx).contains("unsent message"));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let thread = app.coding.current_mut();
            thread.set_draft(String::new(), window, cx);
        });
    });
    choose_menu_item(cx, "code-thread-menu-0", "Archive worktree");
    app.update(cx, |app, _| {
        assert!(app.coding.threads.iter().all(|t| t.key() != key));
        let closed = |action: &Action| matches!(action, Action::Close(k) if *k == key);
        assert!(app.coding.commands.iter().any(closed));
    });
    assert!(worktree.join("file").exists());
    assert!(cx.debug_bounds("code-checkout-repo-next").is_none());
    assert!(cx.debug_bounds("code-archived-repo-next").is_none());
    click(cx, "code-archived");
    click(cx, "code-archived-repo-next");
    assert!(cx.debug_bounds("code-checkout-repo-next").is_some());
    assert!(cx.debug_bounds("code-archived").is_none());

    // Opening an archived worktree some other way also brings it back.
    choose_menu_item(cx, "code-checkout-menu-repo-next", "Archive");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_project(worktree.clone(), None, window, cx);
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-archived").is_none());

    // One deleted without Castle has nothing left to restore.
    click(cx, "code-checkout-repo");
    choose_menu_item(cx, "code-checkout-menu-repo-next", "Archive");
    git(
        &folder.join("repo"),
        &["worktree", "remove", worktree.to_str().unwrap()],
    );
    app.update(cx, |app, cx| {
        app.coding.projects.refresh = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-archived").is_none());
    session.shutdown();
}

#[gpui::test]
fn removing_a_worktree_asks_before_losing_work_and_keeps_the_branch(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_work(cx, temp.path());
    let worktree = folder.join("repo-next");
    click(cx, "code-checkout-repo-next");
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
    assert!(cx.debug_bounds("code-checkout-repo-next").is_none());
    session.shutdown();
}

#[gpui::test]
fn only_linked_worktrees_offer_removal(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (_, cx, session, _) = open_work(cx, temp.path());
    for (menu, linked) in [
        ("code-checkout-menu-repo", false),
        ("code-checkout-menu-repo-next", true),
    ] {
        click(cx, menu);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("New thread").is_some());
            let remove = menu.try_find_by_label("Remove worktree…");
            assert_eq!(remove.is_some(), linked);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
    session.shutdown();
}

#[gpui::test]
fn an_archived_thread_can_be_restored_and_opens_again(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, _) = open_work(cx, temp.path());
    click(cx, "code-checkout-repo");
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
    assert!(cx.debug_bounds("code-project-repo").is_none());
    cx.simulate_resize(size(px(1150.), px(1400.)));
    open_settings(cx);
    click(cx, "code-choose-default-folder");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![folder.clone()])
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-project-repo").is_some());
    let saved = fs::read_to_string(temp.path().join("cache/code/projects.json")).unwrap();
    assert!(saved.contains(folder.to_str().unwrap()));
    click(cx, "code-panel-close");

    // Neither repository has been opened here yet, so the list offers both.
    choose_menu_item(cx, "code-menu", "Projects…");
    click(cx, "code-default-folder-project-0");
    app.update(cx, |app, _| {
        let thread = app.coding.current();
        assert_eq!(thread.checkout(), Some(&*folder.join("other")));
    });
    assert!(cx.debug_bounds("code-project-other").is_some());

    open_settings(cx);
    click(cx, "code-clear-default-folder");
    assert!(cx.debug_bounds("code-project-repo").is_none());
    assert!(cx.debug_bounds("code-project-other").is_some());
    session.shutdown();
}
