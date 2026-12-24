//! Keep the event editor out of the grid's layout. Measure the visible entry
//! before positioning the editor, including after scrolling or resizing.

use std::{cell::Cell, rc::Rc};

use gpui::{Anchor, AvailableSpace, Bounds, PathBuilder, Role, Window, canvas};
use gpui_kit::base::{Placement, Positioner};

use super::*;

pub(super) struct EventAnchor {
    pub(super) day: NaiveDate,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EventAnchor {
    pub(super) fn new(day: NaiveDate) -> Self {
        Self {
            day,
            bounds: Rc::default(),
        }
    }

    pub(super) fn measure(&self) -> impl IntoElement + use<> {
        let target = self.bounds.clone();
        canvas(
            move |bounds, window, _| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                if !visible.is_empty() {
                    target.set(Some(visible));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

impl CalendarState {
    pub(super) fn uses_popover(&self) -> bool {
        matches!(self.view, View::Week | View::Month)
    }
}

impl CastleApp {
    pub(super) fn event_popover(&self, panel: Stateful<Div>, cx: &mut Context<Self>) -> Div {
        let target = self.calendar.popover.bounds.clone();
        let label = if self.calendar.selected_event.is_some() {
            "Edit event"
        } else {
            "New event"
        };
        // Catch outside presses before they can start another event.
        div()
            .absolute()
            .inset_0()
            .child(div().absolute().inset_0().occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_calendar_details(window, cx);
                }),
            ))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let mut popup =
                            positioned_panel(bounds, target.get(), panel, label).into_any_element();
                        popup.prepaint_as_root(
                            Default::default(),
                            AvailableSpace::min_size(),
                            window,
                            cx,
                        );
                        popup
                    },
                    |_, mut popup, window, cx| popup.paint(window, cx),
                )
                .absolute()
                .inset_0(),
            )
    }
}

fn positioned_panel(
    bounds: Bounds<Pixels>,
    target: Option<Bounds<Pixels>>,
    panel: Stateful<Div>,
    label: &'static str,
) -> Positioner {
    let space = bounds.inset(px(10.));
    let width = space.size.width.min(px(356.));
    let height = space.size.height.min(px(568.));
    // Keep the last anchor while the date or time is partially typed.
    // A link or toolbar action may have no visible entry to point at.
    let entry = target.filter(|rect| rect.intersects(&space));
    let position = match entry {
        Some(rect) => Positioner::side(rect)
            .placement(Placement::Right)
            .offset(px(14.)),
        None => Positioner::corner(
            Anchor::TopCenter,
            space.center() - point(px(0.), height / 2.),
        ),
    };
    let surface = div()
        .id("calendar-event-popover")
        .debug_selector(|| "calendar-event-popover".into())
        .role(Role::Dialog)
        .aria_label(label)
        .tab_group()
        .w(width)
        .h(height)
        .rounded_xl()
        .shadow_lg()
        .child(
            panel
                .size_full()
                .border_1()
                .border_color(rgb(LINE))
                .rounded_xl()
                .overflow_hidden()
                .bg(rgb(RAISED)),
        )
        .when_some(entry, |surface, rect| {
            surface.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_arrow(bounds, rect, window),
                )
                .absolute()
                .inset_0(),
            )
        });
    position.boundary(space).occlude().child(surface)
}

fn paint_arrow(panel: Bounds<Pixels>, entry: Bounds<Pixels>, window: &mut Window) {
    let (x, direction) = if panel.left() >= entry.right() + px(10.) {
        (panel.left() + px(1.), -1.)
    } else if panel.right() <= entry.left() - px(10.) {
        (panel.right() - px(1.), 1.)
    } else {
        return;
    };
    let inset = px(24.).min(panel.size.height / 2.);
    let y = entry
        .center()
        .y
        .clamp(panel.top() + inset, panel.bottom() - inset);
    for (mut path, color) in [
        (PathBuilder::fill(), RAISED),
        (PathBuilder::stroke(px(1.)), LINE),
    ] {
        path.move_to(point(x, y - px(10.)));
        path.line_to(point(x + px(11. * direction), y));
        path.line_to(point(x, y + px(10.)));
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(color));
        }
    }
}
