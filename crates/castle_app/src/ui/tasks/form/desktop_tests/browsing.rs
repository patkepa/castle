use super::*;
use gpui::VisualTestContext;

fn browse(app: &Entity<CastleApp>, cx: &mut VisualTestContext, keys: &str, expected: &str) {
    cx.simulate_keystrokes(keys);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let app = app.read(cx);
        let selected = app.tasks.selected.as_ref().unwrap();
        assert_eq!(selected.id, expected, "{keys}");
        assert!(!selected.automatic);
        assert!(app.task_list_focus.is_focused(window));
    });
}

#[gpui::test]
fn arrows_browse_the_board_and_shift_moves_the_same_card_across_columns(
    cx: &mut gpui::TestAppContext,
) {
    let saved = exercise_with_events(cx, |app, cx, session, events| {
        let add = |title: &str, status, cx: &mut VisualTestContext| {
            let id = session
                .client()
                .create_task(CreateTaskInput {
                    fields: TaskFields {
                        title: title.into(),
                        status,
                        ..Default::default()
                    },
                })
                .unwrap()
                .task
                .id;
            drag::publish_move(&app, cx, events);
            id
        };
        let one = add("First", TaskStatus::InProgress, cx);
        let two = add("Second", TaskStatus::InProgress, cx);
        let done = add("Finished", TaskStatus::Done, cx);
        drag::show_board(&app, cx, session);
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| app.focus_shell(window, cx));
        });
        browse(&app, cx, "down", "task_next");
        browse(&app, cx, "down", "task_next");
        browse(&app, cx, "right", &two);
        browse(&app, cx, "up", &one);
        browse(&app, cx, "right", &done);
        browse(&app, cx, "right", &done);
        browse(&app, cx, "left", &one);

        for (key, status) in [
            ("shift-left", TaskStatus::Todo),
            ("shift-right", TaskStatus::InProgress),
            ("shift-right", TaskStatus::InReview),
            ("shift-right", TaskStatus::Blocked),
            ("shift-right", TaskStatus::Done),
        ] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            drag::publish_move(&app, cx, events);
            cx.update(|window, cx| {
                let app = app.read(cx);
                assert!(app.task_list_focus.is_focused(window));
                assert!(app.task_selected(&one));
                assert_eq!(app.selected_task().unwrap().status, status);
            });
        }
        let board = app.read_with(cx, |app, _| app.tasks.board_horizontal_scroll.bounds());
        assert!(board.contains(&cx.debug_bounds("task-column-done").unwrap().center()));

        app.update(cx, |app, cx| {
            let mut preferences = app.library_state.preferences().clone();
            preferences.show_empty_task_columns = false;
            app.library_state
                .apply(RuntimeEvent::ViewPreferencesChanged {
                    epoch: session.epoch(),
                    preferences: Ok(preferences),
                });
            cx.notify();
        });
        for (key, status) in [
            ("shift-left", TaskStatus::InProgress),
            ("shift-right", TaskStatus::Done),
        ] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            drag::publish_move(&app, cx, events);
            app.read_with(cx, |app, _| {
                assert!(app.task_selected(&one));
                assert_eq!(app.selected_task().unwrap().status, status);
            });
        }
    });
    assert_eq!(
        saved
            .tasks
            .iter()
            .find(|t| t.title == "First")
            .unwrap()
            .status,
        TaskStatus::Done
    );
}

#[gpui::test]
fn narrow_browsing_opens_details_on_return_and_cancelling_a_draft_keeps_the_filter(
    cx: &mut gpui::TestAppContext,
) {
    exercise_tasks(cx, |app, cx, _| {
        cx.simulate_resize(gpui::size(px(520.), px(420.)));
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.reset_task_selection(cx);
                app.focus_shell(window, cx);
            });
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("end");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(app.read(cx).task_selected("task_next"));
            assert!(window.try_find("close-task-inspector").is_none());
        });
        cx.simulate_keystrokes("enter");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("close-task-inspector").is_some());
            app.update(cx, |app, cx| {
                app.task_search_input
                    .update(cx, |input, cx| input.set_text("Next", cx));
            });
        });
        cx.simulate_keystrokes("c");
        cx.simulate_input("A task title that extends beyond the available width of the dialog");
        cx.simulate_click(gpui::point(px(3.), px(3.)), Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            assert!(form.inputs[0].contains_focus(window, cx));
        });
        cx.simulate_keystrokes("tab tab shift-tab");
        cx.update(|window, cx| {
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            assert!(form.inputs[1].contains_focus(window, cx));
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            window.render_frame(cx);
            let app = app.read(cx);
            assert!(app.tasks.form.is_none());
            assert_eq!(app.task_search_input.read(cx).text(), "Next");
            assert!(app.task_selected("task_next"));
            assert!(app.task_list_focus.is_focused(window));
        });
    });
}

#[gpui::test]
fn status_menu_cancel_confirm_toggle_and_edit_work_from_the_list(cx: &mut gpui::TestAppContext) {
    let saved = exercise_with_events(cx, |app, cx, _, events| {
        cx.update(|_, cx| cx.set_reduce_motion(true));
        browse(&app, cx, "down", "task_next");
        cx.simulate_keystrokes("s");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .within("popup-menu")
                    .try_find_by_label("In progress")
                    .is_some()
            );
        });
        cx.simulate_keystrokes("down escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let app = app.read(cx);
            assert!(app.tasks.status_menu.is_none());
            assert!(app.task_list_focus.is_focused(window));
            assert_eq!(app.selected_task().unwrap().status, TaskStatus::Todo);
        });
        cx.simulate_keystrokes("s down enter");
        cx.run_until_parked();
        drag::publish_move(&app, cx, events);
        app.read_with(cx, |app, _| {
            assert_eq!(app.selected_task().unwrap().status, TaskStatus::InProgress);
        });
        cx.simulate_keystrokes("x");
        cx.run_until_parked();
        drag::publish_move(&app, cx, events);
        cx.simulate_keystrokes("e");
        cx.update(|window, cx| {
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            assert_eq!(form.status, TaskStatus::Done);
            assert!(form.inputs[0].contains_focus(window, cx));
        });
    });
    assert_eq!(
        saved
            .tasks
            .iter()
            .find(|t| t.id == "task_next")
            .unwrap()
            .status,
        TaskStatus::Done
    );
}

#[gpui::test]
fn c_opens_one_modal_and_shortcuts_leave_search_and_markdown_alone(cx: &mut gpui::TestAppContext) {
    let saved = exercise_with_events(cx, |app, cx, _, events| {
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_keystrokes("cmd-f c s e x shift-right");
        cx.update(|window, cx| {
            let app = app.read(cx);
            assert!(app.tasks.form.is_none() && app.tasks.status_menu.is_none());
            assert!(app.tasks.busy.is_empty());
            assert!(app.task_search_input.focus_handle(cx).is_focused(window));
        });
        cx.simulate_keystrokes("escape c");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            assert!(form.inputs[0].contains_focus(window, cx));
            assert!(form.inputs[0].text(cx).is_empty());
        });
        cx.simulate_keystrokes("enter");
        app.read_with(cx, |app, _| {
            assert!(app.tasks.form.as_ref().unwrap().error.is_some())
        });
        cx.simulate_input("Review agenda tomorrow 10am #work");
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            assert!(form.inputs[1].contains_focus(window, cx));
        });
        cx.simulate_input("Check minutes");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("Send notes");
        cx.simulate_keystrokes("cmd-enter");
        cx.run_until_parked();
        drag::publish_move(&app, cx, events);
        cx.update(|window, cx| {
            let app = app.read(cx);
            assert!(app.tasks.form.is_none());
            assert!(app.task_list_focus.is_focused(window));
            assert_eq!(app.selected_task().unwrap().title, "Review agenda");
        });
    });
    assert_eq!(saved.tasks.len(), 3);
    let new = saved
        .tasks
        .iter()
        .find(|t| t.title == "Review agenda")
        .unwrap();
    assert_eq!(new.target_time, "10:00");
    assert_eq!(new.tags, ["work"]);
    assert!(new.description.contains("Check minutes"));
    assert!(new.description.contains("Send notes"));
}

#[gpui::test]
fn shift_arrows_browse_filtered_rows_from_the_shell_and_reopen_details(
    cx: &mut gpui::TestAppContext,
) {
    exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| app.focus_shell(window, cx));
        });
        browse(&app, cx, "shift-down", "task_next");
        browse(&app, cx, "down", "task_next");
        browse(&app, cx, "shift-down", "task_explore_castle");
        browse(&app, cx, "shift-up", "task_next");
        browse(&app, cx, "shift-up", "task_explore_castle");
        cx.update(|window, cx| window.click("close-task-inspector", cx));
        browse(&app, cx, "shift-down", "task_explore_castle");
        cx.update(|window, _| assert!(window.try_find("close-task-inspector").is_some()));

        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("Next");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_shell(window, cx));
            window.render_frame(cx);
        });
        browse(&app, cx, "shift-up", "task_next");
        browse(&app, cx, "shift-down", "task_next");
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input(" nonexistent");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_shell(window, cx));
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("shift-up shift-down");
        app.read_with(cx, |app, _| assert!(app.tasks.selected.is_none()));
    });
}

#[gpui::test]
fn shift_arrows_leave_task_inputs_and_drafts_alone(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        cx.simulate_keystrokes("cmd-f shift-down");
        cx.update(|window, cx| {
            assert!(
                app.read(cx)
                    .task_search_input
                    .focus_handle(cx)
                    .is_focused(window)
            );
            assert!(app.read(cx).task_selected("task_explore_castle"));
            window.click("new-task", cx);
            window.input("Keep this draft", cx);
            app.update(cx, |app, cx| app.focus_shell(window, cx));
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("shift-up");
        app.read_with(cx, |app, cx| {
            let form = app.tasks.form.as_ref().unwrap();
            assert_eq!(form.inputs[0].text(cx), "Keep this draft");
            assert!(form.error.is_none());
        });
    });
}

#[gpui::test]
fn shift_arrows_follow_board_columns_and_reveal_offscreen_cards(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, session, events| {
        let last = session
            .client()
            .create_task(CreateTaskInput {
                fields: TaskFields {
                    title: "Cancelled task".into(),
                    status: TaskStatus::Cancelled,
                    ..Default::default()
                },
            })
            .unwrap()
            .task
            .id;
        loop {
            let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
            if matches!(event, RuntimeEvent::ContentChanged { .. }) {
                app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
                break;
            }
        }
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            window.click("Board", cx);
        });
        loop {
            let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
            if matches!(event, RuntimeEvent::ViewPreferencesChanged { .. }) {
                app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
                break;
            }
        }
        cx.update(|window, cx| {
            window.render_frame(cx);
            cx.set_reduce_motion(false);
        });
        let board = app.read_with(cx, |app, _| app.tasks.board_horizontal_scroll.clone());
        assert!(app.read_with(cx, |app, _| app.tasks.selected.is_none()));
        browse(&app, cx, "shift-up", &last);
        // The inspector slides in and narrows the board after the first frame.
        for _ in 0..28 {
            advance_frame(cx, 16);
        }
        assert!(board.offset().x < px(0.));
        assert!(
            board
                .bounds()
                .contains(&cx.debug_bounds("task-column-cancelled").unwrap().center())
        );
        browse(&app, cx, "shift-down", "task_explore_castle");
        assert!(
            board
                .bounds()
                .contains(&cx.debug_bounds("task-column-todo").unwrap().center())
        );
        browse(&app, cx, "shift-down", "task_next");
        browse(&app, cx, "shift-down", &last);
        browse(&app, cx, "shift-up", "task_next");
    });
}
