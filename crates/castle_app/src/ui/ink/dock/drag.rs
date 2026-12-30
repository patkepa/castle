//! A page owns one dock. Moving either toolbar previews the same exchange
//! of edges that will be saved on release.
use super::{Edge, next_edge};
use crate::{
    theme::{ACCENT, LOOSE, LOOSE_EDGE},
    ui::{CastleApp, panel::FLOAT_CORNER},
};
use gpui::{
    App, Bounds, Context, CursorStyle, Div, Entity, GestureTuning, HitboxBehavior, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Size, Task, TouchDragEvent,
    TouchPhase, Window, canvas, div, prelude::*, rgb,
};
use std::rc::Rc;

#[derive(Default)]
pub(in crate::ui) struct Dock {
    pub(super) room: Size<Pixels>,
    hold: Option<Task<()>>,
    drag: Option<Drag>,
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Drag {
    start: Point<Pixels>,
    from: Edge,
    to: Edge,
    touch: bool,
    moved: bool,
    /// The other rail's original bounds, before either preview moved.
    occupied: Option<(Edge, Bounds<Pixels>)>,
}

impl Drag {
    fn new(
        start: Point<Pixels>,
        from: Edge,
        occupied: Option<(Edge, Bounds<Pixels>)>,
        touch: bool,
    ) -> Self {
        Self {
            start,
            from,
            to: from,
            touch,
            moved: false,
            occupied,
        }
    }

    pub(in crate::ui) fn destination(self, edge: Edge) -> Edge {
        if edge == self.from {
            self.to
        } else if edge == self.to {
            self.from
        } else {
            edge
        }
    }

    fn target(&mut self, area: Bounds<Pixels>, at: Point<Pixels>) -> Edge {
        let slop = if self.touch {
            f64::from(GestureTuning::default().touch_slop)
        } else {
            4.
        };
        if (at - self.start).magnitude() < slop {
            return self.from;
        }
        self.moved = true;
        if let Some((edge, bounds)) = self.occupied
            && bounds.contains(&(at - area.origin))
        {
            return edge;
        }
        [
            (area.right() - at.x, Edge::Right),
            (area.bottom() - at.y, Edge::Bottom),
            (at.x - area.left(), Edge::Left),
            (at.y - area.top(), Edge::Top),
        ]
        .into_iter()
        .min_by_key(|(distance, _)| *distance)
        .unwrap()
        .1
    }
}

impl Dock {
    pub(in crate::ui) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |state, window, cx| {
            if !window.is_window_active() {
                state.hold = None;
                if state.drag.take().is_some() {
                    cx.notify();
                }
            }
        })
        .detach();
        Self::default()
    }

    pub(in crate::ui) fn edge(&self, saved: Edge) -> Edge {
        self.drag.map_or(saved, |drag| drag.destination(saved))
    }

    pub(in crate::ui) fn dragging(&self, edge: Edge) -> bool {
        self.drag.is_some_and(|drag| drag.from == edge)
    }

    /// Let a tool own a press through release while keeping keyboard activation
    /// on the button. The rail gets first choice of Option-drag and long press.
    pub(in crate::ui) fn tool_press(
        press: impl Fn(Bounds<Pixels>, &mut App) + Clone + 'static,
    ) -> impl IntoElement {
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hit, window, _| {
                let begin = move |window: &mut Window, cx: &mut App| {
                    if hit.is_hovered(window) {
                        window.prevent_default();
                        cx.stop_propagation();
                        press(bounds, cx);
                    }
                };
                let mouse = begin.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        mouse(window, cx);
                    }
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase.bubble() && event.phase == TouchPhase::Started {
                        begin(window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// The grip starts the same move as Option-drag anywhere on the rail.
    pub(in crate::ui) fn grip(
        dock: &Entity<Self>,
        from: Edge,
        occupied: Option<(Edge, Bounds<Pixels>)>,
    ) -> Div {
        let grip = div().absolute().inset_0().cursor(CursorStyle::OpenHand);
        Self::mouse_drag(dock, grip, from, occupied, false)
    }

    fn mouse_drag(
        dock: &Entity<Self>,
        target: Div,
        from: Edge,
        occupied: Option<(Edge, Bounds<Pixels>)>,
        require_alt: bool,
    ) -> Div {
        let mouse = dock.clone();
        target.capture_any_mouse_down(move |event, window, cx| {
            if event.button == MouseButton::Left && (!require_alt || event.modifiers.alt) {
                window.prevent_default();
                cx.stop_propagation();
                mouse.update(cx, |state, cx| {
                    state.hold = None;
                    state.drag = Some(Drag::new(event.position, from, occupied, false));
                    cx.notify();
                });
            }
        })
    }

    pub(in crate::ui) fn rail(
        dock: &Entity<Self>,
        rail: Div,
        from: Edge,
        occupied: Option<(Edge, Bounds<Pixels>)>,
        app: &CastleApp,
        cx: &Context<CastleApp>,
    ) -> Div {
        let touch = dock.clone();
        let state = dock.read(cx);
        let moving = state.dragging(from);
        // Outline the preview without resizing its contents. A thinner edge
        // distinguishes the toolbar that would trade places with this one.
        let rail = rail.when(moving || state.edge(from) != from, |rail| {
            rail.when(moving, |rail| rail.bg(rgb(LOOSE))).child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(FLOAT_CORNER)
                    .map(|outline| {
                        if moving {
                            outline
                                .debug_selector(|| "dragging-tools".into())
                                .border_2()
                                .border_color(rgb(ACCENT))
                        } else {
                            outline
                                .debug_selector(|| "swapping-tools".into())
                                .border_1()
                                .border_color(rgb(LOOSE_EDGE))
                        }
                    }),
            )
        });
        let rail = Self::mouse_drag(dock, rail, from, occupied, true);
        rail.when(app.policy().hold_to_move_tools, |rail| {
            rail.child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hit, window, _| {
                        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                            if !phase.capture()
                                || event.phase != TouchPhase::Started
                                || !hit.is_hovered(window)
                            {
                                return;
                            }
                            // Buttons claim TouchDrag for forgiving taps, so GPUI won't
                            // offer LongPress. Time the hold on the same touch stream.
                            window.prevent_default();
                            let drag = Drag::new(event.start_position, from, occupied, true);
                            touch.update(cx, |state, cx| state.begin_hold(drag, cx));
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
    }

    fn begin_hold(&mut self, drag: Drag, cx: &mut Context<Self>) {
        let timer = cx
            .background_executor()
            .timer(GestureTuning::default().long_press_duration);
        self.hold = Some(cx.spawn(async move |dock, cx| {
            timer.await;
            let _ = dock.update(cx, |state, cx| {
                state.drag = Some(drag);
                cx.notify();
            });
        }));
    }

    fn step(
        &mut self,
        phase: TouchPhase,
        area: Bounds<Pixels>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<Drag> {
        let drag = self.drag.as_mut()?;
        let target = drag.target(area, at);
        if phase == TouchPhase::Moved {
            if target != drag.to {
                drag.to = target;
                cx.notify();
            }
            return None;
        }
        let mut drag = self.drag.take()?;
        cx.notify();
        if phase == TouchPhase::Cancelled {
            return None;
        }
        // Coming back to the grip after a drag isn't a click.
        drag.to = if !drag.touch && !drag.moved {
            next_edge(drag.from)
        } else {
            target
        };
        (drag.to != drag.from).then_some(drag)
    }

    /// Keep receiving motion and release after the rail moves away from
    /// the original press. The area excludes headers, sidebars and tabs.
    pub(in crate::ui) fn region(
        dock: Entity<Self>,
        cx: &Context<CastleApp>,
        save: impl Fn(&mut CastleApp, Drag, &mut Context<CastleApp>) + 'static,
    ) -> Div {
        let app = cx.weak_entity();
        div()
            .absolute()
            .inset_0()
            .when(dock.read(cx).drag.is_some(), |layer| {
                layer.occlude().cursor(CursorStyle::ClosedHand)
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |area, (), window, cx| {
                        if dock.read(cx).room != area.size {
                            let measure = dock.clone();
                            cx.defer(move |cx| {
                                measure.update(cx, |state, cx| {
                                    state.room = area.size;
                                    cx.notify();
                                })
                            });
                        }
                        let commit = Rc::new(move |drag, cx: &mut gpui::App| {
                            let _ = app.update(cx, |app, cx| save(app, drag, cx));
                        });
                        let moves = dock.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if !phase.capture() || moves.read(cx).drag.is_none_or(|d| d.touch) {
                                return;
                            }
                            cx.stop_propagation();
                            let phase = if event.pressed_button == Some(MouseButton::Left) {
                                TouchPhase::Moved
                            } else {
                                TouchPhase::Cancelled
                            };
                            moves.update(cx, |state, cx| {
                                state.step(phase, area, event.position, cx)
                            });
                        });
                        let up = dock.clone();
                        let release = commit.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if !phase.capture()
                                || event.button != MouseButton::Left
                                || up.read(cx).drag.is_none_or(|d| d.touch)
                            {
                                return;
                            }
                            window.prevent_default();
                            cx.stop_propagation();
                            if let Some(drag) = up.update(cx, |state, cx| {
                                state.step(TouchPhase::Ended, area, event.position, cx)
                            }) {
                                release(drag, cx);
                            }
                        });
                        window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
                            if !phase.capture() || event.phase == TouchPhase::Started {
                                return;
                            }
                            let state = dock.read(cx);
                            if !state.drag.is_some_and(|d| d.touch) {
                                if state.hold.is_some()
                                    && (event.phase != TouchPhase::Moved
                                        || (event.position - event.start_position).magnitude()
                                            > f64::from(GestureTuning::default().touch_slop))
                                {
                                    dock.update(cx, |state, _| state.hold = None);
                                }
                                return; // A short tap still goes to its button.
                            }
                            cx.stop_propagation();
                            if let Some(drag) = dock.update(cx, |state, cx| {
                                state.hold = None;
                                state.step(event.phase, area, event.position, cx)
                            }) {
                                commit(drag, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
