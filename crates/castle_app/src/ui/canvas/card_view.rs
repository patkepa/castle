use super::{
    CastleApp, FieldInput, OpenCanvas, canvas_button,
    cards::{canvas_note_heading, canvas_web_url},
    edges::canvas_color,
    elements::{self, Resolved},
    field_for,
    frame::CARD_BORDER,
    geometry::display,
    web_preview::PreviewKey,
};
use crate::{route::Route, theme::*, ui::document_tabs::Document};
use castle_runtime::{AppSnapshot, CanvasMediaKind, CanvasNode, CanvasNodeKind};
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, ObjectFit, SharedString, StyledImage, Window,
    div, img, prelude::*, px, rgb,
};
use std::path::Path;

impl CastleApp {
    pub(super) fn render_canvas_card(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        connect_target: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rect = active.rect_for(node);
        let viewport = active.viewport;
        let resolved = active.resolve_card(node, library);
        let selected = active.selected.contains(&node.id);
        let highlighted = selected || connect_target;
        let frame = self.card_frame(active, node, connect_target, cx);
        if matches!(resolved, Resolved::Widget(_) | Resolved::Unavailable(_)) {
            let body = self.widget_body(active, node, resolved, cx);
            return Self::finish_frame(frame.child(body), active, node, window, highlighted);
        }
        let accent = node
            .text("color")
            .map(|value| canvas_color(Some(value), MUTED));
        let scale = |size: f64| px(display(size * viewport.zoom));
        let group = node.kind == CanvasNodeKind::Group;
        let link = (node.kind == CanvasNodeKind::Link)
            .then(|| node.text("url"))
            .flatten();
        let document = link.and_then(Document::from_address);
        let web = node.kind == CanvasNodeKind::Link && document.is_none();
        let file = (node.kind == CanvasNodeKind::File)
            .then(|| node.text("file"))
            .flatten();
        let cover = if group { node.text("background") } else { file };
        let media = if group {
            cover.and_then(|path| CanvasMediaKind::from_path(Path::new(path)))
        } else {
            resolved.media()
        };
        let image = cover
            .filter(|_| media == Some(CanvasMediaKind::Image))
            .map(|relative| {
                window.with_id(
                    SharedString::from(format!("canvas-image-{}", node.id)),
                    |window| super::media::canvas_image(library, relative, window, cx),
                )
            });
        let note = resolved.note();
        let task = resolved.task();
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        let current = active.browsers.get(&node.id).map(|page| page.location());
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        let link = current.as_deref().or(link);
        let link_host = link.and_then(canvas_web_url).and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_owned())
        });
        let (glyph, document_title) = document.map_or(("document", None), |item| {
            let (glyph, title) = item.label(self, cx);
            (glyph, Some(title))
        });
        let title = match node.kind {
            CanvasNodeKind::Text => "",
            CanvasNodeKind::File => note
                .map(|note| note.title.as_str())
                .or_else(|| file.and_then(|path| Path::new(path).file_stem()?.to_str()))
                .unwrap_or_default(),
            CanvasNodeKind::Link => document_title
                .as_deref()
                .or(link_host.as_deref())
                .or(link)
                .unwrap_or_default(),
            CanvasNodeKind::Group => node.text("label").unwrap_or("Group"),
        };
        let media_name = file
            .filter(|_| media.is_some())
            .and_then(|file| Path::new(file).file_stem()?.to_str())
            .map(|stem| stem.replace('_', " "));
        let preview = media_name
            .as_deref()
            .unwrap_or(title)
            .chars()
            .take(1000)
            .collect::<String>();
        let note_path = file
            .filter(|_| media.is_none())
            .map(|file| format!("{file}{}", node.text("subpath").unwrap_or_default()));
        let location = super::map_card::Location::read(node);
        let markdown = if location.is_some() {
            None
        } else if node.kind == CanvasNodeKind::Text {
            node.text("text").map(|text| (text, ""))
        } else {
            note.map(|note| {
                (
                    library
                        .note_content(&note.id)
                        .map_or(note.excerpt.as_str(), |content| content.content.as_str()),
                    note.id.as_str(),
                )
            })
        };
        let card = frame
            .map(|card| {
                let Some(task) = task else { return card };
                let state = super::task_cards::face::FrameState {
                    accent,
                    selected: highlighted,
                    hovered: active.hovered.as_deref() == Some(&node.id),
                };
                let face = self.render_task_face(library, active, node, task, window, cx);
                self.frame_task_card(card, active, node, task, state, cx)
                    .child(face)
            })
            .when(
                !web && task.is_none()
                    && (node.kind != CanvasNodeKind::Text && media.is_none() || group),
                |card| {
                    card.child(
                        div()
                            .px(scale(if group { 13. } else { 15. }))
                            .py(scale(if group { 11. } else { 14. }))
                            .flex()
                            .items_center()
                            .gap(scale(8.))
                            .flex_none()
                            .when(!group, |header| {
                                header
                                    .child(crate::ui::icons::icon(glyph, 16, TEXT).size(scale(16.)))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(super::viewport::zoomed_font_size(
                                                if group { 11. } else { 13. },
                                                viewport.zoom,
                                            ))
                                            .line_height(scale(17.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if group {
                                                accent.unwrap_or(TEXT_SECONDARY)
                                            } else {
                                                TEXT
                                            }))
                                            .child(super::CanvasText::new(
                                                preview.clone(),
                                                viewport.zoom,
                                            )),
                                    )
                                    .when_some(note_path, |header, detail| {
                                        header.child(
                                            div()
                                                .truncate()
                                                .text_size(super::viewport::zoomed_font_size(
                                                    9.,
                                                    viewport.zoom,
                                                ))
                                                .line_height(scale(13.))
                                                .text_color(rgb(MUTED))
                                                .child(super::CanvasText::new(
                                                    detail,
                                                    viewport.zoom,
                                                )),
                                        )
                                    }),
                            ),
                    )
                },
            )
            .when(web, |card| {
                let header = div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(scale(super::web_preview::HEADER_HEIGHT as f64))
                    .pl(scale(7.))
                    .pr(scale(2.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(scale(9.))
                            .line_height(scale(12.))
                            .text_color(gpui::rgba(0xffffff52))
                            .group_hover("canvas-card", |style| {
                                style.text_color(rgb(TEXT_SECONDARY))
                            })
                            .child(super::CanvasText::new(preview.clone(), viewport.zoom)),
                    );
                #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
                if let Some(page) = active.browsers.get(&node.id) {
                    return card.child(page.render(&node.id, active, rect, header, cx));
                }
                card.child(header).child(
                    active
                        .web_previews
                        .render(PreviewKey::for_card(node).as_ref(), viewport.zoom),
                )
            })
            .when_some(location, |card, place| {
                card.child(self.map_face(active, node, place, window, cx))
            })
            .when(active.inline_text && selected, |card| {
                if let Some(FieldInput::Markdown(editor)) = &active.value {
                    editor.update(cx, |view, cx| {
                        view.set_card_zoom(Some(viewport.zoom as f32), cx)
                    });
                    card.child(editor.clone())
                } else {
                    card
                }
            })
            .when_some(
                markdown.filter(|_| task.is_none() && !(active.inline_text && selected)),
                |card, (text, source_id)| {
                    let blocks = active.markdown.borrow_mut().blocks_for(text);
                    let content = window.with_id(SharedString::from(node.id.clone()), |window| {
                        self.render_canvas_markdown(
                            blocks,
                            source_id,
                            library,
                            (
                                rect.width as f64 - 2. * CARD_BORDER,
                                active.drawing.note_layout(node),
                            ),
                            window,
                            cx,
                        )
                    });
                    card.child(content)
                },
            )
            .when(matches!(resolved, Resolved::File), |card| {
                card.child(
                    div()
                        .px_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .text_size(super::viewport::zoomed_font_size(12., viewport.zoom))
                        .line_height(scale(18.))
                        .child(super::CanvasText::new(
                            "File from this Obsidian vault.",
                            viewport.zoom,
                        )),
                )
            })
            .when(
                matches!(image, Some(super::media::CanvasImage::Unavailable)),
                |card| {
                    card.child(
                        div()
                            .px_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(super::CanvasText::new("Image unavailable", viewport.zoom)),
                    )
                },
            )
            .when_some(
                image.and_then(|image| match image {
                    super::media::CanvasImage::Ready(path) => Some(path),
                    _ => None,
                }),
                |card, path| {
                    card.child(
                        div()
                            .debug_selector(|| "canvas-card-image".into())
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .when(!group, |media| {
                                media.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::pan_canvas_image),
                                )
                            })
                            .child(
                                img(path)
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                },
            )
            .when_some(
                file.filter(|_| media == Some(CanvasMediaKind::Model)),
                |card, path| {
                    card.child(super::model::card(library, active, node, path, window, cx))
                },
            )
            .when_some(
                file.filter(|_| media == Some(CanvasMediaKind::Pdf)),
                |card, path| card.child(super::pdf::card(library, active, node, path, window, cx)),
            )
            .when(!group && media == Some(CanvasMediaKind::Image), |card| {
                card.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .px(scale(9.))
                        .py(scale(7.))
                        .bg(gpui::rgba(0x000000c0))
                        .text_size(super::viewport::zoomed_font_size(10., viewport.zoom))
                        .truncate()
                        .opacity(0.)
                        .group_hover("canvas-card", |s| s.opacity(1.))
                        .when(selected, |s| s.opacity(1.))
                        .child(super::CanvasText::new(preview, viewport.zoom)),
                )
            });
        Self::finish_frame(
            card,
            active,
            node,
            window,
            highlighted && !web && task.is_none(),
        )
    }

    pub(super) fn render_canvas_inspector(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let resolved = active.resolve_card(node, library);
        let note = resolved.note();
        let link = (node.kind == CanvasNodeKind::Link)
            .then(|| node.text("url"))
            .flatten()
            .and_then(canvas_web_url);
        let media = resolved
            .media()
            .and_then(|kind| Some((node.text("file")?.to_owned(), kind)));
        let task = resolved.task();
        let (_, label) = if node.has_element() {
            ("text", "Caption")
        } else if task.is_some() {
            ("file", "Task")
        } else {
            field_for(node.kind)
        };
        div()
            .id("canvas-card-inspector")
            .overflow_y_scroll()
            .w(px(235.))
            .flex_none()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .bg(rgb(NAV))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .when(matches!(resolved, Resolved::Widget(_)), |pane| {
                let id = node.id.clone();
                pane.child(
                    super::elements::action("widget-interact", "Interact").on_click(
                        cx.listener(move |this, _, window, cx| this.start_widget(&id, window, cx)),
                    ),
                )
            })
            .when_some(task, |pane, task| {
                pane.child(self.render_canvas_task_inspector(library, node, task, cx))
            })
            .when_some(
                active.value.as_ref().filter(|_| !active.inline_text),
                |pane, input| {
                    pane.child(
                        div()
                            .h(px(if matches!(input, FieldInput::Markdown(_)) {
                                190.
                            } else {
                                28.
                            }))
                            .child(input.clone()),
                    )
                },
            )
            .when(active.value.is_some(), |pane| {
                pane.child(
                    div()
                        .flex()
                        .gap_2()
                        .child(canvas_button("canvas-apply-card", "Apply", true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.apply_canvas_value(cx);
                            }),
                        ))
                        .when(active.has_draft(cx), |actions| {
                            actions.child(
                                canvas_button("canvas-discard-card-draft", "Revert field", false)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.revert_canvas_field(cx)),
                                    ),
                            )
                        }),
                )
            })
            .when_some(note.filter(|_| task.is_none()), |pane, note| {
                let id = note.id.clone();
                let heading = canvas_note_heading(node);
                pane.child(
                    canvas_button("canvas-open-note", "Open note", false).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.follow_reader_route(
                                Route::Note(id.clone()),
                                heading.clone(),
                                window,
                                cx,
                            );
                        },
                    )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(note.excerpt.clone()),
                )
            })
            .when_some(media, |pane, (file, kind)| {
                pane.child(
                    canvas_button(
                        "canvas-open-media",
                        match kind {
                            CanvasMediaKind::Pdf => "Open PDF",
                            CanvasMediaKind::Image => "Open image",
                            CanvasMediaKind::Model => "Open 3D model",
                        },
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_canvas_asset(&file, cx))),
                )
            })
            .when_some(
                node.text("url")
                    .filter(|_| node.kind == CanvasNodeKind::Link)
                    .and_then(Document::from_address),
                |pane, document| {
                    pane.child(
                        canvas_button("canvas-open-document", "Open link", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.open_document(document.clone(), window, cx);
                            }),
                        ),
                    )
                },
            )
            .when_some(link, |pane, url| {
                #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
                let pane = {
                    let id = node.id.clone();
                    pane.child(
                        canvas_button(
                            "canvas-browse",
                            if active.browsers.contains_key(&id) {
                                "Close browser"
                            } else {
                                "Browse in Canvas"
                            },
                            false,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.toggle_browser(&id, window, cx),
                        )),
                    )
                };
                pane.child(
                    canvas_button("canvas-open-link", "Open link", false)
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str()))),
                )
            })
            .child(self.canvas_color_controls(node.text("color"), cx))
            .child(
                canvas_button("duplicate-selection", "Duplicate card", false)
                    .on_click(cx.listener(|this, _, _, cx| this.duplicate_canvas_selection(cx))),
            )
            .child(
                canvas_button(
                    "canvas-connect",
                    if active.connection.picking() {
                        "Cancel connection"
                    } else {
                        "Connect to card"
                    },
                    active.connection.picking(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(active) = &mut this.canvas.active {
                        active.tool = None;
                        active.connection =
                            match (active.connection.picking(), active.selected_node()) {
                                (false, Some(node)) => super::connections::Connection::PickTarget {
                                    source: node.id.clone(),
                                    side: None,
                                },
                                _ => Default::default(),
                            };
                        cx.notify();
                    }
                })),
            )
            .when(active.connection.picking(), |pane| {
                pane.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("Select the destination card."),
                )
            })
            .child(
                canvas_button("canvas-remove-card", "Delete card", false)
                    .on_click(cx.listener(|this, _, _, cx| this.delete_canvas_selection(cx))),
            )
    }

    pub(super) fn activate_canvas_card(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self
            .canvas
            .active
            .as_ref()
            .and_then(|active| active.document.data.nodes.iter().find(|node| node.id == id))
        else {
            return;
        };
        let resolved = elements::resolve(node, self.library_state.snapshot().map(AsRef::as_ref));
        match resolved {
            Resolved::Widget(_) => self.start_widget(id, window, cx),
            Resolved::Unavailable(_) | Resolved::File => self.select_canvas_node(id, cx),
            Resolved::Media(CanvasMediaKind::Model) => self.reset_model_view(id, cx),
            Resolved::Media(_) => {
                if let Some(file) = node.text("file").map(str::to_owned) {
                    self.open_canvas_asset(&file, cx);
                }
            }
            Resolved::Task(_) => {
                self.select_canvas_node(id, cx);
                if let Some(active) = &mut self.canvas.active {
                    active.details_open = true;
                }
                cx.notify();
            }
            Resolved::Note(note) => {
                self.follow_reader_route(
                    Route::Note(note.id.clone()),
                    canvas_note_heading(node),
                    window,
                    cx,
                );
            }
            Resolved::Link => {
                if let Some(document) = node.text("url").and_then(Document::from_address) {
                    self.open_document(document, window, cx);
                    return;
                }
                #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
                self.toggle_browser(id, window, cx);
                #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
                if let Some(url) = node.text("url").and_then(canvas_web_url) {
                    cx.open_url(url.as_str());
                }
            }
            Resolved::PinnedMap(_) => {
                self.request_map(node.into(), Some(id.to_owned()), window, cx);
            }
            Resolved::Markdown => {
                self.select_canvas_node(id, cx);
                if self
                    .canvas
                    .active
                    .as_ref()
                    .is_some_and(|active| active.selected.contains(id))
                {
                    self.edit_canvas_text(window, cx);
                }
            }
            Resolved::Group => {
                self.select_canvas_node(id, cx);
                if let Some(active) = &mut self.canvas.active {
                    active.details_open = true;
                    cx.notify();
                }
                if let Some(input) = self
                    .canvas
                    .active
                    .as_ref()
                    .filter(|active| active.selected.contains(id))
                    .and_then(|active| active.value.as_ref())
                {
                    gpui::Focusable::focus_handle(input, cx).focus(window, cx);
                }
            }
        }
    }
}
