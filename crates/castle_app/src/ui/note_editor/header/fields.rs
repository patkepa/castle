//! Properties are backed by the same document as the body. The kit inputs
//! hold just their selections and any incomplete number or date being typed.

use std::collections::{BTreeSet, HashMap};

use castle_runtime::{EditorState, NoteForm, Property, PropertyValue, TitleSource};
use gpui::{
    AnyElement, App, Context, Div, Entity, Focusable, SharedString, Window, div, prelude::*, px,
    rgb,
};
use gpui_kit::component::{
    Sizable,
    button::Button,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    switch::Switch,
};

use super::{
    super::{FormFactor, Host, NoteEditor},
    sentence::sentence,
};
use crate::{
    theme::*,
    ui::{
        controls::{Picker, stone_button, words},
        icons::motion,
        sentence::ASIDE,
    },
};

/// How high the buttons below the title are.
const CONTROL: f32 = 24.;
/// Names the hover group of a note's head.
pub(super) const HEAD: &str = "note-head";

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct Slot {
    key: String,
    item: Option<usize>,
}

pub(super) struct Fields {
    pub(super) form: Option<NoteForm>,
    values: Option<Vec<Property>>,
    tags: Vec<String>,
    expanded: bool,
    adding_tag: bool,
    tag: Entity<InputState>,
    key: Entity<InputState>,
    inputs: HashMap<Slot, Entity<TextareaState>>,
    focus: Option<Slot>,
}

impl Fields {
    pub(super) fn new(
        state: &EditorState,
        form: Option<NoteForm>,
        window: &mut Window,
        cx: &mut Context<NoteEditor>,
    ) -> Self {
        let tag = cx.new(|cx| InputState::new(window, cx).placeholder("Add a tag"));
        let key = cx.new(|cx| InputState::new(window, cx).placeholder("Property name"));
        cx.subscribe_in(&tag, window, |view, input, event, window, cx| {
            let field = input.read(cx);
            if field.is_composing() {
                return;
            }
            let value = field.value().to_string();
            match event {
                InputEvent::PressEnter { .. } => view.add_tags(&value, window, cx),
                InputEvent::Change => {
                    if let Some((items, rest)) = value.rsplit_once(',') {
                        view.add_tags(items, window, cx);
                        input.update(cx, |field, cx| field.set_value(rest.to_owned(), window, cx));
                    }
                    view.header_changed(cx);
                }
                _ => {}
            }
        })
        .detach();
        cx.subscribe_in(&key, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.add_property(window, cx);
            }
        })
        .detach();
        let mut fields = Self {
            form,
            values: None,
            tags: Vec::new(),
            expanded: false,
            adding_tag: false,
            tag,
            key,
            inputs: HashMap::new(),
            focus: None,
        };
        fields.read(state);
        fields
    }

    pub(super) fn read(&mut self, state: &EditorState) {
        self.values = state.properties();
        self.tags = match self.value("tags") {
            Some(PropertyValue::List(items)) => items.clone(),
            _ => state.tags(),
        };
        self.inputs.retain(|slot,_| {
            self.values.iter().flatten().any(|property| property.key == slot.key &&
                slot.item.is_none_or(|i| matches!(&property.value, PropertyValue::List(items) if i < items.len())))
        });
    }

    fn value(&self, key: &str) -> Option<&PropertyValue> {
        self.values
            .as_ref()?
            .iter()
            .find(|it| it.key == key)
            .map(|it| &it.value)
    }

    fn editable_tags(&self) -> bool {
        !self.locked("tags")
            && self.values.is_some()
            && matches!(
                self.value("tags"),
                None | Some(PropertyValue::List(_) | PropertyValue::Text(_) | PropertyValue::Empty)
            )
    }

    fn locked(&self, key: &str) -> bool {
        matches!(key, "id" | "type" | "schema_version")
            || self.form.is_some_and(|form| form.owns(key))
    }

    pub(super) fn reset(
        &mut self,
        state: &EditorState,
        window: &mut Window,
        cx: &mut Context<NoteEditor>,
    ) {
        self.read(state);
        for (slot, input) in &self.inputs {
            let Some(text) = self
                .value(&slot.key)
                .map(|value| displayed(value, slot.item))
            else {
                continue;
            };
            if input.read(cx).value() != text {
                input.update(cx, |field, cx| field.set_value(text, window, cx));
            }
        }
    }

    fn suggestions(&self, host: &Host, cx: &App) -> Vec<String> {
        let query = self
            .tag
            .read(cx)
            .value()
            .trim()
            .trim_start_matches('#')
            .to_lowercase();
        let tags = host
            .snapshot
            .iter()
            .flat_map(|library| &library.notes)
            .flat_map(|note| &note.tags)
            .filter(|tag| {
                tag.to_lowercase().contains(&query)
                    && !self.tags.iter().any(|old| old.eq_ignore_ascii_case(tag))
            })
            .collect::<BTreeSet<_>>();
        tags.into_iter().take(6).cloned().collect()
    }

    /// The tags, each with a button that removes it, and a field to add more.
    fn render_tags(&self, host: &Host, cx: &mut Context<NoteEditor>) -> Div {
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.));
        for (index, tag) in self.tags.iter().enumerate() {
            let name = tag.trim_start_matches('#').to_owned();
            let remove = control(
                format!("note-remove-tag-{index}"),
                "×",
                format!("Remove tag {name}"),
                cx,
            )
            .on_click(cx.listener(move |view, _, _, cx| view.remove_tag(index, cx)));
            row = row.child(
                div()
                    .h(px(26.))
                    .pl(px(9.))
                    .pr(px(1.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(rgb(ACTIVE))
                    .text_color(rgb(TEXT))
                    .child(name)
                    .child(
                        div()
                            .debug_selector(move || format!("note-remove-tag-{index}"))
                            .child(remove),
                    ),
            );
        }
        if !self.adding_tag {
            return row;
        }
        row = row.child(
            div()
                .w(px(150.))
                .child(Input::new(&self.tag).small().aria_label("Add a tag")),
        );
        for tag in self.suggestions(host, cx) {
            let selector = format!("note-suggest-{tag}");
            let suggestion = control(selector.clone(), tag.clone(), format!("Add tag {tag}"), cx)
                .on_click(cx.listener(move |view, _, window, cx| view.add_tags(&tag, window, cx)));
            row = row.child(
                div()
                    .debug_selector(move || selector.clone())
                    .child(suggestion),
            );
        }
        row
    }

    /// `away` says that the keyboard is not in the text.
    pub(super) fn render(
        &mut self,
        state: &EditorState,
        host: &Host,
        away: bool,
        window: &mut Window,
        cx: &mut Context<NoteEditor>,
    ) -> Div {
        let note = host.snapshot.as_ref();
        let note = note.and_then(|library| library.note_by_id(&host.note_id));
        let sentence = note.and_then(|note| {
            let sentence = sentence(note, &self.tags, chrono::Local::now());
            host.app
                .update(cx, |app, cx| {
                    app.sentence("note-says", &sentence, ASIDE, cx)
                })
                .ok()
        });
        let mut controls = div().h(px(CONTROL)).ml(px(-6.)).flex().gap(px(2.));
        if let Some(form) = self.form {
            controls = controls.child(record_button(form, host, cx));
        }
        if self.editable_tags() {
            let (label, says) = match (self.adding_tag, self.tags.is_empty()) {
                (true, _) => ("Done", "Finish changing the tags"),
                (_, true) => ("Add tags", "Add tags"),
                _ => ("Edit tags", "Edit tags"),
            };
            let button = control("note-add-tag", label, says, cx).on_click(cx.listener(
                |view, _, window, cx| {
                    if let Some(header) = &view.header
                        && header.fields.adding_tag
                    {
                        let text = header.fields.tag.read(cx).value().to_string();
                        if !text.trim().is_empty() {
                            view.add_tags(&text, window, cx);
                        }
                    }
                    if let Some(header) = &mut view.header {
                        let fields = &mut header.fields;
                        fields.adding_tag = !fields.adding_tag;
                        if fields.adding_tag {
                            window.focus(&fields.tag.focus_handle(cx), cx);
                        }
                    }
                    view.header_changed(cx);
                },
            ));
            controls = controls.child(div().debug_selector(|| "note-add-tag".into()).child(button));
        }
        let says = match self.expanded {
            true => "Collapse properties",
            false => "Expand properties",
        };
        let expand = control("note-properties", "Properties", says, cx)
            .aria_expanded(self.expanded)
            .child(motion::disclosure(self.expanded, 12, MUTED))
            .on_click(cx.listener(|view, _, _, cx| {
                if let Some(header) = &mut view.header {
                    header.fields.expanded = !header.fields.expanded;
                }
                view.header_changed(cx);
            }));
        controls = controls.child(
            div()
                .debug_selector(|| "note-properties".into())
                .child(expand),
        );
        // They show while the pointer or the keyboard is near the title.
        // Fingers can't point.
        let open = self.expanded || self.adding_tag;
        let shown = open
            || self.form.is_some()
            || FormFactor::current() != FormFactor::Desktop
            || (away && window.last_input_was_keyboard());
        let controls = controls.when(!shown, |controls| {
            controls
                .opacity(0.)
                .group_hover(HEAD, |controls| controls.opacity(1.))
        });
        // The space below the sentence has room for them.
        let controls = div()
            .w_full()
            .h(px(if open { CONTROL } else { 0. }))
            .child(controls);
        let mut panel = div()
            .mt(px(12.))
            .w_full()
            .flex()
            .flex_col()
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .text_color(rgb(TEXT_SECONDARY))
            .children(sentence)
            .child(controls)
            .when(open, |panel| panel.gap(px(10.)));
        if self.editable_tags() && (self.adding_tag || self.expanded && !self.tags.is_empty()) {
            panel = panel.child(self.render_tags(host, cx));
        }
        if !self.expanded {
            return panel;
        }
        if let Some(note) = note {
            panel = panel.child(
                div()
                    .debug_selector(|| "note-file-path".into())
                    .text_color(rgb(MUTED))
                    .child(format!("File {}", note.relative_path)),
            );
        }
        let Some(properties) = self.values.clone() else {
            return panel
                .child(
                    div()
                        .debug_selector(|| "note-invalid-properties".into())
                        .text_color(rgb(MUTED))
                        .child("These properties can only be read here."),
                )
                .child(
                    div()
                        .font_family(CODE_FONT)
                        .text_xs()
                        .child(state.frontmatter().to_owned()),
                );
        };
        for property in properties {
            if matches!(state.title().1, TitleSource::Property(key) if key == property.key)
                || (property.key == "tags" && self.editable_tags())
            {
                continue;
            }
            let key = property.key;
            let name = key.clone();
            let locked = self.locked(&key) || matches!(property.value, PropertyValue::Nested(_));
            let list = matches!(property.value, PropertyValue::List(_));
            let value = if locked {
                let label = format!("{} (read only)", key);
                let mut text = displayed(&property.value, None);
                if matches!(property.value, PropertyValue::Nested(_))
                    && let Some(nested) = text.strip_prefix(&format!("{key}:"))
                {
                    text = nested
                        .trim_start_matches(['\r', '\n'])
                        .trim_end()
                        .to_owned();
                }
                div()
                    .id(SharedString::from(format!("note-locked-{key}")))
                    .aria_label(label)
                    .pt_1()
                    .text_color(rgb(MUTED))
                    .child(text)
                    .into_any_element()
            } else {
                self.value_control(&key, &property.value, window, cx)
            };
            let selector = format!("note-field-{key}");
            let key_label = if locked {
                key.replace('_', " ")
            } else {
                key.clone()
            };
            let field = div()
                .w_full()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .w(gpui::relative(0.27))
                        .pt_1()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(key_label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(move || selector.clone())
                        .child(value),
                )
                .when(locked, |row| {
                    row.child(
                        div()
                            .pt_1()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("Locked"),
                    )
                })
                .when(!locked && !list, |row| {
                    row.child(remove_property(name, "×", cx))
                });
            panel = panel.child(field);
        }
        panel.child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .border_t_1()
                .border_color(rgb(LINE_SOFT))
                .pt_2()
                .child(
                    div()
                        .debug_selector(|| "note-property-name".into())
                        .flex_1()
                        .min_w_0()
                        .child(
                            Input::new(&self.key)
                                .small()
                                .aria_label("New property name"),
                        ),
                )
                .child(
                    control("note-add-property", "Add property", "Add property", cx)
                        .on_click(cx.listener(|view, _, window, cx| view.add_property(window, cx))),
                ),
        )
    }

    fn value_control(
        &mut self,
        key: &str,
        value: &PropertyValue,
        window: &mut Window,
        cx: &mut Context<NoteEditor>,
    ) -> AnyElement {
        let name = key.to_owned();
        match value {
            PropertyValue::YesNo(checked) => {
                let selector = format!("note-switch-{key}");
                div()
                    .flex()
                    .child(
                        div().debug_selector(move || selector.clone()).child(
                            Switch::new(SharedString::from(format!("switch-{key}")))
                                .small()
                                .checked(*checked)
                                .color(rgb(ACCENT))
                                .tab_stop(true)
                                .accessibility_label(name.clone())
                                .on_change(cx.listener(move |view, checked: &bool, _, cx| {
                                    view.change_property(
                                        &name,
                                        Some(PropertyValue::YesNo(*checked)),
                                        cx,
                                    );
                                })),
                        ),
                    )
                    .into_any_element()
            }
            PropertyValue::List(items) => {
                let mut list = div().flex().flex_col().gap_1();
                for (i, item) in items.iter().enumerate() {
                    let slot = Slot {
                        key: key.to_owned(),
                        item: Some(i),
                    };
                    let input = self.text(slot, item, window, cx);
                    let name = key.to_owned();
                    let remove = control(
                        format!("remove-item-{key}-{i}"),
                        "×",
                        format!("Remove {key} item {}", i + 1),
                        cx,
                    )
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.change_list(&name, Some(i), cx)),
                    );
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().min_w_0().flex_1().child(input))
                            .child(remove),
                    );
                }
                list.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            control(
                                format!("add-item-{key}"),
                                "Add item",
                                format!("Add {key} item"),
                                cx,
                            )
                            .on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.change_list(&name, None, cx)
                                }),
                            ),
                        )
                        .child(remove_property(key.to_owned(), "Remove list", cx)),
                )
                .into_any_element()
            }
            _ => self.scalar(key, value, window, cx),
        }
    }

    /// Keep direct entry for arbitrary Markdown properties, including partially
    /// typed values. A picker commits a single, complete property edit.
    fn scalar(
        &mut self,
        key: &str,
        value: &PropertyValue,
        window: &mut Window,
        cx: &mut Context<NoteEditor>,
    ) -> AnyElement {
        let slot = Slot {
            key: key.to_owned(),
            item: None,
        };
        let text = self.text(slot.clone(), &displayed(value, None), window, cx);
        let id = format!("note-pick-{key}");
        let metrics = FormFactor::current().metrics();
        let size = metrics.task_relation_row;
        let row = |text| {
            div()
                .flex()
                .gap_1()
                .items_center()
                .child(div().flex_1().min_w_0().child(text))
        };
        let input = self.inputs[&slot].clone();
        let picker = match value {
            PropertyValue::Date(date) => Picker::date(id, key.to_owned(), date).required(),
            PropertyValue::Text(time)
                if time.len() == 5 && chrono::NaiveTime::parse_from_str(time, "%H:%M").is_ok() =>
            {
                Picker::time(id, key.to_owned(), time)
            }
            PropertyValue::Number(number) if let Ok(number) = number.parse::<i64>() => {
                let buttons = [("Decrease", "−", -1), ("Increase", "+", 1)]
                    .into_iter()
                    .filter_map(|(action, glyph, delta)| {
                        let next = number.checked_add(delta)?.to_string();
                        let key = key.to_owned();
                        let input = input.clone();
                        let id = format!("note-{}-{key}", action.to_ascii_lowercase());
                        Some(
                            control(id.clone(), glyph, format!("{action} {key}"), cx)
                                .debug_selector(move || id.clone())
                                .w(size)
                                .h(size)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if view.change_property(
                                        &key,
                                        Some(PropertyValue::Number(next.clone())),
                                        cx,
                                    ) {
                                        input.update(cx, |input, cx| {
                                            input.set_value(next.clone(), window, cx)
                                        });
                                    }
                                })),
                        )
                    });
                return row(text).children(buttons).into_any_element();
            }
            _ => return text,
        };
        let update = cx.listener(move |view, choice: &str, window, cx| {
            let Some(header) = &view.header else { return };
            let value = match header.fields.value(&slot.key) {
                Some(PropertyValue::Date(_)) => PropertyValue::Date(choice.to_owned()),
                Some(PropertyValue::Text(_)) => PropertyValue::Text(choice.to_owned()),
                _ => return,
            };
            if view.change_property(&slot.key, Some(value), cx) {
                input.update(cx, |input, cx| {
                    input.set_value(choice.to_owned(), window, cx)
                });
            }
        });
        row(text)
            .child(
                div()
                    .flex_none()
                    .w(size)
                    .child(picker.icon_only().on_pick(metrics, update)),
            )
            .into_any_element()
    }

    fn text(
        &mut self,
        slot: Slot,
        value: &str,
        window: &mut Window,
        cx: &mut Context<NoteEditor>,
    ) -> AnyElement {
        let input = self.inputs.entry(slot.clone()).or_insert_with(|| {
            let field = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 8)
                    .submit_on_enter(true)
                    .default_value(value.to_owned())
            });
            let slot = slot.clone();
            cx.subscribe_in(&field, window, move |view, input, event, window, cx| {
                let field = input.read(cx);
                let Some(header) = &view.header else {
                    return;
                };
                let Some(property) = header.fields.value(&slot.key) else {
                    return;
                };
                match event {
                    InputEvent::Change if !field.is_composing() => {
                        let text = field.value().to_string();
                        let new = match property {
                            PropertyValue::Number(_) => PropertyValue::Number(text),
                            PropertyValue::Date(_) => PropertyValue::Date(text),
                            PropertyValue::List(items) => {
                                let mut items = items.clone();
                                let Some(item) = slot.item.and_then(|i| items.get_mut(i)) else {
                                    return;
                                };
                                *item = text;
                                PropertyValue::List(items)
                            }
                            _ => PropertyValue::Text(text),
                        };
                        view.change_property(&slot.key, Some(new), cx);
                    }
                    InputEvent::PressEnter { shift: false, .. } => window.focus_next(cx),
                    InputEvent::Blur => {
                        let saved = displayed(property, slot.item);
                        if saved != field.value() {
                            input.update(cx, |field, cx| field.set_value(saved, window, cx));
                            view.header_changed(cx);
                        }
                    }
                    _ => {}
                }
            })
            .detach();
            field
        });
        if self.focus.as_ref() == Some(&slot) {
            self.focus = None;
            let focus = input.focus_handle(cx);
            cx.defer_in(window, move |_, window, cx| window.focus(&focus, cx));
        }
        let label = slot.item.map_or_else(
            || slot.key.clone(),
            |i| format!("{} item {}", slot.key, i + 1),
        );
        let selector = format!("note-input-{label}");
        div()
            .debug_selector(move || selector.clone())
            .child(Textarea::new(input).small().w_full().aria_label(label))
            .into_any_element()
    }
}

fn remove_property(name: String, label: &'static str, cx: &mut Context<NoteEditor>) -> Div {
    let selector = format!("note-remove-{name}");
    let button = control(
        selector.clone(),
        label,
        format!("Remove property {name}"),
        cx,
    )
    .on_click(cx.listener(move |view, _, _, cx| {
        view.change_property(&name, None, cx);
    }));
    div().debug_selector(move || selector.clone()).child(button)
}

/// Opens the form of a person, task or event.
fn record_button(form: NoteForm, host: &Host, cx: &App) -> Div {
    let label = match form {
        NoteForm::Person => "Edit person",
        NoteForm::Task => "Edit task",
        NoteForm::Event => "Edit event",
    };
    let app = host.app.clone();
    let button = control("note-record-form", label, label, cx).on_click(move |_, window, cx| {
        let app = app.clone();
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| app.open_note_form(form, window, cx));
        });
    });
    div()
        .debug_selector(|| "note-record-form".into())
        .child(button)
}

/// A quiet word that does something.
fn control(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    accessible: impl Into<SharedString>,
    cx: &App,
) -> Button {
    stone_button(id.into(), cx)
        .h(px(CONTROL))
        .px(px(6.))
        .rounded(px(5.))
        .gap(px(4.))
        .accessibility_label(accessible)
        .tab_stop(true)
        .child(words(label).text_color(rgb(QUIET)))
}

fn displayed(value: &PropertyValue, item: Option<usize>) -> String {
    match value {
        PropertyValue::Text(value) | PropertyValue::Date(value) | PropertyValue::Number(value) => {
            value.clone()
        }
        PropertyValue::Empty => String::new(),
        PropertyValue::YesNo(checked) => if *checked { "Yes" } else { "No" }.to_owned(),
        PropertyValue::List(items) => item
            .and_then(|i| items.get(i))
            .cloned()
            .unwrap_or_else(|| items.join(", ")),
        PropertyValue::Nested(lines) => lines.trim_end().to_owned(),
    }
}

impl NoteEditor {
    fn header_changed(&mut self, cx: &mut Context<Self>) {
        self.list.remeasure_items(0..1);
        cx.notify();
    }

    fn change_property(
        &mut self,
        key: &str,
        value: Option<PropertyValue>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .header
            .as_ref()
            .is_some_and(|header| header.fields.locked(key))
        {
            return false;
        }
        let result = self.state.set_property(key, value);
        let changed = matches!(result, Ok(true));
        self.header_result(result, cx);
        changed
    }

    fn add_property(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(header) = &self.header else {
            return;
        };
        let input = header.fields.key.clone();
        let key = input.read(cx).value().trim().to_owned();
        if header.fields.value(&key).is_some() {
            return self.header_result(
                Err(anyhow::anyhow!("A property named “{key}” already exists.")),
                cx,
            );
        }
        if key == "tags" || header.fields.locked(&key) {
            return self.header_result(
                Err(anyhow::anyhow!("This property is managed by Castle.")),
                cx,
            );
        }
        if header
            .fields
            .form
            .is_some_and(|form| !form.allows_new_text(&key))
        {
            return self.header_result(
                Err(anyhow::anyhow!(
                    "“{key}” cannot be added as text to this record."
                )),
                cx,
            );
        }
        if self.change_property(&key, Some(PropertyValue::Text(String::new())), cx) {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            if let Some(header) = &mut self.header {
                header.fields.focus = Some(Slot { key, item: None });
            }
        }
    }

    fn change_list(&mut self, key: &str, remove: Option<usize>, cx: &mut Context<Self>) {
        let Some(header) = &mut self.header else {
            return;
        };
        let Some(PropertyValue::List(mut items)) = header.fields.value(key).cloned() else {
            return;
        };
        let focus = if let Some(i) = remove {
            if i >= items.len() {
                return;
            }
            items.remove(i);
            header.fields.inputs.retain(|slot, _| slot.key != key);
            None
        } else {
            items.push(String::new());
            Some(Slot {
                key: key.to_owned(),
                item: Some(items.len() - 1),
            })
        };
        if self.change_property(key, Some(PropertyValue::List(items)), cx)
            && let Some(header) = &mut self.header
        {
            header.fields.focus = focus;
        }
    }

    fn add_tags(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(header) = self.header.as_ref() else {
            return;
        };
        let mut tags = header.fields.tags.clone();
        let input = header.fields.tag.clone();
        for tag in value
            .split(',')
            .map(|tag| tag.trim().trim_start_matches('#').trim())
        {
            if !tag.is_empty() && !tags.iter().any(|old| old.eq_ignore_ascii_case(tag)) {
                tags.push(tag.to_owned());
            }
        }
        if tags != header.fields.tags
            && !self.change_property("tags", Some(PropertyValue::List(tags)), cx)
        {
            return;
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        window.focus(&input.focus_handle(cx), cx);
        self.header_changed(cx);
    }

    fn remove_tag(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(header) = self.header.as_ref() else {
            return;
        };
        let mut tags = header.fields.tags.clone();
        if index < tags.len() {
            tags.remove(index);
            self.change_property("tags", Some(PropertyValue::List(tags)), cx);
        }
    }
}
