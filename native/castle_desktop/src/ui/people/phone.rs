//! The iPhone People tab: a contact book with full-screen profiles, and the
//! relationship graph sized for touch.

use super::*;
use crate::ui::phone::{PhoneTab, TopBar, scroll_clearance, text_action};
use gpui_kit::component::button::{Button, ButtonVariants};

const ROW_HEIGHT: f32 = 60.;
const LIST_AVATAR: f32 = 40.;
const PROFILE_AVATAR: f32 = 88.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum PhoneView {
    Contacts,
    Graph,
}

impl CastleApp {
    /// Screens above the contact book or graph: a profile, then its editor.
    pub(in crate::ui) fn phone_people_depth(&self) -> usize {
        let profile = self.people.phone_profile && self.people.selected.is_some();
        usize::from(profile) + usize::from(self.people.editor.is_some())
    }

    /// The list, profile and graph run beneath the tab bar; the editor's
    /// form stops above it.
    pub(in crate::ui) fn phone_people_scrolls_under(&self) -> bool {
        self.people.editor.is_none()
    }

    pub(in crate::ui) fn phone_people_back(&mut self, cx: &mut Context<Self>) {
        if self.people.editor.is_some() {
            self.cancel_person_editor(cx);
        } else {
            self.close_phone_profile(cx);
        }
    }

    pub(in crate::ui) fn phone_people_to_top(&self) {
        self.people.phone_list_scroll.set_offset(Point::default());
    }

    pub(in crate::ui) fn render_phone_people(
        &self,
        library: &AppSnapshot,
        beneath: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div().min_h_0().flex_1().flex().flex_col().bg(rgb(CANVAS));
        // Beneath the editor lies the profile it edits, if any; beneath the
        // profile, the contact book or graph.
        let editing = self.people.editor.is_some();
        if let Some(editor) = self.people.editor.as_ref().filter(|_| !beneath) {
            return page.child(self.render_person_editor(editor, cx));
        }
        let Some(view) = library
            .relationship_views()
            .and_then(|graph| graph.views.get(self.people.grouping))
        else {
            return page
                .child(TopBar::new(PhoneTab::People.label()))
                .child(muted("The relationship graph could not be loaded.").p_4());
        };
        let index = RelationshipIndex::new(view, false, self.people.selected.as_deref());
        let selected = self
            .people
            .selected
            .as_deref()
            .and_then(|id| index.nodes.get(id).copied());
        if self.people.phone_profile
            && (!beneath || editing)
            && let Some(node) = selected
        {
            return page.child(self.phone_person_profile(library, &index, node, cx));
        }
        let showing = self.people.phone_view.unwrap_or(PhoneView::Contacts);
        let page = page.child(
            TopBar::new(PhoneTab::People.label()).action(self.phone_people_switcher(showing, cx)),
        );
        match showing {
            PhoneView::Contacts => page.child(self.phone_contacts(library, view, cx)),
            PhoneView::Graph => {
                page.child(self.phone_people_graph(library, view, &index, selected, cx))
            }
        }
    }

    fn phone_people_switcher(&self, showing: PhoneView, cx: &mut Context<Self>) -> Div {
        div().flex().gap_1().children(
            [
                (PhoneView::Contacts, "phone-people-contacts", "Contacts"),
                (PhoneView::Graph, "phone-people-graph", "Graph"),
            ]
            .map(|(choice, id, label)| {
                Button::new(id)
                    .ghost()
                    .label(label)
                    .toggled(showing == choice)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_phone_people(choice, cx);
                        this.focus_shell(window, cx);
                    }))
            }),
        )
    }

    fn show_phone_people(&mut self, choice: PhoneView, cx: &mut Context<Self>) {
        let people = &mut self.people;
        if people.phone_view == Some(choice) {
            return;
        }
        people.phone_view = Some(choice);
        if choice == PhoneView::Graph {
            people.mode = Mode::Graph;
            people.auto_fit = true;
            people.simulation.reheat();
        }
        people.drag = None;
        people.map.end_drag();
        cx.notify();
    }

    fn open_phone_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        self.select_relationship(id, cx);
        if self.people.selected.as_deref() == Some(id) {
            self.people.phone_profile = true;
            cx.notify();
        }
    }

    /// Opens the profile of the person whose note is `note_id`, returning
    /// whether the graph knows them.
    pub(in crate::ui) fn open_phone_person(
        &mut self,
        note_id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self
            .library_state
            .snapshot()
            .and_then(|library| library.relationship_views())
            .and_then(|graph| graph.views.get(self.people.grouping))
            .and_then(|view| view.nodes.iter().find(|node| node.note_id == note_id))
            .map(|node| node.id.clone())
        else {
            return false;
        };
        self.open_phone_profile(&id, cx);
        self.people.selected.as_deref() == Some(id.as_str())
    }

    fn close_phone_profile(&mut self, cx: &mut Context<Self>) {
        self.people.phone_profile = false;
        if self.people.phone_view != Some(PhoneView::Graph) {
            self.people.selected = None;
        }
        cx.notify();
    }

    fn phone_contacts(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = self.people.search.read(cx).text().trim().to_lowercase();
        let people = model::people(view, &self.people.excluded, &query);
        let mut rows = Vec::with_capacity(people.len() + 26);
        let mut letter = None;
        for node in &people {
            let initial = section_letter(&node.label);
            if letter != Some(initial) {
                letter = Some(initial);
                rows.push(
                    div()
                        .px_4()
                        .pt_3()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(MUTED))
                        .child(initial.to_string())
                        .into_any_element(),
                );
            }
            rows.push(self.phone_contact_row(library, node, cx));
        }
        let count = people.len();
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(super::super::icons::icon("search", 16, MUTED))
                    .child(div().flex_1().min_w_0().child(self.people.search.clone())),
            )
            .child(
                div()
                    .id("phone-people-list")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.people.phone_list_scroll)
                    .pb(scroll_clearance(true))
                    .when(people.is_empty(), |list| {
                        list.child(div().p_4().child(muted(if query.is_empty() {
                            "No people yet. Add a person note to start your contact book."
                        } else {
                            "No matching people"
                        })))
                    })
                    .children(rows)
                    .when(count > 0, |list| {
                        list.child(div().py_4().flex().justify_center().child(muted(
                            if count == 1 {
                                "1 person".to_owned()
                            } else {
                                format!("{count} people")
                            },
                        )))
                    }),
            )
    }

    fn phone_contact_row(
        &self,
        library: &AppSnapshot,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = node.id.clone();
        let subtitle = person_subtitle(node);
        div()
            .id(SharedString::from(format!("phone-person-{}", node.id)))
            .h(px(ROW_HEIGHT))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .active(|row| row.bg(rgb(HOVER)))
            .child(person_avatar(library, node, LIST_AVATAR))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(TEXT))
                                    .child(node.label.clone()),
                            )
                            .when(!subtitle.is_empty(), |text| {
                                text.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(subtitle),
                                )
                            }),
                    )
                    .child(super::super::icons::icon("chevron-right", 16, MUTED)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_phone_profile(&id, cx)))
            .into_any_element()
    }

    fn phone_person_profile(
        &self,
        library: &AppSnapshot,
        index: &RelationshipIndex<'_>,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> Div {
        let note = library
            .note_by_id(&node.note_id)
            .or_else(|| library.note_by_route(&node.href));
        let editable = node.kind == Kind::Person && self.client.is_some() && note.is_some();
        let back = if self.people.phone_view == Some(PhoneView::Graph) {
            "Graph"
        } else {
            "People"
        };
        let bar = TopBar::new("")
            .back(
                back,
                cx.listener(|this, _, window, cx| {
                    this.focus_shell(window, cx);
                    this.phone_pop(window, cx);
                }),
            )
            .when_some(note.filter(|_| editable), |bar, note| {
                let id = note.id.clone();
                let name = node.label.clone();
                bar.action(
                    text_action("phone-person-edit", "Edit").on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.open_person_editor(id.clone(), name.clone(), window, cx);
                        },
                    )),
                )
            });
        let subtitle = person_subtitle(node);
        let maps = node
            .locations
            .first()
            .map(|location| location.maps_url.as_str())
            .unwrap_or(&node.maps_url);
        let maps = Url::parse(maps)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"));
        let note_id = note.map(|note| note.id.clone());
        let graph_id = node.id.clone();
        let mut actions = Vec::new();
        if let Some(id) = note_id.clone() {
            actions.push(
                quick_action("phone-person-note", "document-open", "Note").on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.navigate(Route::Note(id.clone()), cx);
                        this.focus_shell(window, cx);
                    },
                )),
            );
        }
        if let Some(id) = note_id {
            actions.push(
                quick_action("phone-person-markdown", "edit", "Markdown").on_click(cx.listener(
                    move |this, _, window, cx| {
                        let route = Route::Note(id.clone());
                        this.navigate(route.clone(), cx);
                        if this.route == route {
                            this.start_editing(window, cx);
                        }
                    },
                )),
            );
        }
        if let Some(url) = maps {
            actions.push(
                quick_action("phone-person-map", "map-marker", "Map")
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str()))),
            );
        }
        actions.push(
            quick_action("phone-person-in-graph", "graph", "Graph").on_click(cx.listener(
                move |this, _, _, cx| {
                    this.people.selected = Some(graph_id.clone());
                    this.people.phone_profile = false;
                    this.show_phone_people(PhoneView::Graph, cx);
                    this.people.auto_fit = true;
                    cx.notify();
                },
            )),
        );
        let hero = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .pt_2()
            .pb_4()
            .child(person_avatar(library, node, PROFILE_AVATAR))
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT))
                    .child(node.label.clone()),
            )
            .when(!subtitle.is_empty(), |hero| hero.child(muted(subtitle)))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .justify_center()
                    .gap_3()
                    .children(actions),
            );
        div().min_h_0().flex_1().flex().flex_col().child(bar).child(
            div()
                .id("phone-person-profile")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .track_scroll(&self.people.profile_scroll)
                .px_4()
                .pb(scroll_clearance(true))
                .child(hero)
                .child(self.person_profile_body(library, index, node, cx)),
        )
    }

    fn phone_people_graph(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        index: &RelationshipIndex<'_>,
        selected: Option<&RelationshipNode>,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = self.people.search.read(cx).text().trim().to_lowercase();
        let controls = div()
            .absolute()
            .top_2()
            .right_3()
            .occlude()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                floating_button("phone-graph-zoom-in", "zoom-in", "Zoom in", false)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_people_graph(1.5, cx))),
            )
            .child(
                floating_button("phone-graph-zoom-out", "zoom-out", "Zoom out", false)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_people_graph(1. / 1.5, cx))),
            )
            .child(
                floating_button("phone-graph-fit", "zoom-to-fit", "Fit graph", false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.people.auto_fit = true;
                        cx.notify();
                    }),
                ),
            )
            .child(
                floating_button(
                    "phone-graph-filters",
                    "filter",
                    "Filters",
                    self.people.controls_open,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.people.controls_open = !this.people.controls_open;
                    cx.notify();
                })),
            );
        let card = selected.map(|node| {
            let id = node.id.clone();
            let subtitle = if node.kind == Kind::Person {
                person_subtitle(node)
            } else {
                let peers = index.peers.len();
                if peers == 1 {
                    "1 connection".to_owned()
                } else {
                    format!("{peers} connections")
                }
            };
            div()
                .absolute()
                // Above the tab bar floating over the graph.
                .bottom(scroll_clearance(true).max(px(12.)))
                .left_3()
                .occlude()
                .right_3()
                .p_3()
                .flex()
                .items_center()
                .gap_3()
                .rounded_xl()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(LINE))
                .shadow_lg()
                .child(person_avatar(library, node, LIST_AVATAR))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(TEXT))
                                .child(node.label.clone()),
                        )
                        .when(!subtitle.is_empty(), |text| {
                            text.child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(subtitle),
                            )
                        }),
                )
                .child(
                    Button::new("phone-graph-profile")
                        .primary()
                        .label("Profile")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_phone_profile(&id, cx);
                        })),
                )
        });
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .when(self.people.controls_open, |page| {
                page.child(
                    div()
                        .id("phone-graph-filter-strip")
                        .flex_none()
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .child(self.render_people_filters(view, cx)),
                )
            })
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(self.render_people_graph(view, index, &query, true, cx))
                    .child(controls)
                    .children(card),
            )
    }
}

/// The contact-book section a name sorts under.
fn section_letter(name: &str) -> char {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| {
            if c.is_alphabetic() {
                c.to_uppercase().next().unwrap_or(c)
            } else {
                '#'
            }
        })
        .unwrap_or('#')
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

fn person_subtitle(node: &RelationshipNode) -> String {
    let mut parts = Vec::new();
    for label in [
        node.relation_label.as_str(),
        node.known_from_label.as_str(),
        node.department_label.as_str(),
    ] {
        if !label.is_empty() && !parts.contains(&label) {
            parts.push(label);
        }
    }
    parts.join(" · ")
}

fn person_avatar(library: &AppSnapshot, node: &RelationshipNode, size: f32) -> AnyElement {
    if let Some(path) = library.asset_path(&node.avatar_url) {
        return img(path)
            .flex_none()
            .size(px(size))
            .rounded_full()
            .into_any_element();
    }
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(rgb(parse_color(&node.color)))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.38))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0xffffff))
        .child(initials(&node.label))
        .into_any_element()
}

fn quick_action(id: &'static str, icon: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(68.))
        .py_2()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .rounded_lg()
        .bg(rgb(PANEL))
        .cursor_pointer()
        .active(|button| button.bg(rgb(HOVER)))
        .child(super::super::icons::icon(icon, 20, ACCENT_HOVER))
        .child(div().text_xs().text_color(rgb(ACCENT_HOVER)).child(label))
}

fn floating_button(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(44.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(if selected { ACTIVE } else { PANEL }))
        .border_1()
        .border_color(rgb(LINE))
        .shadow_md()
        .cursor_pointer()
        .active(|button| button.bg(rgb(HOVER)))
        .child(super::super::icons::icon(
            icon,
            20,
            if selected {
                ACCENT_HOVER
            } else {
                TEXT_SECONDARY
            },
        ))
        .aria_label(label)
}

#[cfg(test)]
mod tests {
    use super::{initials, section_letter};

    #[test]
    fn contacts_are_sectioned_by_their_first_letter() {
        assert_eq!(section_letter("ada Lovelace"), 'A');
        assert_eq!(section_letter("Łukasz"), 'Ł');
        assert_eq!(section_letter("“Doc” Brown"), 'D');
        assert_eq!(section_letter("42 Club"), '#');
        assert_eq!(section_letter(""), '#');
    }

    #[test]
    fn avatars_fall_back_to_two_initials() {
        assert_eq!(initials("Ada King Lovelace"), "AK");
        assert_eq!(initials("cher"), "C");
        assert_eq!(initials("  "), "");
    }
}
