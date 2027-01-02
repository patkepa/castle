use std::path::PathBuf;

use castle_runtime::{
    PersonFields, PersonRelation, PersonStatus, UpdatePersonInput, read_person_fields,
};
use chrono::NaiveDate;
use gpui::{App, Context, Div, Focusable, ScrollHandle, Window, div, prelude::*, px, rgb};

use gpui_kit::component::{Disableable, button::Button};

use super::{Browser, CastleApp, Mode, muted, profile::COLUMN};
use crate::{
    theme::*,
    ui::{
        Navigation,
        brick::Brick,
        controls::{Picker, button, compact_button},
        note_editor::FieldInput,
        panel::PANEL_INSET,
        text_input::{TextInput, TextInputKind},
    },
};

const ALIGNMENTS: [(&str, &str); 10] = [
    ("acquaintance", "Acquaintance"),
    ("classmate", "Classmate"),
    ("close_friend", "Close friend"),
    ("coworker", "Coworker"),
    ("crush", "Crush"),
    ("family", "Family"),
    ("former_friend", "Former friend"),
    ("friend", "Friend"),
    ("partner", "Partner"),
    ("unknown", "Unknown"),
];

#[derive(Clone, Copy)]
enum Field {
    Name,
    Nickname,
    Birthday,
    Birthplace,
    Nationality,
    KnownFrom,
    Met,
    MetThrough,
    Location,
    Company,
    Departments,
    Avatar,
    Tags,
    Body,
}

impl Field {
    const ALL: [Field; 14] = [
        Self::Name,
        Self::Nickname,
        Self::Birthday,
        Self::Birthplace,
        Self::Nationality,
        Self::KnownFrom,
        Self::Met,
        Self::MetThrough,
        Self::Location,
        Self::Company,
        Self::Departments,
        Self::Avatar,
        Self::Tags,
        Self::Body,
    ];
    const META: [(&'static str, &'static str, &'static str); 14] = [
        ("person-name", "Name", "Name"),
        ("person-nickname", "Nickname", ""),
        ("person-birthday", "Birthday", "Set date"),
        ("person-birthplace", "Birthplace", ""),
        ("person-nationality", "Nationality", ""),
        ("person-known-from", "Known from", "Family, work"),
        ("person-met", "How we met", ""),
        ("person-met-through", "Met through", ""),
        ("person-location", "Primary location", "Unknown"),
        ("person-company", "Company", ""),
        ("person-departments", "Departments", "Engineering, Platform"),
        ("person-avatar", "Avatar path", "/assets/avatars/name.jpg"),
        ("person-tags", "Tags", ""),
        ("person-body", "Profile notes", ""),
    ];
}

pub(in crate::ui) enum LeavePersonEditor {
    Close,
    Navigate(Navigation),
    Library(PathBuf),
    Select(String),
    View(Mode),
}

pub(super) struct PersonEditor {
    note_id: String,
    title: String,
    request: u64,
    draft: Option<Draft>,
    loading: bool,
    saving: bool,
    error: Option<String>,
    pending: Option<LeavePersonEditor>,
    pub(super) note_expanded: bool,
    scroll: ScrollHandle,
}

struct Draft {
    inputs: [FieldInput; Field::ALL.len()],
    initial_text: [String; Field::ALL.len()],
    initial: PersonFields,
    status: PersonStatus,
    relation: PersonRelation,
    alignments: Vec<String>,
    revision: String,
}

impl Draft {
    fn new(
        fields: PersonFields,
        revision: String,
        note_id: &str,
        brick: Brick,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let initial_text = [
            fields.name.clone(),
            fields.nickname.clone(),
            fields.birthday.clone(),
            fields.birthplace.clone(),
            fields.nationality.clone(),
            fields.known_from.join(", "),
            fields.met.clone(),
            fields.met_through.clone(),
            fields.location.clone(),
            fields.company.clone(),
            fields.departments.join(", "),
            fields.avatar.clone(),
            fields.tags.join(", "),
            fields.body.clone(),
        ];
        let inputs = Field::ALL.map(|field| {
            let index = field as usize;
            let (id, label, placeholder) = Field::META[index];
            if matches!(field, Field::Body) {
                return FieldInput::note_body(
                    &fields.body,
                    label,
                    note_id,
                    &fields.name,
                    brick.clone(),
                    cx,
                );
            }
            let input = cx.new(|cx| {
                let mut input = TextInput::new(cx, TextInputKind::FormField(id), placeholder);
                input.set_text(initial_text[index].clone(), cx);
                input
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            FieldInput::Plain(input)
        });
        Self {
            inputs,
            initial_text,
            status: fields.status,
            relation: fields.relation,
            alignments: fields.alignments.clone(),
            initial: fields,
            revision,
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        self.status != self.initial.status
            || self.relation != self.initial.relation
            || self.alignments != self.initial.alignments
            || self
                .inputs
                .iter()
                .zip(&self.initial_text)
                .any(|(input, original)| input.text(cx) != original)
    }

    fn values(&self, cx: &App) -> PersonFields {
        let value = |field: Field| self.inputs[field as usize].text(cx).to_owned();
        let list = |field, original: &[String]| {
            let text = value(field);
            if text == self.initial_text[field as usize] {
                original.to_vec()
            } else {
                text.split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
        };
        PersonFields {
            name: value(Field::Name),
            nickname: value(Field::Nickname),
            birthday: value(Field::Birthday),
            birthplace: value(Field::Birthplace),
            nationality: value(Field::Nationality),
            status: self.status,
            alignments: self.alignments.clone(),
            relation: self.relation,
            known_from: list(Field::KnownFrom, &self.initial.known_from),
            company: value(Field::Company),
            departments: list(Field::Departments, &self.initial.departments),
            location: value(Field::Location),
            avatar: value(Field::Avatar),
            tags: list(Field::Tags, &self.initial.tags),
            met: value(Field::Met),
            met_through: value(Field::MetThrough),
            body: value(Field::Body),
        }
    }

    fn field(&self, field: Field) -> Div {
        let index = field as usize;
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .gap(px(4.))
            .child(muted(Field::META[index].1))
            .child(div().h(px(28.)).child(self.inputs[index].clone()))
    }
}

impl CastleApp {
    pub(in crate::ui) fn people_has_editor(&self) -> bool {
        self.people.editor.is_some()
    }

    pub(in crate::ui) fn has_dirty_person_editor(&self, cx: &App) -> bool {
        self.people
            .editor
            .as_ref()
            .and_then(|editor| editor.draft.as_ref())
            .is_some_and(|draft| draft.dirty(cx))
    }

    pub(in crate::ui) fn leave_person_editor(
        &mut self,
        action: LeavePersonEditor,
        cx: &mut Context<Self>,
    ) -> bool {
        let dirty = self.has_dirty_person_editor(cx);
        let Some(editor) = self.people.editor.as_mut() else {
            return true;
        };
        if editor.saving {
            return false;
        }
        if dirty {
            editor.pending = Some(action);
            cx.notify();
            return false;
        }
        self.people.editor = None;
        cx.notify();
        true
    }

    pub(super) fn cancel_person_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.people.editor else {
            return;
        };
        if editor.pending.take().is_some() {
            cx.notify();
        } else if editor.note_expanded {
            editor.note_expanded = false;
            cx.notify();
        } else {
            self.leave_person_editor(LeavePersonEditor::Close, cx);
        }
    }

    fn confirm_discard_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self.people.editor.take().and_then(|editor| editor.pending);
        match pending {
            Some(LeavePersonEditor::Navigate(navigation)) => {
                self.navigate_with_history(navigation, cx);
            }
            Some(LeavePersonEditor::Library(path)) => self.begin_library_switch(path, cx),
            Some(LeavePersonEditor::Select(id)) => self.select_relationship(&id, cx),
            Some(LeavePersonEditor::View(mode)) => self.set_people_mode(mode, cx),
            Some(LeavePersonEditor::Close) | None => {}
        }
        self.focus_shell(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn open_person_editor(
        &mut self,
        note_id: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.removal_pending {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.people.mode = Mode::Split;
        if self.people.browser == Browser::Graph {
            self.people.browser = Browser::Tree;
        }
        self.people.editor_request += 1;
        let request = self.people.editor_request;
        self.people.editor = Some(PersonEditor {
            note_id: note_id.clone(),
            title,
            request,
            draft: None,
            loading: true,
            saving: false,
            error: None,
            pending: None,
            note_expanded: false,
            scroll: ScrollHandle::new(),
        });
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move {
                    let source = client.read_source(note_id)?;
                    Ok::<_, anyhow::Error>((read_person_fields(&source.markdown)?, source.revision))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(editor) = this
                    .people
                    .editor
                    .as_mut()
                    .filter(|editor| editor.request == request)
                else {
                    return;
                };
                editor.loading = false;
                match result {
                    Ok((fields, revision)) => {
                        let draft =
                            Draft::new(fields, revision, &editor.note_id, this.brick.clone(), cx);
                        draft.inputs[Field::Name as usize]
                            .focus_handle(cx)
                            .focus(window, cx);
                        editor.draft = Some(draft);
                    }
                    Err(error) => editor.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::ui) fn save_person_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(editor) = self
            .people
            .editor
            .as_mut()
            .filter(|editor| !editor.saving && editor.pending.is_none())
        else {
            return;
        };
        let Some(draft) = editor.draft.as_ref().filter(|draft| draft.dirty(cx)) else {
            return;
        };
        let fields = draft.values(cx);
        if let Some(error) = person_validation(&fields) {
            editor.error = Some(error.to_owned());
            cx.notify();
            return;
        }
        let input = UpdatePersonInput {
            note_id: editor.note_id.clone(),
            fields,
        };
        let revision = draft.revision.clone();
        let request = editor.request;
        let epoch = client.epoch();
        editor.saving = true;
        editor.error = None;
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { client.update_person_at_revision(input, revision) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(editor) = this
                    .people
                    .editor
                    .as_mut()
                    .filter(|editor| editor.request == request)
                else {
                    return;
                };
                match result {
                    Ok(_) => {
                        this.people.editor = None;
                        this.focus_shell(window, cx);
                    }
                    Err(error) => {
                        editor.saving = false;
                        editor.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_person_editor(
        &self,
        editor: &PersonEditor,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let dirty = editor.draft.as_ref().is_some_and(|draft| draft.dirty(cx));
        let confirm = editor.pending.is_some();
        let ready = editor.draft.is_some() && !editor.saving && !confirm;
        let action = |id, label, selected| {
            people_button(id, label, selected).when(!self.policy().hover_actions, |button| {
                button.h(self.metrics().note_touch_target)
            })
        };
        let head =
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(HEAD_FONT)
                        .text_size(px(21.))
                        .line_height(px(27.))
                        .child(if self.on_phone() {
                            editor.title.clone()
                        } else {
                            format!("Edit {}", editor.title)
                        }),
                )
                .when(!editor.saving && !confirm, |actions| {
                    actions.child(action("person-cancel-edit", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| {
                            if this.leave_person_editor(LeavePersonEditor::Close, cx) {
                                this.focus_shell(window, cx);
                            }
                        }),
                    ))
                })
                .when(ready, |actions| {
                    actions.child(
                        action("person-save-profile", "Save changes", dirty)
                            .disabled(!dirty)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_person_editor(window, cx)
                            })),
                    )
                });
        let question = confirm.then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().child("Discard your changes to this person?"))
                .child(
                    action("person-keep-editing", "Keep editing", false).on_click(cx.listener(
                        |this, _, window, cx| {
                            if let Some(editor) = this.people.editor.as_mut() {
                                editor.pending = None;
                                if let Some(draft) = &editor.draft {
                                    let field = if editor.note_expanded {
                                        Field::Body
                                    } else {
                                        Field::Name
                                    };
                                    draft.inputs[field as usize]
                                        .focus_handle(cx)
                                        .focus(window, cx);
                                }
                                cx.notify();
                            }
                        },
                    )),
                )
                .child(
                    action("person-discard-changes", "Discard changes", true).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.confirm_discard_person(window, cx);
                        }),
                    ),
                )
        });
        let retry = (!editor.loading && editor.draft.is_none()).then(|| {
            let id = editor.note_id.clone();
            let title = editor.title.clone();
            div()
                .flex()
                .child(
                    action("person-retry-open", "Try again", false).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.open_person_editor(id.clone(), title.clone(), window, cx)
                        },
                    )),
                )
        });
        let error = editor
            .error
            .as_ref()
            .map(|error| div().text_color(rgb(DANGER)).child(error.clone()));
        let state = match () {
            () if editor.loading => Some("Opening the note…"),
            () if editor.saving => Some("Saving your changes…"),
            () => None,
        };
        // The same column as the profile this takes the place of.
        let column = || div().w_full().max_w(px(COLUMN)).mx_auto();
        self.side_panel()
            .id("edit-person-profile")
            .key_context("CastlePersonEditor")
            .min_w_0()
            .flex_1()
            .min_h_0()
            .child(
                div().flex_none().px(px(PANEL_INSET)).pt(px(20.)).child(
                    column()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .pb(px(12.))
                        .child(head)
                        .children(error)
                        .children(question)
                        .children(state.map(muted))
                        .children(retry),
                ),
            )
            .when_some(editor.draft.as_ref().filter(|_| ready), |pane, draft| {
                if editor.note_expanded {
                    return pane.child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(px(COLUMN + 2. * PANEL_INSET))
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .px(px(PANEL_INSET))
                            .pb(px(PANEL_INSET))
                            .child(self.person_note_editor(draft, true, cx)),
                    );
                }
                pane.child(
                    div()
                        .id("person-editor-fields")
                        .track_scroll(&editor.scroll)
                        .overflow_y_scroll()
                        .min_h_0()
                        .flex_1()
                        .px(px(PANEL_INSET))
                        .pt(px(8.))
                        .pb(px(40.))
                        .child(column().child(self.render_person_fields(draft, cx))),
                )
            })
    }

    fn render_person_fields(&self, draft: &Draft, cx: &mut Context<Self>) -> Div {
        use Field::*;
        let row = || div().flex().gap(px(12.));
        let birthday = &draft.inputs[Birthday as usize];
        let (id, label, _) = Field::META[Birthday as usize];
        let date = Picker::date(id, label, birthday.text(cx))
            .focus(birthday.focus_handle(cx))
            .on_pick(self.metrics(), {
                let birthday = birthday.clone();
                move |date, _, cx| birthday.set_text(date, cx)
            });
        let choices = || div().flex().flex_wrap().gap(px(4.));
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(
                profile_section("Identity")
                    .child(row().child(draft.field(Name)).child(draft.field(Nickname)))
                    .child(muted("Status"))
                    .child(
                        choices().children(
                            [
                                (PersonStatus::Active, "Active"),
                                (PersonStatus::Former, "Former"),
                            ]
                            .map(|(status, label)| {
                                people_button(label, label, draft.status == status).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(draft) = this
                                            .people
                                            .editor
                                            .as_mut()
                                            .and_then(|editor| editor.draft.as_mut())
                                        {
                                            draft.status = status;
                                            cx.notify();
                                        }
                                    }),
                                )
                            }),
                        ),
                    )
                    .child(
                        row()
                            .items_end()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .flex_1()
                                    .min_w_0()
                                    .child(muted(label))
                                    .child(date),
                            )
                            .child(draft.field(Birthplace)),
                    )
                    .child(draft.field(Nationality)),
            )
            .child(
                profile_section("Relationship")
                    .child(muted("Sentiment"))
                    .child(
                        choices().children(
                            [
                                (PersonRelation::Positive, "Positive"),
                                (PersonRelation::Neutral, "Neutral"),
                                (PersonRelation::Flirty, "Flirty"),
                                (PersonRelation::Mixed, "Mixed"),
                                (PersonRelation::Negative, "Negative"),
                            ]
                            .map(|(relation, label)| {
                                people_button(label, label, draft.relation == relation).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(draft) = this
                                            .people
                                            .editor
                                            .as_mut()
                                            .and_then(|editor| editor.draft.as_mut())
                                        {
                                            draft.relation = relation;
                                            cx.notify();
                                        }
                                    }),
                                )
                            }),
                        ),
                    )
                    .child(draft.field(KnownFrom))
                    .child(muted("Alignment"))
                    .child(choices().children(ALIGNMENTS.map(|(key, label)| {
                        let checked = draft.alignments.iter().any(|alignment| alignment == key);
                        people_button(key, label, checked).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(draft) = this
                                    .people
                                    .editor
                                    .as_mut()
                                    .and_then(|editor| editor.draft.as_mut())
                                {
                                    if draft.alignments.iter().any(|alignment| alignment == key) {
                                        draft.alignments.retain(|alignment| alignment != key);
                                    } else {
                                        draft.alignments.push(key.to_owned());
                                    }
                                    cx.notify();
                                }
                            },
                        ))
                    })))
                    .child(row().child(draft.field(Met)).child(draft.field(MetThrough))),
            )
            .child(
                profile_section("Context")
                    .child(draft.field(Location))
                    .child(
                        row()
                            .child(draft.field(Company))
                            .child(draft.field(Departments)),
                    )
                    .child(draft.field(Avatar))
                    .child(draft.field(Tags)),
            )
            .child(self.person_note_editor(draft, false, cx))
    }

    fn person_note_editor(&self, draft: &Draft, expanded: bool, cx: &mut Context<Self>) -> Div {
        let index = Field::Body as usize;
        let note = draft.inputs[index].clone();
        let label = if expanded { "Collapse" } else { "Expand" };
        let toggle = button("person-note-size", label)
            .accessibility_label(if expanded {
                "Collapse profile notes"
            } else {
                "Expand profile notes"
            })
            .when(!self.policy().hover_actions, |button| {
                button.h(self.metrics().note_touch_target)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(editor) = &mut this.people.editor {
                    editor.note_expanded = !expanded;
                    note.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(expanded, |section| section.flex_1().min_h_0())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .child(profile_heading(Field::META[index].1))
                    .child(toggle),
            )
            .child(
                div()
                    .min_h_0()
                    .when(expanded, |body| body.flex_1())
                    .when(!expanded, |body| body.flex_none().h(px(240.)))
                    .child(draft.inputs[index].clone()),
            )
    }
}

/// A button or choice of the form.
fn people_button(id: &'static str, label: &'static str, selected: bool) -> Button {
    compact_button(id, label, selected).h(px(28.)).px(px(11.))
}

fn profile_section(label: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(profile_heading(label))
}

fn profile_heading(label: &'static str) -> Div {
    div()
        .font_family(HEAD_FONT)
        .text_size(px(15.))
        .line_height(px(20.))
        .child(label)
}

fn person_validation(fields: &PersonFields) -> Option<&'static str> {
    if fields.name.trim().is_empty() {
        Some("Enter a name.")
    } else if fields.alignments.is_empty() {
        Some("Choose at least one alignment.")
    } else if fields.known_from.is_empty() {
        Some("Enter at least one Known from value.")
    } else if !fields.birthday.is_empty()
        && !NaiveDate::parse_from_str(&fields.birthday, "%Y-%m-%d")
            .is_ok_and(|date| date.format("%Y-%m-%d").to_string() == fields.birthday)
    {
        Some("Enter a valid birthday in YYYY-MM-DD format.")
    } else {
        None
    }
}
