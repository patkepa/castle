use super::*;
use gpui::VisualTestContext;

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui::test]
fn picking_a_time_dates_the_task_and_clearing_the_day_drops_dependent_fields(
    cx: &mut gpui::TestAppContext,
) {
    let saved = exercise_tasks(cx, |app, cx, _| {
        click(cx, "new-task");
        cx.simulate_input("Review draft");
        click(cx, "expand-task-form");
        click(cx, "task-time");
        click(cx, "picker-hour-plus");
        click(cx, "picker-minute-minus");
        click(cx, "picker-apply");
        let today = Local::now().date_naive().to_string();
        app.update(cx, |app, cx| {
            let form = app.tasks.form.as_mut().unwrap();
            assert_eq!(form.inputs[2].text(cx), today);
            assert_eq!(form.inputs[3].text(cx), "10:59");
            form.recurrence = Some(TaskRecurrence::Weekly);
            form.reminder_minutes = Some(15);
        });
        click(cx, "task-time");
        click(cx, "picker-minute-plus");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("field-options").is_none());
        app.read_with(cx, |app, cx| {
            assert_eq!(app.tasks.form.as_ref().unwrap().inputs[3].text(cx), "10:59")
        });
        click(cx, "task-date");
        click(cx, "picker-clear");
        app.read_with(cx, |app, cx| {
            let fields = app.tasks.form.as_ref().unwrap().fields(cx).unwrap();
            assert!(fields.target_date.is_empty());
            assert!(fields.target_time.is_empty());
            assert_eq!(fields.recurrence, None);
            assert_eq!(fields.reminder_minutes, None);
        });
        click(cx, "task-deadline");
        click(cx, "picker-today");
        click(cx, "task-deadline");
        cx.simulate_keystrokes("right enter");
        cx.run_until_parked();
        let tomorrow = Local::now().date_naive().succ_opt().unwrap().to_string();
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.tasks.form.as_ref().unwrap().inputs[4].text(cx),
                tomorrow
            )
        });
        click(cx, "submit-task-form");
    });
    let task = saved
        .tasks
        .iter()
        .find(|t| t.title == "Review draft")
        .unwrap();
    assert!(task.target_date.is_empty());
    assert_eq!(
        reserved_value(&task.tags, DEADLINE),
        Local::now().date_naive().succ_opt().unwrap().to_string()
    );
}

#[gpui::test]
fn people_search_adds_by_name_or_alias_without_submitting_the_form(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, _| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_task_form(Some("task_next"), window, cx)
            })
        });
        click(cx, "task-people");
        cx.simulate_input("missing");
        cx.simulate_keystrokes("enter");
        assert!(!app.read_with(cx, |app, cx| app.task_has_unsaved(cx)));
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("zOE");
        cx.run_until_parked();
        assert!(cx.debug_bounds("task-people-result-0").is_some());
        assert!(cx.debug_bounds("task-people-result-1").is_none());
        cx.simulate_keystrokes("cmd-a backspace");
        cx.run_until_parked();
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            let people = &app.tasks.form.as_ref().unwrap().people;
            assert_eq!(people.len(), 1);
            assert_eq!(
                app.library_state
                    .snapshot()
                    .unwrap()
                    .note_by_id(&people[0])
                    .unwrap()
                    .title,
                "Zoë"
            );
        });
        cx.simulate_input("zOE");
        cx.run_until_parked();
        assert!(cx.debug_bounds("task-people-result-0").is_none());
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("sandy");
        cx.run_until_parked();
        let alex = cx.debug_bounds("task-people-result-0").unwrap();
        cx.simulate_click(alex.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        let zoe = app.read_with(cx, |app, _| {
            let people = &app.tasks.form.as_ref().unwrap().people;
            assert_eq!(people.len(), 2);
            people[0].clone()
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(SharedString::from(format!("task-people-remove-{zoe}")), cx);
        });
        click(cx, "submit-task-form");
    });
    let people = &saved
        .tasks
        .iter()
        .find(|t| t.id == "task_next")
        .unwrap()
        .people;
    assert_eq!(people.len(), 1);
    assert_eq!(saved.note_by_id(&people[0].note_id).unwrap().title, "Alex");
}
