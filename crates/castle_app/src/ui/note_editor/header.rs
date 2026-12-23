//! The first row of the note. Input entities live as long as the note, even
//! when the list scrolls the row out of view.

use castle_runtime::{NoteForm, Selection, Unit};
use gpui::{
    AnyElement, Context, Entity, Focusable, FontWeight, Subscription, Window, div, prelude::*, rgb,
};
use gpui_kit::component::{
    Sizable, Size,
    input::{self, InputEvent, Textarea, TextareaState},
};

use super::{FormFactor, NoteEditor, NoteEvent};
use crate::theme::*;

mod fields;

pub(super) struct Header {
    fields: fields::Fields,
    pub(super) title: Entity<TextareaState>,
    refresh: bool,
    problem: Option<String>,
    _subscription: Subscription,
}

impl NoteEditor {
    pub(super) fn prepare_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.host.snapshot.is_none() {
            return;
        }
        let text = self.state.title().0;
        if let Some(header) = &mut self.header {
            if std::mem::take(&mut header.refresh) {
                header.problem = None;
                header.fields.reset(&self.state, window, cx);
                if header.title.read(cx).value() != text {
                    header.title.update(cx, |input, cx| {
                        input.set_value(text.to_owned(), window, cx);
                        input.set_selected_range(text.len()..text.len(), cx);
                    });
                }
            }
            return;
        }
        let title = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 24)
                .submit_on_enter(true)
                .soft_wrap(true)
                .placeholder("Title")
                .default_value(text.to_owned())
        });
        let subscription = cx.subscribe_in(&title, window, |view, input, event, window, cx| {
            let field = input.read(cx);
            match event {
                InputEvent::PressEnter { .. } => {
                    view.refresh_header();
                    view.enter_body(window, cx);
                }
                InputEvent::Change if !field.is_composing() => {
                    let text = field.value().to_string();
                    let line = text.replace(['\n', '\r'], " ");
                    if line != text {
                        input.update(cx, |field, cx| field.set_value(line.clone(), window, cx));
                    }
                    view.change_title(&line, cx);
                }
                InputEvent::Blur => {
                    // A cleared or invalid title was never put in the file.
                    let saved = view.state.title().0.to_owned();
                    if field.value() != saved {
                        input.update(cx, |field, cx| field.set_value(saved, window, cx));
                        view.list.remeasure_items(0..1);
                        cx.notify();
                    }
                }
                _ => {}
            }
        });
        self.header = Some(Header {
            fields: fields::Fields::new(
                &self.state,
                NoteForm::for_file(&self.host.source_file),
                window,
                cx,
            ),
            title,
            refresh: false,
            problem: None,
            _subscription: subscription,
        });
    }

    pub(super) fn refresh_header(&mut self) {
        if let Some(header) = &mut self.header {
            header.refresh = true;
            self.list.remeasure_items(0..1);
        }
    }

    fn change_title(&mut self, text: &str, cx: &mut Context<Self>) {
        if self
            .header
            .as_ref()
            .is_some_and(|header| header.fields.form.is_some())
        {
            return;
        }
        let old = self.state.title().0;
        let alias = self.host.snapshot.as_ref().and_then(|library| {
            let note = library.note_by_id(&self.host.note_id)?;
            (note.title == old && library.is_linked_by_title(&note.id))
                .then_some(note.title.as_str())
        });
        let result = self
            .state
            .set_title(text, alias, cx.background_executor().now());
        self.header_result(result, cx);
    }

    fn header_result(&mut self, result: anyhow::Result<bool>, cx: &mut Context<Self>) {
        if let Some(header) = &mut self.header {
            header.problem = match result {
                Ok(changed) => {
                    if changed {
                        header.fields.read(&self.state);
                        cx.emit(NoteEvent::Edited);
                    }
                    None
                }
                Err(error) => Some(format!("{error:#}")),
            };
        }
        self.list.remeasure_items(0..1);
        cx.notify();
    }

    pub(super) fn enter_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self
            .state
            .next(self.state.selection().head, Unit::Document, false);
        self.state.select(Selection::caret(start));
        self.goal_x = None;
        self.upstream = false;
        window.focus(&self.focus, cx);
        if FormFactor::current().policy().requests_virtual_keyboard {
            window.request_virtual_keyboard();
        }
        self.moved(cx);
    }

    pub(super) fn enter_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(header) = &self.header else {
            return false;
        };
        if header.fields.form.is_some() {
            return false;
        }
        let title = header.title.clone();
        self.stop_composing();
        self.show_row(0, cx);
        title.update(cx, |input, cx| {
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
            window.focus(&input.focus_handle(cx), cx);
        });
        true
    }

    pub(super) fn render_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let metrics = FormFactor::current().metrics();
        let top = div().pt(metrics.reader_inset_y);
        let Some(header) = &mut self.header else {
            return top.into_any_element();
        };
        let library = self.host.snapshot.as_ref();
        let note = library.and_then(|library| library.note_by_id(&self.host.note_id));
        let title = header.title.clone();
        let title_row = div()
            .mt_3()
            .w_full()
            .text_size(metrics.note_title_size)
            .line_height(metrics.note_title_line_height)
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(TEXT));
        let title_input = if let Some(form) = header.fields.form {
            let label = match form {
                NoteForm::Person => "Edit person",
                NoteForm::Task => "Edit task",
                NoteForm::Event => "Edit event",
            };
            let app = self.host.app.clone();
            let button =
                fields::control("note-record-form", label, label).on_click(move |_, window, cx| {
                    let app = app.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |app, cx| app.open_note_form(form, window, cx));
                    });
                });
            div()
                .child(
                    title_row
                        .debug_selector(|| "note-locked-title".into())
                        .child(self.state.title().0.to_owned()),
                )
                .child(
                    div().mt_1().flex().child(
                        div()
                            .debug_selector(|| "note-record-form".into())
                            .child(button),
                    ),
                )
        } else {
            // Textarea keeps an internal text inset even without its frame.
            let size = Size::XSmall;
            title_row
                .debug_selector(|| "note-title".into())
                .capture_action(cx.listener(|view, _: &input::MoveDown, window, cx| {
                    let Some(header) = &view.header else {
                        return;
                    };
                    let input = header.title.read(cx);
                    if !input.is_composing()
                        && input.selected_range().is_empty()
                        && input.cursor() == input.value().len()
                    {
                        cx.stop_propagation();
                        view.enter_body(window, cx);
                    }
                }))
                .child(
                    div().mx(-size.input_px()).child(
                        Textarea::new(&title)
                            .with_size(size)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(metrics.note_title_size)
                            .line_height(metrics.note_title_line_height)
                            .aria_label("Note title"),
                    ),
                )
        };
        top.w_full()
            .key_context("CastleNoteHeader")
            // Kit propagates submit so a containing form can accept it.
            // This row is the form. It must not reach the body's Enter key.
            .on_action(|_: &input::Enter, _, _| {})
            .pb_5()
            .border_b_1()
            .border_color(rgb(LINE))
            .capture_action(cx.listener(|view, _: &input::Undo, _, cx| {
                cx.stop_propagation();
                view.undo(true, cx);
            }))
            .capture_action(cx.listener(|view, _: &input::Redo, _, cx| {
                cx.stop_propagation();
                view.undo(false, cx);
            }))
            .capture_action(cx.listener(|_, _: &input::IndentInline, window, cx| {
                cx.stop_propagation();
                window.focus_next(cx);
            }))
            .capture_action(cx.listener(|_, _: &input::OutdentInline, window, cx| {
                cx.stop_propagation();
                window.focus_prev(cx);
            }))
            .when_some(note, |row, note| {
                row.child(
                    div()
                        .text_size(gpui::px(9.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(ACCENT_HOVER))
                        .child(note.section_label.to_uppercase()),
                )
            })
            .child(title_input)
            .when_some(note, |row, note| {
                row.child(div().mt_3().text_xs().text_color(rgb(MUTED)).child(format!(
                    "{} words  ·  {} min read  ·  {}",
                    note.word_count, note.reading_minutes, note.relative_path
                )))
            })
            .child(header.fields.render(&self.state, &self.host, window, cx))
            .when_some(header.problem.clone(), |row, problem| {
                row.child(
                    div()
                        .mt_2()
                        .text_sm()
                        .text_color(rgb(DANGER))
                        .child(problem),
                )
            })
            .into_any_element()
    }
}
