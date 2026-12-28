//! A page owns one dock. Moving either toolbar previews the same exchange
//! of edges that will be saved on release.
use super::{Edge, next_edge};
use crate::{theme::ACCENT, ui::CastleApp};
use gpui::{
    Bounds, Context, CursorStyle, Div, Entity, GestureTuning, HitboxBehavior, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Size, Task, TouchDragEvent, TouchPhase, Window,
    canvas, div, prelude::*, rgb,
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
    /// The other rail's original bounds, before either preview moved.
    occupied: Option<(Edge, Bounds<Pixels>)>,
}

impl Drag {
    pub(in crate::ui) fn destination(self, edge: Edge) -> Edge {
        if edge == self.from {
            self.to
        } else if edge == self.to {
            self.from
        } else {
            edge
        }
    }

    fn target(self, area: Bounds<Pixels>, at: Point<Pixels>) -> Edge {
        let slop = if self.touch {
            f64::from(GestureTuning::default().touch_slop)
        } else {
            4.
        };
        if (at - self.start).magnitude() < slop {
            return self.from;
        }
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

    pub(in crate::ui) fn rail(
        dock: &Entity<Self>,
        rail: Div,
        from: Edge,
        occupied: Option<(Edge, Bounds<Pixels>)>,
        app: &CastleApp,
        cx: &Context<CastleApp>,
    ) -> Div {
        let mouse = dock.clone();
        let touch = dock.clone();
        let drag = move |start, touch| Drag {
            start,
            from,
            to: from,
            touch,
            occupied,
        };
        rail.when(dock.read(cx).drag.is_some_and(|d| d.from == from), |rail| {
            rail.border_color(rgb(ACCENT))
        })
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button == MouseButton::Left && event.modifiers.alt {
                window.prevent_default();
                cx.stop_propagation();
                mouse.update(cx, |state, cx| {
                    state.hold = None;
                    state.drag = Some(drag(event.position, false));
                    cx.notify();
                });
            }
        })
        .when(app.policy().hold_to_move_tools, |rail| {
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
                            let drag = drag(event.start_position, true);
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
        drag.to = if !drag.touch && (at - drag.start).magnitude() < 4. {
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
