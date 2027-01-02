use super::{
    CastleApp, OpenCanvas, PlacementTool,
    arrows::{self, Arrow, Mark},
    canvas_button,
    edge_path::EdgePath,
    geometry::display,
    gestures::{Click, SurfaceGesture},
    task_cards::task_for_node,
};
use crate::{
    theme::*,
    ui::{brick::WHITE, panel::afloat},
};
use castle_runtime::{AppSnapshot, CanvasNodeKind};
use gpui::{
    AnyElement, Bounds, Context, ExternalPaths, MouseButton, MouseDownEvent, RenderImage, canvas,
    div, point, prelude::*, px, rgb, rgba, size,
};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};
impl CastleApp {
    pub(super) fn render_canvas_surface(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        _tool_insets: &gpui::Edges<gpui::Pixels>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        active.markdown.borrow_mut().begin_frame();
        active.drawing.begin_frame();
        active.suspend_offscreen_widget(window, cx);
        let viewport = active.viewport;

        let placing = active.tool.is_some();
        let data = &active.document.data;
        let mut spatial = active.spatial.borrow_mut();
        let (nodes, edge_indices) = spatial.candidates(active);
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        self.prepare_browsers(active, &nodes, _tool_insets);
        let room = active.scroll.bounds().size;
        // The tasks the lines on screen leave, by card.
        let mut tasks = HashMap::new();
        let connections = edge_indices
            .into_iter()
            .filter_map(|i| {
                let edge = &data.edges[i];
                let (from, to) = spatial.endpoints(i)?;
                let path = EdgePath::new(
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
                if !active.initial_fit && !path.visible_in(room, viewport.zoom as f32, labeled) {
                    return None;
                }
                let task = *tasks
                    .entry(from)
                    .or_insert_with(|| task_for_node(library, &data.nodes[from]));
                Some((edge, path, arrows::ink(active, edge, task)))
            })
            .collect::<Vec<_>>();
        let hit_paths = connections
            .iter()
            .map(|(edge, path, _)| (edge.id.clone(), *path))
            .collect::<Vec<_>>();
        let mut lines = Vec::new();
        let mut marks = Vec::new();
        for (edge, path, ink) in connections {
            let shown = active.motion.reveal(&edge.id);
            let mark = (shown >= 0.5)
                .then(|| Mark::of(active, edge, &path, window))
                .flatten();
            lines.push(Arrow::new(edge, path.prefix(shown), ink, mark.as_ref()));
            marks.extend(mark.map(|mark| self.render_arrow_mark(active, edge, mark, ink, cx)));
        }
        let wire = active.wire_preview();
        let target = wire.and_then(|(_, target)| target);
        if let Some((path, _)) = wire {
            lines.push(Arrow::wire(path));
        }
        let initial_fit = active.initial_fit;
        let drawing = active.drawing.tool.is_some();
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
                                            active.cancel_widget_gesture(cx);
                                            active.space_pan = false;
                                            active.drag = None;
                                            active.gesture = None;
                                            active.map_zoom = Default::default();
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
                                    active.motion.stop_camera();
                                    active.viewport = active.viewport.resized(
                                        &active.document.data.nodes,
                                        active.drawing.bounds(),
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
                {
                    let touch_owner = zoom_owner.clone();
                    let hitbox = hitbox.clone();
                    window.on_mouse_event(
                        move |event: &gpui::TouchDragEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            // The drawing overlay blocks hover but lets scroll
                            // through. GPUI hit-tests drags at their start.
                            let on_board = if drawing {
                                hitbox.should_handle_scroll(window)
                            } else {
                                hitbox.is_hovered_at(event.start_position, window)
                            };
                            let _ = touch_owner.update(cx, |this, cx| {
                                this.track_canvas_pointer(on_board.then_some(event.position), cx);
                                this.touch_canvas(event, on_board, window, cx);
                            });
                        },
                    );
                }
                let board = hitbox.clone();
                let pinch_owner = zoom_owner.clone();
                window.on_mouse_event(move |event: &gpui::PinchEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let _ = pinch_owner.update(cx, |this, cx| {
                            if this.pinch_canvas(
                                event.position,
                                f64::from(event.delta),
                                event.phase == gpui::TouchPhase::Started,
                                matches!(
                                    event.phase,
                                    gpui::TouchPhase::Ended | gpui::TouchPhase::Cancelled
                                ),
                                cx,
                            ) {
                                cx.stop_propagation();
                            }
                        });
                    }
                });
                // A selected map or the dialog preview owns wheel zoom over
                // its bounds. Elsewhere the board keeps its usual shortcuts.
                window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let on_board = hitbox.should_handle_scroll(window);
                    let _ = zoom_owner.update(cx, |this, cx| {
                        let dialog = this
                            .canvas
                            .active
                            .as_ref()
                            .is_some_and(|active| active.card_dialog.is_some());
                        if (on_board || dialog) && this.scroll_canvas_map(event, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        if !on_board || dialog {
                            return;
                        }
                        if let Some(active) = &mut this.canvas.active {
                            if active.scroll_pdf(event) {
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            // GPUI locks a finger's scroll to one axis, so
                            // fingers pan and pinch the board through UIKit,
                            // in `magnify`, instead.
                            #[cfg(target_os = "ios")]
                            if event.source == gpui::ScrollSource::Touch {
                                cx.stop_propagation();
                                return;
                            }
                            if active.live_widget_at(event.position, cx) {
                                return;
                            }
                            // Leave Option-wheel to scrollable card content.
                            if event.modifiers.alt
                                && active.gesture.is_none()
                                && active
                                    .widget_at(active.canvas_world_point(Some(event.position)))
                                    .is_some_and(|node| {
                                        matches!(
                                            node.kind,
                                            CanvasNodeKind::Text | CanvasNodeKind::File
                                        )
                                    })
                            {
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
                super::gestures::capture_pointer(pointer_owner, board, window);
                for line in lines {
                    line.paint(bounds.origin, viewport.zoom as f32, window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let map_visible = nodes.iter().any(|&i| {
            let node = &data.nodes[i];
            node.properties.contains_key("castleElement")
                && active.visible_rect(active.rect_for(node))
                && super::map_card::Location::read(node).is_some()
        });
        let stage = div()
            .relative()
            .flex_none()
            .size_full()
            .child(canvas_grid(
                24. * viewport.zoom,
                -viewport.x * viewport.zoom,
                -viewport.y * viewport.zoom,
                active.needs_grid(),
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
            .when(data.nodes.is_empty() && !active.needs_grid() && active.drawing.is_empty(), |stage| {
                stage.child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(24.))
                        .child(super::view::empty_board(
                            "An empty board",
                            "Double-click to write, drag an element from the toolbar, or drop an image, a PDF or a 3D model.",
                        )),
                )
            })
            .child(edges)
            .children(marks)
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
            .child(active.render_drawings())
            .children(self.canvas_peers(active, cx))
            .when(drawing || self.policy().pencil_starts_canvas_drawing, |stage| {
                stage.children(self.drawing_input(active, window, cx))
            })
            .children(active.drag_guides(&nodes))
            .children(self.render_resize_handles(active, cx))
            .children(self.render_port(active, cx))
            .when(map_visible, |stage| {
                // One readable credit under the board controls, independent of card zoom.
                stage.child(
                    super::map_card::map_credit("canvas-map-credit")
                        .absolute()
                        .right(px(14.))
                        .bottom_0()
                        .px_1()
                        .bg(rgb(CANVAS))
                        .occlude(),
                )
            })
            .children(active.relation_menu.as_ref().map(|menu| menu.render(active)))
            .when_some(active.connection.drop_menu(), |stage, (source, x, y)| {
                let mut position = viewport.position(x, y);
                let room = active.scroll.bounds().size;
                position.x = position
                    .x
                    .min((room.width - px(140.)).max(px(0.)))
                    .max(px(0.));
                position.y = position
                    .y
                    .min((room.height - px(224.)).max(px(0.)))
                    .max(px(0.));
                let source_task = data.nodes.iter()
                    .find(|node| node.id == source.id)
                    .and_then(|node| task_for_node(library, node))
                    .map(|task| task.id.clone());
                let point = (x as f64, y as f64);
                let task_bounds = PlacementTool::Task.bounds(point, point);
                let task_choices = [("New task", None)]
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
                    afloat(div())
                        .absolute()
                        .left(position.x)
                        .top(position.y)
                        .p(px(6.))
                        .flex()
                        .flex_col()
                        .children(
                            super::elements::tools()
                            .filter(|s| matches!(s.tool, PlacementTool::Card(CanvasNodeKind::Text | CanvasNodeKind::File)))
                            .filter_map(|s| Some((s.wire?, s.tool)))
                            .map(|(label, tool)| {
                                let source = source.clone();
                                let bounds = tool.bounds(point, point);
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
                                        this.place_element(
                                            tool,
                                            bounds,
                                            Some(source.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                            }),
                        )
                        .children(task_choices)
                        .child({
                            let source = source.clone();
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(super::elements::action("canvas-connected-element", "Add element…")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_element_picker(Some((source.clone(), point)), window, cx)
                                    })))
                        }),
                )
            })
            .when_some(active.gesture.as_ref().and_then(|g| g.bounds()), |stage, bounds| {
                let origin = viewport.position(bounds.x, bounds.y);
                stage.child(
                    div()
                        .absolute()
                        .left(origin.x)
                        .top(origin.y)
                        .w(px(display(bounds.width as f64 * viewport.zoom)))
                        .h(px(display(bounds.height as f64 * viewport.zoom)))
                        .rounded(px(3.))
                        .border(px(1.5))
                        .map(|preview| match &active.gesture {
                            Some(SurfaceGesture::Placement(drag)) => preview
                                .debug_selector(|| "canvas-placement-preview".into())
                                .cursor_crosshair()
                                .border_color(rgb(ACCENT_HOVER))
                                .bg(rgba(LOOSE << 8 | 0xc0))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(crate::ui::icons::glyph(drag.tool.spec().icon, 24., TEXT)),
                            _ => preview.border_color(rgb(WHITE)).bg(rgba(WHITE << 8 | 0x12)),
                        }),
                )
            });
        let app = cx.weak_entity();
        div()
            .id("canvas-scroll")
            .debug_selector(|| "canvas-scroll".into())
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
                        .map(|(id, path)| (id, path.distance_to(location)))
                        .filter(|(_, d)| *d <= 8.)
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((id, _)) = hit {
                        this.press_canvas_edge(id, event.position, event.click_count, window, cx);
                    } else if event.click_count == 2 {
                        // The surface's default mouse-down focus would steal
                        // the first keystrokes from the new inline editor.
                        window.prevent_default();
                        let center = active.canvas_world_point(Some(event.position));
                        let bounds =
                            PlacementTool::Card(CanvasNodeKind::Text).bounds(center, center);
                        this.request_card(CanvasNodeKind::Text, bounds, None, window, cx);
                    } else {
                        this.begin_canvas_surface(event, window, cx);
                        if let Some(active) = &mut this.canvas.active {
                            active.set_pan_click(Click::Deselect);
                        }
                    }
                }),
            )
            .track_scroll(&active.scroll)
            .drag_over(
                move |style, _: &crate::ui::document_tabs::Document, _, cx| {
                    if app
                        .upgrade()
                        .is_some_and(|app| app.read(cx).document_tabs.dragging_link())
                    {
                        style.border_2().border_color(rgb(WHITE))
                    } else {
                        style
                    }
                },
            )
            .on_drop(cx.listener(Self::drop_canvas_tab))
            .drag_over(|style, _: &ExternalPaths, _, _| style.border_2().border_color(rgb(WHITE)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_canvas_media(paths.paths().to_vec(), window, cx);
            }))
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

/// The dots stay in the dark until there is something to line up.
const DOT: u8 = 0x16;
const LIT_DOT: u8 = 0x2e;

fn grid_strip(step: f32, lit: bool) -> &'static Arc<RenderImage> {
    // At the minimum visible spacing (12 px), a dot occupies 19 texels.
    static STRIPS: [[OnceLock<Arc<RenderImage>>; 20]; 2] =
        [const { [const { OnceLock::new() }; 20] }; 2];
    let gray = if lit { LIT_DOT } else { DOT };
    let ink = (CELL_TEXELS as f32 * DOT_SIZE / step)
        .round()
        .clamp(1., 19.) as u32;
    STRIPS[lit as usize][ink as usize].get_or_init(|| {
        let pixels = image::RgbaImage::from_fn(STRIP_DOTS * CELL_TEXELS, 4, |x, _| {
            let start = (CELL_TEXELS - ink) / 2;
            if (start..start + ink).contains(&(x % CELL_TEXELS)) {
                image::Rgba([gray, gray, gray, 255])
            } else {
                image::Rgba([0; 4])
            }
        });
        Arc::new(RenderImage::new([image::Frame::new(pixels)]))
    })
}

// Every coarser layer uses a subset of the original board dots. Blend
// layers across the threshold instead of changing density in a single frame.
fn grid_layers(spacing: f64) -> [(f64, f32); 3] {
    let fade = |lo: f64, hi: f64| ((spacing - lo) / (hi - lo)).clamp(0., 1.) as f32;
    let fine = fade(18., 24.);
    let medium = fade(9., 12.);
    [(1., fine), (2., medium - fine), (4., fade(3., 5.) - medium)]
}

pub(super) fn canvas_grid(spacing: f64, pan_x: f64, pan_y: f64, lit: bool) -> impl IntoElement {
    div().absolute().size_full().overflow_hidden().children(
        grid_layers(spacing)
            .into_iter()
            .filter(|(_, alpha)| *alpha > 0.)
            .map(move |(stride, alpha)| {
                let step = spacing * stride;
                // Keep the phase precise even far from the origin. Start outside
                // the clip so a dot slides across the edge without popping.
                let first = |pan: f64| ((pan + spacing / 2.).rem_euclid(step) - step) as f32;
                div()
                    .absolute()
                    .size_full()
                    .opacity(alpha)
                    .child(grid_layer(step as f32, first(pan_x), first(pan_y), lit))
            }),
    )
}

fn grid_layer(step: f32, first_x: f32, first_y: f32, lit: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let strip = grid_strip(step, lit);
            let strip_width = STRIP_DOTS as f32 * step;
            let strip_size = size(px(strip_width), px(DOT_SIZE));
            let left = first_x - step / 2.;
            window.paint_layer(|window| {
                let mut y = first_y;
                while y < f32::from(bounds.size.height) + DOT_SIZE / 2. {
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

#[test]
fn grid_density_changes_continuously_at_fractional_zoom() {
    for step in [3., 5., 9., 12., 18., 24.] {
        let before = grid_layers(step - 0.0001);
        let after = grid_layers(step + 0.0001);
        for ((_, a), (_, b)) in before.into_iter().zip(after) {
            assert!((a - b).abs() < 0.001);
        }
    }
    for i in 50..=480 {
        let spacing = i as f64 / 10.;
        let layers = grid_layers(spacing);
        assert!(
            layers
                .iter()
                .all(|(stride, alpha)| *alpha >= 0. && (*alpha == 0. || stride * spacing >= 12.))
        );
        assert!((layers.iter().map(|(_, a)| a).sum::<f32>() - 1.).abs() < 0.0001);
    }
}
