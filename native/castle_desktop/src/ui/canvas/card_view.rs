use super::{
    CastleApp, OpenCanvas, canvas_button,
    cards::{canvas_note_heading, canvas_web_url},
    edge_path::Side,
    edges::canvas_color,
    field_for,
    geometry::{Handle, display},
    web_preview::PreviewKey,
};
use crate::{route::Route, theme::*};
use castle_runtime::{
    AppSnapshot, CanvasMediaKind, CanvasNode, CanvasNodeKind, resolve_canvas_media,
};
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, ObjectFit,
    SharedString, StyledImage, Window, div, img, prelude::*, px, rgb,
};
use std::path::Path;
impl CastleApp {
    pub(super) fn render_canvas_card(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        connect_target: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rect = active.rect_for(node);
        let viewport = active.viewport;
        let position = viewport.position(rect.x, rect.y);
        let selected = active.selected.contains(&node.id);
        let color = canvas_color(
            node.text("color"),
            if selected { ACCENT_HOVER } else { LINE },
        );
        let id = node.id.clone();
        let drag_id = id.clone();
        let resize_id = id.clone();
        let group = node.kind == CanvasNodeKind::Group;
        let file = (node.kind == CanvasNodeKind::File)
            .then(|| node.text("file"))
            .flatten();
        let cover = if group { node.text("background") } else { file };
        let media = cover.and_then(|path| CanvasMediaKind::from_path(Path::new(path)));
        let image = cover
            .filter(|_| media == Some(CanvasMediaKind::Image))
            .and_then(|path| resolve_canvas_media(library.library_root(), path).ok());
        let note = file
            .filter(|_| media.is_none())
            .and_then(|path| library.note_by_source(path.trim_start_matches('/')));
        let link = (node.kind == CanvasNodeKind::Link)
            .then(|| node.text("url"))
            .flatten();
        let link_host = link.and_then(canvas_web_url).and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_owned())
        });
        let title = match node.kind {
            CanvasNodeKind::Text => "",
            CanvasNodeKind::File => note
                .map(|note| note.title.as_str())
                .or_else(|| file.and_then(|path| Path::new(path).file_stem()?.to_str()))
                .unwrap_or_default(),
            CanvasNodeKind::Link => link_host.as_deref().or(link).unwrap_or_default(),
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
        let markdown = if node.kind == CanvasNodeKind::Text {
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
        div()
            .id(SharedString::from(format!("canvas-item-{id}")))
            .tab_index(0)
            .absolute()
            .left(position.x)
            .top(position.y)
            .w(px(display(rect.width as f64 * viewport.zoom)))
            .h(px(display(rect.height as f64 * viewport.zoom)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(if connect_target { ACCENT_HOVER } else { color }))
            .rounded_sm()
            .when(!group, |card| {
                card.bg(rgb(if selected { ACTIVE } else { PANEL }))
            })
            .when(group, |group| group.bg(rgb(NAV)))
            .when(active.tool.is_some(), |card| card.cursor_crosshair())
            .when(active.tool.is_none(), |card| {
                card.cursor_pointer()
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if (event.click_count() == 2 || event.is_keyboard())
                            && this
                                .canvas
                                .active
                                .as_ref()
                                .is_some_and(|active| !active.connection.picking())
                        {
                            this.activate_canvas_card(&id, window, cx);
                        } else if this
                            .canvas
                            .active
                            .as_ref()
                            .is_some_and(|a| a.connection.picking())
                        {
                            this.click_canvas_node(&id, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if this.canvas.active.as_ref().is_some_and(|a| a.space_pan) {
                                return;
                            }
                            if let Some(active) = &this.canvas.active {
                                if active.inline_text && active.selected.contains(&drag_id) {
                                    cx.stop_propagation();
                                    return;
                                }
                                active.focus.focus(window, cx);
                                if matches!(
                                    active.gesture,
                                    Some(super::gestures::SurfaceGesture::Pan {
                                        from_image: true,
                                        ..
                                    })
                                ) {
                                    this.select_canvas_node(&drag_id, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                            }
                            if event.modifiers.shift {
                                this.toggle_canvas_selection(&drag_id, cx);
                            } else {
                                this.begin_canvas_drag(&drag_id, event.position, None, cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
            })
            .when(node.kind != CanvasNodeKind::Text, |card| {
                card.child(
                    div()
                        .p_2()
                        .flex_none()
                        .text_size(px(display(15. * viewport.zoom).clamp(7., 22.)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(1)
                        .child(preview)
                        .when_some(
                            note_path.or_else(|| link.map(str::to_owned)),
                            |header, detail| {
                                header.child(
                                    div()
                                        .mt_1()
                                        .text_size(px(display(10. * viewport.zoom).clamp(7., 19.)))
                                        .text_color(rgb(MUTED))
                                        .line_clamp(1)
                                        .child(detail),
                                )
                            },
                        ),
                )
            })
            .when(node.kind == CanvasNodeKind::Link, |card| {
                card.child(
                    active
                        .web_previews
                        .render(PreviewKey::for_card(node).as_ref()),
                )
            })
            .when(active.inline_text && selected, |card| {
                card.when_some(active.value.as_ref(), |card, input| {
                    card.child(div().flex_1().min_h_0().child(input.clone()))
                })
            })
            .when_some(
                markdown.filter(|_| !(active.inline_text && selected)),
                |card, (text, source_id)| {
                    card.child(self.render_canvas_markdown(
                        text,
                        source_id,
                        library,
                        viewport.zoom,
                        cx,
                    ))
                },
            )
            .when(
                file.is_some() && media.is_none() && note.is_none(),
                |card| {
                    card.child(
                        div()
                            .px_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("File unavailable"),
                    )
                },
            )
            .when(
                media == Some(CanvasMediaKind::Image) && image.is_none(),
                |card| {
                    card.child(
                        div()
                            .px_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("Image unavailable"),
                    )
                },
            )
            .when_some(image, |card, path| {
                card.child(
                    div()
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
            })
            .when(!group && media == Some(CanvasMediaKind::Pdf), |card| {
                card.child(
                    div()
                        .px_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("PDF document"),
                )
            })
            .when(
                selected && !group && active.tool.is_none() && !active.inline_text,
                |card| {
                    card.children(
                        [Side::Left, Side::Right, Side::Top, Side::Bottom].map(|side| {
                            let source = super::connections::Source {
                                id: node.id.clone(),
                                side,
                            };
                            let dot = div()
                                .id(SharedString::from(format!("port-{}", side.name())))
                                .debug_selector(move || {
                                    format!("canvas-selected-port-{}", side.name())
                                })
                                .absolute()
                                .size(px(11.))
                                .rounded_full()
                                .bg(rgb(ACCENT))
                                .cursor_crosshair();
                            let dot = match side {
                                Side::Left => dot.left_0().top(gpui::relative(0.50)),
                                Side::Right => dot.right_0().top(gpui::relative(0.50)),
                                Side::Top => dot.top_0().left(gpui::relative(0.50)),
                                Side::Bottom => dot.bottom_0().left(gpui::relative(0.50)),
                            };
                            dot.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.begin_wire(source.clone(), event.position, cx);
                                }),
                            )
                            .on_click(|_, _, cx| cx.stop_propagation())
                        }),
                    )
                },
            )
            .when(
                selected && !active.inline_text && active.tool.is_none(),
                |card| {
                    card.children(Handle::ALL.map(|handle| {
                        let id = resize_id.clone();
                        let dot = div()
                            .id(handle.name)
                            .debug_selector(move || format!("canvas-selected-{}", handle.name))
                            .cursor(match (handle.x, handle.y) {
                                (0, _) => gpui::CursorStyle::ResizeUpDown,
                                (_, 0) => gpui::CursorStyle::ResizeLeftRight,
                                (x, y) if x == y => gpui::CursorStyle::ResizeUpLeftDownRight,
                                _ => gpui::CursorStyle::ResizeUpRightDownLeft,
                            })
                            .absolute()
                            .size(px(9.))
                            .bg(rgb(ACCENT));
                        let dot = match handle.x {
                            -1 => dot.left_0(),
                            1 => dot.right_0(),
                            _ => dot.left(gpui::relative(0.35)),
                        };
                        let dot = match handle.y {
                            -1 => dot.top_0(),
                            1 => dot.bottom_0(),
                            _ => dot.top(gpui::relative(0.35)),
                        };
                        dot.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.begin_canvas_drag(&id, event.position, Some(handle), cx);
                                cx.stop_propagation();
                            }),
                        )
                    }))
                },
            )
            .into_any_element()
    }

    pub(super) fn render_canvas_inspector(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let note = (node.kind == CanvasNodeKind::File)
            .then(|| node.text("file"))
            .flatten()
            .and_then(|source| library.note_by_source(source.trim_start_matches('/')));
        let link = (node.kind == CanvasNodeKind::Link)
            .then(|| node.text("url"))
            .flatten()
            .and_then(canvas_web_url);
        let media = (node.kind == CanvasNodeKind::File)
            .then(|| node.text("file"))
            .flatten()
            .and_then(|file| {
                Some((
                    file.to_owned(),
                    CanvasMediaKind::from_path(Path::new(file))?,
                ))
            });
        let (_, label) = field_for(node.kind);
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
            .when_some(
                active.value.as_ref().filter(|_| !active.inline_text),
                |pane, input| {
                    pane.child(
                        div()
                            .h(px(if node.kind == CanvasNodeKind::Text {
                                190.
                            } else {
                                28.
                            }))
                            .child(input.clone()),
                    )
                },
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        canvas_button("canvas-apply-card", "Apply", true).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.apply_canvas_value(cx);
                            },
                        )),
                    )
                    .when(active.has_draft(cx), |actions| {
                        actions.child(
                            canvas_button("canvas-discard-card-draft", "Revert field", false)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.revert_canvas_field(cx)),
                                ),
                        )
                    }),
            )
            .when_some(note, |pane, note| {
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
                        if kind == CanvasMediaKind::Pdf {
                            "Open PDF"
                        } else {
                            "Open image"
                        },
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_canvas_asset(&file, cx))),
                )
            })
            .when_some(link, |pane, url| {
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

    fn activate_canvas_card(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(node) = self
            .canvas
            .active
            .as_ref()
            .and_then(|active| active.document.data.nodes.iter().find(|node| node.id == id))
        else {
            return;
        };
        match node.kind {
            CanvasNodeKind::File => {
                let Some(file) = node.text("file") else {
                    return;
                };
                if CanvasMediaKind::from_path(Path::new(file)).is_some() {
                    let file = file.to_owned();
                    self.open_canvas_asset(&file, cx);
                } else if let Some(note) = self
                    .library_state
                    .snapshot()
                    .and_then(|library| library.note_by_source(file.trim_start_matches('/')))
                {
                    let route = Route::Note(note.id.clone());
                    let heading = canvas_note_heading(node);
                    self.follow_reader_route(route, heading, window, cx);
                }
            }
            CanvasNodeKind::Link => {
                if let Some(url) = node.text("url").and_then(canvas_web_url) {
                    cx.open_url(url.as_str());
                }
            }
            CanvasNodeKind::Text => {
                self.select_canvas_node(id, cx);
                self.edit_canvas_text(window, cx);
            }
            CanvasNodeKind::Group => {
                self.select_canvas_node(id, cx);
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
