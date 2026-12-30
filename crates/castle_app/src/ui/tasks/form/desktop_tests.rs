use super::*;
use crate::ui::motion::advance_frame;
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent, TaskViewMode};
use gpui_kit::test::TestWindowExt;
use std::{fs, path::Path, time::Duration};

// Exercise a real project in a temporary directory, then check what persisted on disk.
fn exercise_tasks(
    cx: &mut gpui::TestAppContext,
    exercise: impl FnOnce(Entity<CastleApp>, &mut gpui::VisualTestContext, &LibrarySession),
) -> std::sync::Arc<AppSnapshot> {
    exercise_with_events(cx, |app, cx, session, _| exercise(app, cx, session))
}

fn exercise_with_events(
    cx: &mut gpui::TestAppContext,
    exercise: impl FnOnce(
        Entity<CastleApp>,
        &mut gpui::VisualTestContext,
        &LibrarySession,
        &std::sync::mpsc::Receiver<RuntimeEvent>,
    ),
) -> std::sync::Arc<AppSnapshot> {
    exercise_list(cx, 0, exercise)
}

// Adds `more` plain tasks, `task_0` onwards, below the two every test starts with.
fn exercise_list(
    cx: &mut gpui::TestAppContext,
    more: usize,
    exercise: impl FnOnce(
        Entity<CastleApp>,
        &mut gpui::VisualTestContext,
        &LibrarySession,
        &std::sync::mpsc::Receiver<RuntimeEvent>,
    ),
) -> std::sync::Arc<AppSnapshot> {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    let cache = temp.path().join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(library.join("tasks")).unwrap();
    fs::create_dir_all(library.join("people")).unwrap();
    for (key, name, alias) in [("alex", "Alex", "Sandy"), ("zoe", "Zoë", "Z")] {
        fs::write(library.join(format!("people/{key}.md")), format!(
            "---\ntype: person\nschema_version: 1\nid: person_{key}\nname: {name}\naliases: [{alias}]\nlocation: Unknown\nalignment: [friend]\nrelation: positive\nknown_from: [community]\n---\n\n# {name}\n"
        )).unwrap();
    }
    let path = library.join("tasks/explore_castle.md");
    fs::write(
            &path,
            "---\ntype: task\nschema_version: 1\nid: task_explore_castle\ntitle: Explore Castle\nstatus: todo\nsort_order: 10\n---\n\n# Explore Castle\n\n- [ ] Read the guide\n- [x] Open a note\n",
        )
        .unwrap();
    fs::write(library.join("tasks/next.md"),
          "---\ntype: task\nschema_version: 1\nid: task_next\ntitle: Next task\nstatus: todo\nsort_order: 20\n---\n\n# Next task\n",
        ).unwrap();
    for i in 0..more {
        fs::write(
            library.join(format!("tasks/{i}.md")),
            format!(
                "---\ntype: task\nschema_version: 1\nid: task_{i}\ntitle: Task {i}\nstatus: todo\nsort_order: {}\n---\n\n# Task {i}\n",
                30 + i
            ),
        )
        .unwrap();
    }
    let project = crate::ui::import_test_project(&library);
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
            let mut app = CastleApp::new(
                SessionLauncher::new(&repo, &cache),
                Ok(vec![]),
                Ok(None),
                cx,
            );
            app.library_chooser_visible = false;
            app.route = Route::Tasks;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app.select_task("task_explore_castle", window, cx);
            app.task_list_focus.focus(window, cx);
            app
        });
        content = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = content.unwrap();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(px(1240.), px(1000.)));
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
fn task_view_menu_hides_only_empty_board_columns(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, _, events| {
        let receive_settings = |cx: &mut gpui::VisualTestContext| {
            loop {
                let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
                if matches!(event, RuntimeEvent::ViewPreferencesChanged { .. }) {
                    app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
                    break;
                }
            }
            cx.update(|window, cx| window.render_frame(cx));
        };
        cx.update(|window, cx| {
            assert!(
                window.find("new-task").bounds().right()
                    <= window.find("task-view-options").bounds().left()
            );
            window.click("Board", cx);
        });
        receive_settings(cx);
        for shown in [true, false] {
            assert!(cx.debug_bounds("task-column-todo").is_some());
            assert_eq!(cx.debug_bounds("task-column-in_progress").is_some(), shown);
            let toggle = cx.update(|window, cx| {
                window.click("task-view-options", cx);
                window.render_frame(cx);
                let menu = window.within("popup-menu");
                assert_eq!(menu.find_by_label("Show completed").checked(), Some(true));
                let item = menu.find_by_label("Show empty categories");
                assert_eq!(item.checked() == Some(true), shown);
                item.bounds().center()
            });
            cx.simulate_click(toggle, Default::default());
            cx.run_until_parked();
            receive_settings(cx);
            if shown {
                for query in ["no matches", ""] {
                    app.update(cx, |app, cx| {
                        app.task_search_input
                            .update(cx, |input, cx| input.set_text(query, cx));
                    });
                    cx.run_until_parked();
                    cx.update(|window, cx| window.render_frame(cx));
                    assert_eq!(
                        cx.debug_bounds("task-empty-state").is_some(),
                        !query.is_empty()
                    );
                    assert_eq!(
                        cx.debug_bounds("task-column-todo").is_some(),
                        query.is_empty()
                    );
                }
            }
        }
        assert!(cx.debug_bounds("task-column-in_progress").is_some());
    });
}

#[gpui::test]
fn status_picker_cancels_confirms_and_saves_on_reopen(cx: &mut gpui::TestAppContext) {
    let snapshot = exercise_tasks(cx, |app, cx, session| {
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("open-task-note").is_none());
            let menu = window.within("popup-menu");
            for label in ["Open", "Copy wiki link", "Copy record ID"] {
                assert!(menu.try_find_by_label(label).is_none());
            }
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("castle://app/note/tasks/explore_castle".to_owned())
            );
            assert!(app.read(cx).task_list_focus.is_focused(window));
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.task_view_mode = TaskViewMode::Kanban;
                app.library_state
                    .apply(RuntimeEvent::ViewPreferencesChanged {
                        epoch: session.epoch(),
                        preferences: Ok(preferences),
                    });
                cx.notify();
            });
            window.render_frame(cx);
        });
        let card = cx.debug_bounds("task-card-task_next").unwrap().center();
        cx.simulate_mouse_down(card, gpui::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(card, gpui::MouseButton::Right, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("castle://app/note/tasks/next".to_owned())
            );
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.task_view_mode = TaskViewMode::List;
                app.library_state
                    .apply(RuntimeEvent::ViewPreferencesChanged {
                        epoch: session.epoch(),
                        preferences: Ok(preferences),
                    });
                app.task_list_focus.focus(window, cx);
                cx.notify();
            });
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.simulate_keystrokes("down down enter");
        cx.run_until_parked();
        let picker = app.read_with(cx, |app, _| {
            app.tasks.form.as_ref().unwrap().status_picker.clone()
        });
        let trigger = cx.update(|_, cx| picker.focus_handle(cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            let combo = window.find("task-status");
            assert_eq!(combo.role(), Some(gpui::Role::ComboBox));
            assert_eq!(combo.label(), Some("Task status"));
            assert_eq!(combo.value(), Some("To do"));
            window.click("input", cx);
            let opened = window.find("task-status");
            assert_eq!(
                opened.expanded(),
                Some(true),
                "{opened:?}, input={:?}",
                window.find("input")
            );
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("task-status").expanded(), Some(true));
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            assert!(
                trigger.is_focused(window),
                "focus={:?}, combo={:?}",
                window.focused(cx),
                window.try_find("task-status")
            );
            assert_eq!(picker.read(cx).selected_value(), Some(&TaskStatus::Todo));
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            assert!(!form.dirty(cx));
            form.inputs
                .last()
                .unwrap()
                .focus_handle(cx)
                .focus(window, cx);
        });
        // The group suggestions button follows the editable group name.
        cx.simulate_keystrokes("tab tab");
        cx.update(|window, _| assert!(trigger.is_focused(window)));
        cx.simulate_keystrokes("enter");
        cx.simulate_keystrokes("down");
        cx.simulate_keystrokes("enter");
        cx.update(|window, cx| {
            assert!(
                trigger.is_focused(window),
                "focus={:?}, combo={:?}",
                window.focused(cx),
                window.try_find("task-status")
            );
            assert_eq!(
                app.read(cx).tasks.form.as_ref().unwrap().status,
                TaskStatus::InProgress
            );
            app.update(cx, |app, cx| app.submit_task_form(window, cx));
        });
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.tasks.form.is_none()));
    });
    assert_eq!(
        snapshot
            .tasks
            .iter()
            .find(|t| t.id == "task_explore_castle")
            .unwrap()
            .status,
        TaskStatus::InProgress
    );
}

#[gpui::test]
fn dismissed_details_stay_closed_across_workspaces_until_a_row_is_selected(
    cx: &mut gpui::TestAppContext,
) {
    exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            window.click("close-task-inspector", cx);
            app.update(cx, |app, cx| {
                app.navigate(crate::route::Route::library_root(), cx);
                app.navigate(crate::route::Route::Tasks, cx);
                assert!(app.tasks.selected.is_none());
                app.select_task("task_next", window, cx);
                assert_eq!(app.tasks.selected.as_ref().unwrap().id, "task_next");
            });
        });
    });
}

#[gpui::test]
fn closing_the_inspector_gives_the_list_its_width_back_gradually(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_app, cx, _| {
        let width = |cx: &mut gpui::VisualTestContext| {
            cx.debug_bounds("task-list-task_next").unwrap().size.width
        };
        let open = width(cx);
        cx.update(|window, cx| {
            cx.set_reduce_motion(false);
            window.click("close-task-inspector", cx);
        });
        cx.run_until_parked();
        advance_frame(cx, 60);
        let partial = width(cx);
        assert!(cx.debug_bounds("task-inspector-exit").is_some());
        cx.update(|window, _| assert!(window.try_find("close-task-inspector").is_none()));
        for _ in 0..28 {
            advance_frame(cx, 16);
        }
        let closed = width(cx);
        assert!(cx.debug_bounds("task-inspector-exit").is_none());
        assert!(
            open < partial && partial < closed,
            "{open:?} {partial:?} {closed:?}"
        );
        assert_eq!(closed - open, px(crate::ui::tasks::INSPECTOR_WIDTH));
        let next = cx.debug_bounds("task-list-task_next").unwrap().center();
        cx.simulate_click(next, Default::default());
        cx.update(|_, cx| cx.set_reduce_motion(true));
        advance_frame(cx, 16);
        assert_eq!(width(cx), open);
    });
}

#[gpui::test]
fn a_completed_task_checks_in_place_before_its_row_collapses(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, _, events| {
        cx.update(|window, cx| {
            cx.set_reduce_motion(false);
            app.update(cx, |app, _| app.tasks.hide_completed = true);
            window.click("complete-task_explore_castle", cx);
        });
        cx.run_until_parked();
        loop {
            let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
            if matches!(event, RuntimeEvent::ContentChanged { .. }) {
                app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
                break;
            }
        }
        cx.run_until_parked();
        let row = "task-list-task_explore_castle";
        let full = cx.debug_bounds(row).unwrap().size.height;
        advance_frame(cx, 160);
        assert_eq!(cx.debug_bounds(row).unwrap().size.height, full);
        advance_frame(cx, 140);
        let partial = cx.debug_bounds(row).unwrap().size.height;
        assert!(partial > px(0.) && partial < full);
        advance_frame(cx, 100);
        assert!(cx.debug_bounds(row).is_none());
        app.read_with(cx, |app, _| {
            assert_eq!(app.tasks.selected.as_ref().unwrap().id, "task_next")
        });
        advance_frame(cx, 180);
        assert!(cx.debug_bounds("task-list-task_next").is_some());
    });
}

#[gpui::test]
fn completing_another_row_keeps_the_inspector_on_its_task(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _| {
        let first = cx.debug_bounds("task-list-task_explore_castle").unwrap();
        let second = cx.debug_bounds("task-list-task_next").unwrap();
        assert!(first.bottom() <= second.top());
        cx.update(|window, cx| {
            assert_eq!(
                window.find("complete-task_next").role(),
                Some(gpui::Role::CheckBox)
            );
            window.click("complete-task_next", cx);
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.tasks.selected.as_ref().unwrap().id,
                "task_explore_castle"
            );
            assert!(app.tasks.notice.is_none(), "{:?}", app.tasks.notice);
        });
    });
    let task = saved.tasks.iter().find(|t| t.id == "task_next").unwrap();
    assert_eq!(task.status, TaskStatus::Done);
}

#[gpui::test]
fn quick_add_saves_on_return_and_more_keeps_the_draft(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _| {
        cx.simulate_resize(gpui::size(px(1120.), px(640.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("new-task", cx);
            assert_eq!(window.find("task-status").value(), Some("To do"));
            assert!(window.try_find("task-deadline").is_none());
            assert!(
                window.find("submit-task-form").bounds().bottom() <= window.viewport_size().height
            );
            window.input("Plan a trip tomorrow 9am #travel", cx);
            window.click("expand-task-form", cx);
            assert!(window.try_find("task-deadline").is_some());
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            let fields = form.fields(cx).unwrap();
            assert_eq!(fields.title, "Plan a trip");
            assert_eq!(fields.target_time, "09:00");
            assert_eq!(fields.tags, ["travel"]);
            window.click("cancel-task-form", cx);
            window.click("new-task", cx);
            window.input("Call Alex #work", cx);
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.tasks.form.is_none()));
    });
    let created = saved
        .tasks
        .iter()
        .find(|task| task.title == "Call Alex")
        .unwrap();
    assert_eq!(created.tags, ["work"]);
    assert_eq!(saved.tasks.len(), 3);
}

#[gpui::test]
fn new_task_is_centered_and_leaves_the_list_in_place(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        for (width, height) in [(1120., 660.), (840., 660.), (510., 420.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            cx.update(|window, cx| {
                cx.set_reduce_motion(true);
                window.render_frame(cx);
            });
            let before = cx.debug_bounds("task-list-task_explore_castle").unwrap();
            cx.update(|window, cx| {
                window.click("new-task", cx);
                window.input("Check the draft", cx);
                window.render_frame(cx);
                assert!(
                    app.read(cx).tasks.form.as_ref().unwrap().inputs[0]
                        .focus_handle(cx)
                        .is_focused(window)
                );
            });
            let dialog = cx.debug_bounds("new-task-dialog").unwrap();
            let task = cx.debug_bounds("task-list-task_explore_castle").unwrap();
            assert_eq!(task, before);
            assert!(
                (dialog.center().x - px(width * 0.5)).abs() <= px(1.),
                "{dialog:?}"
            );
            assert!(
                (dialog.center().y - px(height * 0.5)).abs() <= px(1.),
                "{dialog:?}"
            );
            assert!(dialog.left() > px(0.) && dialog.top() > px(0.));
            cx.update(|window, cx| {
                assert!(dialog.contains(&window.find("submit-task-form").bounds().center()));
                window.click("expand-task-form", cx);
                assert!(window.find("submit-task-form").bounds().bottom() <= px(height));
                window.click("cancel-task-form", cx);
                window.render_frame(cx);
                assert!(app.read(cx).task_list_focus.is_focused(window));
            });
            assert!(cx.debug_bounds("new-task-dialog").is_none());
        }
    });
}

#[gpui::test]
fn returning_to_tasks_keeps_the_selected_row(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.select_task("task_next", window, cx);
                app.navigate(Route::library_root(), cx);
                app.navigate(Route::Tasks, cx);
                assert!(app.task_selected("task_next"));
            })
        });
    });
}

#[gpui::test]
fn explicit_date_wins_over_the_quick_entry_title(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |_app, cx, _| {
        cx.update(|window, cx| {
            window.click("new-task", cx);
            window.input("Print agenda tomorrow 9am #event", cx);
            assert!(window.try_find("edit-parsed-date").is_some());
            window.click("Today", cx);
            assert!(window.try_find("edit-parsed-date").is_none());
            window.render_frame(cx);
        });
        assert!(cx.debug_bounds("task-tag-preview").is_some());
        cx.update(|window, cx| window.click("submit-task-form", cx));
        cx.run_until_parked();
    });
    let task = saved
        .tasks
        .iter()
        .find(|t| t.title == "Print agenda")
        .unwrap();
    assert_eq!(task.target_date, Local::now().date_naive().to_string());
    assert_eq!(task.target_time, "09:00");
    assert_eq!(task.tags, ["event"]);
}

#[gpui::test]
fn no_date_clears_the_parsed_day_and_time(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |_, cx, _| {
        cx.update(|window, cx| {
            window.click("new-task", cx);
            window.input("Print agenda tomorrow 9am", cx);
            window.click("No date", cx);
            window.click("submit-task-form", cx);
        });
        cx.run_until_parked();
    });
    let task = saved
        .tasks
        .iter()
        .find(|t| t.title == "Print agenda")
        .unwrap();
    assert!(task.target_date.is_empty());
    assert!(task.target_time.is_empty());
}

#[gpui::test]
fn narrow_list_waits_for_selection_and_inline_edit_only_changes_its_field(
    cx: &mut gpui::TestAppContext,
) {
    let saved = exercise_tasks(cx, |app, cx, _| {
        cx.simulate_resize(gpui::size(px(840.), px(720.)));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.reset_task_selection(cx));
            window.render_frame(cx);
            assert!(window.try_find("close-task-inspector").is_none());
        });
        let title = cx
            .debug_bounds("task-list-task_explore_castle")
            .unwrap()
            .center();
        cx.simulate_click(title, Default::default());
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("close-task-inspector").is_some());
        });
        let estimate = cx.debug_bounds("task-edit-estimate").unwrap().center();
        cx.simulate_click(estimate, Default::default());
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.input("45", cx);
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            let mut expected = form.original_fields.clone();
            expected.estimate_minutes = 45;
            assert_eq!(form.fields(cx).unwrap(), expected);
            window.click("submit-task-form", cx);
        });
        cx.run_until_parked();
    });
    let task = saved
        .tasks
        .iter()
        .find(|task| task.id == "task_explore_castle")
        .unwrap();
    assert_eq!(task.estimate_minutes, 45);
    assert_eq!(task.subtasks.len(), 2);
}

#[gpui::test]
#[ignore = "opens up to 1,000 tasks to measure GPUI redraws"]
fn task_list_draw_times(cx: &mut gpui::TestAppContext) {
    for tasks in [50, 500, 1_000] {
        exercise_list(cx, tasks - 2, |_, cx, _, _| {
            cx.simulate_resize(gpui::size(px(1440.), px(900.)));
            for state in ["at rest", "moving"] {
                let mut times = Vec::new();
                for i in 0..130 {
                    if state == "moving" {
                        // A new row now and then keeps the white on its way.
                        if i % 6 == 0 {
                            cx.simulate_keystrokes("down");
                        }
                        cx.executor().advance_clock(Duration::from_millis(16));
                    }
                    let elapsed = cx.update(|window, cx| {
                        let start = std::time::Instant::now();
                        window.refresh();
                        window.draw(cx).clear(cx);
                        start.elapsed()
                    });
                    if i >= 10 {
                        times.push(elapsed);
                    }
                }
                times.sort_unstable();
                eprintln!(
                    "{tasks} tasks {state}: median {:?}, 95th percentile {:?}, slowest {:?}",
                    times[60], times[114], times[119]
                );
            }
        });
    }
}

mod brick;
mod browsing;
mod drag;
mod fields;

#[gpui::test]
fn task_form_recovers_partial_input_and_repeat_settings_before_save(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.start_task_form(None, FormMode::Full, window, cx);
                let form = app.editable_task_form().unwrap();
                form.inputs[0].set_text("Water plants", cx);
                form.inputs[1].set_text("**Weekly**\n\n- Herbs", cx);
                form.inputs[2].set_text("2027-01-", cx);
                form.recurrence = Some(TaskRecurrence::Weekly);
                form.reminder_minutes = Some(15);
                app.journal_task_form(cx);
                let project = app.library_state.snapshot().unwrap().project_path.clone();
                app.tasks.form = None;
                app.tasks.forms = Default::default();
                app.load_task_forms(&project);
                assert!(app.has_task_form_to_resume());
                app.resume_task_form(window, cx);
                let form = app.editable_task_form().unwrap();
                assert_eq!(form.inputs[2].text(cx), "2027-01-");
                assert_eq!(form.inputs[1].text(cx), "**Weekly**\n\n- Herbs");
                form.inputs[2].set_text("2027-01-20", cx);
                app.submit_task_form(window, cx);
            });
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| assert!(app.tasks.form.is_none()));
    });
    let matching = saved
        .tasks
        .iter()
        .filter(|task| task.title == "Water plants")
        .collect::<Vec<_>>();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0].description, "**Weekly**\n\n- Herbs");
    assert_eq!(matching[0].recurrence, Some(TaskRecurrence::Weekly));
    assert_eq!(matching[0].reminder_minutes, Some(15));
}

#[gpui::test]
fn return_in_a_group_name_submits_the_group_and_keeps_the_task_list_open(
    cx: &mut gpui::TestAppContext,
) {
    exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.start_task_group(window, cx));
            window.render_frame(cx);
        });
        cx.simulate_input("Trips");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.tasks.group_draft.is_none());
            assert_eq!(app.tasks.group.label(), "Trips");
            assert!(app.tasks.form.is_none());
        });
    });
}

#[gpui::test]
fn tablet_task_swipe_preserves_confirmation_and_saves_completion(cx: &mut gpui::TestAppContext) {
    use gpui::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point};
    let saved = exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.form_factor = crate::ui::form_factor::FormFactor::Tablet;
                cx.notify();
            });
            window.render_frame(cx);
        });
        let name = "task-list-task_next";
        let rest = cx.debug_bounds(name).unwrap();
        let swipe = |cx: &mut gpui::VisualTestContext, dx, end| {
            for (touch_phase, x) in [(TouchPhase::Started, dx), (end, 0.)] {
                cx.simulate_event(ScrollEvent {
                    position: rest.center(),
                    delta: ScrollDelta::Pixels(point(px(x), px(0.))),
                    touch_phase,
                    source: ScrollSource::Touch,
                    ..Default::default()
                });
                cx.run_until_parked();
            }
        };
        swipe(cx, 99., TouchPhase::Cancelled);
        assert!(app.read_with(cx, |app, _| app.tasks.busy.is_empty()));
        swipe(cx, -420., TouchPhase::Ended);
        assert!(cx.debug_bounds(name).unwrap().left() < rest.left());
        app.read_with(cx, |app, _| {
            assert_eq!(app.tasks.pending_delete, None);
            assert!(app.tasks.busy.is_empty());
        });
        let trash = cx.debug_bounds("swipe-trash").unwrap().center();
        cx.simulate_click(trash, Default::default());
        cx.run_until_parked();
        assert!(
            app.read_with(cx, |app, _| app.tasks.pending_delete.as_deref()
                == Some("task_next"))
        );
        swipe(cx, 100., TouchPhase::Ended);
        assert!(cx.debug_bounds("swipe-trash").is_none());
        assert!(app.read_with(cx, |app, _| app.tasks.pending_delete.is_none()));
        assert_eq!(cx.debug_bounds(name).unwrap(), rest);
        swipe(cx, 100., TouchPhase::Ended);
    });
    let task = saved.tasks.iter().find(|t| t.id == "task_next").unwrap();
    assert_eq!(task.status, TaskStatus::Done);
}
