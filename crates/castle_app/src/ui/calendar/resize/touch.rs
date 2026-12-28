//! A hold lifts an event without a click. Once lifted, its body and handles
//! can claim the next touch immediately, even after the first finger lifts.

use super::*;
use gpui::{
    App, HitboxBehavior, LongPressEvent, Point, TouchDragEvent, TouchPhase, Window, canvas,
};

impl CastleApp {
    pub(in crate::ui::calendar) fn touch_calendar_entry(
        &self,
        entry: AnyElement,
        item: Item<'_>,
        day: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.touch_selected(&item);
        let month = self.calendar.view == View::Month;
        // Keep the handles outside the clipped title, with room on both sides
        // of the boundary. Stagger them so a short event still has a body.
        let mut card = div().relative().w_full().child(entry).child(touch_target(
            cx,
            item,
            day,
            selected,
            Part::Body,
        ));
        if selected {
            card = card.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_sm()
                    .border_2()
                    .border_color(rgb(ACCENT_HOVER)),
            );
            for (part, visible) in [(Part::Start, item.starts_here), (Part::End, item.ends_here)] {
                if !visible {
                    continue;
                }
                let start = part == Part::Start;
                let id = if start {
                    "calendar-resize-start"
                } else {
                    "calendar-resize-end"
                };
                let mut handle = div().absolute().max_w(relative(0.38)).flex().items_center();
                if month {
                    handle = handle
                        .top_0()
                        .h_full()
                        .w(px(32.))
                        .px(px(3.))
                        .when(start, |h| h.left_0().justify_start())
                        .when(!start, |h| h.right_0().justify_end());
                } else {
                    handle = handle
                        .size(px(44.))
                        .when(start, |h| {
                            h.top(px(-22.)).right_0().pr(px(6.)).justify_end()
                        })
                        .when(!start, |h| {
                            h.bottom(px(-22.)).left_0().pl(px(6.)).justify_start()
                        });
                }
                let handle = handle
                    .child(
                        div()
                            .debug_selector(move || id.into())
                            .size(px(14.))
                            .rounded_full()
                            .border_2()
                            .border_color(rgb(CANVAS))
                            .bg(rgb(ACCENT_HOVER)),
                    )
                    .child(touch_target(cx, item, day, true, part));
                card = card.child(handle);
            }
        }
        card.into_any_element()
    }

    /// The original entry can disappear as the preview crosses into another
    /// day. Keep listening on the grid, including for a release outside it.
    pub(in crate::ui::calendar) fn event_touch_continuation(
        &self,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let app = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let step = move |phase, at, window: &mut Window, cx: &mut App| {
                    let state = &app.read(cx).calendar;
                    if phase == TouchPhase::Started
                        || state.touch_event.is_none()
                        || state.event_drag.is_none()
                        || state.busy()
                    {
                        return;
                    }
                    cx.stop_propagation();
                    app.update(cx, |this, cx| this.touch_event_step(phase, at, window, cx));
                };
                let hold = step.clone();
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    if phase.capture() {
                        hold(event.phase, event.position, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase.capture() {
                        step(event.phase, event.position, window, cx);
                    }
                });
            },
        )
        .absolute()
    }

    fn touch_event_step(
        &mut self,
        phase: TouchPhase,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let day = self.calendar_ink.day_at(self.calendar.view, at);
        if phase == TouchPhase::Cancelled || (phase == TouchPhase::Ended && day.is_none()) {
            self.cancel_calendar_selection(cx);
            return;
        }
        if let Some(day) = day {
            self.update_event_drag(day, at.y, cx);
            if phase == TouchPhase::Ended {
                self.finish_event_drag(window, cx);
                return;
            }
        }
        if self.calendar.view != View::Month
            && let Some(drag) = &mut self.calendar.event_drag
            && drag.moved
            && drag.scroll_at.replace(at).is_none()
        {
            self.scroll_event_on_next_frame(window, cx);
        }
    }

    /// Let a stationary finger at the edge reach offscreen hours. The drag
    /// owns the pending position, so dropping or cancelling stops the loop.
    fn scroll_event_on_next_frame(&self, window: &mut Window, cx: &Context<Self>) {
        let last = cx.background_executor().now();
        cx.on_next_frame(window, move |this, window, cx| {
            let Some(at) = this
                .calendar
                .event_drag
                .as_mut()
                .and_then(|d| d.scroll_at.take())
            else {
                return;
            };
            if this.calendar.busy() || this.calendar_ink.day_at(this.calendar.view, at).is_none() {
                return;
            }
            let scroll = &this.calendar.time_scroll;
            let bounds = scroll.bounds();
            let top = at.y - bounds.top();
            let bottom = bounds.bottom() - this.scroll_clearance() - at.y;
            let edge = |distance: Pixels| (1. - f32::from(distance) / 44.).clamp(0., 1.);
            let speed = (edge(top) - edge(bottom)) * HOUR_HEIGHT * 4.;
            let seconds = (cx.background_executor().now() - last)
                .as_secs_f32()
                .min(0.05);
            let offset = scroll.offset();
            let y = (offset.y + px(speed * seconds)).clamp(-scroll.max_offset().y, px(0.));
            if offset.y != y {
                scroll.set_offset(point(offset.x, y));
                this.touch_event_step(TouchPhase::Moved, at, window, cx);
                cx.notify();
            }
        });
    }
}

fn touch_target(
    cx: &Context<CastleApp>,
    item: Item<'_>,
    day: NaiveDate,
    selected: bool,
    part: Part,
) -> impl IntoElement + use<> {
    let app = cx.entity();
    let note = item.note_id.to_owned();
    let (start, end) = (item.starts_here, item.ends_here);
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hit, window, _| {
            let begin = move |at: Point<Pixels>, window: &mut Window, cx: &mut App| {
                if !hit.is_hovered(window) || window.default_prevented() || cx.has_active_drag() {
                    return;
                }
                app.update(cx, |this, cx| {
                    if this.calendar.selection.is_some() || this.calendar.event_drag.is_some() {
                        return;
                    }
                    // A hold directly on a timed edge can resize in one gesture.
                    let edge = (bounds.size.height / 4.).min(px(14.));
                    let part = if part != Part::Body || this.calendar.view == View::Month {
                        part
                    } else if start && at.y < bounds.top() + edge {
                        Part::Start
                    } else if end && at.y > bounds.bottom() - edge {
                        Part::End
                    } else {
                        Part::Body
                    };
                    if this.begin_event_drag(&note, part, day, at.y, cx) {
                        this.calendar.touch_event = Some(note.clone());
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
            };
            if selected {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase.bubble() && event.phase == TouchPhase::Started {
                        begin(event.start_position, window, cx);
                    }
                });
            } else {
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    if phase.bubble() && event.phase == TouchPhase::Started {
                        begin(event.start_position, window, cx);
                    }
                });
            }
        },
    )
    .absolute()
    .inset_0()
}
