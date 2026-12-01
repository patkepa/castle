use super::{
    CastleApp, OpenCanvas, PlacementTool, canvas_button,
    edge_path::{EdgeCurve, edge_arrow},
    edges::canvas_color,
    geometry::{Rect, display},
};
use crate::theme::*;
use castle_runtime::{AppSnapshot, CanvasNodeKind};
use gpui::{
    AnyElement, Context, ExternalPaths, MouseButton, MouseDownEvent, PathBuilder, SharedString,
    canvas, div, point, prelude::*, px, rgb, rgba,
};
use std::collections::HashMap;
impl CastleApp {
    pub(super) fn render_canvas_surface(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = active.viewport;

        let placing = active.tool.is_some();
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
        let mut lines = connections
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
        let wire = active.wire_preview();
        let target = wire.and_then(|(_, target)| target);
        if let Some((curve, _)) = wire {
            lines.push((curve, ACCENT, true, false, true));
        }
        let initial_fit = active.initial_fit;
        let previews_changed = active.previews_changed();
        let weak = cx.entity().downgrade();
        let pointer_owner = weak.clone();
        let edges = canvas(
            move |_, window, _cx| {
                #[cfg(all(target_os = "macos", not(test)))]
                super::magnify::listen(weak.clone(), window, _cx);
                if initial_fit || previews_changed {
                    window.on_next_frame(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(active) = &mut this.canvas.active
                                && active.initial_fit
                            {
                                active.initial_fit = false;
                                active.activation = Some(cx.observe_window_activation(
                                    window,
                                    |this, window, cx| {
                                        if !window.is_window_active()
                                            && let Some(active) = &mut this.canvas.active
                                        {
                                            active.space_pan = false;
                                            active.drag = None;
                                            active.gesture = None;
                                            active.connection = Default::default();
                                            cx.notify();
                                        }
                                    },
                                ));
                                this.fit_canvas(false, cx);
                            }
                            if previews_changed {
                                this.refresh_canvas_web_previews(cx);
                            }
                        });
                    });
                }
            },
            move |bounds, (), window, _| {
                super::gestures::capture_pointer(pointer_owner, window);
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
        .size_full();
        let stage = div()
            .relative()
            .flex_none()
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let spacing = (24. * viewport.zoom) as f32;
                        if spacing < 5. {
                            return;
                        }
                        let mut x = ((-viewport.x * viewport.zoom) as f32).rem_euclid(spacing);
                        let mut path = PathBuilder::stroke(px(1.));
                        while x < f32::from(bounds.size.width) {
                            let mut y = ((-viewport.y * viewport.zoom) as f32).rem_euclid(spacing);
                            while y < f32::from(bounds.size.height) {
                                let p = bounds.origin + point(px(x), px(y));
                                path.move_to(p);
                                path.line_to(p + point(px(1.), px(0.)));
                                y += spacing;
                            }
                            x += spacing;
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(LINE));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(
                data.nodes
                    .iter()
                    .filter(|node| {
                        node.kind == CanvasNodeKind::Group
                            && active.visible_rect(active.rect_for(node))
                    })
                    .map(|node| {
                        self.render_canvas_card(
                            library,
                            active,
                            node,
                            target == Some(node.id.as_str()),
                            cx,
                        )
                    }),
            )
            .when(data.nodes.is_empty() && active.tool.is_none(), |stage| {
                stage.child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(if active.local_path.is_none() {
                            "Double-click to add a card, or drop an image or PDF."
                        } else {
                            "Double-click to add a card."
                        }),
                )
            })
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
                .when(!placing, |button| {
                    button.on_click(cx.listener(
                        move |this, event: &gpui::ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.select_canvas_edge(&id, cx);
                            if event.click_count() == 2
                                && let Some(input) =
                                    this.canvas.active.as_ref().and_then(|a| a.value.as_ref())
                            {
                                gpui::Focusable::focus_handle(input, cx).focus(window, cx);
                            }
                        },
                    ))
                })
                .when(placing, |button| button.cursor_crosshair())
            }))
            .children(
                data.nodes
                    .iter()
                    .filter(|node| {
                        node.kind != CanvasNodeKind::Group
                            && (active.visible_rect(active.rect_for(node))
                                || active.inline_text && active.selected.contains(&node.id))
                    })
                    .map(|node| {
                        self.render_canvas_card(
                            library,
                            active,
                            node,
                            target == Some(node.id.as_str()),
                            cx,
                        )
                    }),
            )
            .when_some(active.connection.drop_menu(), |stage, (source, x, y)| {
                let mut position = viewport.position(x, y);
                let room = active.scroll.bounds().size;
                position.x = position
                    .x
                    .min((room.width - px(140.)).max(px(0.)))
                    .max(px(0.));
                position.y = position
                    .y
                    .min((room.height - px(76.)).max(px(0.)))
                    .max(px(0.));
                stage.child(
                    div()
                        .absolute()
                        .left(position.x)
                        .top(position.y)
                        .bg(rgb(PANEL))
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(
                            [
                                ("New card", CanvasNodeKind::Text),
                                ("From library", CanvasNodeKind::File),
                            ]
                            .map(|(label, kind)| {
                                let source = source.clone();
                                let bounds = Rect {
                                    x: super::geometry::snap(x as f64 - 140.),
                                    y: super::geometry::snap(y as f64 - 90.),
                                    width: 280,
                                    height: 180,
                                };
                                canvas_button(label, label, false)
                                    .debug_selector(move || format!("canvas-connected-{label}"))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if let Some(active) = &mut this.canvas.active {
                                            active.connection = Default::default();
                                        }
                                        this.request_card(
                                            kind,
                                            bounds,
                                            Some(source.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                            }),
                        ),
                )
            })
            .when_some(active.gesture.and_then(|g| g.bounds()), |stage, bounds| {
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
            });
        div()
            .id("canvas-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(CANVAS))
            .track_focus(&active.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let Some(active) = &this.canvas.active else {
                        return;
                    };
                    if active.card_dialog.is_some() {
                        return;
                    }
                    active.focus.focus(window, cx);
                    if active.tool.is_some() || event.modifiers.shift || active.space_pan {
                        this.begin_canvas_surface(event, window, cx);
                        return;
                    }
                    let location = event.position - active.scroll.bounds().origin;
                    let hit = hit_paths
                        .iter()
                        .map(|(id, curve)| (id, curve.distance_to(location)))
                        .filter(|(_, d)| *d <= 8.)
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((id, _)) = hit {
                        this.select_canvas_edge(id, cx);
                        if event.click_count == 2
                            && let Some(input) =
                                this.canvas.active.as_ref().and_then(|a| a.value.as_ref())
                        {
                            gpui::Focusable::focus_handle(input, cx).focus(window, cx);
                        }
                    } else if event.click_count == 2 {
                        let center = active.canvas_world_point(Some(event.position));
                        let bounds =
                            PlacementTool::Card(CanvasNodeKind::Text).bounds(center, center);
                        this.request_card(CanvasNodeKind::Text, bounds, None, window, cx);
                    } else {
                        this.set_canvas_selection(Default::default(), cx);
                        this.begin_canvas_surface(event, window, cx);
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                if let Some(active) = &mut this.canvas.active {
                    let delta = f32::from(event.delta.pixel_delta(px(16.)).y) as f64;
                    active.zoom_canvas(
                        Some(event.position),
                        active.viewport.zoom * (delta * 0.004).exp(),
                    );
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .track_scroll(&active.scroll)
            .when(active.local_path.is_none(), |surface| {
                surface
                    .drag_over(|style, _: &ExternalPaths, _, _| {
                        style.border_2().border_color(rgb(ACCENT))
                    })
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.drop_canvas_media(paths.paths().to_vec(), window, cx);
                    }))
            })
            .when(placing, |surface| surface.cursor_crosshair())
            .when(!placing, |surface| {
                surface.on_mouse_down(MouseButton::Middle, cx.listener(Self::begin_canvas_surface))
            })
            .child(stage)
            .into_any_element()
    }
}
