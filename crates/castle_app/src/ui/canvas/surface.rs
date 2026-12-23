use super::{
    CastleApp, OpenCanvas, PlacementTool, canvas_button,
    edge_path::{EdgeCurve, edge_arrow},
    edges::canvas_color,
    geometry::{Rect, display},
};
use crate::theme::*;
use castle_runtime::{AppSnapshot, CanvasNodeKind};
use gpui::{
    AnyElement, Bounds, Context, ExternalPaths, MouseButton, MouseDownEvent, PathBuilder,
    RenderImage, SharedString, canvas, div, point, prelude::*, px, rgb, rgba, size,
};
use std::sync::{Arc, OnceLock};
impl CastleApp {
    pub(super) fn render_canvas_surface(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        active.markdown.borrow_mut().begin_frame();
        let viewport = active.viewport;

        let placing = active.tool.is_some();
        let data = &active.document.data;
        let mut spatial = active.spatial.borrow_mut();
        let (nodes, edge_indices) = spatial.candidates(active);
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        self.prepare_browsers(active, &nodes);
        let room = active.scroll.bounds().size;
        let connections = edge_indices
            .into_iter()
            .filter_map(|i| {
                let edge = &data.edges[i];
                let (from, to) = spatial.endpoints(i)?;
                let curve = EdgeCurve::new(
                    active.rect_for(&data.nodes[from]),
                    active.rect_for(&data.nodes[to]),
                    edge,
                    viewport,
                );
                let labeled = edge
                    .properties
                    .get("label")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty());
                (active.initial_fit || curve.visible_in(room, viewport.zoom as f32, labeled))
                    .then_some((edge, curve))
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
                    canvas_color(property("color"), 0x717171),
                    selected,
                    property("fromEnd") == Some("arrow"),
                    property("toEnd") != Some("none"),
                    super::task_relations::EdgeRelation::of(edge).and_then(|r| r.dash()),
                )
            })
            .collect::<Vec<_>>();
        let wire = active.wire_preview();
        let target = wire.and_then(|(_, target)| target);
        if let Some((curve, _)) = wire {
            lines.push((curve, ACCENT, true, false, true, None));
        }
        let initial_fit = active.initial_fit;
        let board = active.focus.clone();
        let previews_changed = active.previews_changed(&nodes);
        let start_previews = active.web_previews.available_slots() > 0;
        let weak = cx.entity().downgrade();
        let pointer_owner = weak.clone();
        let zoom_owner = weak.clone();
        let edges = canvas(
            move |bounds, window, _cx| {
                #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
                super::magnify::listen(weak.clone(), window, _cx);
                let resized = !initial_fit && room != bounds.size;
                if initial_fit || resized || previews_changed || start_previews {
                    window.on_next_frame(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(active) = &mut this.canvas.active
                                && active.focus == board
                                && active.initial_fit
                            {
                                // Opened from the sidebar: hand the board its shortcuts.
                                if this.focus_regions.sidebar.contains_focused(window, cx) {
                                    active.focus.focus(window, cx);
                                }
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
                                this.restore_canvas_view(cx);
                            }
                            if resized
                                && let Some(active) = &mut this.canvas.active
                                && active.focus == board
                                && !active.initial_fit
                            {
                                let size = active.scroll.bounds().size;
                                if size != room {
                                    active.viewport = active.viewport.resized(
                                        &active.document.data.nodes,
                                        room,
                                        size,
                                    );
                                    active.min_zoom = active.min_zoom.min(active.viewport.zoom);
                                    cx.notify();
                                }
                            }
                            if previews_changed {
                                this.refresh_canvas_web_previews(cx);
                            }
                            if previews_changed || start_previews {
                                this.load_canvas_web_previews(window, cx);
                            }
                        });
                    });
                }
                window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, _| {
                // Every touch passes here first, even one a control over the
                // board claims, so a pan never starts from a control.
                #[cfg(target_os = "ios")]
                {
                    let touch_owner = zoom_owner.clone();
                    let hitbox = hitbox.clone();
                    window.on_mouse_event(
                        move |event: &gpui::TouchDragEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Capture
                                || event.phase != gpui::TouchPhase::Started
                            {
                                return;
                            }
                            let on_board = hitbox.should_handle_scroll(window);
                            let _ = touch_owner.update(cx, |this, _| {
                                if let Some(active) = &mut this.canvas.active {
                                    active
                                        .touch
                                        .touch_started(on_board.then_some(event.start_position));
                                }
                            });
                        },
                    );
                }
                // Wheel zoom owns this gesture, including over scrollable card content.
                window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || !hitbox.should_handle_scroll(window)
                    {
                        return;
                    }
                    let _ = zoom_owner.update(cx, |this, cx| {
                        if let Some(active) = &mut this.canvas.active {
                            // GPUI locks a finger's scroll to one axis, so
                            // fingers pan and pinch the board through UIKit,
                            // in `magnify`, instead.
                            #[cfg(target_os = "ios")]
                            if event.source == gpui::ScrollSource::Touch {
                                cx.stop_propagation();
                                return;
                            }
                            let delta = f64::from(f32::from(event.delta.pixel_delta(px(16.)).y));
                            if active.zoom_canvas(
                                Some(event.position),
                                active.viewport.zoom * (delta * 0.004).exp(),
                            ) {
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                    });
                });
                super::gestures::capture_pointer(pointer_owner, window);
                for (curve, color, selected, from_arrow, to_arrow, dash) in lines {
                    let mut path = PathBuilder::stroke(px(
                        (if selected { 2.5 } else { 2. }) * viewport.zoom as f32
                    ));
                    let start = bounds.origin + curve.from;
                    let end = bounds.origin + curve.to;
                    let ctrl_from = bounds.origin + curve.control_from;
                    let ctrl_to = bounds.origin + curve.control_to;
                    match dash {
                        Some(dash) => dashed_curve(
                            &mut path,
                            curve,
                            bounds.origin,
                            dash * viewport.zoom as f32,
                        ),
                        None => {
                            path.move_to(start);
                            path.cubic_bezier_to(end, ctrl_from, ctrl_to);
                        }
                    }
                    let ink = rgb(if selected { ACCENT_HOVER } else { color });
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ink);
                    }
                    if from_arrow || to_arrow {
                        let mut arrows = PathBuilder::fill();
                        if from_arrow {
                            edge_arrow(&mut arrows, ctrl_from, start, viewport.zoom as f32);
                        }
                        if to_arrow {
                            edge_arrow(&mut arrows, ctrl_to, end, viewport.zoom as f32);
                        }
                        if let Ok(path) = arrows.build() {
                            window.paint_path(path, ink);
                        }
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
            .child(canvas_grid(
                (24. * viewport.zoom) as f32,
                (-viewport.x * viewport.zoom) as f32,
                (-viewport.y * viewport.zoom) as f32,
            ))
            .children(
                nodes
                    .iter()
                    .map(|&i| &data.nodes[i])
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
                            window,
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
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px(px(24.))
                                .py(px(20.))
                                .bg(rgba(0x171717d1))
                                .border_1()
                                .border_color(rgb(LINE))
                                .text_color(rgb(MUTED))
                                .flex_col()
                                .gap_1()
                                .child(crate::ui::icons::icon("new-object", 24, ACCENT_HOVER))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(TEXT))
                                        .child("Start with a card"),
                                )
                                .text_size(px(10.))
                                .child(if active.local_path.is_none() {
                                    "Double-click, choose a tool, or drop an image, PDF, or 3D model."
                                } else {
                                    "Double-click the canvas or choose a tool."
                                }),
                        ),
                )
            })
            .child(edges)
            .children(connections.into_iter().filter_map(|(edge, curve)| {
                let id = edge.id.clone();
                let center = (curve.from + curve.to) / 2.;
                let label = edge
                    .properties
                    .get("label")
                    .and_then(|value| value.as_str())
                    .filter(|label| !label.is_empty())?;
                let scale = viewport.zoom as f32;
                let width = (label.chars().count() as f32 * 6. + 16.).clamp(22., 250.) * scale;
                Some(
                    canvas_button(
                        SharedString::from(format!("canvas-edge-{id}")),
                        super::CanvasText::new(label.to_owned(), viewport.zoom),
                        active.selected_edge.as_deref() == Some(&id),
                    )
                    .absolute()
                    .left(center.x - px(width / 2.))
                    .top(center.y - px(10. * scale))
                    .w(px(width))
                    .h(px(20. * scale))
                    .p_0()
                    .justify_center()
                    .text_size(super::viewport::zoomed_font_size(10., viewport.zoom))
                    .line_height(px(14. * scale))
                    .truncate()
                    .bg(rgb(0x101010))
                    .border(px(scale))
                    .border_color(rgb(LINE))
                    .when(!placing, |button| {
                        button.on_click(cx.listener(
                            move |this, event: &gpui::ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.select_canvas_edge(&id, cx);
                                if event.click_count() == 2
                                    && let Some(active) = &mut this.canvas.active
                                    && let Some(input) = &active.value
                                {
                                    active.details_open = true;
                                    cx.notify();
                                    gpui::Focusable::focus_handle(input, cx).focus(window, cx);
                                }
                            },
                        ))
                    })
                    .when(placing, |button| button.cursor_crosshair()),
                )
            }))
            .children(
                nodes
                    .iter()
                    .map(|&i| &data.nodes[i])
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
                            window,
                            cx,
                        )
                    }),
            )
            .children(active.drag_guides(&nodes))
            .when_some(self.render_relate_menu(active, cx), |stage, menu| {
                stage.child(menu)
            })
            .when_some(active.connection.drop_menu(), |stage, (source, x, y)| {
                let mut position = viewport.position(x, y);
                let room = active.scroll.bounds().size;
                position.x = position
                    .x
                    .min((room.width - px(140.)).max(px(0.)))
                    .max(px(0.));
                position.y = position
                    .y
                    .min((room.height - px(150.)).max(px(0.)))
                    .max(px(0.));
                let source_task = (active.local_path.is_none())
                    .then(|| {
                        let node = data.nodes.iter().find(|node| node.id == source.id)?;
                        super::task_cards::task_for_node(library, node)
                    })
                    .flatten()
                    .map(|task| task.id.clone());
                let task_bounds = Rect {
                    x: super::geometry::snap(
                        x as f64 - super::task_cards::TASK_CARD_SIZE.0 as f64 / 2.,
                    ),
                    y: super::geometry::snap(
                        y as f64 - super::task_cards::TASK_CARD_SIZE.1 as f64 / 2.,
                    ),
                    width: super::task_cards::TASK_CARD_SIZE.0,
                    height: super::task_cards::TASK_CARD_SIZE.1,
                };
                let task_choices = active
                    .local_path
                    .is_none()
                    .then(|| {
                        [("New task", None)]
                            .into_iter()
                            .chain(source_task.into_iter().flat_map(|task_id| {
                                [
                                    (
                                        "Sub-task",
                                        Some(super::task_cards::TaskLink {
                                            kind: castle_runtime::TaskRelationKind::Parent,
                                            task_id: task_id.clone(),
                                        }),
                                    ),
                                    (
                                        "Next step",
                                        Some(super::task_cards::TaskLink {
                                            kind: castle_runtime::TaskRelationKind::BlockedBy,
                                            task_id,
                                        }),
                                    ),
                                ]
                            }))
                    })
                    .into_iter()
                    .flatten()
                    .map(|(label, link)| {
                        let source = source.clone();
                        canvas_button(label, label, false)
                            .debug_selector(move || format!("canvas-connected-{label}"))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Some(active) = &mut this.canvas.active {
                                    active.connection = Default::default();
                                }
                                this.request_task_card(
                                    task_bounds,
                                    Some(source.clone()),
                                    link.clone(),
                                    window,
                                    cx,
                                );
                            }))
                    })
                    .collect::<Vec<_>>();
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
                        )
                        .children(task_choices),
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
                            && let Some(active) = &mut this.canvas.active
                            && let Some(input) = &active.value
                        {
                            window.prevent_default();
                            active.details_open = true;
                            cx.notify();
                            gpui::Focusable::focus_handle(input, cx).focus(window, cx);
                        }
                    } else if event.click_count == 2 {
                        // The surface's default mouse-down focus would steal
                        // the first keystrokes from the new inline editor.
                        window.prevent_default();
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
            .map(|surface| self.canvas_context_menu(surface, cx))
            .into_any_element()
    }
}

// Paint a row of dots with one atlas lookup and scene primitive per strip.
// Quantizing ink width in texture pixels keeps dots close to 1.8 logical pixels.
const STRIP_DOTS: u32 = 8;
const CELL_TEXELS: u32 = 128;
const DOT_SIZE: f32 = 1.8;

fn grid_strip(step: f32) -> &'static Arc<RenderImage> {
    // At the minimum visible spacing (12 px), a dot occupies 19 texels.
    static STRIPS: [OnceLock<Arc<RenderImage>>; 20] = [const { OnceLock::new() }; 20];
    let ink = (CELL_TEXELS as f32 * DOT_SIZE / step)
        .round()
        .clamp(1., 19.) as u32;
    STRIPS[ink as usize].get_or_init(|| {
        let pixels = image::RgbaImage::from_fn(STRIP_DOTS * CELL_TEXELS, 4, |x, _| {
            let start = (CELL_TEXELS - ink) / 2;
            if (start..start + ink).contains(&(x % CELL_TEXELS)) {
                image::Rgba([0x22, 0x22, 0x22, 255])
            } else {
                image::Rgba([0; 4])
            }
        });
        Arc::new(RenderImage::new([image::Frame::new(pixels)]))
    })
}

pub(super) fn canvas_grid(spacing: f32, pan_x: f32, pan_y: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if spacing < 3. {
                return;
            }
            let stride = if spacing < 9. {
                4.
            } else if spacing < 18. {
                2.
            } else {
                1.
            };
            let step = spacing * stride;
            let first_x = (pan_x + spacing / 2.).rem_euclid(step);
            let first_y = (pan_y + spacing / 2.).rem_euclid(step);
            let strip = grid_strip(step);
            let strip_width = STRIP_DOTS as f32 * step;
            let strip_size = size(px(strip_width), px(DOT_SIZE));
            let left = first_x - step / 2.;
            window.paint_layer(|window| {
                let mut y = first_y;
                while y < f32::from(bounds.size.height) {
                    let mut x = left;
                    while x < f32::from(bounds.size.width) {
                        let origin = bounds.origin + point(px(x), px(y - DOT_SIZE / 2.));
                        let row = Bounds::new(origin, strip_size);
                        let _ = window.paint_image(
                            bounds.intersect(&row),
                            row,
                            Default::default(),
                            strip.clone(),
                            0,
                            false,
                        );
                        x += strip_width;
                    }
                    y += step;
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// Traces `curve` as dashes `dash` long with gaps as long, for relation
/// arrows that are not blockers.
fn dashed_curve(
    path: &mut PathBuilder,
    curve: super::edge_path::EdgeCurve,
    origin: gpui::Point<gpui::Pixels>,
    dash: f32,
) {
    const STEPS: usize = 96;
    let dash = dash.max(1.);
    let mut previous = curve.at(0.);
    let mut travelled = 0.;
    let mut drawing = true;
    path.move_to(origin + previous);
    for step in 1..=STEPS {
        let next = curve.at(step as f32 / STEPS as f32);
        let delta = next - previous;
        travelled += f32::from(delta.x).hypot(f32::from(delta.y));
        if drawing {
            path.line_to(origin + next);
        }
        if travelled >= dash {
            travelled = 0.;
            drawing = !drawing;
            if drawing {
                path.move_to(origin + next);
            }
        }
        previous = next;
    }
}
