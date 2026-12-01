use std::collections::HashMap;

use castle_runtime::{AppSnapshot, CanvasEdge, CanvasNode, CanvasNodeKind};
use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, Point, ScrollHandle, SharedString, Window, canvas, div, img,
    point, prelude::*, px, rgb,
};
use url::Url;

use super::{CastleApp, OpenCanvas, canvas_button, canvas_file_name, field_for};
use crate::ui::actions::{CanvasRedo, CanvasUndo};
use crate::{route::Route, theme::*};

#[derive(Clone, Copy)]
pub(super) struct CanvasViewport {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    zoom: f64,
}

impl CanvasViewport {
    pub fn fit(nodes: &[CanvasNode]) -> Self {
        Self::fit_to(nodes, 740., 510.)
    }

    fn fit_to(nodes: &[CanvasNode], room_width: f64, room_height: f64) -> Self {
        let mut min_x: f64 = 0.;
        let mut min_y: f64 = 0.;
        let mut max_x: f64 = 640.;
        let mut max_y: f64 = 420.;
        if let Some(first) = nodes.first() {
            min_x = first.x as f64;
            min_y = first.y as f64;
            max_x = min_x + first.width as f64;
            max_y = min_y + first.height as f64;
        }
        for node in nodes {
            min_x = min_x.min(node.x as f64);
            min_y = min_y.min(node.y as f64);
            max_x = max_x.max(node.x as f64 + node.width as f64);
            max_y = max_y.max(node.y as f64 + node.height as f64);
        }
        let width = max_x - min_x + 160.;
        let height = max_y - min_y + 160.;
        let zoom = (room_width.max(80.) / width)
            .min(room_height.max(80.) / height)
            .clamp(0.00001, 1.);
        Self {
            x: min_x - 80.,
            y: min_y - 80.,
            width,
            height,
            zoom,
        }
    }

    fn position(self, x: i64, y: i64) -> Point<Pixels> {
        point(
            px(display((x as f64 - self.x) * self.zoom)),
            px(display((y as f64 - self.y) * self.zoom)),
        )
    }
}

fn display(value: f64) -> f32 {
    value.clamp(-2_000_000., 2_000_000.) as f32
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
}

impl From<&CanvasNode> for Rect {
    fn from(node: &CanvasNode) -> Self {
        Self {
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        }
    }
}

const SAFE_INTEGER: i64 = 9_007_199_254_740_991;

pub(super) struct Drag {
    id: String,
    start: Point<Pixels>,
    original: Rect,
    rect: Rect,
    resize: bool,
}

impl OpenCanvas {
    fn rect_for(&self, node: &CanvasNode) -> Rect {
        self.drag
            .as_ref()
            .filter(|drag| drag.id == node.id)
            .map_or_else(|| Rect::from(node), |drag| drag.rect)
    }

    fn unique_id(&mut self, prefix: &str) -> String {
        loop {
            let id = format!("{prefix}-{}", self.next_id);
            self.next_id = self.next_id.wrapping_add(1);
            if !self.document.data.nodes.iter().any(|node| node.id == id)
                && !self.document.data.edges.iter().any(|edge| edge.id == id)
            {
                return id;
            }
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn render_canvas(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .key_context("CastleCanvas")
            .on_action(
                cx.listener(|this, _: &CanvasUndo, _, cx| this.canvas_history_step(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CanvasRedo, _, cx| this.canvas_history_step(true, cx)),
            )
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.render_canvas_library(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when_some(self.canvas.error.as_ref(), |canvas, error| {
                        canvas.child(
                            div()
                                .p_3()
                                .text_sm()
                                .text_color(rgb(DANGER))
                                .border_b_1()
                                .border_color(rgb(LINE))
                                .child(error.clone()),
                        )
                    })
                    .when(self.canvas.creating, |canvas| {
                        canvas.child(self.render_create_canvas(cx))
                    })
                    .when(self.canvas.opening, |canvas| {
                        canvas.child(div().p_3().text_sm().child("Opening canvas…"))
                    })
                    .when_some(
                        self.canvas.active.as_ref().filter(|_| !self.canvas.opening),
                        |canvas, active| canvas.child(self.render_open_canvas(library, active, cx)),
                    )
                    .when(
                        self.canvas.active.is_none()
                            && !self.canvas.opening
                            && !self.canvas.creating,
                        |canvas| {
                            canvas.child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(MUTED))
                                    .child("Open a library canvas or create one."),
                            )
                        },
                    ),
            )
    }

    fn render_canvas_library(&self, cx: &mut Context<Self>) -> Div {
        let path = self
            .canvas
            .active
            .as_ref()
            .map(|active| active.document.file.relative_path.as_str());
        div()
            .w(px(208.))
            .min_h_0()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(NAV))
            .border_r_1()
            .border_color(rgb(LINE))
            .p_3()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Canvases"))
                    .child(
                        canvas_button("refresh-canvases", "Refresh", false).on_click(
                            cx.listener(|this, _, _, cx| this.refresh_canvas_catalog(cx)),
                        ),
                    ),
            )
            .child(
                canvas_button("new-canvas", "New canvas", true)
                    .on_click(cx.listener(|this, _, window, cx| this.begin_new_canvas(window, cx))),
            )
            .child(
                div()
                    .id("managed-canvases")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(self.canvas.loading, |list| {
                        list.child(
                            div()
                                .py_2()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child("Reading your canvases…"),
                        )
                    })
                    .children(self.canvas.files.iter().map(|file| {
                        let relative = file.relative_path.clone();
                        let title = file
                            .name
                            .rsplit_once('.')
                            .map_or(file.name.as_str(), |(name, _)| name)
                            .replace('_', " ");
                        canvas_button(
                            SharedString::from(format!("managed-canvas-{}", file.relative_path)),
                            title,
                            Some(file.relative_path.as_str()) == path,
                        )
                        .flex_col()
                        .items_start()
                        .my_1()
                        .truncate()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .truncate()
                                .child(file.relative_path.clone()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_managed_canvas(relative.clone(), false, cx)
                        }))
                    })),
            )
    }

    fn render_create_canvas(&self, cx: &mut Context<Self>) -> Div {
        let name = canvas_file_name(self.canvas.name.read(cx).text());
        div()
            .p_4()
            .gap_2()
            .flex()
            .flex_wrap()
            .items_center()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(self.canvas.name.clone())
            .child(div().text_xs().text_color(rgb(MUTED)).child(name))
            .child(
                canvas_button("confirm-create-canvas", "Create canvas", true)
                    .on_click(cx.listener(|this, _, _, cx| this.save_canvas_action(cx))),
            )
            .child(
                canvas_button("cancel-create-canvas", "Cancel", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.cancel_canvas_action(cx);
                    },
                )),
            )
    }

    fn render_open_canvas(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Div {
        let status = if active.saving {
            "Saving…"
        } else if active.dirty(cx) {
            "Unsaved changes"
        } else {
            "Saved"
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(active.document.file.name.clone()),
                    )
                    .child(div().text_xs().text_color(rgb(MUTED)).child(status))
                    .child(div().flex_1())
                    .children(
                        [
                            ("Add text", CanvasNodeKind::Text),
                            ("Add file", CanvasNodeKind::File),
                            ("Add link", CanvasNodeKind::Link),
                            ("Add group", CanvasNodeKind::Group),
                        ]
                        .map(|(label, kind)| {
                            canvas_button(label, label, false).on_click(cx.listener(
                                move |this, _, window, cx| this.add_canvas_node(kind, window, cx),
                            ))
                        }),
                    )
                    .child(
                        canvas_button("canvas-fit", "Fit", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(active) = &mut this.canvas.active {
                                    active.viewport =
                                        CanvasViewport::fit(&active.document.data.nodes);
                                    active.scroll = ScrollHandle::new();
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .children([("−", 0.8), ("+", 1.25)].map(|(label, factor)| {
                        canvas_button(label, label, false).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(active) = &mut this.canvas.active {
                                    active.viewport.zoom =
                                        (active.viewport.zoom * factor).clamp(0.00001, 2.);
                                    cx.notify();
                                }
                            },
                        ))
                    }))
                    .when(!active.undo.is_empty(), |bar| {
                        bar.child(canvas_button("canvas-undo", "Undo", false).on_click(
                            cx.listener(|this, _, _, cx| this.canvas_history_step(false, cx)),
                        ))
                    })
                    .when(!active.redo.is_empty(), |bar| {
                        bar.child(canvas_button("canvas-redo", "Redo", false).on_click(
                            cx.listener(|this, _, _, cx| this.canvas_history_step(true, cx)),
                        ))
                    })
                    .child(
                        canvas_button("canvas-save", "Save", false)
                            .on_click(cx.listener(|this, _, _, cx| this.save_canvas_action(cx))),
                    )
                    .when(active.dirty(cx) && !active.saving, |bar| {
                        bar.child(
                            canvas_button("canvas-discard", "Discard changes…", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(active) = &mut this.canvas.active {
                                        active.autosave = None;
                                    }
                                    this.canvas.confirm_reload = true;
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            )
            .when(self.canvas.confirm_reload, |canvas| {
                canvas.child(
                    div()
                        .px_4()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .bg(rgb(PANEL))
                        .child("Discard unsaved changes and reopen the saved file?")
                        .child(
                            canvas_button("canvas-confirm-reload", "Discard and reopen", true)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let path = this.canvas.active.as_mut().map(|active| {
                                        active.autosave = None;
                                        active.document.file.relative_path.clone()
                                    });
                                    if let Some(path) = path {
                                        this.open_managed_canvas(path, true, cx);
                                    }
                                })),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.render_canvas_surface(library, active, cx))
                    .when_some(active.selected_node(), |row, node| {
                        row.child(self.render_canvas_inspector(library, active, node, cx))
                    }),
            )
    }

    fn render_canvas_surface(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = active.viewport;
        let width = px(display(viewport.width * viewport.zoom));
        let height = px(display(viewport.height * viewport.zoom));
        let data = &active.document.data;
        let nodes = data
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), active.rect_for(node)))
            .collect::<HashMap<_, _>>();
        let lines = data
            .edges
            .iter()
            .filter_map(|edge| {
                let from = nodes.get(edge.from_node.as_str())?;
                let to = nodes.get(edge.to_node.as_str())?;
                let point = |rect: &Rect, side: Option<&str>, right: bool| match side {
                    Some("top") => (rect.x + rect.width / 2, rect.y),
                    Some("bottom") => (rect.x + rect.width / 2, rect.y + rect.height),
                    Some("left") => (rect.x, rect.y + rect.height / 2),
                    Some("right") => (rect.x + rect.width, rect.y + rect.height / 2),
                    _ if right => (rect.x + rect.width, rect.y + rect.height / 2),
                    _ => (rect.x, rect.y + rect.height / 2),
                };
                let (x1, y1) = point(
                    from,
                    edge.properties
                        .get("fromSide")
                        .and_then(|value| value.as_str()),
                    from.x <= to.x,
                );
                let (x2, y2) = point(
                    to,
                    edge.properties
                        .get("toSide")
                        .and_then(|value| value.as_str()),
                    from.x > to.x,
                );
                let color = canvas_color(
                    edge.properties
                        .get("color")
                        .and_then(|value| value.as_str()),
                    ACCENT,
                );
                let arrow = |key| {
                    edge.properties.get(key).and_then(|value| value.as_str()) == Some("arrow")
                };
                Some((
                    viewport.position(x1, y1),
                    viewport.position(x2, y2),
                    color,
                    arrow("fromEnd"),
                    arrow("toEnd"),
                ))
            })
            .collect::<Vec<_>>();
        let edges = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for (start, end, color, from_arrow, to_arrow) in lines {
                    let mut path = PathBuilder::stroke(px(1.5));
                    let start = bounds.origin + start;
                    let end = bounds.origin + end;
                    path.move_to(start);
                    path.line_to(end);
                    if from_arrow {
                        edge_arrow(&mut path, end, start);
                    }
                    if to_arrow {
                        edge_arrow(&mut path, start, end);
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w(width)
        .h(height);
        let stage = div()
            .relative()
            .flex_none()
            .w(width)
            .h(height)
            .children(
                data.nodes
                    .iter()
                    .filter(|node| node.kind == CanvasNodeKind::Group)
                    .map(|node| self.render_canvas_card(library, active, node, cx)),
            )
            .child(edges)
            .children(
                data.nodes
                    .iter()
                    .filter(|node| node.kind != CanvasNodeKind::Group)
                    .map(|node| self.render_canvas_card(library, active, node, cx)),
            );
        div()
            .id("canvas-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_scroll()
            .bg(rgb(CANVAS))
            .track_scroll(&active.scroll)
            .on_mouse_move(cx.listener(Self::drag_canvas_node))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_canvas_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_canvas_drag))
            .child(stage)
            .into_any_element()
    }

    fn render_canvas_card(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rect = active.rect_for(node);
        let viewport = active.viewport;
        let position = viewport.position(rect.x, rect.y);
        let selected = active.selected.as_deref() == Some(&node.id);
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
        let asset = cover.and_then(|path| library.asset_path(&format!("/{path}")));
        let title = match node.kind {
            CanvasNodeKind::Text => node.text("text").unwrap_or_default(),
            CanvasNodeKind::File => file
                .and_then(|source| library.note_by_source(source))
                .map(|note| note.title.as_str())
                .or(file)
                .unwrap_or_default(),
            CanvasNodeKind::Link => node.text("url").unwrap_or_default(),
            CanvasNodeKind::Group => node.text("label").unwrap_or("Group"),
        };
        let preview = title.chars().take(1000).collect::<String>();
        div()
            .id(SharedString::from(format!("canvas-item-{id}")))
            .tab_index(0)
            .absolute()
            .left(position.x)
            .top(position.y)
            .w(px(display(rect.width as f64 * viewport.zoom)))
            .h(px(display(rect.height as f64 * viewport.zoom)))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(color))
            .rounded_sm()
            .when(!group, |card| {
                card.bg(rgb(if selected { ACTIVE } else { PANEL }))
            })
            .when(group, |group| group.bg(rgb(NAV)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.click_canvas_node(&id, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.begin_canvas_drag(&drag_id, event.position, false, cx);
                }),
            )
            .child(
                div()
                    .p_2()
                    .text_size(px(display(15. * viewport.zoom).clamp(7., 22.)))
                    .font_weight(if group {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .line_clamp(if group { 1 } else { 6 })
                    .child(preview),
            )
            .when_some(
                asset.filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            matches!(
                                ext.to_ascii_lowercase().as_str(),
                                "webp" | "png" | "jpeg" | "jpg" | "gif"
                            )
                        })
                }),
                |card, asset| card.child(img(asset).max_w_full().max_h_full()),
            )
            .when(selected, |card| {
                card.child(
                    div()
                        .id("canvas-resize-handle")
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .size(px(12.))
                        .bg(rgb(ACCENT))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.begin_canvas_drag(&resize_id, event.position, true, cx);
                                cx.stop_propagation();
                            }),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_canvas_inspector(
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
            .and_then(|raw| Url::parse(raw).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"));
        let (_, label) = field_for(node.kind);
        div()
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
            .when_some(active.value.as_ref(), |pane, input| {
                pane.child(
                    div()
                        .h(px(if node.kind == CanvasNodeKind::Text {
                            190.
                        } else {
                            28.
                        }))
                        .child(input.clone()),
                )
            })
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
                                .on_click(cx.listener(|this, _, _, cx| this.revert_card_draft(cx))),
                        )
                    }),
            )
            .when_some(note, |pane, note| {
                let id = note.id.clone();
                let heading = node
                    .text("subpath")
                    .and_then(|path| path.strip_prefix('#'))
                    .map(str::to_owned);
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
            .when_some(link, |pane, url| {
                pane.child(
                    canvas_button("canvas-open-link", "Open link", false)
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str()))),
                )
            })
            .child(
                canvas_button(
                    "canvas-connect",
                    if active.connecting.is_some() {
                        "Cancel connection"
                    } else {
                        "Connect to card"
                    },
                    active.connecting.is_some(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(active) = &mut this.canvas.active {
                        active.connecting = if active.connecting.is_some() {
                            None
                        } else {
                            active.selected.clone()
                        };
                        cx.notify();
                    }
                })),
            )
            .when(active.connecting.is_some(), |pane| {
                pane.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("Select the destination card."),
                )
            })
            .child(
                canvas_button("canvas-remove-card", "Delete card", false)
                    .on_click(cx.listener(|this, _, _, cx| this.delete_canvas_node(cx))),
            )
    }

    fn click_canvas_node(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if let Some(source) = active.connecting.take().filter(|source| source != id) {
            let edge_id = active.unique_id("edge");
            let mut edge = CanvasEdge {
                id: edge_id,
                from_node: source,
                to_node: id.to_owned(),
                properties: Default::default(),
            };
            edge.properties.insert("toEnd".into(), "arrow".into());
            active.remember();
            active.document.data.edges.push(edge);
            self.change_canvas(cx);
        }
        self.select_canvas_node(id, cx);
        cx.notify();
    }

    fn begin_canvas_drag(
        &mut self,
        id: &str,
        start: Point<Pixels>,
        resize: bool,
        cx: &mut Context<Self>,
    ) {
        self.select_canvas_node(id, cx);
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|active| active.connecting.is_none())
        else {
            return;
        };
        let Some(node) = active.selected_node().filter(|node| node.id == id) else {
            return;
        };
        let rect = Rect::from(node);
        active.drag = Some(Drag {
            id: id.to_owned(),
            start,
            original: rect,
            rect,
            resize,
        });
    }

    fn drag_canvas_node(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(drag) = &mut active.drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            active.drag = None;
            cx.notify();
            return;
        }
        let offset = event.position - drag.start;
        if drag.rect == drag.original && f32::from(offset.x).hypot(f32::from(offset.y)) < 3. {
            return;
        }
        let dx = (f64::from(f32::from(offset.x)) / active.viewport.zoom).round() as i64;
        let dy = (f64::from(f32::from(offset.y)) / active.viewport.zoom).round() as i64;
        let change = |value: i64, delta: i64| {
            value
                .saturating_add(delta)
                .clamp(-SAFE_INTEGER, SAFE_INTEGER)
        };
        if drag.resize {
            drag.rect.width = change(drag.original.width, dx).max(64);
            drag.rect.height = change(drag.original.height, dy).max(48);
        } else {
            drag.rect.x = change(drag.original.x, dx);
            drag.rect.y = change(drag.original.y, dy);
        }
        cx.notify();
    }

    fn finish_canvas_drag(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(drag) = active.drag.take().filter(|drag| drag.rect != drag.original) else {
            return;
        };
        let Some(index) = active
            .document
            .data
            .nodes
            .iter()
            .position(|node| node.id == drag.id)
        else {
            return;
        };
        active.remember();
        let node = &mut active.document.data.nodes[index];
        node.x = drag.rect.x;
        node.y = drag.rect.y;
        node.width = drag.rect.width;
        node.height = drag.rect.height;
        self.change_canvas(cx);
    }

    fn add_canvas_node(
        &mut self,
        kind: CanvasNodeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = self
            .library_state
            .snapshot()
            .and_then(|library| library.notes.first())
            .map(|note| note.source_file.clone());
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.has_draft(cx) {
            self.canvas.error = Some("Apply or discard the current card edit first.".into());
            cx.notify();
            return;
        }
        let id = active.unique_id("node");
        let size = active.scroll.bounds().size;
        let offset = active.scroll.offset();
        let center_x = f64::from(f32::from(size.width / 2. - offset.x));
        let center_y = f64::from(f32::from(size.height / 2. - offset.y));
        let (width, height) = if kind == CanvasNodeKind::Group {
            (440, 300)
        } else {
            (240, 150)
        };
        let mut node = CanvasNode {
            id: id.clone(),
            kind,
            x: ((active.viewport.x + center_x / active.viewport.zoom).round() as i64)
                .clamp(-SAFE_INTEGER, SAFE_INTEGER)
                .saturating_sub(width / 2)
                .max(-SAFE_INTEGER),
            y: ((active.viewport.y + center_y / active.viewport.zoom).round() as i64)
                .clamp(-SAFE_INTEGER, SAFE_INTEGER)
                .saturating_sub(height / 2)
                .max(-SAFE_INTEGER),
            width,
            height,
            properties: Default::default(),
        };
        let default = match kind {
            CanvasNodeKind::Text => String::new(),
            CanvasNodeKind::File => first.unwrap_or_else(|| "notes/".into()),
            CanvasNodeKind::Link => "https://".into(),
            CanvasNodeKind::Group => "Group".into(),
        };
        node.set_text(field_for(kind).0, default);
        active.remember();
        active.document.data.nodes.push(node);
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
        if let Some(input) = self
            .canvas
            .active
            .as_ref()
            .and_then(|active| active.value.as_ref())
        {
            gpui::Focusable::focus_handle(input, cx).focus(window);
        }
    }

    fn revert_card_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active
            && let Some((node, input)) = active.selected_node().zip(active.value.as_ref())
        {
            let value = node
                .text(field_for(node.kind).0)
                .unwrap_or_default()
                .to_owned();
            input.update(cx, |input, cx| input.set_text(value, cx));
            self.canvas.error = None;
            cx.notify();
        }
    }

    fn delete_canvas_node(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if let Some(id) = active.selected.take() {
            active.remember();
            active.value = None;
            active.connecting = None;
            active.document.data.nodes.retain(|node| node.id != id);
            active
                .document
                .data
                .edges
                .retain(|edge| edge.from_node != id && edge.to_node != id);
            self.change_canvas(cx);
        }
    }
}

fn edge_arrow(path: &mut PathBuilder, from: Point<Pixels>, to: Point<Pixels>) {
    let delta = to - from;
    let length = f32::from(delta.x).hypot(f32::from(delta.y));
    if length <= f32::EPSILON {
        return;
    }
    let x = f32::from(delta.x) / length;
    let y = f32::from(delta.y) / length;
    path.move_to(to + point(px(-x * 9. - y * 4.), px(-y * 9. + x * 4.)));
    path.line_to(to);
    path.line_to(to + point(px(-x * 9. + y * 4.), px(-y * 9. - x * 4.)));
}

fn canvas_color(value: Option<&str>, fallback: u32) -> u32 {
    match value {
        Some("1") => 0xe06c75,
        Some("2") => 0xf0a576,
        Some("3") => 0xf8d276,
        Some("4") => 0x7ab889,
        Some("5") => ACCENT,
        Some("6") => 0xa999ec,
        Some(hex) => hex
            .strip_prefix('#')
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .unwrap_or(fallback),
        None => fallback,
    }
}
