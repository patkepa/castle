use super::*;

#[gpui::test]
fn inbox_only_announces_new_synced_items_and_opens_the_task(cx: &mut TestAppContext) {
    use castle_runtime::{CreateTaskInput, TaskFields};
    let (app, cx, fixture) = open(cx);
    let add = |title: &str, from_sync| {
        let task = fixture
            .session
            .client()
            .create_task(CreateTaskInput {
                fields: TaskFields {
                    title: title.into(),
                    ..Default::default()
                },
            })
            .unwrap()
            .task;
        loop {
            let mut event = fixture
                .events
                .recv_timeout(Duration::from_secs(30))
                .unwrap();
            if let RuntimeEvent::ContentChanged { synced, .. } = &mut event {
                assert!(!*synced);
                *synced = from_sync;
                break (task, event);
            }
        }
    };
    let (_, own) = add("Local edit", false);
    app.update(cx, |app, cx| app.apply_runtime_event(own, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-badge").is_none());
    let (task, change) = add("Shared plan", true);
    app.update(cx, |app, cx| app.apply_runtime_event(change.clone(), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-preview").is_some());
    click(cx, "inbox-preview");
    assert!(cx.debug_bounds("inbox-preview").is_none());
    cx.update(|window, cx| {
        window.click(
            gpui::SharedString::from(format!("inbox-open-added-{}", task.note_id)),
            cx,
        )
    });
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.route.is_tasks() && !a.inbox.open));
    click(cx, "top-bar-inbox");
    cx.update(|window, cx| {
        window.click(
            gpui::SharedString::from(format!("inbox-dismiss-added-{}", task.note_id)),
            cx,
        )
    });
    app.update(cx, |app, cx| app.apply_runtime_event(change, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-empty").is_some());
    fixture.session.shutdown();
}

#[gpui::test]
fn inbox_is_the_last_square_and_closes_without_navigating(cx: &mut TestAppContext) {
    for layout in [FormFactor::Desktop, FormFactor::Tablet, FormFactor::Phone] {
        let (app, cx, fixture) = open_layout(cx, layout, |_| {});
        for width in [1240., 640., 320.] {
            cx.simulate_resize(size(px(width), px(730.)));
            draw_frames(cx, 3);
            let tile = cx.debug_bounds("top-bar-inbox").unwrap();
            assert_eq!(tile.size.width, tile.size.height);
            assert_eq!(tile.right(), px(width - GAP), "{layout:?}");
            let before = app.read_with(cx, |a, _| a.route.clone());
            click(cx, "top-bar-inbox");
            let panel = cx.debug_bounds("inbox-panel").unwrap();
            assert!(panel.left() >= px(0.) && panel.right() == tile.right());
            assert!(panel.top() >= tile.bottom());
            assert!(cx.debug_bounds("inbox-empty").is_some());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(cx.debug_bounds("inbox-panel").is_none());
            assert_eq!(before, app.read_with(cx, |a, _| a.route.clone()));
        }
        fixture.session.shutdown();
    }
}

#[gpui::test]
fn inbox_opens_the_calendar_occurrence_and_snoozes_a_task(cx: &mut TestAppContext) {
    use chrono::{Local, TimeDelta, TimeZone, Timelike};
    let now = Local::now().naive_local();
    let event = now + TimeDelta::minutes(10);
    let (app, cx, fixture) = open_with(cx, |library| {
        let folder = library.join(format!("events/{}", event.format("%Y")));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("team.md"), format!(
            "---\ntype: calendar_event\nschema_version: 1\nid: event_team\ntitle: Team\ndate: \"{}\"\nstart: \"{}\"\nkind: work\n---\n\n# Team\n",
            event.date(), event.format("%H:%M")
        )).unwrap();
        fs::create_dir_all(library.join("tasks")).unwrap();
        fs::write(library.join("tasks/call.md"), format!(
            "---\ntype: task\nschema_version: 1\nid: task_call\ntitle: Call\nstatus: todo\ndue_date: \"{}\"\ndue_time: \"{}\"\nreminder_minutes: 0\n---\n\n# Call\n",
            now.date(), now.format("%H:%M")
        )).unwrap();
    });
    let (task, event_id, note) = app.update(cx, |app, cx| {
        app.sync_task_reminders(false, cx);
        cx.notify();
        let task = app.inbox.system_reminders().next().unwrap();
        let note = app.library_state.snapshot().unwrap().calendar_events[0]
            .note_id
            .clone();
        let at = Local
            .from_local_datetime(&event.with_second(0).unwrap().with_nanosecond(0).unwrap())
            .earliest()
            .unwrap()
            .timestamp()
            - 900;
        let event_id = format!(
            "event.{}.{}:{at}",
            castle_runtime::source_revision("event_team"),
            event.date()
        );
        (format!("{}:{}", task.key, task.at), event_id, note)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-badge").is_some());
    click(cx, "top-bar-inbox");
    cx.update(|window, cx| {
        window.click(gpui::SharedString::from(format!("inbox-snooze-{task}")), cx)
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.inbox.system_reminders().next().unwrap().at > Local::now().timestamp());
    });
    cx.update(|window, cx| {
        window.click(
            gpui::SharedString::from(format!("inbox-open-{event_id}")),
            cx,
        )
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.route,
            Route::Calendar {
                date: Some(event.date()),
                event: Some(note)
            }
        );
        assert!(!app.inbox.open);
    });
    fixture.session.shutdown();
}
