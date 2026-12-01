use std::{collections::HashMap, path::Path};

use castle_runtime::{
    AppSnapshot, CanvasEdge, CanvasMediaKind, CanvasNode, CanvasNodeKind, resolve_canvas_media,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder, Pixels, Point, ScrollHandle,
    SharedString, StyledImage, Window, canvas, div, img, point, prelude::*, px, rgb, rgba,
};
use percent_encoding::percent_decode_str;
use url::Url;

use super::web_preview::PreviewKey;
use super::{CastleApp, MediaPlacement, OpenCanvas, canvas_button, canvas_file_name, field_for};
use crate::ui::actions::{CanvasRedo, CanvasUndo};
use crate::ui::icons::icon;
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

    fn world_at(self, location: Point<Pixels>) -> (f64, f64) {
        (
            self.x + f64::from(f32::from(location.x)) / self.zoom,
            self.y + f64::from(f32::from(location.y)) / self.zoom,
        )
    }

    fn position(self, x: i64, y: i64) -> Point<Pixels> {
        point(
            px(display((x as f64 - self.x) * self.zoom)),
            px(display((y as f64 - self.y) * self.zoom)),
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

fn canvas_note_heading(node: &CanvasNode) -> Option<String> {
    let fragment = node.text("subpath")?.strip_prefix('#')?;
    let heading = percent_decode_str(fragment).decode_utf8().ok()?;
    let slug = castle_runtime::github_slug(&heading);
    (!slug.is_empty()).then_some(slug)
}

fn display(value: f64) -> f32 {
    value.clamp(-2_000_000., 2_000_000.) as f32
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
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

pub(super) fn canvas_coordinate(value: f64) -> i64 {
    (value.round() as i64).clamp(-SAFE_INTEGER, SAFE_INTEGER)
}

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

    pub(super) fn canvas_world_point(&self, pointer: Option<Point<Pixels>>) -> (f64, f64) {
        let bounds = self.scroll.bounds();
        let location = pointer.map_or_else(
            || point(bounds.size.width / 2., bounds.size.height / 2.),
            |p| p - bounds.origin,
        ) - self.scroll.offset();
        self.viewport.world_at(location)
    }

    pub(super) fn unique_id(&mut self, prefix: &str) -> String {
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
            .filter(|active| active.local_path.is_none())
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
                canvas_button("open-local-canvas", "Open local .canvas", false)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_local_canvas(cx))),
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
        let status = if self.canvas.importing {
            "Importing media…"
        } else if active.saving {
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
                    .children([("minus", 0.8), ("plus", 1.25)].map(|(name, factor)| {
                        canvas_button(name, icon(name, 16, TEXT_SECONDARY), false).on_click(cx.listener(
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
                    .when(active.local_path.is_none(), |bar| {
                        bar.child(
                            canvas_button("canvas-place-media", "Place media", active.media_placement.is_some())
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_canvas_media_placement(cx))),
                        )
                        .child(
                            canvas_button("canvas-import", "Import media…", false)
                                .on_click(cx.listener(|this, _, _, cx| this.pick_canvas_media(None, cx))),
                        )
                        .child(
                            canvas_button("canvas-save", "Save", false).on_click(
                                cx.listener(|this, _, _, cx| this.save_canvas_action(cx)),
                            ),
                        )
                    })
                    .child(
                        canvas_button(
                            "canvas-export",
                            if active.local_path.is_some() {
                                "Export…"
                            } else {
                                "Export copy…"
                            },
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.export_canvas(cx))),
                    )
                    .when(
                        active.dirty(cx) && !active.saving && !self.canvas.importing,
                        |bar| {
                            bar.child(
                                canvas_button("canvas-discard", "Discard changes…", false)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(active) = &mut this.canvas.active {
                                            active.autosave = None;
                                        }
                                        this.canvas.confirm_reload = true;
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            )
            .when(active.media_placement.is_some(), |canvas| {
                canvas.child(
                    div().px_4().py_2().text_sm().text_color(rgb(MUTED))
                        .border_b_1().border_color(rgb(LINE))
                        .child("Click to place or drag to size an image or PDF. Press Escape to cancel."),
                )
            })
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
                                    this.reload_current_canvas(cx);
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
                    })
                    .when_some(active.selected_edge(), |row, edge| {
                        row.child(self.render_edge_inspector(active, edge, cx))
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
        let placing_media = active.media_placement.is_some();
        let data = &active.document.data;
        let nodes = data
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), active.rect_for(node)))
            .collect::<HashMap<_, _>>();
        let connections = data
            .edges
            .iter()
            .filter_map(|edge| {
                let from = nodes.get(edge.from_node.as_str())?;
                let to = nodes.get(edge.to_node.as_str())?;
                Some((edge, EdgeCurve::new(*from, *to, edge, viewport)))
            })
            .collect::<Vec<_>>();
        let hit_paths = connections
            .iter()
            .map(|(edge, curve)| (edge.id.clone(), *curve))
            .collect::<Vec<_>>();
        let lines = connections
            .iter()
            .map(|(edge, curve)| {
                let property = |key| edge.properties.get(key).and_then(|value| value.as_str());
                let selected = active.selected_edge.as_deref() == Some(edge.id.as_str());
                (
                    *curve,
                    canvas_color(property("color"), ACCENT),
                    selected,
                    property("fromEnd") == Some("arrow"),
                    property("toEnd") != Some("none"),
                )
            })
            .collect::<Vec<_>>();
        let edges = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for (curve, color, selected, from_arrow, to_arrow) in lines {
                    let mut path = PathBuilder::stroke(px(if selected { 2.8 } else { 1.5 }));
                    let start = bounds.origin + curve.from;
                    let end = bounds.origin + curve.to;
                    let ctrl_from = bounds.origin + curve.control_from;
                    let ctrl_to = bounds.origin + curve.control_to;
                    path.move_to(start);
                    path.cubic_bezier_to(end, ctrl_from, ctrl_to);
                    if from_arrow {
                        edge_arrow(&mut path, ctrl_from, start);
                    }
                    if to_arrow {
                        edge_arrow(&mut path, ctrl_to, end);
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(if selected { ACCENT_HOVER } else { color }));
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
            .children(connections.into_iter().map(|(edge, curve)| {
                let id = edge.id.clone();
                let center = curve.at(0.5);
                let label = edge
                    .properties
                    .get("label")
                    .and_then(|value| value.as_str())
                    .filter(|label| !label.is_empty());
                let width = label.map_or(18., |label| {
                    (label.chars().count() as f32 * 7. + 16.).clamp(22., 160.)
                });
                canvas_button(
                    SharedString::from(format!("canvas-edge-{id}")),
                    label.unwrap_or("•").to_owned(),
                    active.selected_edge.as_deref() == Some(&id),
                )
                .absolute()
                .left(center.x - px(width / 2.))
                .top(center.y - px(10.))
                .w(px(width))
                .h(px(20.))
                .p_0()
                .flex()
                .justify_center()
                .text_xs()
                .truncate()
                .when(!placing_media, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.select_canvas_edge(&id, cx);
                    }))
                })
                .when(placing_media, |button| button.cursor_crosshair())
            }))
            .children(
                data.nodes
                    .iter()
                    .filter(|node| node.kind != CanvasNodeKind::Group)
                    .map(|node| self.render_canvas_card(library, active, node, cx)),
            )
            .when_some(active.media_placement, |stage, placement| {
                if let MediaPlacement::Drawing { bounds, .. } = placement {
                    let origin = viewport.position(bounds.x, bounds.y);
                    stage.child(
                        div()
                            .absolute()
                            .left(origin.x)
                            .top(origin.y)
                            .w(px(display(bounds.width as f64 * viewport.zoom)))
                            .h(px(display(bounds.height as f64 * viewport.zoom)))
                            .border_1()
                            .border_color(rgb(ACCENT))
                            .bg(rgba((ACCENT << 8) | 0x26)),
                    )
                } else {
                    stage
                }
            });
        div()
            .id("canvas-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_scroll()
            .bg(rgb(CANVAS))
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                let gpui::ClickEvent::Mouse(click) = event else {
                    return;
                };
                let delta = click.up.position - click.down.position;
                if f32::from(delta.x).hypot(f32::from(delta.y)) > 3. {
                    return;
                }
                let Some(active) = &this.canvas.active else {
                    return;
                };
                if active.media_placement.is_some() {
                    return;
                }
                let location =
                    click.up.position - active.scroll.bounds().origin - active.scroll.offset();
                let hit = hit_paths
                    .iter()
                    .filter_map(|(id, curve)| {
                        let distance = curve.distance_to(location);
                        (distance <= 8.).then_some((id.as_str(), distance))
                    })
                    .min_by(|left, right| left.1.total_cmp(&right.1));
                if let Some((id, _)) = hit {
                    this.select_canvas_edge(id, cx);
                }
            }))
            .track_scroll(&active.scroll)
            .when(active.local_path.is_none(), |surface| {
                surface.on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    this.drop_canvas_media(paths.paths().to_vec(), window, cx);
                }))
            })
            .when(placing_media, |surface| {
                surface
                    .cursor_crosshair()
                    .capture_any_mouse_down(cx.listener(Self::begin_canvas_media_placement))
                    .capture_any_mouse_up(cx.listener(Self::finish_canvas_media_placement))
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(Self::finish_canvas_media_placement),
                    )
                    .on_mouse_move(cx.listener(Self::move_canvas_media_placement))
            })
            .when(!placing_media, |surface| {
                surface
                    .on_mouse_move(cx.listener(Self::drag_canvas_node))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_canvas_drag))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_canvas_drag))
            })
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
            .border_color(rgb(color))
            .rounded_sm()
            .when(!group, |card| {
                card.bg(rgb(if selected { ACTIVE } else { PANEL }))
            })
            .when(group, |group| group.bg(rgb(NAV)))
            .when(active.media_placement.is_some(), |card| {
                card.cursor_crosshair()
            })
            .when(active.media_placement.is_none(), |card| {
                card.cursor_pointer()
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if (event.click_count() == 2 || event.is_keyboard())
                            && this
                                .canvas
                                .active
                                .as_ref()
                                .is_some_and(|active| active.connecting.is_none())
                        {
                            this.activate_canvas_card(&id, window, cx);
                        } else {
                            this.click_canvas_node(&id, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.begin_canvas_drag(&drag_id, event.position, false, cx);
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
            .when_some(markdown, |card, (text, source_id)| {
                card.child(self.render_canvas_markdown(text, source_id, library, viewport.zoom, cx))
            })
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
                    div().flex_1().min_h_0().relative().child(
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
            .when(selected && active.media_placement.is_none(), |card| {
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
                        active.media_placement = None;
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
            CanvasNodeKind::Text | CanvasNodeKind::Group => {
                self.select_canvas_node(id, cx);
                if let Some(input) = self
                    .canvas
                    .active
                    .as_ref()
                    .filter(|active| active.selected.as_deref() == Some(id))
                    .and_then(|active| active.value.as_ref())
                {
                    gpui::Focusable::focus_handle(input, cx).focus(window);
                }
            }
        }
    }

    fn click_canvas_node(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.has_draft(cx) && active.connecting.is_some() {
            self.canvas.error = Some("Apply or revert the card field before connecting it.".into());
            cx.notify();
            return;
        }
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
        active.media_placement = None;
        let id = active.unique_id("node");
        let (center_x, center_y) = active.canvas_world_point(None);
        let (width, height) = if kind == CanvasNodeKind::Group {
            (440, 300)
        } else {
            (240, 150)
        };
        let mut node = CanvasNode {
            id: id.clone(),
            kind,
            x: canvas_coordinate(center_x)
                .saturating_sub(width / 2)
                .max(-SAFE_INTEGER),
            y: canvas_coordinate(center_y)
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

    pub(super) fn revert_canvas_field(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &self.canvas.active
            && let Some((value, input)) = active.selected_text().zip(active.value.as_ref())
        {
            let value = value.to_owned();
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

pub(super) fn canvas_color(value: Option<&str>, fallback: u32) -> u32 {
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            "left" => Some(Self::Left),
            _ => None,
        }
    }

    fn pair(from: Rect, to: Rect) -> (Self, Self) {
        let dx = to.x + to.width / 2 - (from.x + from.width / 2);
        let dy = to.y + to.height / 2 - (from.y + from.height / 2);
        if dx.abs() >= dy.abs() {
            if dx >= 0 {
                (Self::Right, Self::Left)
            } else {
                (Self::Left, Self::Right)
            }
        } else if dy >= 0 {
            (Self::Bottom, Self::Top)
        } else {
            (Self::Top, Self::Bottom)
        }
    }

    fn anchor(self, rect: Rect, viewport: CanvasViewport) -> Point<Pixels> {
        let (x, y) = match self {
            Self::Top => (rect.x + rect.width / 2, rect.y),
            Self::Right => (rect.x + rect.width, rect.y + rect.height / 2),
            Self::Bottom => (rect.x + rect.width / 2, rect.y + rect.height),
            Self::Left => (rect.x, rect.y + rect.height / 2),
        };
        viewport.position(x, y)
    }

    fn direction(self, distance: Pixels) -> Point<Pixels> {
        match self {
            Self::Top => point(px(0.), -distance),
            Self::Right => point(distance, px(0.)),
            Self::Bottom => point(px(0.), distance),
            Self::Left => point(-distance, px(0.)),
        }
    }
}

#[derive(Clone, Copy)]
struct EdgeCurve {
    from: Point<Pixels>,
    to: Point<Pixels>,
    control_from: Point<Pixels>,
    control_to: Point<Pixels>,
}

impl EdgeCurve {
    fn new(from: Rect, to: Rect, edge: &CanvasEdge, viewport: CanvasViewport) -> Self {
        let (from_auto, to_auto) = Side::pair(from, to);
        let side = |key, fallback| {
            edge.properties
                .get(key)
                .and_then(|value| value.as_str())
                .and_then(Side::parse)
                .unwrap_or(fallback)
        };
        let from_side = side("fromSide", from_auto);
        let to_side = side("toSide", to_auto);
        let from = from_side.anchor(from, viewport);
        let to = to_side.anchor(to, viewport);
        let delta = to - from;
        let length = f32::from(delta.x).hypot(f32::from(delta.y));
        let scale = viewport.zoom as f32;
        let distance = px((length * 0.42).clamp(48. * scale, 180. * scale));
        Self {
            from,
            to,
            control_from: from + from_side.direction(distance),
            control_to: to + to_side.direction(distance),
        }
    }

    fn at(self, t: f32) -> Point<Pixels> {
        let u = 1. - t;
        self.from * u.powi(3)
            + self.control_from * (3. * u * u * t)
            + self.control_to * (3. * u * t * t)
            + self.to * t.powi(3)
    }

    fn distance_to(self, point: Point<Pixels>) -> f32 {
        let mut previous = self.from;
        let mut best = f32::INFINITY;
        for index in 1..=16 {
            let next = self.at(index as f32 / 16.);
            let segment = next - previous;
            let delta = point - previous;
            let (dx, dy) = (f32::from(segment.x), f32::from(segment.y));
            let (px, py) = (f32::from(delta.x), f32::from(delta.y));
            let fraction =
                ((px * dx + py * dy) / (dx * dx + dy * dy).max(f32::EPSILON)).clamp(0., 1.);
            best = best.min((px - fraction * dx).hypot(py - fraction * dy));
            previous = next;
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_card_links_normalize_bare_hosts_and_require_web_schemes() {
        assert_eq!(
            canvas_web_url("example.com/path").unwrap().as_str(),
            "https://example.com/path"
        );
        assert_eq!(
            canvas_web_url("HTTP://Example.com").unwrap().as_str(),
            "http://example.com/"
        );
        assert_eq!(
            canvas_web_url("example.com/?next=https://example.net")
                .unwrap()
                .as_str(),
            "https://example.com/?next=https://example.net",
        );
        assert!(canvas_web_url("file:///private/notes.md").is_none());
        assert!(canvas_web_url("javascript:alert(1)").is_none());
    }

    #[test]
    fn canvas_note_links_decode_heading_fragments() {
        let mut node = CanvasNode {
            id: "note".into(),
            kind: CanvasNodeKind::File,
            x: 0,
            y: 0,
            width: 240,
            height: 150,
            properties: Default::default(),
        };
        node.set_text("subpath", "#Release%20Notes-1");
        assert_eq!(
            canvas_note_heading(&node).as_deref(),
            Some("release-notes-1")
        );
        node.set_text("subpath", "#");
        assert!(canvas_note_heading(&node).is_none());
    }

    #[test]
    fn canvas_pointer_and_preview_share_the_zoomed_coordinates() {
        let view = CanvasViewport {
            x: -350.,
            y: 120.,
            width: 800.,
            height: 500.,
            zoom: 0.5,
        };
        let canvas_position = view.position(-100, 280);
        assert_eq!(canvas_position, point(px(125.), px(80.)));
        assert_eq!(view.world_at(canvas_position), (-100., 280.));
    }

    #[test]
    fn connector_uses_vertical_anchors_and_hit_testing_follows_the_curve() {
        let view = CanvasViewport {
            x: 0.,
            y: 0.,
            width: 800.,
            height: 500.,
            zoom: 1.,
        };
        let from = Rect {
            x: 40,
            y: 40,
            width: 100,
            height: 70,
        };
        let to = Rect {
            x: 80,
            y: 280,
            width: 100,
            height: 70,
        };
        let mut edge = CanvasEdge {
            id: "edge".into(),
            from_node: "a".into(),
            to_node: "b".into(),
            properties: Default::default(),
        };
        let inferred = EdgeCurve::new(from, to, &edge, view);
        assert_eq!(inferred.from, point(px(90.), px(110.)));
        assert_eq!(inferred.to, point(px(130.), px(280.)));
        edge.properties.insert("fromSide".into(), "right".into());
        let curve = EdgeCurve::new(from, to, &edge, view);
        assert_eq!(curve.from, point(px(140.), px(75.)));
        assert!(curve.distance_to(curve.at(0.5)) < 0.1);
        assert!(curve.distance_to(point(px(300.), px(300.))) > 20.);
    }
}
