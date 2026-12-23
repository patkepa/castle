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
use castle_runtime::{AppSnapshot, CanvasMediaKind, CanvasNode, CanvasNodeKind};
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rect = active.rect_for(node);
        let viewport = active.viewport;
        let position = viewport.position(rect.x, rect.y);
        let selected = active.selected.contains(&node.id);
        let accent = node
            .text("color")
            .map(|value| canvas_color(Some(value), MUTED));
        let scale = |size: f64| px(display(size * viewport.zoom));
        let id = node.id.clone();
        let drag_id = id.clone();
        let resize_id = id.clone();
        let group = node.kind == CanvasNodeKind::Group;
        let web = node.kind == CanvasNodeKind::Link;
        let file = (node.kind == CanvasNodeKind::File)
            .then(|| node.text("file"))
            .flatten();
        let cover = if group { node.text("background") } else { file };
        let media = cover.and_then(|path| CanvasMediaKind::from_path(Path::new(path)));
        let image = cover
            .filter(|_| media == Some(CanvasMediaKind::Image))
            .map(|relative| {
                window.with_id(
                    SharedString::from(format!("canvas-image-{}", node.id)),
                    |window| super::media::canvas_image(library, relative, window, cx),
                )
            });
        let note = file
            .filter(|_| media.is_none())
            .and_then(|path| library.note_by_source(path.trim_start_matches('/')));
        let task = super::task_cards::task_for_node(library, node);
        let link = web.then(|| node.text("url")).flatten();
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        let current = active.browsers.get(&node.id).map(|page| page.location());
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        let link = current.as_deref().or(link);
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
        let ports_shown = task.is_some() && active.hovered.as_deref() == Some(&node.id);
        let card = div()
            .id(SharedString::from(format!("canvas-item-{id}")))
            .tab_index(0)
            .group("canvas-card")
            .absolute()
            .left(position.x)
            .top(position.y)
            .w(px(display(rect.width as f64 * viewport.zoom)))
            .h(px(display(rect.height as f64 * viewport.zoom)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .border(scale(if !web && (selected || connect_target) {
                2.
            } else {
                1.
            }))
            .border_color(if selected || connect_target {
                rgb(ACCENT_HOVER)
            } else if let Some(color) = accent {
                gpui::rgba(color << 8 | if group { 122 } else { 158 })
            } else {
                gpui::rgba(0xffffff2e)
            })
            .rounded(scale(1.))
            .bg(if group {
                accent.map_or(gpui::rgba(0xffffff06), |c| gpui::rgba(c << 8 | 31))
            } else {
                let base = rgb(0x1e1e1e);
                accent.map_or(base, |c| base.blend(gpui::rgba(c << 8 | 31)))
            })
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
                            this.click_canvas_node(&id, window, cx);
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
            .map(|card| {
                let Some(task) = task else { return card };
                let state = super::task_cards::face::FrameState {
                    accent,
                    selected: selected || connect_target,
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
                                header.child(
                                    crate::ui::icons::icon("document", 16, TEXT).size(scale(16.)),
                                )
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
            .when(active.inline_text && selected, |card| {
                card.when_some(active.value.as_ref(), |card, input| {
                    card.child(div().flex_1().min_h_0().child(input.clone()))
                })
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
                            rect.width as f64 - if selected || connect_target { 4. } else { 2. },
                            window,
                            cx,
                        )
                    });
                    card.child(content)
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
                            .text_size(super::viewport::zoomed_font_size(12., viewport.zoom))
                            .line_height(scale(18.))
                            .child(super::CanvasText::new(
                                "File from this Obsidian vault.",
                                viewport.zoom,
                            )),
                    )
                },
            )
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
            .when(!group && media == Some(CanvasMediaKind::Pdf), |card| {
                card.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(scale(7.))
                        .items_center()
                        .justify_center()
                        .bg(rgb(HOVER))
                        .text_size(super::viewport::zoomed_font_size(10., viewport.zoom))
                        .child(
                            crate::ui::icons::icon("document", 20, accent.unwrap_or(ACCENT_HOVER))
                                .size(scale(26.)),
                        )
                        .child(super::CanvasText::new("PDF document", viewport.zoom))
                        .child(div().text_color(rgb(MUTED)).child(super::CanvasText::new(
                            "Double-click to open",
                            viewport.zoom,
                        ))),
                )
            })
            .when(
                !group && media.is_some() && media != Some(CanvasMediaKind::Model),
                |card| {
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
                },
            )
            .when(
                !group && active.tool.is_none() && !active.inline_text,
                |card| {
                    card.children(
                        [Side::Left, Side::Right, Side::Top, Side::Bottom].map(|side| {
                            let source = super::connections::Source {
                                id: node.id.clone(),
                                side,
                            };
                            let hit_size = px((22. * viewport.zoom as f32).clamp(8., 22.));
                            let dot = div()
                                .id(SharedString::from(format!("port-{}", side.name())))
                                .debug_selector(move || {
                                    format!(
                                        "canvas-{}-port-{}",
                                        if selected { "selected" } else { "hover" },
                                        side.name()
                                    )
                                })
                                .absolute()
                                .size(hit_size)
                                .opacity(if ports_shown { 0.6 } else { 0. })
                                .hover(|port| port.opacity(1.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px((8. * viewport.zoom as f32).clamp(4., 12.)))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(TEXT))
                                        .bg(rgb(ACCENT_HOVER)),
                                )
                                .cursor_crosshair();
                            let dot = match side {
                                Side::Left => {
                                    dot.left_0().top(gpui::relative(0.50)).mt(-hit_size / 2.)
                                }
                                Side::Right => {
                                    dot.right_0().top(gpui::relative(0.50)).mt(-hit_size / 2.)
                                }
                                Side::Top => {
                                    dot.top_0().left(gpui::relative(0.50)).ml(-hit_size / 2.)
                                }
                                Side::Bottom => {
                                    dot.bottom_0().left(gpui::relative(0.50)).ml(-hit_size / 2.)
                                }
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
                            .size(px((14. * viewport.zoom as f32).clamp(6., 14.)))
                            .opacity(0.)
                            .hover(|handle| handle.opacity(1.))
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
            .into_any_element();
        super::card_scale::CardScale {
            rem_size: window.rem_size() * viewport.zoom as f32,
            child: card,
        }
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
        let task = super::task_cards::task_for_node(library, node);
        let (_, label) = if task.is_some() {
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
            .when_some(task, |pane, task| {
                pane.child(self.render_canvas_task_inspector(library, node, task, cx))
            })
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
        match node.kind {
            CanvasNodeKind::File => {
                let Some(file) = node.text("file") else {
                    return;
                };
                if CanvasMediaKind::from_path(Path::new(file)) == Some(CanvasMediaKind::Model) {
                    self.reset_model_view(id, cx);
                } else if CanvasMediaKind::from_path(Path::new(file)).is_some() {
                    let file = file.to_owned();
                    self.open_canvas_asset(&file, cx);
                } else if self.library_state.snapshot().is_some_and(|library| {
                    super::task_cards::task_for_node(library, node).is_some()
                }) {
                    // A task opens its controls in place, beside the card.
                    self.select_canvas_node(id, cx);
                    if let Some(active) = &mut self.canvas.active {
                        active.details_open = true;
                    }
                    cx.notify();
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
                #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
                self.toggle_browser(id, window, cx);
                #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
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
