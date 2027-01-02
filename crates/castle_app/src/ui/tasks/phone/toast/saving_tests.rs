use super::*;
use crate::route::Route;
use crate::ui::tasks::form::fields_from_task;
use castle_runtime::{AppSnapshot, MutateTaskInput, TaskCommand, TaskStatus};
use gpui::Entity;
use std::sync::mpsc::Receiver;

use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui_kit::test::TestWindowExt;
use std::{fs, path::Path, time::Duration};

// Exercise a real project in a temporary directory, then check what persisted on disk.
fn exercise_tasks(
    cx: &mut gpui::TestAppContext,
    exercise: impl FnOnce(
        Entity<CastleApp>,
        &mut gpui::VisualTestContext,
        &LibrarySession,
        &Receiver<RuntimeEvent>,
    ),
) -> std::sync::Arc<AppSnapshot> {
    let temp = tempfile::tempdir().unwrap();
    exercise_tasks_at(temp.path(), cx, exercise)
}

fn exercise_tasks_at(
    root: &Path,
    cx: &mut gpui::TestAppContext,
    exercise: impl FnOnce(
        Entity<CastleApp>,
        &mut gpui::VisualTestContext,
        &LibrarySession,
        &Receiver<RuntimeEvent>,
    ),
) -> std::sync::Arc<AppSnapshot> {
    let library = root.join("library");
    let cache = root.join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(library.join("tasks")).unwrap();
    let path = library.join("tasks/explore_castle.md");
    fs::write(
            &path,
            "---\ntype: task\nschema_version: 1\nid: task_explore_castle\ntitle: Explore Castle\nstatus: todo\nsort_order: 10\n---\n\n# Explore Castle\n\n- [ ] Read the guide\n- [x] Open a note\n",
        )
        .unwrap();
    fs::write(library.join("tasks/next.md"),
          "---\ntype: task\nschema_version: 1\nid: task_next\ntitle: Next task\nstatus: todo\nsort_order: 20\n---\n\n# Next task\n",
        ).unwrap();
    let project = library.with_extension("castle");
    if !project.exists() {
        crate::ui::import_test_project(&library);
    }
    let open = || {
        let (session, events) =
            LibrarySession::spawn(LibrarySessionOptions::new(&project, &repo, &cache));
        loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            match &event {
                RuntimeEvent::LibraryReady { .. } => break (session, event, events),
                RuntimeEvent::ServiceStatus { status, .. } => assert_ne!(
                    status.kind,
                    castle_runtime::ServiceStatusKind::Unavailable,
                    "{}",
                    status.message
                ),
                _ => {}
            }
        }
    };
    let (session, ready, events) = open();
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            let mut app = CastleApp::with_layout(
                SessionLauncher::new(&repo, &cache),
                Ok(vec![]),
                Ok(None),
                crate::ui::form_factor::FormFactor::Phone,
                cx,
            );
            app.library_chooser_visible = false;
            app.route = Route::Tasks;
            app.library_state.activate(session.epoch());
            app.client = Some(session.client());
            app.apply_runtime_event(ready, cx);
            app.select_task("task_explore_castle", window, cx);
            assert!(app.tasks.detail.is_some());
            app
        });
        content = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = content.unwrap();
    cx.simulate_resize(gpui::size(px(390.), px(844.)));
    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    exercise(app, cx, &session, &events);
    session.shutdown();
    let (reopened, ready, _reopened_events) = open();
    let RuntimeEvent::LibraryReady { snapshot, .. } = ready else {
        unreachable!()
    };

    reopened.shutdown();
    snapshot
}

#[gpui::test]
fn phone_status_dropdown_has_touch_rows_and_selects_the_last_status(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _, _| {
        app.update(cx, |app, cx| {
            app.close_phone_task_detail(cx);
            app.tasks.selected = None;
            cx.notify();
        });
        cx.run_until_parked();
        let last = cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("phone-top-bar-menu").is_none());
            window.click("phone-task-options", cx);
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            assert_eq!(menu.find_by_label("Any status").checked(), Some(true));
            let bounds = menu.find_by_label("Cancelled").bounds();
            assert!(bounds.size.height >= px(44.));
            assert!(bounds.bottom() <= window.find("popup-menu").bounds().bottom());
            bounds.center()
        });
        cx.simulate_click(last, Default::default());
        cx.run_until_parked();
        assert_eq!(
            app.read_with(cx, |app, _| app.tasks.filter),
            Some(TaskStatus::Cancelled)
        );
    });
}

#[gpui::test]
fn empty_group_is_centered_in_the_available_phone_list(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _, _| {
        app.update(cx, |app, cx| {
            app.close_phone_task_detail(cx);
            app.tasks.selected = None;
            app.tasks.group = crate::ui::tasks::presentation::TaskGroup::Custom(
                "A group with a long name that wraps".into(),
            );
            cx.notify();
        });
        for width in [320., 430.] {
            cx.simulate_resize(gpui::size(px(width), px(710.)));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let space = cx.debug_bounds("phone-task-empty-space").unwrap();
            let message = cx.debug_bounds("phone-task-empty").unwrap();
            let delta = space.center() - message.center();
            assert!(
                delta.x.abs() <= px(1.) && delta.y.abs() <= px(1.),
                "{space:?} {message:?}"
            );
            assert!(message.size.height < space.size.height);
        }
    });
}

const ID: &str = "task_explore_castle";

fn take_change(events: &Receiver<RuntimeEvent>) -> RuntimeEvent {
    loop {
        let update = events.recv_timeout(Duration::from_secs(8)).unwrap();
        if matches!(update, RuntimeEvent::ContentChanged { .. }) {
            return update;
        }
    }
}
fn apply_change(
    app: &Entity<CastleApp>,
    cx: &mut gpui::VisualTestContext,
    events: &Receiver<RuntimeEvent>,
) {
    let update = take_change(events);
    cx.update(|_, cx| app.update(cx, |app, cx| app.apply_runtime_event(update, cx)));
}
#[gpui::test]
fn back_preserves_the_edit_queued_while_saving(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _, events| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.edit_phone_detail(cx, |f| f.status = TaskStatus::InProgress);
                assert!(app.tasks_busy(ID));
                app.edit_phone_detail(cx, |f| f.estimate_minutes = 30);
                assert_eq!(
                    app.phone_task_fields(&app.find_task(ID).unwrap())
                        .estimate_minutes,
                    30
                );
                app.close_task_overlays(cx);
            })
        });
        cx.run_until_parked();
        apply_change(&app, cx, events);
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.tasks.notice.is_none(), "{:?}", app.tasks.notice);
        });
    });
    let t = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(t.status, TaskStatus::InProgress);
    assert_eq!(t.estimate_minutes, 30);
}

#[gpui::test]
fn closing_an_untouched_task_preserves_external_edits(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, session, events| {
        let mut fields = app.read_with(cx, |app, _| fields_from_task(&app.find_task(ID).unwrap()));
        fields.title = "Edited elsewhere".into();
        fields.description = "New notes".into();
        session
            .client()
            .mutate_task(MutateTaskInput {
                task_id: ID.into(),
                command: TaskCommand::Update { fields },
            })
            .unwrap();
        apply_change(&app, cx, events);
        cx.run_until_parked();
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                assert_eq!(app.find_task(ID).unwrap().title, "Edited elsewhere");
                app.close_task_overlays(cx);
            })
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.tasks.notice.is_none(), "{:?}", app.tasks.notice);
        });
    });
    let t = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(t.title, "Edited elsewhere");
    assert_eq!(t.description, "New notes");
}

#[gpui::test]
fn undo_while_completion_is_saving_reopens_the_task(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _, events| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.close_task_overlays(cx);
                app.toggle_phone_task_done(ID.into(), cx);
                assert!(app.tasks_busy(ID));
                assert!(app.tasks.toast.is_some());
                app.undo_task_toast(cx);
            })
        });
        cx.run_until_parked();
        apply_change(&app, cx, events);
        cx.run_until_parked();
    });
    let t = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(t.status, TaskStatus::Todo);
}

#[gpui::test]
fn consecutive_edits_save_against_the_acknowledged_revision(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _, events| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.edit_phone_detail(cx, |f| f.status = TaskStatus::InProgress);
                app.edit_phone_detail(cx, |f| f.estimate_minutes = 30);
            })
        });
        cx.run_until_parked();
        apply_change(&app, cx, events);
        cx.run_until_parked();
        apply_change(&app, cx, events);
        cx.run_until_parked();
    });
    let t = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(t.status, TaskStatus::InProgress);
    assert_eq!(t.estimate_minutes, 30);
}

#[cfg(unix)]
#[gpui::test]
fn failed_task_save_can_be_retried_after_leaving_the_screen(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _, events| {
        let blocker = app.read_with(cx, |app, _| {
            app.library_state
                .snapshot()
                .unwrap()
                .library_root()
                .join(".unsupported")
        });
        std::os::unix::fs::symlink("missing", &blocker).unwrap();
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.edit_phone_detail(cx, |fields| fields.estimate_minutes = 75);
                app.close_task_overlays(cx);
            })
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| assert!(app.tasks.drafts[ID].error.is_some()));
        fs::remove_file(blocker).unwrap();
        cx.update(|_, cx| app.update(cx, |app, cx| app.retry_task_draft(ID, false, cx)));
        cx.run_until_parked();
        apply_change(&app, cx, events);
        app.read_with(cx, |app, _| assert!(app.tasks.drafts.is_empty()));
    });
    assert_eq!(
        saved
            .tasks
            .iter()
            .find(|t| t.id == ID)
            .unwrap()
            .estimate_minutes,
        75
    );
}

#[gpui::test]
fn undo_cannot_revert_an_unrelated_newer_edit(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, session, events| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.close_task_overlays(cx);
                app.toggle_phone_task_done(ID.into(), cx);
            })
        });
        cx.run_until_parked();
        apply_change(&app, cx, events);
        let mut fields = app.read_with(cx, |app, _| fields_from_task(&app.find_task(ID).unwrap()));
        fields.title = "Renamed elsewhere".into();
        session
            .client()
            .mutate_task(MutateTaskInput {
                task_id: ID.into(),
                command: TaskCommand::Update { fields },
            })
            .unwrap();
        apply_change(&app, cx, events);
        cx.update(|_, cx| app.update(cx, |app, cx| app.undo_task_toast(cx)));
        cx.run_until_parked();
        app.read_with(cx, |app, _| assert!(app.tasks.drafts[ID].error.is_some()));
    });
    let task = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(task.title, "Renamed elsewhere");
    assert_eq!(task.status, TaskStatus::Done);
}

// Run an isolated copy of this test. Terminate it while input is waiting for
// the debounce timer, so neither the save callback nor a quit hook can help.
#[gpui::test]
fn reopening_after_process_termination_recovers_pending_task_text(cx: &mut gpui::TestAppContext) {
    const CHILD: &str = "CASTLE_TEST_TASK_CRASH_PROJECT";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = Path::new(&root);
        exercise_tasks_at(root, cx, |app, cx, _, _| {
            cx.update(|window, cx| {
                let input = app.read(cx).tasks.detail.as_ref().unwrap().title.clone();
                input.update(cx, |input, cx| {
                    input.set_value("Offline title", window, cx);
                    cx.emit(gpui_kit::component::input::InputEvent::Change);
                });
            });
            app.read_with(cx, |app, _| {
                assert_eq!(app.tasks.drafts[ID].fields.title, "Offline title");
                assert!(!app.tasks_busy(ID));
            });
            fs::write(root.join("ready"), "").unwrap();
            std::thread::sleep(Duration::from_secs(30));
        });
        panic!("child should have been stopped");
    }
    let temp = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("reopening_after_process_termination_recovers_pending_task_text")
        .arg("--test-threads=1")
        .env(CHILD, temp.path())
        .env("TMPDIR", temp.path())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while !temp.path().join("ready").exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "child stopped before saving the draft"
        );
        if start.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child did not journal the draft");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let saved = exercise_tasks_at(temp.path(), cx, |app, cx, _, events| {
        cx.run_until_parked();
        apply_change(&app, cx, events);
        app.read_with(cx, |app, _| assert!(app.tasks.drafts.is_empty()));
    });
    assert_eq!(
        saved.tasks.iter().find(|t| t.id == ID).unwrap().title,
        "Offline title"
    );
}

#[gpui::test]
fn task_reply_before_snapshot_does_not_make_the_next_edit_stale(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, session, events| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.edit_phone_detail(cx, |f| f.status = TaskStatus::InProgress);
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                assert!(!app.tasks_busy(ID));
                app.edit_phone_detail(cx, |f| f.estimate_minutes = 45);
            })
        });
        cx.run_until_parked();
        apply_change(&app, cx, events);
        apply_change(&app, cx, events);
        let source = session.client().read_source(ID).unwrap();
        assert!(
            !source.markdown.contains("description:"),
            "tasks without notes must keep using their live preview"
        );
        app.read_with(cx, |app, _| {
            assert!(app.tasks.drafts.is_empty());
            assert!(app.tasks.acknowledged.is_empty());
        });
    });
    let task = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(task.status, TaskStatus::InProgress);
    assert_eq!(task.estimate_minutes, 45);
}

#[gpui::test]
fn task_edit_queued_behind_a_child_relation_uses_the_parents_revision(
    cx: &mut gpui::TestAppContext,
) {
    let saved = exercise_tasks(cx, |app, cx, _, _| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.mutate_task(
                    ID.into(),
                    TaskCommand::AddRelation {
                        relation: castle_runtime::TaskRelationKind::Child,
                        target_task_id: "task_next".into(),
                    },
                    cx,
                );
                app.edit_phone_detail(cx, |f| f.estimate_minutes = 90);
            })
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| assert!(app.tasks.drafts.is_empty()));
    });
    let parent = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(parent.child_task_ids, ["task_next"]);
    assert_eq!(parent.estimate_minutes, 90);
}

#[gpui::test]
fn narrow_phone_status_buttons_fit_and_save_the_selected_status(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _, events| {
        cx.simulate_resize(gpui::size(px(320.), px(640.)));
        for (id, label, status) in [
            (
                "phone-detail-status-in_review",
                "In review",
                TaskStatus::InReview,
            ),
            ("phone-detail-status-failed", "Failed", TaskStatus::Failed),
            (
                "phone-detail-status-cancelled",
                "Cancelled",
                TaskStatus::Cancelled,
            ),
        ] {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.click("phone-status-choice", cx);
                window.render_frame(cx);
                let button = window.find(id);
                assert_eq!(button.label(), Some(label));
                let bounds = button.bounds();
                assert!(bounds.left() >= px(0.) && bounds.right() <= window.viewport_size().width);
                assert!(bounds.size.width >= px(44.) && bounds.size.height >= px(44.));
                window.click(id, cx);
            });
            cx.run_until_parked();
            apply_change(&app, cx, events);
            cx.run_until_parked();
            app.read_with(cx, |app, _| {
                assert_eq!(app.find_task(ID).unwrap().status, status)
            });
        }
    });
    let task = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(task.status, TaskStatus::Cancelled);
    assert!(task.completed_at.is_empty());
}

#[gpui::test]
fn phone_detail_preserves_rows_and_fits_wrapped_notes(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _, _| {
        cx.update(|window, _| window.activate_window());
        let before = cx.debug_bounds("note-editor").unwrap();
        cx.simulate_click(before.center(), Default::default());
        cx.simulate_input("Review all of the interview notes from this month before sharing the report with everyone on the team.");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        let after = cx.debug_bounds("note-editor").unwrap();
        assert!(after.size.height > before.size.height);
        let phrase = cx.debug_bounds("phone-detail-row-Due").unwrap();
        assert!(phrase.size.height >= px(44.) && phrase.top() >= after.bottom());
        cx.update(|window, cx| {
            window.click("phone-all-fields", cx);
            window.render_frame(cx);
        });
        let first = cx.debug_bounds("phone-detail-row-Due").unwrap();
        let last = cx.debug_bounds("phone-detail-row-Estimate").unwrap();
        assert!(first.top() >= after.bottom());
        assert_eq!(first.size.height, px(48.));
        assert!(last.bottom() - first.top() >= px(9. * 48.));
    });
}

#[gpui::test]
fn phone_task_markdown_saves_formatting_on_blur(cx: &mut gpui::TestAppContext) {
    let expected = "**Bring water**\n\n- Pack lunch";
    let saved = exercise_tasks(cx, |app, cx, _, _| {
        cx.update(|window, _| window.activate_window());
        let bounds = cx.debug_bounds("note-editor").unwrap();
        assert!(bounds.size.height >= px(30.) && bounds.size.height <= px(240.));
        cx.simulate_click(bounds.center(), Default::default());
        cx.simulate_input("**Bring water**");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("- ");
        cx.simulate_input("Pack lunch");
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("note-editor").unwrap().size.height > bounds.size.height);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert_eq!(
                    app.phone_task_fields(&app.find_task(ID).unwrap())
                        .description,
                    expected
                );
                app.focus_shell(window, cx);
            });
            window.render_frame(cx);
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.tasks.drafts.is_empty(), "{:?}", app.tasks.notice)
        });
    });
    let task = saved.tasks.iter().find(|t| t.id == ID).unwrap();
    assert_eq!(task.description, expected);
}

#[gpui::test]
fn quick_capture_keeps_a_filtered_list_and_can_open_the_new_task(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _, events| {
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |a, cx| {
                a.close_task_overlays(cx);
                a.tasks.group = crate::ui::tasks::presentation::TaskGroup::Today;
                a.tasks.filter = Some(TaskStatus::Blocked);
                a.task_search_input
                    .update(cx, |input, cx| input.set_text("Explore", cx));
                a.open_quick_task(window, cx);
            });
            window.render_frame(cx);
        });
        cx.simulate_input("Review draft tomorrow");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("quick-task-save", cx);
        });
        cx.run_until_parked();
        apply_change(&app, cx, events);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("quick-view-saved", cx);
            let a = app.read(cx);
            assert_eq!(a.tasks.group.label(), "Today");
            assert_eq!(a.tasks.filter, Some(TaskStatus::Blocked));
            assert_eq!(a.task_search_input.read(cx).text(), "Explore");
            assert!(a.tasks.form.is_none());
            let task = a.find_task(a.phone_task_id().unwrap()).unwrap();
            assert_eq!(task.title, "Review draft");
        });
    });
    assert_eq!(
        saved
            .tasks
            .iter()
            .filter(|task| task.title == "Review draft")
            .count(),
        1
    );
}
