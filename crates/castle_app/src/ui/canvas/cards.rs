use super::{
    CastleApp, FieldInput, TextInput, TextInputKind, canvas_button, connections::Source, field_for,
    geometry::Rect,
};
use crate::ui::document_tabs::Document;
use crate::{
    theme::*,
    ui::actions::{OpenSearchResult, SearchNext, SearchPrevious},
};
use castle_runtime::{AppSnapshot, CanvasNode, CanvasNodeKind};
use gpui::{Context, Div, Entity, Focusable, SharedString, Window, div, prelude::*, px, rgb};
use percent_encoding::percent_decode_str;
use url::Url;

pub(super) struct CardDialog {
    pub(super) kind: CanvasNodeKind,
    pub(super) bounds: Rect,
    pub(super) source: Option<Source>,
    pub(super) input: Entity<TextInput>,
    pub(super) purpose: CardPurpose,
}

/// What the dialog adds: a card for a note, file or link, or a task.
pub(super) enum CardPurpose {
    Card,
    Map(super::map_card::Picker),
    Note(NotePicker),
    /// A task, related as given to the task card a wire came from.
    Task(Option<super::task_cards::TaskLink>),
}

#[derive(Default)]
pub(super) struct NotePicker {
    query: String,
    selection: usize,
    scroll: gpui::ScrollHandle,
}

impl NotePicker {
    /// Resolve keyboard and pointer choices from the same ordered set. A literal
    /// file path is an explicit choice, never an implicit fallback for a title.
    fn options<'a>(&'a self, library: &'a AppSnapshot) -> Vec<(&'a str, &'a str)> {
        let raw = self.query.trim();
        let query = raw.to_lowercase();
        let mut rows = Vec::new();
        let exact = library.note_by_source(raw.trim_start_matches('/'));
        if let Some(note) = exact {
            rows.push((note.title.as_str(), note.source_file.as_str()));
        }
        for note in &library.notes {
            if rows.len() == 80 {
                break;
            }
            if exact.is_some_and(|n| n.source_file == note.source_file) {
                continue;
            }
            if query.is_empty()
                || note.title.to_lowercase().contains(&query)
                || note.source_file.to_lowercase().contains(&query)
            {
                rows.push((note.title.as_str(), note.source_file.as_str()));
            }
        }
        if exact.is_none()
            && !query.is_empty()
            && let Some(index) = rows
                .iter()
                .position(|(title, _)| title.to_lowercase() == query)
        {
            rows[..=index].rotate_right(1);
        }
        if exact.is_none() && (raw.contains('/') || std::path::Path::new(raw).extension().is_some())
        {
            rows.push(("Add reference", raw));
        }
        rows
    }
}

impl CastleApp {
    fn step_canvas_note(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .canvas
            .active
            .as_mut()
            .and_then(|a| a.card_dialog.as_mut())
        else {
            return;
        };
        let CardPurpose::Note(picker) = &mut dialog.purpose else {
            return;
        };
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let count = picker.options(library).len();
        if count > 0 {
            picker.selection =
                (picker.selection as isize + step).rem_euclid(count as isize) as usize;
            picker.scroll.scroll_to_item(picker.selection);
            cx.notify();
        }
    }

    pub(super) fn request_card(
        &mut self,
        kind: CanvasNodeKind,
        bounds: Rect,
        source: Option<Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        if matches!(kind, CanvasNodeKind::File | CanvasNodeKind::Link) {
            let input = cx.new(|cx| {
                TextInput::new(
                    cx,
                    if kind == CanvasNodeKind::File {
                        TextInputKind::Palette
                    } else {
                        TextInputKind::FormField("canvas-new-card")
                    },
                    if kind == CanvasNodeKind::File {
                        "Search notes by title"
                    } else {
                        "Web address"
                    },
                )
            });
            cx.observe(&input, |this, input, cx| {
                if let Some(dialog) = this
                    .canvas
                    .active
                    .as_mut()
                    .and_then(|a| a.card_dialog.as_mut())
                    && input == dialog.input
                    && let CardPurpose::Note(picker) = &mut dialog.purpose
                    && picker.query != input.read(cx).text()
                {
                    picker.query = input.read(cx).text().to_owned();
                    picker.selection = 0;
                    picker.scroll.scroll_to_item(0);
                }
                cx.notify();
            })
            .detach();
            input.focus_handle(cx).focus(window, cx);
            if let Some(active) = &mut self.canvas.active {
                active.card_dialog = Some(CardDialog {
                    kind,
                    bounds,
                    source,
                    input,
                    purpose: if kind == CanvasNodeKind::File {
                        CardPurpose::Note(NotePicker::default())
                    } else {
                        CardPurpose::Card
                    },
                });
            }
            cx.notify();
        } else {
            self.insert_canvas_card(
                kind,
                bounds,
                source,
                if kind == CanvasNodeKind::Group {
                    "New group"
                } else {
                    ""
                }
                .into(),
                window,
                cx,
            );
        }
    }

    pub(super) fn submit_card(
        &mut self,
        chosen: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(dialog) = &active.card_dialog else {
            return;
        };
        if matches!(dialog.purpose, CardPurpose::Task(_)) {
            self.submit_task_card(chosen, cx);
            return;
        }
        if matches!(dialog.purpose, CardPurpose::Map(_)) {
            return self.search_map(cx);
        }
        let value = match (chosen, &dialog.purpose) {
            (Some(path), _) => path,
            (None, CardPurpose::Note(picker)) => {
                let Some(library) = self.library_state.snapshot() else {
                    return;
                };
                let Some(&(_, path)) = picker.options(library).get(picker.selection) else {
                    return;
                };
                path.to_owned()
            }
            _ => dialog.input.read(cx).text().trim().to_owned(),
        };
        let value = match dialog.kind {
            CanvasNodeKind::Link => match canvas_web_url(&value) {
                Some(url) => url.to_string(),
                None => {
                    self.canvas.error = Some("Enter a valid HTTP or HTTPS address.".into());
                    cx.notify();
                    return;
                }
            },
            _ if value.is_empty() => return,
            _ => value,
        };
        let dialog = active.card_dialog.take().unwrap();
        self.insert_canvas_card(dialog.kind, dialog.bounds, dialog.source, value, window, cx);
    }

    pub(super) fn drop_canvas_tab(
        &mut self,
        item: &Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.document_tabs.dragging_link()
            || self.canvas.opening
            || self.canvas.importing
            || self.canvas.confirm_reload
        {
            return;
        }
        let Some(active) = &self.canvas.active else {
            return;
        };
        if active.card_dialog.is_some() {
            return;
        }
        let (kind, value) = if let Some(note) = self
            .library_state
            .snapshot()
            .and_then(|library| item.note(library))
        {
            (CanvasNodeKind::File, note.source_file.clone())
        } else if let Some(address) = item.address() {
            (CanvasNodeKind::Link, address)
        } else {
            return;
        };
        let center = active.canvas_world_point(Some(window.mouse_position()));
        // Internal links use a compact card, with no embedded browser.
        let bounds = super::PlacementTool::Card(CanvasNodeKind::File).bounds(center, center);
        if self.apply_canvas_value(cx) {
            self.insert_canvas_card(kind, bounds, None, value, window, cx);
        }
    }

    fn insert_canvas_card(
        &mut self,
        kind: CanvasNodeKind,
        bounds: Rect,
        source: Option<Source>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let id = active.unique_id("node");
        let mut node = CanvasNode {
            id: id.clone(),
            kind,
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            properties: Default::default(),
        };
        node.set_text(field_for(kind).0, value);
        if !self.commit_insert(node, source, cx) {
            return;
        }
        if kind == CanvasNodeKind::Text {
            self.edit_canvas_text(window, cx);
        } else if let Some(active) = &self.canvas.active {
            active.focus.focus(window, cx);
        }
    }

    pub(super) fn edit_canvas_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        if let Some(active) = &mut self.canvas.active
            && let Some(FieldInput::Markdown(input)) = &active.value
            && !active.inline_text
        {
            active.inline_text = true;
            active.typing_batch = None;
            input.update(cx, |input, _| input.end_typing());
            input.focus_handle(cx).focus(window, cx);
            let scope = input.read(cx).scope().clone();
            active.blur = Some(cx.on_focus_out(&scope, window, |this, _, _, cx| {
                if let Some(active) = &mut this.canvas.active {
                    active.inline_text = false;
                }
                cx.notify();
            }));
            cx.notify();
        }
    }

    pub(super) fn render_card_dialog(
        &self,
        dialog: &CardDialog,
        library: &AppSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if matches!(dialog.purpose, CardPurpose::Task(_)) {
            return self.render_task_card_dialog(dialog, library, cx);
        }
        if let CardPurpose::Map(picker) = &dialog.purpose {
            return self.map_dialog(dialog, picker, window, cx);
        }
        let picker = match &dialog.purpose {
            CardPurpose::Note(picker) => Some((picker, picker.options(library))),
            _ => None,
        };
        let can_add = picker
            .as_ref()
            .is_none_or(|(picker, rows)| picker.selection < rows.len());
        div()
            .on_action(cx.listener(|this, _: &SearchPrevious, _, cx| this.step_canvas_note(-1, cx)))
            .on_action(cx.listener(|this, _: &SearchNext, _, cx| this.step_canvas_note(1, cx)))
            .on_action(cx.listener(|this, _: &OpenSearchResult, window, cx| {
                this.submit_card(None, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &crate::ui::actions::SaveNote, window, cx| {
                    this.submit_card(None, window, cx)
                }),
            )
            .p_3()
            .bg(rgb(PANEL))
            .flex()
            .flex_col()
            .gap_2()
            .child(if dialog.kind == CanvasNodeKind::File {
                "Add note"
            } else {
                "Add web link"
            })
            .child(dialog.input.clone())
            .when_some(picker, |form, (picker, rows)| {
                if rows.is_empty() {
                    return form.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("No matching notes. Try another title."),
                    );
                }
                form.child(
                    div()
                        .id("canvas-note-matches")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .track_scroll(&picker.scroll)
                        .children(rows.into_iter().enumerate().map(|(index, (title, path))| {
                            let location = library
                                .note_by_source(path)
                                .map(note_location)
                                .unwrap_or_else(|| path.to_owned());
                            let path = path.to_owned();
                            canvas_button(
                                SharedString::from(format!("choose-{path}")),
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(format!("{title} · {location}")),
                                index == picker.selection,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.submit_card(Some(path.clone()), window, cx)
                                },
                            ))
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        canvas_button("confirm-new-card", "Add card", can_add)
                            .when(can_add, |button| {
                                button.on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_card(None, window, cx)
                                }))
                            })
                            .when(!can_add, |button| button.opacity(0.5).cursor_default()),
                    )
                    .child(canvas_button("cancel-new-card", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.cancel_canvas_action(window, cx);
                        }),
                    )),
            )
    }
}

pub(super) fn linked_document(node: &CanvasNode) -> Option<Document> {
    node.text("url")
        .filter(|_| node.kind == CanvasNodeKind::Link)
        .and_then(Document::from_address)
}

pub(super) fn note_location(note: &castle_runtime::CatalogNote) -> String {
    note.relative_path
        .rsplit('/')
        .nth(1)
        .map_or_else(|| note.section_label.clone(), castle_runtime::folder_label)
}

pub(super) fn canvas_web_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.starts_with('/') {
        return None;
    }
    let has_scheme = raw.split_once("://").is_some_and(|(prefix, _)| {
        let mut bytes = prefix.bytes();
        bytes
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte))
    });
    let url = if has_scheme {
        Url::parse(raw)
    } else {
        Url::parse(&format!("https://{raw}"))
    }
    .ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host().is_some()).then_some(url)
}

pub(super) fn canvas_note_heading(node: &CanvasNode) -> Option<String> {
    let fragment = node.text("subpath")?.strip_prefix('#')?;
    let heading = percent_decode_str(fragment).decode_utf8().ok()?;
    let slug = castle_runtime::github_slug(&heading);
    (!slug.is_empty()).then_some(slug)
}
