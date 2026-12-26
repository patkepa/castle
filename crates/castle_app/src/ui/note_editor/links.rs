//! Editing an equation, a link, a caption or a code block's language. The
//! form is a draft. Only Apply (or Enter) changes the note.

use super::{Cancel, NoteEditor, menus::panel, movement::Hit};
use crate::ui::document_tabs::Document;
use crate::{theme::*, ui::media::NoteAssetKind};
use castle_runtime::{
    ATOM, Atom, BlockId, CatalogNote, Content, MarkKind, Position, ResolvedNoteLink, Selection,
};
use gpui::{
    Bounds, Context, Div, Entity, Focusable, Pixels, Point, Subscription, Window, div, prelude::*,
    px, rgb, size,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    input::{self, Input, InputEvent, InputState, Textarea, TextareaState},
};

mod preview;
pub(super) use preview::Hover;

enum Target {
    Math { display: bool },
    Address { linked: bool },
    Note { embed: bool },
    Image { title: Option<String> },
    Language,
}

struct Draft {
    target: Target,
    address: String,
    label: Option<String>,
    selection: Selection,
}

enum Value {
    Line(Entity<InputState>),
    Math(Entity<TextareaState>),
}

pub(super) struct Form {
    pub(super) anchor: Bounds<Pixels>,
    draft: Draft,
    value: Value,
    label: Option<Entity<InputState>>,
    error: Option<&'static str>,
    _listeners: Vec<Subscription>,
}

impl NoteEditor {
    pub(super) fn note_link_target<'a>(&self, note: &'a CatalogNote) -> Option<&'a str> {
        // Prefer a stable path to an ambiguous title. Check the exact
        // destination with the same resolver used when following it.
        let file = note
            .source_file
            .strip_suffix(".md")
            .unwrap_or(&note.source_file);
        [file, &note.id, &note.title].into_iter().find(|candidate| {
            !candidate.contains(['[', ']', '|', '#', '\n'])
                && matches!(
                    self.host.resolve(candidate, false),
                    Some(ResolvedNoteLink::Note { route, .. }) if route == note.route
                )
        })
    }

    pub(super) fn tab_link_hit(&self, window: &Window, cx: &gpui::App) -> Option<Hit> {
        let app = self.host.app.upgrade()?;
        let at = window.mouse_position();
        if !app.read(cx).document_tabs.dragging_link()
            || (self.field.is_none()
                && self
                    .list
                    .bounds_for_item(0)
                    .is_some_and(|header| at.y < header.bottom()))
        {
            return None;
        }
        let hit = self.hit(at)?;
        self.accepts_inline_object(Selection::caret(hit.position))
            .then_some(hit)
    }

    pub(super) fn drop_tab_link(
        &mut self,
        item: &Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hit) = self.tab_link_hit(window, cx) else {
            return;
        };
        let Some(app) = self.host.app.upgrade() else {
            return;
        };
        let Some(library) = app.read(cx).library_state.snapshot().cloned() else {
            return;
        };
        self.set_snapshot(&library, cx);
        let note = item.note(&library);
        let target = note.and_then(|note| self.note_link_target(note));
        let link = note
            .map(|note| (note.title.clone(), note.route.clone()))
            .or_else(|| Some((item.label(app.read(cx), cx).1, item.address()?)));
        let Some((label, address)) = link else { return };
        window.focus(&self.focus, cx);
        self.menu = None;
        self.stop_composing();
        self.edit(cx, |state| {
            state.select(Selection::caret(hit.position));
            if let Some(target) = target {
                state.replace_with_atom(Atom::NoteLink {
                    target: target.to_owned(),
                    label: None,
                    embed: false,
                });
            } else {
                state.edit_link(Some(&label), &address);
            }
        });
    }

    fn atom_at(&self, at: Position) -> Option<&Atom> {
        let block = &self.document().blocks()[self.document().index_of(at.block)?];
        let text = block.text_at(at.cell)?;
        if !text.text.get(at.offset..)?.starts_with(ATOM) {
            return None;
        }
        text.atoms.get(text.text[..at.offset].matches(ATOM).count())
    }

    fn object_draft(&self, at: Position) -> Option<Draft> {
        let selection = Selection {
            anchor: at,
            head: Position {
                offset: at.offset + ATOM.len_utf8(),
                ..at
            },
        };
        Some(match self.atom_at(at)? {
            Atom::Math { latex, display } => Draft {
                target: Target::Math { display: *display },
                address: latex.clone(),
                label: None,
                selection,
            },
            Atom::Footnote { .. } => return None,
            Atom::NoteLink {
                target,
                label,
                embed,
            } => Draft {
                target: Target::Note { embed: *embed },
                address: target.clone(),
                label: Some(label.clone().unwrap_or_default()),
                selection,
            },
            Atom::Image {
                alt,
                address,
                title,
            } => Draft {
                target: Target::Image {
                    title: title.clone(),
                },
                address: address.clone(),
                label: Some(alt.clone()),
                selection,
            },
        })
    }

    fn link_draft(&self) -> Option<Draft> {
        let (start, end) = self.state.range();
        let same = start.block == end.block && start.cell == end.cell;
        if same
            && (start == end || end.offset == start.offset + ATOM.len_utf8())
            && let Some(draft) = self.object_draft(start)
        {
            return Some(draft);
        }
        let block = &self.document().blocks()[self.document().index_of(start.block)?];
        let text = block.text_at(start.cell)?;
        if same {
            if let Some((address, range)) = text.marks.iter().find_map(|mark| {
                let MarkKind::Link { address, .. } = &mark.kind else {
                    return None;
                };
                (mark.range.start <= start.offset && end.offset <= mark.range.end)
                    .then_some((address, mark.range.clone()))
            }) {
                let label = &text.text[range.clone()];
                return Some(Draft {
                    target: Target::Address { linked: true },
                    address: address.clone(),
                    label: (!label.contains([ATOM, '\n'])).then(|| label.to_owned()),
                    selection: Selection {
                        anchor: Position {
                            offset: range.start,
                            ..start
                        },
                        head: Position {
                            offset: range.end,
                            ..end
                        },
                    },
                });
            }
            if start == end {
                return self.object_draft(Position {
                    offset: start.offset.checked_sub(ATOM.len_utf8())?,
                    ..start
                });
            }
        }
        let label = same
            .then(|| &text.text[start.offset..end.offset])
            .filter(|s| !s.contains([ATOM, '\n']))
            .map(str::to_owned);
        Some(Draft {
            target: Target::Address { linked: false },
            address: String::new(),
            label,
            selection: self.state.selection(),
        })
    }

    pub(super) fn select_object(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.character_at(point) else {
            return false;
        };
        // Audio and video have their own click actions.
        match self.atom_at(at) {
            Some(Atom::Math { .. }) => {}
            Some(Atom::Image { address, .. })
                if !matches!(
                    NoteAssetKind::from_path(address),
                    Some(NoteAssetKind::Audio | NoteAssetKind::Video)
                ) => {}
            Some(Atom::NoteLink {
                target,
                embed: true,
                ..
            }) if NoteAssetKind::from_path(target) == Some(NoteAssetKind::Image) => {}
            _ => return false,
        }
        let Some(draft) = self.object_draft(at) else {
            return false;
        };
        self.state.select(draft.selection);
        self.moved(cx);
        window.focus(&self.focus, cx);
        true
    }

    pub(super) fn edit_current_link(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(draft) = self.link_draft() else {
            return false;
        };
        self.open_form(draft, window, cx);
        true
    }

    pub(super) fn insert_math(
        &mut self,
        selection: Selection,
        display: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.accepts_inline_object(selection) {
            self.open_form(
                Draft {
                    target: Target::Math { display },
                    address: String::new(),
                    label: None,
                    selection,
                },
                window,
                cx,
            );
        }
    }

    pub(super) fn code_language(
        &mut self,
        block: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.document().index_of(block) else {
            return;
        };
        let Content::Code { language, .. } = self.document().blocks()[index].content() else {
            return;
        };
        let selection = if self.state.selection().head.block == block {
            self.state.selection()
        } else {
            Selection::caret(Position {
                block,
                cell: None,
                offset: 0,
            })
        };
        self.open_form(
            Draft {
                target: Target::Language,
                address: language.clone(),
                label: None,
                selection,
            },
            window,
            cx,
        );
    }

    fn open_form(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_composing();
        self.menu = None;
        self.hover = Default::default();
        let at = draft.selection.anchor;
        let anchor = self
            .geometry_of(at)
            .map(|geometry| {
                Bounds::new(
                    geometry.position_for_index(at.offset),
                    size(px(1.), geometry.line_height()),
                )
            })
            .unwrap_or_else(|| Bounds::new(window.mouse_position(), size(px(1.), px(1.))));
        let mut listeners = vec![];
        let mut field = |value: &str, placeholder: &'static str| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value.to_owned())
            });
            listeners.push(
                cx.subscribe_in(&input, window, |view, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        view.apply_form(false, window, cx);
                    }
                }),
            );
            input
        };
        let label = draft.label.as_deref().map(|text| {
            field(
                text,
                match draft.target {
                    Target::Image { .. } | Target::Note { embed: true } => "Caption",
                    Target::Note { .. } => "Use note title",
                    _ => "Link text",
                },
            )
        });
        let value =
            if matches!(draft.target, Target::Math { .. }) {
                let input = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 5)
                        .soft_wrap(true)
                        .submit_on_enter(true)
                        .placeholder(r"\frac{a}{b}")
                        .default_value(draft.address.clone())
                });
                listeners.push(
                    cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
                        InputEvent::PressEnter { .. } => view.apply_form(false, window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }),
                );
                input.update(cx, |field, cx| {
                    field.set_selected_range(0..field.value().len(), cx);
                    window.focus(&field.focus_handle(cx), cx);
                });
                Value::Math(input)
            } else {
                let value = field(
                    &draft.address,
                    match draft.target {
                        Target::Language => "Plain text",
                        Target::Note { .. } => "Note name or path",
                        _ => "Address",
                    },
                );
                let focus = if matches!(
                    draft.target,
                    Target::Image { .. } | Target::Note { embed: true }
                ) {
                    label.as_ref().unwrap_or(&value)
                } else {
                    &value
                };
                focus.update(cx, |field, cx| {
                    field.set_selected_range(0..field.value().len(), cx);
                    window.focus(&field.focus_handle(cx), cx);
                });
                Value::Line(value)
            };
        self.form = Some(Form {
            anchor,
            draft,
            value,
            label,
            error: None,
            _listeners: listeners,
        });
        cx.notify();
    }

    fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn apply_form(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else {
            return;
        };
        let target = &form.draft.target;
        let address = match &form.value {
            Value::Line(value) => value.read(cx).value(),
            Value::Math(value) => value.read(cx).value(),
        }
        .trim()
        .to_owned();
        let label = form
            .label
            .as_ref()
            .map(|field| field.read(cx).value().to_string());
        let name = label.as_deref().unwrap_or_default();
        form.error = match target {
            _ if remove => None,
            Target::Math { .. } if address.is_empty() => Some("Enter a LaTeX expression."),
            Target::Math { display: false } if address.contains('\n') => {
                Some("Use one line for inline math.")
            }
            Target::Math { display }
                if address.contains(ATOM) || Atom::math(&address, *display).is_none() =>
            {
                Some("Enter the formula without delimiters. Use \\$ for a dollar sign.")
            }
            Target::Language if address.contains(char::is_whitespace) => {
                Some("Enter a single language name.")
            }
            Target::Language => None,
            _ if address.is_empty() => Some("Enter a destination."),
            Target::Note { .. }
                if address.contains(['[', ']', '|']) || name.contains(['[', ']', '|']) =>
            {
                Some("Brackets and pipes cannot appear in a note link.")
            }
            Target::Address { .. } if label.is_some() && name.trim().is_empty() => {
                Some("Enter link text.")
            }
            _ => None,
        };
        if form.error.is_some() {
            cx.notify();
            return;
        }
        if !remove && address == form.draft.address && label == form.draft.label {
            return self.close_form(window, cx);
        }
        self.state.select(form.draft.selection);
        match target {
            Target::Math { display: true } if form.draft.address.is_empty() => {
                self.state.insert_display_math(address);
            }
            Target::Math { display } => self.state.replace_with_atom(Atom::Math {
                latex: address,
                display: *display,
            }),
            Target::Language => {
                if !self.state.set_code_language(&address) {
                    form.error = Some("Keep a language name before this block’s extra settings.");
                    cx.notify();
                    return;
                }
            }
            Target::Address { .. } => {
                if remove {
                    self.state.edit_link(None, "");
                } else {
                    self.state.edit_link(label.as_deref(), &address);
                }
            }
            Target::Image { title } => self.state.replace_with_atom(Atom::Image {
                alt: name.to_owned(),
                address,
                title: title.clone(),
            }),
            Target::Note { embed } if remove => {
                let shown =
                    self.host
                        .label(&form.draft.address, form.draft.label.as_deref(), *embed);
                self.state.paste_literal(&shown);
            }
            Target::Note { embed } => self.state.replace_with_atom(Atom::NoteLink {
                target: address,
                label: label.filter(|s| !s.trim().is_empty()),
                embed: *embed,
            }),
        }
        self.close_form(window, cx);
        self.after_edit(cx);
    }

    pub(super) fn render_form(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let (title, field, unlink) = match &form.draft.target {
            Target::Math { display: false } => ("Inline math · LaTeX", "", false),
            Target::Math { display: true } => ("Block math · LaTeX", "", false),
            Target::Address { linked } => ("Link address", "Link text", *linked),
            Target::Note { embed: false } => ("Note destination", "Link label", true),
            Target::Note { embed: true } => ("Embed source", "Caption", false),
            Target::Image { .. } => ("Image source", "Caption", false),
            Target::Language => ("Code language", "", false),
        };
        panel()
            .debug_selector(|| "note-link-form".into())
            .w(px(288.))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .key_context("CastleNoteHeader")
            .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                view.form = None;
                cx.notify();
            }))
            .capture_action(cx.listener(|view, _: &input::Escape, window, cx| {
                cx.stop_propagation();
                view.close_form(window, cx);
            }))
            .on_action(cx.listener(|view, _: &Cancel, window, cx| view.close_form(window, cx)))
            .on_action(|_: &input::Enter, _, _| {})
            .child(div().text_xs().text_color(rgb(MUTED)).child(title))
            .child(match &form.value {
                Value::Line(input) => Input::new(input)
                    .small()
                    .aria_label(title)
                    .into_any_element(),
                Value::Math(input) => {
                    let latex = input.read(cx).value();
                    let display = matches!(form.draft.target, Target::Math { display: true });
                    div()
                        .debug_selector(|| "note-equation-form".into())
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Textarea::new(input).small().w_full().aria_label(title))
                        .when(!latex.trim().is_empty(), |el| {
                            el.child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .max_h(px(100.))
                                    .overflow_hidden()
                                    .child(crate::ui::markdown::math::Formula { latex, display }),
                            )
                        })
                        .into_any_element()
                }
            })
            .when_some(form.label.as_ref(), |el, label| {
                el.child(div().text_xs().text_color(rgb(MUTED)).child(field))
                    .child(Input::new(label).small().aria_label(field))
            })
            .when_some(form.error, |el, error| {
                el.child(div().text_xs().text_color(rgb(DANGER)).child(error))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(unlink, |row| {
                        row.child(
                            div().debug_selector(|| "note-unlink".into()).child(
                                Button::new("remove")
                                    .ghost()
                                    .small()
                                    .label("Unlink")
                                    .tab_stop(true)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.apply_form(true, window, cx)
                                    })),
                            ),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .small()
                            .label("Cancel")
                            .tab_stop(true)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.close_form(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("apply")
                            .primary()
                            .small()
                            .label("Apply")
                            .tab_stop(true)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.apply_form(false, window, cx)
                            })),
                    ),
            )
    }

    pub(super) fn cancel_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() || self.hover.visible() {
            self.hover = Default::default();
            cx.notify();
        } else if self.find.open() {
            self.close_find(window, cx);
        } else if !self.state.selection().is_caret()
            && self.dismissed != Some(self.state.selection())
        {
            self.dismissed = Some(self.state.selection());
            cx.notify();
        } else if self.field.is_some() {
            // Let the owning form or board apply its normal Escape behavior.
            cx.propagate();
        } else {
            self.leave(window, cx);
        }
    }
}
