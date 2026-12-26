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
