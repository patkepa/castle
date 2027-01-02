//! Keep the event editor out of the grid's layout. Measure the visible entry
//! before positioning the editor, including after scrolling or resizing.

use std::{cell::Cell, rc::Rc};

use gpui::{Anchor, AvailableSpace, Bounds, Role, canvas};
use gpui_kit::base::{Placement, Positioner};

use super::*;
use crate::ui::panel::afloat;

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
        let label = if self.calendar.form.is_none() {
            "Event details"
        } else if self.calendar.selected_event.is_some() {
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
    let width = space.size.width.min(px(form::FORM_WIDTH));
    let height = space.size.height.min(px(540.));
    // Keep the last anchor while the date or time is partially typed.
    // A link or toolbar action may have no visible entry to point at.
    let entry = target.filter(|rect| rect.intersects(&space));
    let position = match entry {
        Some(rect) => Positioner::side(rect)
            .placement(Placement::Right)
            .offset(px(GAP * 3.)),
        None => Positioner::corner(
            Anchor::TopCenter,
            space.center() - point(px(0.), height / 2.),
        ),
    };
    let surface = afloat(div())
        .id("calendar-event-popover")
        .debug_selector(|| "calendar-event-popover".into())
        .role(Role::Dialog)
        .aria_label(label)
        .tab_group()
        .w(width)
        .child(panel.w_full().max_h(height));
    position.boundary(space).occlude().child(surface)
}
