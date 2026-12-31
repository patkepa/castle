//! Markdown embedded in a form or card. The owner decides when to commit the
//! value. No note session, title, properties or file saves belong to a field.

use std::cell::OnceCell;

use castle_runtime::EditorState;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, Pixels, Window, div, prelude::*, px,
    rgb, rgba,
};

use super::{Host, NoteEditor, NoteEvent};
use crate::{
    theme::*,
    ui::{CastleApp, brick::Brick, controls::TINT, text_input::TextInput},
};

pub(super) struct Field {
    pub(super) label: &'static str,
    /// Full note bodies use the page layout. Their form owns the title.
    note_title: Option<String>,
    /// Includes the editor's floating tools, link form and find input.
    pub(super) scope: FocusHandle,
    pub(super) card_zoom: Option<f32>,
    pub(super) auto_height: Option<Pixels>,
    min_height: Pixels,
    // Drawing, dirty checks and draft recovery can read the same value many
    // times per edit. Keep the original bytes until the first actual edit.
    pub(super) markdown: OnceCell<String>,
}

impl Field {
    fn state(&self, source: &str) -> EditorState {
        match &self.note_title {
            Some(title) => EditorState::for_note_body(source, title),
            None => EditorState::for_field(source),
        }
    }
}

impl NoteEditor {
    pub(in crate::ui) fn field(
        source: &str,
        label: &'static str,
        note_id: &str,
        cx: &mut Context<CastleApp>,
    ) -> Entity<Self> {
        Self::embedded(source, label, note_id, None, cx)
    }

    fn embedded(
        source: &str,
        label: &'static str,
        note_id: &str,
        note_title: Option<&str>,
        cx: &mut Context<CastleApp>,
    ) -> Entity<Self> {
        let host = Host::new(cx.weak_entity(), note_id.to_owned(), String::new(), None);
        cx.new(|cx| {
            let field = Field {
                label,
                note_title: note_title.map(str::to_owned),
                scope: cx.focus_handle(),
                card_zoom: None,
                auto_height: None,
                min_height: px(0.),
                markdown: OnceCell::from(source.to_owned()),
            };
            let mut editor = Self::from_state(field.state(source), host, cx);
            editor.field = Some(field);
            editor
        })
    }

    pub(super) fn compact_field(&self) -> Option<&Field> {
        self.field
            .as_ref()
            .filter(|field| field.note_title.is_none())
    }

    pub(in crate::ui) fn markdown(&self) -> &str {
        self.field
            .as_ref()
            .expect("only embedded editors expose a field value")
            .markdown
            .get_or_init(|| self.document().write())
    }

    pub(in crate::ui) fn field_history(&self) -> (usize, Option<String>) {
        self.state.field_history()
    }

    pub(in crate::ui) fn scope(&self) -> &FocusHandle {
        self.field
            .as_ref()
            .map_or(&self.focus, |field| &field.scope)
    }

    pub(in crate::ui) fn set_card_zoom(&mut self, zoom: Option<f32>, cx: &mut Context<Self>) {
        if let Some(field) = &mut self.field
            && field.card_zoom != zoom
        {
            field.card_zoom = zoom;
            self.rows.fill(None);
            self.list.remeasure();
            cx.notify();
        }
    }

    pub(in crate::ui) fn end_typing(&mut self) {
        self.state.select(self.state.selection());
    }

    pub(in crate::ui) fn auto_grow(&mut self, brick: crate::ui::brick::Brick, min_height: Pixels) {
        self.pen.borrow(brick);
        if let Some(field) = &mut self.field {
            field.min_height = min_height;
            field.auto_height = Some(min_height);
        }
    }

    // The list's intrinsic size is measured before the page width is known.
    // Use the laid-out rows so wrapped lines count, up to a scrollable viewport.
    pub(super) fn measure_field(&mut self, cx: &mut Context<Self>) {
        let Some(Field {
            auto_height: Some(height),
            min_height,
            ..
        }) = &mut self.field
        else {
            return;
        };
        let first = self.list.bounds_for_item(0);
        let last = self
            .list
            .bounds_for_item(self.list.item_count().saturating_sub(1));
        let measured = match (first, last) {
            (Some(first), Some(last)) => (last.bottom() - first.top())
                .ceil()
                .clamp(*min_height, px(240.)),
            _ => px(240.),
        };
        if *height != measured {
            *height = measured;
            cx.notify();
        }
    }

    /// Reverting a draft or refreshing an idle field starts a fresh history.
    pub(in crate::ui) fn reset_field(&mut self, source: String, cx: &mut Context<Self>) {
        let Some(mut field) = self.field.take() else {
            return;
        };
        let mut editor = Self::from_state(field.state(&source), self.host.clone(), cx);
        editor.pen = std::mem::take(&mut self.pen);
        field.markdown = OnceCell::from(source);
        editor.field = Some(field);
        editor.focus = self.focus.clone();
        *self = editor;
        cx.notify();
    }

    pub(super) fn refresh_field_links(&mut self, cx: &mut Context<Self>) {
        if let Some(app) = self.host.app.upgrade()
            && let Some(library) = app.read(cx).library_state.snapshot().cloned()
        {
            self.set_snapshot(&library, cx);
        }
    }
}

/// A form may have both single-line values and a Markdown body. Each field
/// has one authoritative buffer, including while its form is being recovered.
#[derive(Clone, IntoElement)]
pub(in crate::ui) enum FieldInput {
    Plain(Entity<TextInput>),
    Markdown(Entity<NoteEditor>),
}

impl FieldInput {
    pub(in crate::ui) fn note_body(
        source: &str,
        label: &'static str,
        note_id: &str,
        title: &str,
        brick: Brick,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let editor = NoteEditor::embedded(source, label, note_id, Some(title), cx);
        editor.update(cx, |editor, _| editor.pen.borrow(brick));
        Self::observe_markdown(editor, cx)
    }

    pub(in crate::ui) fn markdown(
        source: &str,
        label: &'static str,
        note_id: &str,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let editor = NoteEditor::field(source, label, note_id, cx);
        Self::observe_markdown(editor, cx)
    }

    fn observe_markdown(editor: Entity<NoteEditor>, cx: &mut Context<CastleApp>) -> Self {
        cx.subscribe(&editor, |_, _, _: &NoteEvent, cx| cx.notify())
            .detach();
        Self::Markdown(editor)
    }

    pub(in crate::ui) fn text<'a>(&'a self, cx: &'a App) -> &'a str {
        match self {
            Self::Plain(input) => input.read(cx).text(),
            Self::Markdown(editor) => editor.read(cx).markdown(),
        }
    }

    pub(in crate::ui) fn set_text(&self, value: impl Into<String>, cx: &mut App) {
        match self {
            Self::Plain(input) => input.update(cx, |input, cx| input.set_text(value, cx)),
            Self::Markdown(editor) => {
                editor.update(cx, |editor, cx| editor.reset_field(value.into(), cx))
            }
        }
    }

    pub(in crate::ui) fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Plain(input) => input.focus_handle(cx).is_focused(window),
            Self::Markdown(editor) => editor.read(cx).scope().contains_focused(window, cx),
        }
    }
}

impl Focusable for FieldInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Plain(input) => input.focus_handle(cx),
            Self::Markdown(editor) => editor.focus_handle(cx),
        }
    }
}

impl RenderOnce for FieldInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self {
            Self::Plain(input) => input.into_any_element(),
            Self::Markdown(editor) => {
                let focused = editor.read(cx).scope().contains_focused(window, cx);
                editor.update(cx, |view, cx| view.set_card_zoom(None, cx));
                div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(if focused {
                        rgb(ACCENT)
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(rgba(TINT))
                    .child(editor)
                    .into_any_element()
            }
        }
    }
}
