use super::projects::{git, notice};
use super::*;

fn review_repo(root: &Path) {
    git(root, &["init", "-b", "main"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["checkout", "-b", "feature"]);
    git(root, &["branch", "release/next"]);
    git(root, &["update-ref", "refs/remotes/origin/stable", "HEAD"]);
}

#[gpui::test]
fn slash_offers_only_review_and_commit_and_tab_never_sends(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("/");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-0").is_some());
    assert!(cx.debug_bounds("code-suggestion-1").is_some());
    assert!(cx.debug_bounds("code-suggestion-2").is_none());
    cx.simulate_keystrokes("down tab");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/commit");
    assert!(cx.debug_bounds("code-suggestions").is_none());
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    fs::write(temp.path().join("Example/file"), "edit").unwrap();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let Some(Action::Send { prompt, folder, .. }) = app.coding.commands.pop() else {
            panic!("expected a local commit request")
        };
        assert!(prompt.contains("local Git commit"));
        assert!(prompt.contains(folder.path().to_str().unwrap()));
        assert!(prompt.contains("Do not push"));
        assert_eq!(app.coding.current().turns[0].prompt, "/commit");
        assert!(app.coding.commands.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn tab_completes_review_then_a_filtered_branch_before_sending(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("/rev");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-1").is_none());
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/review ");
    assert!(cx.debug_bounds("code-suggestion-1").is_some());
    cx.simulate_input("next");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/review release/next");
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(draft(&app, cx).is_empty());
    app.update(cx, |app, _| {
        let Some(Action::Review {
            key,
            folder,
            target,
            ..
        }) = app.coding.commands.pop()
        else {
            panic!("expected a review")
        };
        assert_eq!(key, app.coding.current().key());
        assert_eq!(target.checkout.path(), folder.path());
        assert_eq!(target.branch, "release/next");
        assert!(app.coding.commands.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn return_opens_review_and_clicking_a_remote_branch_runs_it(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("/review");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/review ");
    cx.simulate_input("stable");
    click(cx, "code-suggestion-0");
    app.update(cx, |app, _| {
        assert!(matches!(app.coding.commands.pop(),
            Some(Action::Review { target, .. }) if target.branch == "origin/stable"));
    });
    session.shutdown();
}

fn type_query(app: &Entity<CastleApp>, cx: &mut VisualTestContext, text: &str, query: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert!(matches!(
            coding.commands.pop(),
            Some(Action::Files { query: q, .. }) if q == query
        ));
        coding.commands.clear();
        let key = coding.current().key();
        let root = coding.current().folder.as_ref().unwrap().path().to_owned();
        let files = vec![root.join("src/lib.rs"), root.join("src/library.rs")];
        coding.event(Event::Thread(key, Update::Files(query.into(), files)), cx);
    });
    cx.run_until_parked();
}

fn attached(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Vec<String> {
    app.update(cx, |app, _| {
        let attachments = &app.coding.current().options.attachments;
        attachments.iter().map(actions::attachment_label).collect()
    })
}

fn draft(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    app.update(cx, |app, cx| {
        app.coding.current().draft.read(cx).value().to_string()
    })
}

#[gpui::test]
fn review_rechecks_the_chosen_branch_and_never_sends_a_missing_one(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("/review release/");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    git(
        &temp.path().join("Example"),
        &["branch", "-d", "release/next"],
    );
    click(cx, "code-send");
    assert_eq!(draft(&app, cx), "/review release/next");
    assert!(notice(&app, cx).contains("Branch unavailable"));
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    session.shutdown();
}

#[gpui::test]
fn commit_requires_explicit_send_and_checks_for_uncommitted_work(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("/co");
    click(cx, "code-suggestion-0");
    assert_eq!(draft(&app, cx), "/commit");
    assert!(notice(&app, cx).is_empty());
    click(cx, "code-send");
    assert!(notice(&app, cx).contains("No local changes"));
    assert_eq!(draft(&app, cx), "/commit");
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    session.shutdown();
}

#[gpui::test]
fn reviewing_with_return_keeps_attachments_out_of_the_request(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    app.update(cx, |app, _| {
        let t = app.coding.current_mut();
        let path = t.folder.as_ref().unwrap().path().join("notes/plan.md");
        t.options.attachments.push(Attachment::Path(path));
    });
    cx.simulate_input("/");
    cx.simulate_keystrokes("enter enter");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["plan.md"]);
    app.update(cx, |app, _| {
        let Some(Action::Review {
            target, options, ..
        }) = app.coding.commands.pop()
        else {
            panic!("expected a review")
        };
        assert_eq!(target.branch, "main");
        assert!(options.attachments.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn git_commands_cannot_be_queued_or_steered_into_a_running_turn(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("Do some work");
    click(cx, "code-send");
    app.update(cx, |app, _| app.coding.commands.clear());
    cx.simulate_input("/commit");
    click(cx, "code-queue");
    assert!(notice(&app, cx).contains("Wait for this turn"));
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("/review main");
    click(cx, "code-steer");
    assert_eq!(draft(&app, cx), "/review main");
    app.update(cx, |app, _| {
        assert!(app.coding.commands.is_empty());
        assert!(app.coding.current().queue.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn slash_suggestions_dismiss_and_leave_paths_in_messages_untouched(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("/");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/");
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_input("tmp/file and /rev");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(matches!(app.coding.commands.pop(),
            Some(Action::Send { prompt, .. }) if prompt == "/tmp/file and /rev"));
    });
    session.shutdown();
}

#[gpui::test]
fn return_attaches_the_highlighted_file_instead_of_sending(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    type_query(&app, cx, "Explain @lib", "lib");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["library.rs"]);
    assert_eq!(draft(&app, cx), "Explain ");
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));

    // The list has closed, so Return sends again.
    cx.simulate_input("briefly");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send { prompt, .. }) if prompt == "Explain briefly"
        ));
    });
    session.shutdown();
}

#[gpui::test]
fn tab_completes_the_word_at_the_cursor(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input(" before the tests");
    cx.simulate_keystrokes("cmd-left");
    type_query(&app, cx, "Read @lib", "lib");
    // Up from the first choice wraps to the last.
    cx.simulate_keystrokes("up tab");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["library.rs"]);
    assert_eq!(draft(&app, cx), "Read  before the tests");
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().draft.read(cx).cursor(), "Read ".len());
    });
    session.shutdown();
}

#[gpui::test]
fn escape_closes_suggestions_before_the_panel(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    type_query(&app, cx, "Ask @lib", "lib");
    assert!(cx.debug_bounds("code-suggestions").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(attached(&app, cx).is_empty());
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send { prompt, .. }) if prompt == "Ask @lib"
        ));
    });
    session.shutdown();
}

#[gpui::test]
fn return_attaches_a_skill(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, _| {
        app.coding.current_mut().skills = vec![
            ("format".into(), "/skills/format".into()),
            ("review".into(), "/skills/review".into()),
        ];
    });
    cx.simulate_input("Use $rev");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(attached(&app, cx), ["$review"]);
    assert_eq!(draft(&app, cx), "Use ");
    session.shutdown();
}

#[gpui::test]
fn recalling_a_prompt_does_not_reopen_suggestions(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, _| {
        let t = app.coding.current_mut();
        t.skills = vec![("review".into(), "/skills/review/SKILL.md".into())];
        for prompt in ["First", "Run $rev"] {
            t.turns.push(Turn {
                prompt: prompt.into(),
                ..Default::default()
            });
        }
    });
    cx.simulate_input("a");
    cx.simulate_keystrokes("backspace up");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "Run $rev");
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "First");
    session.shutdown();
}
