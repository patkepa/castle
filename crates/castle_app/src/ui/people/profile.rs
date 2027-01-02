//! What Castle knows about a person or group: a few sentences, and what they
//! are connected to.

use super::*;
use crate::ui::{
    controls::panel_button,
    panel::{PANEL_INSET, section_heading},
    sentence::{ASIDE, Sentence, Target, capitalized, count, day, day_name},
    tasks::stone::status_label,
};
use castle_runtime::{CalendarEvent, CatalogNote, Task};
use chrono::{Local, NaiveDate};

/// How many events a profile lists.
const EVENTS: usize = 4;
/// The words in a profile that has the page to itself are no wider than this.
pub(super) const COLUMN: f32 = 640.;

/// The values of a label that lists several, without what isn't known.
fn listed(label: &str) -> impl Iterator<Item = &str> {
    label
        .split(", ")
        .filter(|value| !value.is_empty() && *value != "Unknown")
}

/// "Harbor Commons", or "Design at Northstar Labs".
fn known_place(path: &str) -> Option<String> {
    let mut parts = path.split(" / ").filter(|part| *part != "Unknown");
    let group = parts.next()?;
    Some(match (parts.next(), parts.next()) {
        (None, _) => group.to_owned(),
        (Some(company), None) => company.to_owned(),
        (Some(company), Some(department)) => format!("{department} at {company}"),
    })
}

/// Who someone is, in a few sentences.
fn describe_person(node: &RelationshipNode) -> Sentence {
    let mut about = Sentence::default();
    let ties = listed(&node.alignment_label)
        .enumerate()
        .map(|(index, tie)| match index {
            0 => tie.to_owned(),
            _ => tie.to_lowercase(),
        })
        .collect::<Vec<_>>();
    let mut places = listed(&node.known_from_label)
        .filter_map(known_place)
        .collect::<Vec<_>>();
    let mut department = node.department_label.as_str();
    if let [place] = &mut places[..]
        && !department.is_empty()
        && node.known_from_label.matches(" / ").count() == 1
    {
        *place = format!("{department} at {place}");
        department = "";
    } else if places.iter().any(|place| place.contains(department)) {
        department = "";
    }
    fn names(names: &[String]) -> Vec<&str> {
        names.iter().map(String::as_str).collect()
    }
    if !ties.is_empty() {
        about = about.strong_list(&names(&ties));
    }
    if !places.is_empty() {
        let from = if ties.is_empty() {
            "Known from"
        } else {
            "from"
        };
        about = about.words(from).strong_list(&names(&places));
    }
    if !about.is_empty() {
        about = about.words(".");
    }
    if !node.location.is_empty() && node.location != "Unknown" {
        about = about.words("Based in");
        about = match web_address(&node.maps_url) {
            Some(map) => about.name(node.location.clone(), Target::Web(map)),
            None => about.strong(node.location.clone()),
        }
        .words(".");
    }
    if !department.is_empty() {
        about = about.words("Works in").strong(department).words(".");
    }
    if !node.relation_label.is_empty() {
        about = about
            .words("The relationship is")
            .strong(node.relation_label.to_lowercase())
            .words(".");
    }
    if !node.status.is_empty() {
        about = about
            .words("Marked as")
            .strong(node.status.replace('_', " "))
            .words(".");
    }
    about
}

/// What a group is part of, and how many people are in it.
fn describe_group(index: &RelationshipIndex<'_>, node: &RelationshipNode) -> Sentence {
    let people = count(index.people_in(&node.id).len() as i64, "1 person", "people");
    if node.kind == Kind::Root {
        let groups = index.children_of(&node.id).len();
        let groups = count(groups as i64, "1 group", "groups");
        return Sentence::default()
            .strong(people)
            .words("in")
            .strong(groups)
            .words(".");
    }
    match index
        .parent_of(&node.id)
        .filter(|parent| parent.kind != Kind::Root)
    {
        Some(parent) => Sentence::new("Part of")
            .strong(parent.label.clone())
            .words(", with")
            .strong(people)
            .words("."),
        None => Sentence::new("A group with").strong(people).words("."),
    }
}

/// The address, if it leads to a page on the web.
pub(super) fn web_address(address: &str) -> Option<String> {
    Url::parse(address)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(|url| url.to_string())
}

impl CastleApp {
    /// The profile beside the graph or a list, or over the graph's right side.
    pub(super) fn profile_panel(
        &self,
        library: &AppSnapshot,
        index: &RelationshipIndex<'_>,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> Div {
        self.side_panel()
            .w(px(PROFILE_WIDTH - GAP))
            .child(self.profile_header(library, node, true, cx))
            .child(
                div()
                    .id("person-profile-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.people.profile_scroll)
                    .px(px(PANEL_INSET))
                    .pb(px(24.))
                    .child(self.person_profile_body(library, index, node, cx)),
            )
    }

    /// The profile beside the narrow list of the split view, which has the
    /// rest of the page.
    pub(super) fn profile_page(
        &self,
        library: &AppSnapshot,
        index: &RelationshipIndex<'_>,
        selected: Option<&RelationshipNode>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = &self.people.editor {
            return self.render_person_editor(editor, cx).into_any_element();
        }
        let page = self.side_panel().flex_1().min_w_0();
        let Some(node) = selected else {
            return page
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child("Choose someone to see how you know them.")
                .into_any_element();
        };
        let words = div()
            .w_full()
            .max_w(px(COLUMN))
            .mx_auto()
            .child(self.profile_header(library, node, false, cx).px_0())
            .child(self.person_profile_body(library, index, node, cx));
        let page = page.child(
            div()
                .id("person-profile-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.people.profile_scroll)
                .px(px(PANEL_INSET))
                .pt(px(20.))
                .pb(px(40.))
                .child(words),
        );
        super::super::motion::floating_panel("profile-in", page.relative(), px(0.))
            .into_any_element()
    }

    /// The name, and what can be done with the profile.
    fn profile_header(
        &self,
        library: &AppSnapshot,
        node: &RelationshipNode,
        closes: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let note = profile_note(library, node);
        let editable = node.kind == Kind::Person && self.client.is_some();
        let edit = note.filter(|_| editable).map(|note| {
            let (id, name) = (note.id.clone(), node.label.clone());
            panel_button("person-edit-profile", "edit", "Edit profile", cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_person_editor(id.clone(), name.clone(), window, cx);
                },
            ))
        });
        let remove = note.filter(|_| editable).map(|note| {
            let id = note.id.clone();
            panel_button("person-remove", "trash", "Remove person", cx)
                .size(self.metrics().menu_row)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_note_removal(id.clone(), window, cx);
                }))
        });
        let close = closes.then(|| {
            panel_button("person-close-profile", "cross", "Close details", cx).on_click(
                cx.listener(|this, _, _, cx| {
                    this.clear_person_selection();
                    cx.notify();
                }),
            )
        });
        self.document_drag_source(div().id("person-header"), cx)
            .flex_none()
            .pt(px(20.))
            .pl(px(PANEL_INSET))
            .pr(px(10.))
            .flex()
            .items_start()
            .gap(px(12.))
            .when_some(library.asset_path(&node.avatar_url), |header, path| {
                header.child(img(path).flex_none().size(px(44.)).rounded(px(6.)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(HEAD_FONT)
                    .text_size(px(21.))
                    .line_height(px(27.))
                    .child(crate::ui::brick::heading(node.label.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .children(edit)
                    .children(remove)
                    .children(close),
            )
    }

    pub(super) fn person_profile_body(
        &self,
        library: &AppSnapshot,
        index: &RelationshipIndex<'_>,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = Local::now().date_naive();
        let (about, people) = match node.kind {
            Kind::Person => (describe_person(node), index.contacts()),
            _ => (describe_group(index, node), index.people_in(&node.id)),
        };
        let heading = match node.kind {
            Kind::Person => "Knows",
            _ => "People",
        };
        let people = people.into_iter().map(|person| {
            let id = person.id.clone();
            let row = self
                .link_row(
                    format!("people-row-related-{id}"),
                    person.label.clone(),
                    person.alignment_label.clone(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_relationship(&id, cx);
                }));
            self.relationship_item_menu(row, person.id.as_str().into(), false, cx)
        });
        let people = people.collect::<Vec<_>>();
        div()
            .child(self.sentence("person-about", &about, ASIDE, cx).mt(px(14.)))
            .children(self.person_tasks(library, node, cx))
            .children(
                (!people.is_empty())
                    .then(|| div().child(section_heading(heading)).children(people)),
            )
            .children(self.person_places(node, cx))
            .children(self.person_events(library, node, today, cx))
            .children(self.person_mentions(library, node, cx))
            .children(self.person_note(library, node, today, cx))
    }

    /// The open tasks someone is on.
    fn person_tasks(
        &self,
        library: &AppSnapshot,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut rows = open_tasks(library, node)
            .map(|task| {
                let id = task.id.clone();
                self.link_row(
                    format!("person-task-{id}"),
                    task.title.clone(),
                    status_label(task.status),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_task_in_tasks(&id, window, cx);
                }))
            })
            .peekable();
        rows.peek()?;
        Some(div().child(section_heading("On it")).children(rows))
    }

    /// All addresses, if there is more than the one in the sentence.
    fn person_places(&self, node: &RelationshipNode, cx: &mut Context<Self>) -> Option<Div> {
        if node.locations.len() < 2 {
            return None;
        }
        let rows = node.locations.iter().enumerate().map(|(index, place)| {
            let row = self.link_row(
                format!("people-location-{index}"),
                place.address.clone(),
                place.label.clone(),
            );
            match web_address(&place.maps_url) {
                Some(map) => row.on_click(cx.listener(move |_, _, _, cx| cx.open_url(&map))),
                None => row.cursor_default(),
            }
        });
        let rows = rows.collect::<Vec<_>>();
        Some(div().child(section_heading("Places")).children(rows))
    }

    fn person_events(
        &self,
        library: &AppSnapshot,
        node: &RelationshipNode,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut events = events_with(library, node).collect::<Vec<_>>();
        events.sort_by(|left, right| right.date.cmp(&left.date));
        let mut rows = events
            .into_iter()
            .take(EVENTS)
            .map(|event| {
                let id = event.note_id.clone();
                self.link_row(
                    format!("person-event-{}", event.id),
                    event.title.clone(),
                    event_day(event, today),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.navigate(Route::Note(id.clone()), cx);
                    this.focus_shell(window, cx);
                }))
            })
            .peekable();
        rows.peek()?;
        Some(div().child(section_heading("Events")).children(rows))
    }

    /// The notes that mention someone, without the tasks and events above.
    fn person_mentions(
        &self,
        library: &AppSnapshot,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let content = library.note_content(&profile_note(library, node)?.id)?;
        let tasks = open_tasks(library, node).map(|task| task.note_id.as_str());
        let events = events_with(library, node).map(|event| event.note_id.as_str());
        let mut listed = tasks.chain(events).collect::<HashSet<_>>();
        let notes = content.backlinks.iter().filter_map(|backlink| {
            let id = backlink.source_note_id.as_str();
            listed.insert(id).then(|| library.note_by_id(id))?
        });
        let mut rows = notes
            .map(|note| self.note_row_beside("person-mention", library, note, cx))
            .peekable();
        rows.peek()?;
        Some(div().child(section_heading("In notes")).children(rows))
    }

    /// What is written about someone.
    fn person_note(
        &self,
        library: &AppSnapshot,
        node: &RelationshipNode,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let quiet = |words: &'static str| div().text_color(rgb(MUTED)).child(words);
        let Some(note) = profile_note(library, node) else {
            // Groups have no notes of their own.
            return (node.kind == Kind::Person)
                .then(|| div().mt(px(24.)).child(quiet("No note is linked.")));
        };
        let edited = note.modified_at.get(..10).unwrap_or(&note.modified_at);
        let edited = edited.parse().map(|date| day(date, today));
        let heading = section_heading("Note").when_some(edited.ok(), |heading, day| {
            heading.child(format!("Edited {day}"))
        });
        let text = match library.note_content(&note.id) {
            Some(content) if !content.content.trim().is_empty() => self
                .render_description(without_title(&content.content, node), &note.id, cx)
                .line_height(px(21.))
                .text_color(rgb(QUIET)),
            Some(_) => quiet("This note is empty."),
            None => quiet("This person’s note could not be loaded."),
        };
        Some(div().child(heading).child(text))
    }
}

fn is_note(id: &str, node: &RelationshipNode) -> bool {
    !id.is_empty() && id == node.note_id
}

fn open_tasks<'a>(
    library: &'a AppSnapshot,
    node: &'a RelationshipNode,
) -> impl Iterator<Item = &'a Task> {
    library.tasks.iter().filter(|task| {
        let mut people = task.people.iter();
        !task.status.is_closed() && people.any(|person| is_note(&person.note_id, node))
    })
}

fn events_with<'a>(
    library: &'a AppSnapshot,
    node: &'a RelationshipNode,
) -> impl Iterator<Item = &'a CalendarEvent> {
    library.calendar_events.iter().filter(|event| {
        let mut people = event.people.iter();
        people.any(|person| is_note(&person.note_id, node))
    })
}

fn profile_note<'a>(library: &'a AppSnapshot, node: &RelationshipNode) -> Option<&'a CatalogNote> {
    library
        .note_by_id(&node.note_id)
        .or_else(|| library.note_by_route(&node.href))
}

/// The text of a note without the name at its top, which the profile shows.
fn without_title<'a>(text: &'a str, node: &RelationshipNode) -> &'a str {
    let text = text.trim_start();
    text.strip_prefix("# ")
        .and_then(|text| text.strip_prefix(node.label.as_str()))
        .filter(|rest| rest.is_empty() || rest.starts_with(['\n', '\r']))
        .unwrap_or(text)
}

fn event_day(event: &CalendarEvent, today: NaiveDate) -> String {
    let Ok(date) = event.date.parse::<NaiveDate>() else {
        return event.date.clone();
    };
    capitalized(&day_name(date, today))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(ties: &str, known_from: &str, department: &str) -> RelationshipNode {
        serde_json::from_value(serde_json::json!({
            "id": "person:ada", "type": "person", "label": "Ada",
            "categoryIds": [], "categoryLabel": "", "relationLabel": "", "relationColor": "",
            "alignmentLabel": ties, "knownFromLabel": known_from, "departmentLabel": department,
            "status": "", "tags": [], "href": "", "avatarUrl": "", "color": "",
            "radius": 0, "x": 0, "y": 0
        }))
        .unwrap()
    }

    #[test]
    fn a_profile_opens_with_how_you_know_someone() {
        let mut ada = person(
            "Friend, Acquaintance",
            "Community / Harbor Commons, Conference / Civic Futures",
            "Partnerships",
        );
        ada.location = "Gdańsk, Poland".into();
        ada.relation_label = "Positive".into();
        assert_eq!(
            describe_person(&ada).text(),
            "Friend and acquaintance from Harbor Commons and Civic Futures. \
             Based in Gdańsk, Poland. Works in Partnerships. The relationship is positive."
        );
        let mut quinn = person("Former friend", "Work / Old Studio", "Operations");
        quinn.location = "Unknown".into();
        quinn.status = "former".into();
        assert_eq!(
            describe_person(&quinn).text(),
            "Former friend from Operations at Old Studio. Marked as former."
        );
    }

    #[test]
    fn a_profile_leaves_out_what_is_not_known() {
        let about = |ties, known_from| describe_person(&person(ties, known_from, "")).text();
        assert_eq!(about("Unknown", "Unknown"), "");
        assert_eq!(about("Unknown", "Family"), "Known from Family.");
        assert_eq!(about("Classmate", "Unknown"), "Classmate.");
        assert_eq!(
            about("Coworker", "Work / Northstar Labs / Design"),
            "Coworker from Design at Northstar Labs."
        );
    }

    #[test]
    fn a_profile_shows_a_note_without_repeating_the_name() {
        let ada = person("", "", "");
        assert_eq!(
            without_title("\n# Ada\n\nMet at work.", &ada),
            "\n\nMet at work."
        );
        assert_eq!(without_title("# Adam\n\nText", &ada), "# Adam\n\nText");
        assert_eq!(without_title("Text", &ada), "Text");
    }
}
