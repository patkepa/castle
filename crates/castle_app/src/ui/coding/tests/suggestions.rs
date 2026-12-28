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
fn slash_offers_git_and_settings_commands_and_tab_never_sends(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), review_repo);
    cx.simulate_input("/");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-0").is_some());
    assert!(cx.debug_bounds("code-suggestion-1").is_some());
    assert!(cx.debug_bounds("code-suggestion-2").is_some());
    assert!(cx.debug_bounds("code-suggestion-3").is_some());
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
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-0").is_some());
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_input(query);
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

fn reasoning_model(id: &str) -> Model {
    Model {
        id: id.into(),
        efforts: vec!["low".into(), "xhigh".into(), "high".into()],
        default_effort: "low".into(),
        ..Default::default()
    }
}

#[gpui::test]
fn tab_completes_model_and_effort_and_return_applies_them_to_the_thread(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, cx| {
        // The exact ID comes after a longer match in the CLI catalog.
        app.coding.event(
            Event::Models(vec![
                reasoning_model("test"),
                reasoning_model("pro-large"),
                reasoning_model("pro"),
            ]),
            cx,
        );
        let t = app.coding.current_mut();
        let file = t.folder.as_ref().unwrap().path().join("notes/plan.md");
        t.options.attachments.push(Attachment::Path(file));
    });
    cx.simulate_input("/mod");
    cx.simulate_keystrokes("tab");
    assert_eq!(draft(&app, cx), "/model ");
    cx.simulate_input("pro");
    cx.simulate_keystrokes("tab");
    assert_eq!(draft(&app, cx), "/model pro");
    app.update(cx, |app, _| {
        assert_eq!(app.coding.current().options.model.as_deref(), Some("test"));
        assert!(app.coding.commands.is_empty());
    });
    cx.simulate_keystrokes("enter");
    assert!(draft(&app, cx).is_empty());
    cx.simulate_input("/eff");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/effort ");
    assert!(cx.debug_bounds("code-suggestion-2").is_some());
    cx.simulate_input("h");
    cx.simulate_keystrokes("tab");
    assert_eq!(draft(&app, cx), "/effort high");
    app.update(cx, |app, _| {
        let t = app.coding.current();
        assert_eq!(t.options.model.as_deref(), Some("pro"));
        assert_eq!(t.options.effort.as_deref(), Some("low"));
        assert!(t.turns.is_empty() && app.coding.commands.is_empty());
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(attached(&app, cx), ["plan.md"]);
    assert!(draft(&app, cx).is_empty());
    // Reselecting the same model with Send keeps a valid effort.
    cx.simulate_input("/model pro");
    click(cx, "code-send");
    cx.simulate_input("Read this");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(app.coding.commands.len(), 1);
        let Some(Action::Send {
            prompt, options, ..
        }) = app.coding.commands.pop()
        else {
            panic!("expected exactly one message")
        };
        assert_eq!(prompt, "Read this");
        assert_eq!(options.model.as_deref(), Some("pro"));
        assert_eq!(options.effort.as_deref(), Some("high"));
        assert_eq!(options.attachments.len(), 1);
        let defaults = app.coding.codex.preferences.defaults.options();
        assert!(defaults.model.is_none() && defaults.effort.is_none());
    });
    session.shutdown();
}

#[gpui::test]
fn settings_use_the_thread_agent_and_its_reported_model(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Models(vec![reasoning_model("test"), reasoning_model("shared")]),
            cx,
        );
        app.coding.receive(
            Agent::Claude,
            Event::Ready {
                owner: "other".into(),
                plan: "Claude Pro".into(),
            },
            cx,
        );
        app.coding.receive(
            Agent::Claude,
            Event::Models(vec![reasoning_model("claude-a"), reasoning_model("shared")]),
            cx,
        );
    });
    cx.simulate_input("/model");
    cx.simulate_keystrokes("enter");
    assert_eq!(draft(&app, cx), "/model ");
    // Both agents list this ID. Tab must preserve the highlighted agent.
    cx.simulate_input("shared");
    cx.simulate_keystrokes("down tab");
    assert_eq!(draft(&app, cx), "/model claude/shared");
    cx.simulate_keystrokes("enter");
    app.update(cx, |app, cx| {
        let coding = &mut app.coding;
        assert_eq!(coding.agent(), Agent::Claude);
        assert_eq!(coding.current().options.model.as_deref(), Some("shared"));
        let key = coding.current().key();
        coding.receive(
            Agent::Claude,
            Event::Thread(
                key,
                Update::Opened {
                    id: "original".into(),
                    model: "shared".into(),
                    history: Some(vec![]),
                },
            ),
            cx,
        );
        coding.receive(
            Agent::Claude,
            Event::Thread(key, Update::Model("claude-a".into())),
            cx,
        );
        coding.commands.clear();
    });
    cx.simulate_input("/effort ");
    click(cx, "code-suggestion-1");
    assert!(draft(&app, cx).is_empty());
    app.update(cx, |app, _| {
        let saved = app.coding.claude.preferences.selections["original"].options();
        assert_eq!(saved.model.as_deref(), Some("claude-a"));
        assert_eq!(saved.effort.as_deref(), Some("xhigh"));
    });
    // The Codex model is no longer an option once the conversation exists.
    cx.simulate_input("/model test");
    click(cx, "code-send");
    assert_eq!(draft(&app, cx), "/model test");
    assert!(cx.debug_bounds("code-suggestion-0").is_none());
    app.update(cx, |app, _| {
        assert_eq!(app.coding.agent(), Agent::Claude);
        assert!(app.coding.commands.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn invalid_or_stale_settings_never_become_messages(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    app.update(cx, |app, cx| {
        app.coding
            .event(Event::Models(vec![reasoning_model("test")]), cx);
    });
    cx.simulate_input("/effort x");
    cx.simulate_keystrokes("tab");
    assert_eq!(draft(&app, cx), "/effort xhigh");
    app.update(cx, |app, cx| app.coding.event(test_models(), cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "/effort xhigh");
    assert!(cx.debug_bounds("code-suggestions").is_some());
    cx.simulate_keystrokes("escape cmd-a");
    cx.simulate_input("/model missing");
    cx.simulate_keystrokes("escape cmd-enter");
    assert_eq!(draft(&app, cx), "/model missing");
    app.update(cx, |app, _| {
        assert!(app.coding.current().options.effort.is_none());
        assert!(app.coding.commands.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn permissions_command_still_asks_before_granting_full_access(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("/per");
    cx.simulate_keystrokes("tab down tab");
    assert_eq!(draft(&app, cx), "/permissions full");
    assert!(!cx.has_pending_prompt());
    click(cx, "code-send");
    assert!(cx.has_pending_prompt());
    app.update(cx, |app, _| {
        assert_eq!(app.coding.current().permissions, Permissions::Workspace)
    });
    cx.simulate_prompt_answer("Allow full access");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(app.coding.current().permissions, Permissions::FullAccess)
    });
    cx.simulate_input("/permissions default");
    cx.simulate_keystrokes("enter");
    app.update(cx, |app, _| {
        assert_eq!(app.coding.current().permissions, Permissions::Workspace);
        assert!(app.coding.commands.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn panel_and_compact_commands_wait_for_submit(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    for (prefix, name, panel) in [
        ("/set", "/settings", Panel::Settings),
        ("/di", "/diff", Panel::Changes),
    ] {
        cx.simulate_input(prefix);
        cx.simulate_keystrokes("tab");
        assert_eq!(draft(&app, cx), name);
        app.update(cx, |app, _| {
            assert!(app.coding.current().panel == Panel::None)
        });
        cx.simulate_keystrokes("enter");
        assert!(draft(&app, cx).is_empty());
        app.update(cx, |app, _| assert!(app.coding.current().panel == panel));
        click(cx, "code-panel-close");
    }
    app.update(cx, |app, _| {
        app.coding.current_mut().id = Some("thread".into());
    });
    cx.simulate_input("/comp");
    cx.simulate_keystrokes("tab");
    assert_eq!(draft(&app, cx), "/compact");
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_keystrokes("enter");
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.as_slice(),
            [Action::Compact { .. }]
        ))
    });
    session.shutdown();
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
fn slash_commands_cannot_be_queued_or_steered_into_a_running_turn(cx: &mut gpui::TestAppContext) {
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
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("/model test");
    click(cx, "code-queue");
    assert_eq!(draft(&app, cx), "/model test");
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("/effort low");
    cx.simulate_keystrokes("cmd-enter");
    assert_eq!(draft(&app, cx), "/effort low");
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
fn files_opens_the_project_root_before_a_search(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        fs::write(root.join(".hidden"), "private").unwrap();
        fs::write(root.join("main.rs"), "fn main() {}").unwrap();
    });
    cx.simulate_input("Review @");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-1").is_some());
    click(cx, "code-suggestion-0");
    assert_eq!(draft(&app, cx), "Review ");
    assert_eq!(attached(&app, cx), ["main.rs"]);
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    session.shutdown();
}

#[gpui::test]
fn return_attaches_the_highlighted_file_instead_of_sending(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    type_query(&app, cx, "Explain @", "lib");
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
    type_query(&app, cx, "Read @", "lib");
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
    type_query(&app, cx, "Ask @", "lib");
    assert!(cx.debug_bounds("code-suggestions").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-5").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(attached(&app, cx).is_empty());
    app.update(cx, |app, _| {
        assert!(matches!(
            app.coding.commands.pop(),
            Some(Action::Send { prompt, .. }) if prompt == "Ask"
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

#[gpui::test]
fn attaches_a_task_and_canvas_without_pasting_either_into_the_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    crate::ui::copy_example_library(&temp.path().join("Example"));
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("Implement @");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestion-5").is_some());
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    cx.simulate_input("open studio");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "Implement ");
    assert_eq!(attached(&app, cx), ["Prepare the Atlas open studio"]);
    click(cx, "code-preview-attachment-0");
    assert!(cx.debug_bounds("code-attachment-preview").is_some());
    click(cx, "code-preview-close");
    cx.simulate_input("using @ca");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-picker-back").is_some());
    click(cx, "code-suggestion-0");
    assert_eq!(draft(&app, cx), "Implement using ");
    assert_eq!(attached(&app, cx).len(), 2);
    click(cx, "code-preview-attachment-1");
    assert!(cx.debug_bounds("code-attachment-preview").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-attachment-preview").is_none());
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let Some(Action::Send {
            prompt, options, ..
        }) = app.coding.commands.pop()
        else {
            panic!("no message")
        };
        assert_eq!(prompt, "Implement using");
        let [Attachment::Castle(task), Attachment::Castle(board)] = &options.attachments[..] else {
            panic!("missing context")
        };
        assert_eq!(task.text.matches("- [ ]").count(), 4);
        assert!(task.text.contains("quiet feedback station"));
        assert!(
            board.text.contains("8 connections")
                && board.text.contains("→")
                && board.text.contains("guided by")
        );
        assert!(!board.text.contains("Make the prototype legible"));
        let png = board.diagram().unwrap();
        assert!(image::load_from_memory(&png).unwrap().width() > 200);
        assert!(app.coding.current().options.attachments.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn attaches_local_records_via_the_menu_and_filters_private_person_fields(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    crate::ui::copy_example_library(&temp.path().join("Example"));
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("Compare ");
    for (category, query) in [
        ("People", "Maya"),
        ("Events", "open studio"),
        ("Notes", "design principles"),
        ("Notes", "design principles"),
    ] {
        choose_menu_item(cx, "code-attach", category);
        cx.simulate_input(query);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert_eq!(draft(&app, cx), "Compare ");
    app.update(cx, |app, _| {
        let t = app.coding.current();
        let [
            Attachment::Castle(person),
            Attachment::Castle(event),
            Attachment::Castle(note),
        ] = &t.options.attachments[..]
        else {
            panic!("missing records")
        };
        assert!(
            person.text.contains("Northstar Labs")
                && !person.text.contains("Sopot")
                && !person.text.contains("positive")
        );
        assert!(event.text.contains("17:30") && event.text.contains("Maya Singh"));
        assert!(note.text.contains("Protect the quiet corner"));
        assert!(app.coding.commands.is_empty());
    });
    click(cx, "code-remove-attachment-1");
    assert_eq!(attached(&app, cx), ["Maya Singh", "Design principles"]);
    session.shutdown();
}

#[gpui::test]
fn avoids_sending_empty_results_and_ignores_email_and_late_files(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("A person@example.com");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-suggestions").is_none());
    cx.simulate_input(" @");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("late");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let commands = &mut app.coding.commands;
        assert!(matches!(commands.last(), Some(Action::Files {query, ..}) if query == "late"));
        // The text system can emit a change for each keystroke.
        assert!(commands.drain(..).all(|action| {
            matches!(action, Action::Files {query, ..} if !query.is_empty() && "late".starts_with(&query))
        }));
    });
    click(cx, "code-picker-back");
    click(cx, "code-suggestion-1");
    cx.simulate_input("does not exist");
    app.update(cx, |app, cx| {
        let t = app.coding.current();
        let file = t.folder.as_ref().unwrap().path().join("late");
        app.coding.event(
            Event::Thread(t.key(), Update::Files("late".into(), vec![file])),
            cx,
        );
    });
    cx.simulate_keystrokes("enter tab");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "A person@example.com @does not exist");
    assert!(attached(&app, cx).is_empty());
    app.update(cx, |app, _| assert!(app.coding.commands.is_empty()));
    cx.simulate_keystrokes("escape escape");
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "A person@example.com ");
    session.shutdown();
}

#[gpui::test]
fn picker_stays_with_its_thread_and_distinguishes_notes_with_the_same_title(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("Example/notes");
    fs::create_dir_all(&notes).unwrap();
    for (name, body) in [("alpha", "One"), ("beta", "Two")] {
        fs::write(
            notes.join(format!("{name}.md")),
            format!("# Specification\n\n{body}"),
        )
        .unwrap();
    }
    fs::write(
        notes.join("large.md"),
        format!("# Large\n\n{}", "a".repeat(32_001)),
    )
    .unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("Compare @no");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("alpha");
    click(cx, "code-new");
    assert!(cx.debug_bounds("code-suggestions").is_none());
    assert!(draft(&app, cx).is_empty());
    assert!(attached(&app, cx).is_empty());
    click(cx, "code-thread-0");
    assert_eq!(draft(&app, cx), "Compare @alpha");
    cx.simulate_keystrokes("enter");
    for query in ["beta", "alpha", "large"] {
        cx.simulate_input("@no");
        cx.simulate_keystrokes("enter");
        cx.simulate_input(query);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
    assert_eq!(draft(&app, cx), "Compare ");
    assert!(notice(&app, cx).contains("32 KB"));
    app.update(cx, |app, _| {
        let [Attachment::Castle(first), Attachment::Castle(second)] =
            &app.coding.current().options.attachments[..]
        else {
            panic!("expected two notes")
        };
        assert_eq!(first.title, second.title);
        assert_ne!(first.id, second.id);
        assert!(first.text.contains("One") && second.text.contains("Two"));
        assert!(!app.coding.commands.iter().any(|command| matches!(
            command,
            Action::Send { .. } | Action::Steer { .. } | Action::Files { .. }
        )));
    });
    session.shutdown();
}

#[gpui::test]
fn task_action_and_queued_context_keep_the_selected_versions(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    crate::ui::copy_example_library(&temp.path().join("Example"));
    let mut cx = native_text(cx);
    let (app, cx, session) = code_window(&mut cx, temp.path());
    let id = app.update(cx, |app, cx| {
        app.coding.event(
            Event::Ready {
                owner: "test".into(),
                plan: "plus".into(),
            },
            cx,
        );
        app.coding.event(test_models(), cx);
        let library = app.library_state.snapshot().unwrap();
        let task = library
            .tasks
            .iter()
            .find(|t| t.title == "Prepare the Atlas open studio")
            .unwrap()
            .clone();
        let id = library
            .note_by_source("notes/design_principles.md")
            .unwrap()
            .id
            .clone();
        app.code_from_task(&task, cx);
        id
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_project(temp.path().join("Example"), None, window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(draft(&app, cx), "Implement this task.");
    assert_eq!(attached(&app, cx), ["Prepare the Atlas open studio"]);
    click(cx, "code-send");
    app.update(cx, |app, cx| {
        let Some(Action::Send { key, options, .. }) = app.coding.commands.pop() else {
            panic!("no task")
        };
        assert!(matches!(
            &options.attachments[..],
            [Attachment::Castle(t)] if t.text.contains("quiet feedback station")
        ));
        let opened = Update::Opened {
            id: "thread".into(),
            model: "test".into(),
            history: None,
        };
        app.coding.event(Event::Thread(key, opened), cx);
    });
    let client = session.client();
    let board = client.create_canvas("Diagram".into()).unwrap();
    let diagram = r##"{
        "nodes":[
            {"id":"a","type":"text","text":"Gateway","x":0,"y":0,"width":150,"height":100},
            {"id":"b","type":"text","text":"Cache","x":200,"y":0,"width":150,"height":100}
        ],
        "edges":[{"id":"ba","fromNode":"a","toNode":"b","fromEnd":"arrow","toEnd":"none","label":"reads"}],
        "castleDrawings":[{"id":"ink","version":1,"kind":"arrow","color":"#ff0000","width":4,"points":"30,60 70,80"}]
    }"##;
    let path = board.file.relative_path;
    let board = client
        .save_canvas(
            path.clone(),
            board.revision,
            castle_runtime::JsonCanvas::parse(diagram).unwrap(),
        )
        .unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.drop_code_document(&Document::Note(id.clone()), window, cx);
            app.drop_code_document(&Document::Canvas(path.clone()), window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(attached(&app, cx).len(), 2);
    client
        .save_canvas(path, board.revision, Default::default())
        .unwrap();
    cx.simulate_input("Review the plan");
    click(cx, "code-queue");
    let original = session.client().read_source(id).unwrap();
    session
        .client()
        .save_source(castle_runtime::SaveSourceInput {
            note_id: original.note_id,
            source_file: original.source_file,
            expected_revision: original.revision,
            markdown: original
                .markdown
                .replace("Protect the quiet corner", "New draft"),
        })
        .unwrap();
    app.update(cx, |app, cx| {
        let thread = app.coding.current_mut();
        let queued = thread.queue.front().unwrap();
        let saved = serde_json::to_string(queued).unwrap();
        let recovered: Message = serde_json::from_str(&saved).unwrap();
        assert_eq!(queued.options.attachments, recovered.options.attachments);
        let key = thread.key();
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let Some(Action::Send { options, .. }) = app.coding.commands.pop() else {
            panic!("no follow-up")
        };
        let [Attachment::Castle(note), Attachment::Castle(canvas)] = &options.attachments[..]
        else {
            panic!("lost snapshots")
        };
        assert!(note.text.contains("Protect the quiet corner") && !note.text.contains("New draft"));
        assert!(canvas.text.contains("#1 ← #2 reads"));
        let drawing = image::load_from_memory(&canvas.diagram().unwrap())
            .unwrap()
            .to_rgb8();
        assert!(drawing.pixels().any(|pixel| pixel.0 == [255, 0, 0]));
    });
    session.shutdown();
}
