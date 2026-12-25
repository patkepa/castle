//! Chats that follow their agent into a worktree, on real repositories.
use super::{
    projects::{finish_turn, git, notice, open_work},
    review::{comment, comments},
    *,
};
use castle_runtime::coding::git::Status;
use std::path::PathBuf;

/// Opens `repo` and finishes a turn there. `repo-next` is its worktree.
fn open_repo<'a>(
    cx: &'a mut gpui::TestAppContext,
    root: &Path,
) -> (
    Entity<CastleApp>,
    &'a mut VisualTestContext,
    LibrarySession,
    PathBuf,
) {
    let (app, cx, session, folder) = open_work(cx, root);
    choose_menu_item(cx, "code-project-menu", "repo");
    finish_turn(cx, &app, "one");
    (app, cx, session, folder)
}

/// The runtime says that the selected thread's agent moved.
fn move_to(app: &Entity<CastleApp>, cx: &mut VisualTestContext, path: Option<&Path>) {
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let place = path.map(|path| Workspace::open(path).unwrap());
        let update = Update::Worktree(place);
        app.coding.event(Event::Thread(key, update), cx);
    });
    cx.run_until_parked();
}

fn event(app: &Entity<CastleApp>, cx: &mut VisualTestContext, update: Update) {
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        app.coding.event(Event::Thread(key, update), cx);
    });
    cx.run_until_parked();
}

fn opened(id: &str, history: Option<Vec<Turn>>) -> Update {
    Update::Opened {
        id: id.into(),
        model: "test".into(),
        history,
    }
}

fn checkout(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> PathBuf {
    app.update(cx, |app, _| {
        app.coding.current().checkout().unwrap().to_owned()
    })
}

fn status<T>(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&Status) -> T,
) -> T {
    app.update(cx, |app, _| {
        read(app.coding.current().repo.status.as_ref().unwrap())
    })
}

#[gpui::test]
fn a_chat_follows_its_agent_into_a_worktree(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let worktree = folder.join("repo-next");
    fs::write(worktree.join("done"), "text\n").unwrap();
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-m", "done"]);
    fs::write(worktree.join("file"), "edit\n").unwrap();
    assert_eq!(status(&app, cx, |s| s.branch.clone()), "main");
    click(cx, "code-changes");
    assert!(cx.debug_bounds("code-changes-since").is_none());

    move_to(&app, cx, Some(&worktree));
    assert_eq!(checkout(&app, cx), worktree);
    let (branch, paths) = status(&app, cx, |s| {
        let paths: Vec<_> = s.changes.iter().map(|c| c.path.clone()).collect();
        (s.branch.clone(), paths)
    });
    assert_eq!(branch, "next");
    assert_eq!(paths, ["done", "file"]);
    // Changes stays open and shows the other checkout's files.
    assert!(cx.debug_bounds("code-file-1").is_some());
    assert!(cx.debug_bounds("code-changes-since").is_some());

    // The conversation still belongs to the folder it started in.
    app.update(cx, |app, _| app.coding.commands.clear());
    cx.simulate_input("Go on");
    click(cx, "code-send");
    app.update(cx, |app, _| {
        let mut sent = app.coding.commands.iter();
        assert!(
            sent.any(|action| matches!(action, Action::Send { folder: to, .. }
            if to.path() == folder.join("repo")))
        );
    });
    move_to(&app, cx, None);
    assert_eq!(checkout(&app, cx), folder.join("repo"));
    assert_eq!(status(&app, cx, |s| s.branch.clone()), "main");
    session.shutdown();
}

#[gpui::test]
fn a_chat_in_a_worktree_leaves_its_project_free(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let busy = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        app.update(cx, |app, _| app.coding.current().busy())
    };
    cx.simulate_input("Go on");
    click(cx, "code-send");
    move_to(&app, cx, Some(&folder.join("repo-next")));
    assert!(busy(&app, cx));

    for (name, free) in [("repo-next", false), ("repo", true)] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_code_project(folder.join(name), None, window, cx);
            });
        });
        cx.simulate_input("Something else");
        click(cx, "code-send");
        assert_eq!(busy(&app, cx), free, "{name}");
        assert_eq!(notice(&app, cx).contains("Another thread"), !free);
    }
    session.shutdown();
}

#[gpui::test]
fn a_reopened_chat_and_its_forks_show_the_worktree_again(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let worktree = folder.join("repo-next");
    move_to(&app, cx, Some(&worktree));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.close_thread(window, cx);
            app.open_code_project(folder.join("repo"), None, window, cx);
            assert_eq!(app.coding.current().checkout(), Some(&*folder.join("repo")));
            app.resume_thread(Agent::Codex, "one", window, cx);
        });
    });
    event(&app, cx, opened("one", Some(vec![])));
    assert_eq!(checkout(&app, cx), worktree);
    assert_eq!(status(&app, cx, |s| s.branch.clone()), "next");

    cx.update(|window, cx| app.update(cx, |app, cx| app.fork_code(None, window, cx)));
    event(&app, cx, opened("two", Some(vec![])));
    assert_eq!(checkout(&app, cx), worktree);
    app.update(cx, |app, _| {
        let saved = &app.coding.codex.preferences.worktrees;
        assert_eq!(saved.get("one"), Some(&worktree));
        assert_eq!(saved.get("two"), Some(&worktree));
    });
    // A new thread starts over in the project.
    cx.update(|window, cx| app.update(cx, |app, cx| app.new_thread_here(window, cx)));
    assert_eq!(checkout(&app, cx), folder.join("repo"));
    session.shutdown();
}

#[gpui::test]
fn a_chat_returns_to_its_project_when_its_worktree_is_gone(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let (repo, worktree) = (folder.join("repo"), folder.join("repo-next"));
    let remove = ["worktree", "remove", "--force", worktree.to_str().unwrap()];
    move_to(&app, cx, Some(&worktree));
    git(&repo, &remove);
    event(&app, cx, Update::Finished(None));
    assert_eq!(checkout(&app, cx), repo);
    assert_eq!(status(&app, cx, |s| s.branch.clone()), "main");
    assert_eq!(notice(&app, cx), "");
    app.update(cx, |app, _| {
        assert!(app.coding.codex.preferences.worktrees.is_empty());
    });

    // An agent can also make it again in the same place.
    git(&repo, &["worktree", "add", "../repo-next", "next"]);
    move_to(&app, cx, Some(&worktree));
    git(&repo, &remove);
    git(&repo, &["worktree", "add", "../repo-next", "next"]);
    event(&app, cx, Update::Finished(None));
    assert_eq!(checkout(&app, cx), worktree);
    assert_eq!(status(&app, cx, |s| s.branch.clone()), "next");
    assert_eq!(notice(&app, cx), "");

    // Or it goes while the chat is closed.
    git(&repo, &remove);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.close_thread(window, cx);
            app.open_code_project(repo.clone(), None, window, cx);
            app.resume_thread(Agent::Codex, "one", window, cx);
        });
    });
    event(&app, cx, opened("one", Some(vec![])));
    assert_eq!(checkout(&app, cx), repo);
    session.shutdown();
}

#[gpui::test]
fn moving_keeps_a_comment_being_written(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    fs::write(folder.join("repo/file"), "base\nmore\n").unwrap();
    click(cx, "code-changes");
    comment(&app, cx, "file", (1, 2));
    cx.simulate_input("Half");
    move_to(&app, cx, Some(&folder.join("repo-next")));
    cx.simulate_input(" done");
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert_eq!(comments(&app, cx), ["Half done"]);
    session.shutdown();
}

#[gpui::test]
fn undo_covers_only_uncommitted_edits_in_a_worktree(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let worktree = folder.join("repo-next");
    for name in ["clean", "both"] {
        fs::write(worktree.join(name), "one\ntwo\n").unwrap();
    }
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-m", "more"]);
    // Only `both` is part of the worktree's own work.
    git(&folder.join("repo"), &["merge", "next"]);
    fs::write(worktree.join("both"), "first\ntwo\n").unwrap();
    git(&worktree, &["commit", "-am", "again"]);
    move_to(&app, cx, Some(&worktree));

    cx.simulate_input("Go on");
    click(cx, "code-send");
    fs::write(worktree.join("clean"), "one\nedit\n").unwrap();
    fs::write(worktree.join("both"), "first\nedit\n").unwrap();
    let diff = git(&worktree, &["diff", "HEAD"]);
    event(&app, cx, Update::Diff(diff));
    event(&app, cx, Update::Finished(None));
    click(cx, "code-changes");
    app.update(cx, |app, cx| {
        let thread = app.coding.current();
        assert_eq!(thread.repo.patches.len(), 2);
        assert!(!thread.can_undo("both"));
        assert!(thread.can_undo("clean"));
        app.undo_code("clean".into(), cx);
    });
    cx.run_until_parked();
    let text = |name| fs::read_to_string(worktree.join(name)).unwrap();
    assert_eq!(text("clean"), "one\ntwo\n");
    assert_eq!(text("both"), "first\nedit\n");
    session.shutdown();
}

#[gpui::test]
fn links_open_the_worktrees_file_before_the_projects(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let repo = folder.join("repo");
    git(
        &repo,
        &["worktree", "add", "-b", "x", ".claude/worktrees/x"],
    );
    let worktree = repo.join(".claude/worktrees/x");
    fs::write(worktree.join("file"), "in the worktree").unwrap();
    fs::write(repo.join("only-here"), "in the project").unwrap();
    move_to(&app, cx, Some(&worktree));
    for (path, text) in [
        ("file", "in the worktree"),
        // Steps name files by their path in the project.
        (".claude/worktrees/x/file", "in the worktree"),
        ("only-here", "in the project"),
    ] {
        app.update(cx, |app, cx| app.open_code_source(path.into(), None, cx));
        cx.run_until_parked();
        app.update(cx, |app, _| {
            let source = app.coding.current().repo.source.as_ref();
            assert_eq!(source.unwrap().lines[0], text, "{path}");
        });
    }
    session.shutdown();
}

#[gpui::test]
fn sending_notices_that_the_worktree_was_removed(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let (repo, worktree) = (folder.join("repo"), folder.join("repo-next"));
    move_to(&app, cx, Some(&worktree));
    let moved = app.update(cx, |app, _| app.coding.current().key());
    // Another chat works in the project meanwhile.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_project(repo.clone(), None, window, cx);
        });
    });
    cx.simulate_input("Something else");
    click(cx, "code-send");
    let other = app.update(cx, |app, _| {
        assert!(app.coding.current().busy());
        app.coding.commands.clear();
        app.coding.current().key()
    });
    git(
        &repo,
        &["worktree", "remove", "--force", worktree.to_str().unwrap()],
    );

    let select = |key: Key, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut threads = app.coding.threads.iter();
                let index = threads.position(|t| t.key() == key).unwrap();
                app.select_thread(index, window, cx);
            });
        });
        cx.run_until_parked();
    };
    select(moved, cx);
    cx.simulate_input("Go on");
    click(cx, "code-send");
    assert_eq!(checkout(&app, cx), repo);
    assert!(notice(&app, cx).contains("Another thread"));

    // Its CLI starts again, as it can still be in the folder that is gone.
    app.update(cx, |app, cx| {
        let done = Event::Thread(other, Update::Finished(None));
        app.coding.event(done, cx);
    });
    cx.run_until_parked();
    click(cx, "code-send");
    app.update(cx, |app, _| {
        let about = app
            .coding
            .commands
            .iter()
            .filter(|a| a.key() == Some(moved));
        let sent: Vec<_> = about.collect();
        assert!(
            matches!(&sent[..], [Action::Close(_), Action::Send { folder: to, .. }]
            if to.path() == repo),
            "{sent:?}"
        );
    });
    session.shutdown();
}

#[gpui::test]
fn returning_to_castle_shows_what_git_says_now(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    let (repo, worktree) = (folder.join("repo"), folder.join("repo-next"));
    let leave_and_return = |cx: &mut VisualTestContext, work: &dyn Fn()| {
        cx.deactivate_window();
        cx.run_until_parked();
        work();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    };
    let branch = |cx: &mut VisualTestContext| {
        app.update(cx, |app, _| app.coding.branch(app.coding.current()))
    };
    move_to(&app, cx, Some(&worktree));
    leave_and_return(cx, &|| {
        git(
            &repo,
            &["worktree", "remove", "--force", worktree.to_str().unwrap()],
        );
    });
    assert_eq!(checkout(&app, cx), repo);
    assert_eq!(branch(cx).as_deref(), Some("main"));
    leave_and_return(cx, &|| {
        git(&repo, &["switch", "-c", "later"]);
    });
    assert_eq!(branch(cx).as_deref(), Some("later"));
    session.shutdown();
}

#[gpui::test]
fn a_fork_from_an_earlier_message_starts_in_the_project(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = open_repo(cx, temp.path());
    move_to(&app, cx, Some(&folder.join("repo-next")));
    // The agent moved after this message, so the fork doesn't know about it.
    cx.update(|window, cx| app.update(cx, |app, cx| app.fork_code(Some(0), window, cx)));
    cx.run_until_parked();
    assert_eq!(checkout(&app, cx), folder.join("repo"));
    session.shutdown();
}
