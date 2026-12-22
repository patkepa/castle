use super::{
    CastleApp, TextInput, TextInputKind, canvas_button, connections::Source, field_for,
    geometry::Rect,
};
use crate::theme::*;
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
    /// A task, related as given to the task card a wire came from.
    Task(Option<super::task_cards::TaskLink>),
}

impl CastleApp {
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
                    TextInputKind::FormField("canvas-new-card"),
                    if kind == CanvasNodeKind::File {
                        "Search notes or enter a library path"
                    } else {
                        "Web address"
                    },
                )
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            input.focus_handle(cx).focus(window, cx);
            if let Some(active) = &mut self.canvas.active {
                active.card_dialog = Some(CardDialog {
                    kind,
                    bounds,
                    source,
                    input,
                    purpose: CardPurpose::Card,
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
        let value = chosen.unwrap_or_else(|| dialog.input.read(cx).text().trim().to_owned());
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
        active.remember();
        active.document.data.nodes.push(node);
        if let Some(source) = source {
            active.append_connection(source, &id, None);
        }
        self.canvas.error = None;
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
        if kind == CanvasNodeKind::Text {
            self.edit_canvas_text(window, cx);
        } else if let Some(active) = &self.canvas.active {
            active.focus.focus(window, cx);
        }
    }

    pub(super) fn edit_canvas_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active
            && let Some(input) = &active.value
        {
            active.inline_text = true;
            let handle = input.focus_handle(cx);
            handle.focus(window, cx);
            active.blur = Some(cx.on_blur(&handle, window, |this, _, cx| {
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
        cx: &mut Context<Self>,
    ) -> Div {
        if matches!(dialog.purpose, CardPurpose::Task(_)) {
            return self.render_task_card_dialog(dialog, library, cx);
        }
        let query = dialog.input.read(cx).text().to_lowercase();
        div()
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
                "Add note or file"
            } else {
                "Add web link"
            })
            .child(div().h(px(32.)).child(dialog.input.clone()))
            .when(dialog.kind == CanvasNodeKind::File, |form| {
                form.child(
                    div()
                        .id("canvas-note-matches")
                        .max_h(px(144.))
                        .overflow_y_scroll()
                        .children(
                            library
                                .notes
                                .iter()
                                .filter(|n| {
                                    n.title.to_lowercase().contains(&query)
                                        || n.source_file.to_lowercase().contains(&query)
                                })
                                .take(80)
                                .map(|n| {
                                    let path = n.source_file.clone();
                                    canvas_button(
                                        SharedString::from(format!("choose-{path}")),
                                        format!("{} · {path}", n.title),
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.submit_card(Some(path.clone()), window, cx)
                                        },
                                    ))
                                }),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        canvas_button("confirm-new-card", "Add card", true).on_click(
                            cx.listener(|this, _, window, cx| this.submit_card(None, window, cx)),
                        ),
                    )
                    .child(canvas_button("cancel-new-card", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.cancel_canvas_action(window, cx);
                        }),
                    )),
            )
    }
}

pub(super) fn canvas_web_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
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
