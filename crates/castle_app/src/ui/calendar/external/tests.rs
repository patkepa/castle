use super::*;
use serde_json::json;

#[cfg(target_os = "macos")]
mod review;

fn sample() -> Vec<u8> {
    let meeting = json!({
        "calendar":"work", "id":"review", "occurrence":1, "title":"Studio review",
        "start":"2026-12-23T12:30:00", "end":"2026-12-23T13:30:00", "all_day":false,
        "location":"Microsoft Teams", "url":"","notes":"Join <https://teams.microsoft.com/l/meetup-join/example?context=studio>"
    });
    let mut repeat = meeting.clone();
    repeat["occurrence"] = json!(2);
    repeat["start"] = json!("2026-12-24T12:30:00");
    repeat["end"] = json!("2026-12-24T13:30:00");
    let trip = json!({
        "calendar":"family", "id":"trip", "occurrence":1, "title":"Winter break",
        "start":"2026-12-23T00:00:00", "end":"2026-12-25T00:00:00", "all_day":true,
        "location":"", "url":"", "notes":""
    });
    let train = json!({
        "calendar":"family", "id":"train", "occurrence":1, "title":"Night train",
        "start":"2026-12-22T23:15:00", "end":"2026-12-23T06:45:00", "all_day":false,
        "location":"", "url":"", "notes":""
    });
    let events = vec![meeting.clone(), meeting, repeat, trip, train];
    json!({
        "access":"granted",
        "calendars":[
            {"id":"family","title":"Family","account":"iCloud","color":"green"},
            {"id":"work","title":"Design team","account":"Exchange","color":"blue"},
            {"id":"studio","title":"Project milestones","account":"Exchange","color":"amber"},
            {"id":"personal","title":"Personal","account":"Google","color":"violet"}
        ],
        "events":events
    })
    .to_string()
    .into_bytes()
}

// Exercise the asynchronous picker and projection without requesting access
// to the developer's calendar or displaying any real account information.
#[derive(Default)]
pub(super) struct Store {
    granted: bool,
    pub(super) response: Option<Vec<u8>>,
    queried: BTreeSet<String>,
}

impl Store {
    pub(super) fn read(
        &mut self,
        ids: &BTreeSet<String>,
        prompt: bool,
    ) -> async_channel::Receiver<Vec<u8>> {
        let (sender, receiver) = async_channel::bounded(1);
        self.queried = ids.clone();
        self.granted |= prompt || !ids.is_empty();
        let response = self.response.clone().unwrap_or_else(|| {
            if self.granted {
                sample()
            } else {
                br#"{"access":"ask"}"#.to_vec()
            }
        });
        sender.try_send(response).unwrap();
        receiver
    }
}

impl Connections {
    pub(in crate::ui::calendar) fn set_test_response(&mut self, reply: Option<&[u8]>) {
        self.store.response = reply.map(<[u8]>::to_vec);
    }

    pub(in crate::ui::calendar) fn queried(&self) -> &BTreeSet<String> {
        &self.store.queried
    }
}

fn day(date: &str) -> NaiveDate {
    date.parse().unwrap()
}

#[test]
fn selects_only_requested_calendars_and_deduplicates_occurrences_across_ranges() {
    let bytes = sample();
    let ids = BTreeSet::from(["work".into()]);
    let catalog = Catalog::read(&bytes, &ids);
    assert_eq!(catalog.calendars[0].title, "Design team");
    assert_eq!(catalog.events.len(), 2);
    let event = &catalog.events[0];
    assert_ne!(event.key, catalog.events[1].key);
    assert_eq!(event.key, Catalog::read(&bytes, &ids).events[0].key);
    assert_eq!(event.meeting.as_ref().unwrap().label, "Join Teams meeting");
    assert!(Catalog::read(&bytes, &BTreeSet::new()).events.is_empty());
    let mut denied: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    denied["access"] = json!("denied");
    let denied = Catalog::read(&serde_json::to_vec(&denied).unwrap(), &ids);
    assert!(denied.events.is_empty() && denied.calendars.is_empty());
    assert!(Catalog::read(b"invalid", &ids).access == Access::Error);
}

#[test]
fn overnight_and_all_day_events_share_the_grid_sidebar_and_busy_dates() {
    let catalog = Catalog::read(&sample(), &BTreeSet::from(["family".into()]));
    let events = &catalog.events;
    let first = day("2026-12-22");
    let dates = first.iter_days().take(4).collect();
    let days = schedule(&[], events, &[], None, dates);
    assert_eq!(days[0].items[0].time(), "23:15–24:00");
    let holiday = &days[1].items[0];
    assert_eq!(holiday.time(), "All day");
    assert!(!holiday.editable_event());
    assert!(
        holiday
            .label(days[1].date)
            .contains("Family, read-only, Green")
    );
    assert_eq!(days[1].items[1].time(), "00:00–06:45");
    assert!(days[2].items[0].ends_here);
    assert!(days[3].items.is_empty());
    assert_eq!(
        model::busy_days(&[], events, &[], first, days[3].date).len(),
        3
    );
    let now = days[1].date.and_hms_opt(7, 0, 0).unwrap();
    let upcoming = model::upcoming(&[], events, &[], now);
    assert_eq!(upcoming.len(), 1);
    assert_eq!(upcoming[0].1.len(), 1);
    assert_eq!(upcoming[0].1[0].title, "Winter break");
    assert_eq!(
        events[0].about(now.date()).text(),
        "Today all day through tomorrow. From Family."
    );
}

#[test]
fn coverage_merges_nearby_weeks_and_limits_distant_queries() {
    let mut coverage = Coverage {
        month: day("2026-12-01"),
        mini: day("2026-12-01"),
        year: false,
        today: day("2026-12-23"),
    };
    assert_eq!(coverage.spans(), [["2026-11-30", "2027-01-11"]]);
    coverage.year = true;
    coverage.today = day("2040-03-01");
    coverage.mini = day("2001-01-01");
    let spans = coverage.spans();
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[1], ["2026-01-01", "2027-01-01"]);
    assert_eq!(spans[2], ["2040-03-01", "2040-03-09"]);
}

#[test]
fn saves_only_device_calendar_ids_per_project_and_forgets_disconnected_events() {
    let root = tempfile::tempdir().unwrap();
    let project = Path::new("Studio.castle");
    let mut state = Connections::load(root.path(), project);
    assert!(state.choices.connected.is_empty());
    state
        .save(Choices {
            connected: BTreeSet::from(["work".into()]),
            ..Default::default()
        })
        .unwrap();
    state.catalog = Catalog::read(&sample(), &state.choices.visible());
    assert!(!state.events().is_empty());
    assert_eq!(
        fs::read_to_string(state.path.as_ref().unwrap()).unwrap(),
        r#"{"connected":["work"],"hidden":[]}"#
    );
    assert_eq!(
        Connections::load(root.path(), project).choices.connected,
        state.choices.connected
    );
    assert!(
        Connections::load(root.path(), Path::new("Other.castle"))
            .choices
            .connected
            .is_empty()
    );
    state.save(Choices::default()).unwrap();
    assert!(state.events().is_empty());
    assert!(
        Connections::load(root.path(), project)
            .choices
            .connected
            .is_empty()
    );
}

#[test]
fn remembers_hidden_calendars_separately_and_upgrades_existing_choices() {
    let root = tempfile::tempdir().unwrap();
    let project = Path::new("Studio.castle");
    let mut state = Connections::load(root.path(), project);
    let original = Choices::read(br#"["family","work"]"#);
    assert_eq!(original.visible().len(), 2);
    state.catalog = Catalog::read(&sample(), &original.visible());
    let mut choices = original.clone();
    choices.hidden.insert("work".into());
    state.save(choices).unwrap();
    assert_eq!(state.events().len(), 2);
    let saved = Connections::load(root.path(), project).choices;
    assert_eq!(saved.connected, original.connected);
    assert_eq!(saved.visible(), BTreeSet::from(["family".into()]));
    let mut disconnected = saved;
    disconnected.connected.remove("work");
    state.save(disconnected).unwrap();
    assert!(state.choices.hidden.is_empty());
    assert_eq!(state.choices.visible(), state.choices.connected);
}

#[test]
fn health_tracks_missing_sources_until_reconnected_and_forgets_names_on_revocation() {
    use super::health::Problem;
    let mut state = Connections::default();
    state.choices.connected = BTreeSet::from(["family".into(), "work".into()]);
    state.choices.hidden.insert("family".into());
    assert!(state.problem().is_none());
    let visible = state.choices.visible();
    state.apply_catalog(Catalog::read(&sample(), &visible));
    assert!(state.problem().is_none());
    assert_eq!(state.visible_count(), 1);
    let mut partial = Catalog::read(&sample(), &visible);
    partial.calendars.retain(|c| c.id != "family");
    state.apply_catalog(partial);
    state.invalidate();
    assert!(state.problem() == Some(Problem::Missing(1)));
    assert_eq!(state.names["family"], "Family · iCloud");
    assert_eq!(state.events().len(), 2);
    state.apply_catalog(Catalog::read(&sample(), &visible));
    assert!(state.problem().is_none());
    for (access, problem) in [
        (Access::Denied, Problem::Denied),
        (Access::Restricted, Problem::Restricted),
        (Access::Ask, Problem::NeedsPermission),
        (Access::Error, Problem::ReadFailed),
    ] {
        state.apply_catalog(Catalog {
            access,
            ..Default::default()
        });
        assert!(state.names.is_empty() && state.events().is_empty());
        assert!(state.problem() == Some(problem));
    }
}

#[test]
fn join_buttons_require_recognized_https_meeting_links() {
    let mut data: serde_json::Value = serde_json::from_slice(&sample()).unwrap();
    for (url, label) in [
        (
            "https://teams.microsoft.com/meet/123?p=abc",
            Some("Join Teams meeting"),
        ),
        (
            "https://meet.google.com/abc-defg-hij",
            Some("Join Google Meet"),
        ),
        ("https://eu.zoom.us/j/1234", Some("Join Zoom meeting")),
        (
            "https://teams.microsoft.com.evil.example/l/meetup-join/1",
            None,
        ),
        ("https://teams.microsoft.com@evil.example/meet/123", None),
        ("https://evil.example@teams.microsoft.com/meet/123", None),
        ("http://meet.google.com/abc", None),
        ("javascript:alert(1)", None),
    ] {
        data["events"][0]["notes"] = json!(url);
        let catalog = Catalog::read(
            &serde_json::to_vec(&data).unwrap(),
            &BTreeSet::from(["work".into()]),
        );
        assert_eq!(
            catalog.events[0].meeting.as_ref().map(|m| m.label),
            label,
            "{url}"
        );
    }
}
