use super::*;
use castle_runtime::{CalendarEvent, Task, TaskStatus};
use chrono::{NaiveDate, TimeZone};

fn event() -> CalendarEvent {
    serde_json::from_value(serde_json::json!({
        "id": "event_team", "noteId": "events/team", "route": "/events/team",
        "title": "Design review", "description": "", "kind": "work", "people": [],
        "date": "2026-12-17", "startTime": "00:05", "endTime": "12:00",
        "recurrence": "weekly", "repeatUntil": "2026-12-24"
    }))
    .unwrap()
}

fn task() -> Task {
    Task {
        id: "task_check".into(),
        note_id: "tasks/check".into(),
        title: "Review sketches".into(),
        target_date: "2026-12-23".into(),
        target_time: "23:55".into(),
        reminder_minutes: Some(0),
        ..Default::default()
    }
}

#[test]
fn inbox_follows_the_occurrence_across_midnight_and_reconciles_changes() {
    let mut inbox = Inbox::default();
    let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
    let at = Local
        .with_ymd_and_hms(2026, 12, 23, 23, 50, 0)
        .unwrap()
        .timestamp();
    let mut task = task();
    let mut event = event();
    let rebuild = |inbox: &mut Inbox, task: &Task, event: &CalendarEvent| {
        inbox.rebuild(
            std::slice::from_ref(task),
            std::slice::from_ref(event),
            today,
        );
    };
    rebuild(&mut inbox, &task, &event);
    assert_eq!(inbox.system_reminders().count(), 1);
    inbox.prefs.calendar_alerts = true;
    rebuild(&mut inbox, &task, &event);
    assert_eq!(inbox.system_reminders().count(), 2);
    inbox.tick(at - 1);
    assert!(inbox.active.is_empty());
    inbox.tick(at);
    assert_eq!(inbox.active.len(), 1);
    let event_id = inbox.reminders[0].id();
    assert_eq!(
        inbox.reminders[0].target,
        Target::Event(event.note_id.clone(), today.succ_opt().unwrap())
    );
    inbox.prefs.actions.insert(event_id.clone(), Some(at + 600));
    rebuild(&mut inbox, &task, &event);
    inbox.tick(at + 599);
    assert_eq!(inbox.active.len(), 1);
    assert!(!inbox.reminders[0].calendar);
    inbox.tick(at + 600);
    assert_eq!(inbox.active.len(), 2);
    inbox.prefs.actions.insert(event_id, None);
    task.status = TaskStatus::Done;
    rebuild(&mut inbox, &task, &event);
    inbox.tick(at + 600);
    assert!(inbox.active.is_empty());
    assert_eq!(inbox.system_reminders().count(), 0);
    event.start_time = "00:10".into();
    rebuild(&mut inbox, &task, &event);
    inbox.tick(at + 600);
    assert_eq!(inbox.active.len(), 1);
    inbox.tick(at + 90000);
    assert!(inbox.active.is_empty());
}

#[test]
fn inbox_preferences_round_trip_without_titles_or_chat_text() {
    let mut prefs = Preferences::default();
    prefs.incoming.push(schedule::Arrival {
        target: Target::Event(
            "events/team".into(),
            NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
        ),
        at: 20,
    });
    prefs.actions.insert("dismissed".to_owned(), None);
    prefs.actions.insert("snoozed".to_owned(), Some(35));
    let bytes = serde_json::to_vec(&prefs).unwrap();
    let restored: Preferences = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored.actions, prefs.actions);
    assert_eq!(restored.incoming[0].target.note(), "events/team");
}
