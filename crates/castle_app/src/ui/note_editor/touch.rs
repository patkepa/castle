//! GPUI resolves ordinary taps (including double taps) and scrolls. Claim
//! only a drag starting on a selection handle, or a recognized long press.

use castle_runtime::{Position, Selection};
use gpui::{
    Bounds, Context, DispatchPhase, Entity, Hitbox, LongPressEvent, Pixels, Point, TouchDragEvent,
    TouchPhase, Window, fill, point, px, rgb, size,
};
use gpui_kit::base::text::editor_host::Caret;

use super::{FormFactor, NoteEditor};
use crate::ui::brick::WHITE;

mod keyboard;

type PointPx = Point<Pixels>;

#[derive(Clone, Copy)]
enum Gesture {
    /// A hold in text moves a single insertion point. A handle moves one
    /// end of a selection and leaves the other end fixed, even if they cross.
    Caret,
    Handle {
        fixed: Position,
        offset: PointPx,
    },
    Link,
}

pub(super) struct Touch {
    pub(super) virtual_input: bool,
    pub(super) content_changed: bool,
    formatting: bool,
    last_selection: Option<Selection>,
    viewport: Option<Bounds<Pixels>>,
    gesture: Option<Gesture>,
    pointer: Option<PointPx>,
}

impl Default for Touch {
    fn default() -> Self {
        Self {
            virtual_input: FormFactor::current().policy().requests_virtual_keyboard,
            content_changed: false,
            formatting: false,
            last_selection: None,
            viewport: None,
            gesture: None,
            pointer: None,
        }
    }
}

impl Touch {
    pub(super) fn cancel(&mut self) {
        self.gesture = None;
        self.pointer = None;
    }

    pub(super) fn dragging(&self) -> bool {
        matches!(self.gesture, Some(Gesture::Caret | Gesture::Handle { .. }))
    }

    pub(super) fn pointer(&self) -> Option<PointPx> {
        self.pointer
    }
}

struct Handle {
    stem: Bounds<Pixels>,
    knob: PointPx,
    fixed: Position,
}

impl NoteEditor {
    pub(super) fn update_input(&mut self, window: &Window) {
        if !self.focus.is_focused(window) {
            if self.touch.dragging() {
                self.touch.cancel();
            }
            self.touch.last_selection = None;
            self.touch.formatting = false;
            return;
        }
        let selection = self.state.selection();
        let previous = self.touch.last_selection.replace(selection);
        let changed_leaf = previous.is_some_and(|last| {
            (last.head.block, last.head.cell) != (selection.head.block, selection.head.cell)
        });
        if std::mem::take(&mut self.touch.content_changed) || changed_leaf {
            window.notify_text_input_changed(&self.focus);
        } else if previous != Some(selection) {
            window.notify_text_selection_changed(&self.focus);
        }
    }

    pub(super) fn resize_body(&mut self, viewport: Bounds<Pixels>, window: &Window) {
        // The shell already subtracts the IME inset. The list also loses
        // the height of the accessory bar when the software keyboard opens.
        if self.touch.viewport.replace(viewport).is_some_and(|last| {
            viewport.size.height < last.size.height || viewport.size.width != last.size.width
        }) && self.focus.is_focused(window)
            && !self.touch.dragging()
        {
            self.reveal = 3;
        }
    }

    fn handles(&self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Handle> {
        if !self.touch.virtual_input
            || !self.focus.is_focused(window)
            || self.state.selection().is_caret()
            || self.composing.is_some()
            || self.find.open()
            || self.menu.is_some()
        {
            return vec![];
        }
        let (start, end) = self.state.range();
        [(start, end, true), (end, start, false)]
            .into_iter()
            .filter_map(|(at, fixed, left)| {
                let layout = self.geometry_of(at)?;
                let caret = if left {
                    Caret::new(at.offset)
                } else {
                    Caret::upstream(at.offset)
                };
                let mut origin = layout.position_for_caret(caret);
                origin.y += (layout.line_height() - layout.caret_height()) / 2.;
                let stem = Bounds::new(
                    origin - point(px(1.), px(0.)),
                    size(px(2.), layout.caret_height()),
                );
                if !bounds.intersects(&stem) {
                    return None;
                }
                let y = if left {
                    stem.top() - px(3.)
                } else {
                    stem.bottom() + px(3.)
                };
                let knob = point(
                    origin.x,
                    y.clamp(
                        bounds.top() + px(5.),
                        (bounds.bottom() - px(5.)).max(bounds.top() + px(5.)),
                    ),
                );
                Some(Handle {
                    stem: stem.intersect(&bounds),
                    knob,
                    fixed,
                })
            })
            .collect()
    }

    pub(super) fn paint_touch_handles(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let radius = px(5.);
        for handle in self.handles(bounds, window) {
            let circle = Bounds::new(
                handle.knob - point(radius, radius),
                size(radius * 2., radius * 2.),
            );
            window.paint_quad(fill(handle.stem, rgb(WHITE)));
            window.paint_quad(fill(circle, rgb(WHITE)).corner_radii(radius));
        }
    }

    pub(super) fn listen_touch(view: Entity<Self>, hit: Hitbox, window: &mut Window) {
        let handles = view.clone();
        let area = hit.clone();
        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if event.phase == TouchPhase::Started {
                if window.default_prevented() || !area.is_hovered(window) {
                    return;
                }
                let at = event.start_position;
                let Some(handle) = handles
                    .read(cx)
                    .handles(area.bounds, window)
                    .into_iter()
                    .filter_map(|handle| {
                        let distance = (handle.knob - at).magnitude();
                        (distance <= 22.).then_some((distance, handle))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, handle)| handle)
                else {
                    return;
                };
                window.prevent_default();
                handles.update(cx, |view, cx| {
                    view.touch.gesture = Some(Gesture::Handle {
                        fixed: handle.fixed,
                        offset: handle.stem.center() - at,
                    });
                    cx.notify();
                });
            } else if matches!(handles.read(cx).touch.gesture, Some(Gesture::Handle { .. })) {
                handles.update(cx, |view, cx| {
                    view.touch_step(event.phase, event.position, cx)
                });
            } else {
                return;
            }
            cx.stop_propagation();
        });
        window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if event.phase == TouchPhase::Started {
                if window.default_prevented() || !hit.is_hovered(window) {
                    return;
                }
                let claimed = view.update(cx, |view, cx| {
                    view.begin_hold(event.start_position, hit.bounds, window, cx)
                });
                if !claimed {
                    return;
                }
                window.prevent_default();
            } else if matches!(
                view.read(cx).touch.gesture,
                Some(Gesture::Link | Gesture::Caret)
            ) {
                view.update(cx, |view, cx| {
                    view.touch_step(event.phase, event.position, cx)
                });
            } else {
                return;
            }
            cx.stop_propagation();
        });
    }

    fn begin_hold(
        &mut self,
        at: PointPx,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.form.is_some()
            || self
                .list
                .bounds_for_item(0)
                .is_some_and(|header| at.y < header.bottom())
            || self
                .hit(at)
                .and_then(|hit| self.geometry_of(hit.position))
                .is_none_or(|g| !g.bounds().contains(&at))
        {
            return false;
        }
        self.menu = None;
        self.stop_composing();
        if self.hold_link(at, bounds, cx) {
            self.touch.gesture = Some(Gesture::Link);
        } else {
            self.touch.virtual_input = true;
            self.touch.gesture = Some(Gesture::Caret);
            window.focus(&self.focus, cx);
            window.request_virtual_keyboard();
            self.move_touch(at, cx);
        }
        true
    }

    fn touch_step(&mut self, phase: TouchPhase, position: PointPx, cx: &mut Context<Self>) {
        if phase == TouchPhase::Cancelled && matches!(self.touch.gesture, Some(Gesture::Link)) {
            self.hover = Default::default();
        }
        if phase == TouchPhase::Moved || phase == TouchPhase::Ended {
            let at = match self.touch.gesture {
                Some(Gesture::Handle { offset, .. }) => Some(position + offset),
                Some(Gesture::Caret) => Some(position),
                _ => None,
            };
            if let Some(at) = at {
                self.touch.pointer = Some(at);
                self.move_touch(at, cx);
            }
        }
        if matches!(phase, TouchPhase::Cancelled | TouchPhase::Ended) {
            if self.touch.dragging() {
                self.reveal = 3;
            }
            self.touch.cancel();
            cx.notify();
        }
    }

    pub(super) fn move_touch(&mut self, at: PointPx, cx: &mut Context<Self>) {
        let Some(hit) = self.hit(at) else {
            return;
        };
        let anchor = match self.touch.gesture {
            Some(Gesture::Handle { fixed, .. }) => fixed,
            Some(Gesture::Caret) => hit.position,
            _ => return,
        };
        self.state.select(Selection {
            anchor,
            head: hit.position,
        });
        self.upstream = hit.upstream;
        self.goal_x = None;
        self.dismissed = None;
        cx.notify();
    }
}
