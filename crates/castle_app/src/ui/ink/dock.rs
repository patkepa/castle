//! The floating pencil on notes and the calendar. Only the chosen edge is
//! saved. The drag belongs to the page and disappears when the page does.
use super::{Action, Tools, tools};
use crate::{theme::ACCENT, ui::CastleApp};
use castle_runtime::{DrawingEdge as Edge, UpdateViewPreference, ViewPreferences};
use gpui::{
    App, Bounds, Context, CursorStyle, Div, Entity, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Size, WeakEntity, Window, canvas, div, prelude::*, px, rgb,
};

#[derive(Clone, Copy)]
pub(in crate::ui) enum Page {
    Note,
    Calendar,
}

impl Page {
    pub(in crate::ui) fn settings(self, prefs: &ViewPreferences) -> (bool, Edge) {
        match self {
            Self::Note => (prefs.show_note_drawing_tools, prefs.note_drawing_edge),
            Self::Calendar => (
                prefs.show_calendar_drawing_tools,
                prefs.calendar_drawing_edge,
            ),
        }
    }

    pub(in crate::ui) fn toggle(self) -> UpdateViewPreference {
        match self {
            Self::Note => UpdateViewPreference::ToggleNoteDrawingTools,
            Self::Calendar => UpdateViewPreference::ToggleCalendarDrawingTools,
        }
    }

    pub(in crate::ui) fn move_to(self, edge: Edge) -> UpdateViewPreference {
        match self {
            Self::Note => UpdateViewPreference::NoteDrawingEdge(edge),
            Self::Calendar => UpdateViewPreference::CalendarDrawingEdge(edge),
        }
    }
}

pub(in crate::ui) fn next_edge(edge: Edge) -> Edge {
    match edge {
        Edge::Right => Edge::Bottom,
        Edge::Bottom => Edge::Left,
        Edge::Left => Edge::Top,
        Edge::Top => Edge::Right,
    }
}

#[derive(Default)]
struct Dock {
    room: Size<Pixels>,
    drag: Option<Drag>,
}

#[derive(Clone, Copy)]
struct Drag {
    start: Point<Pixels>,
    edge: Edge,
}

fn nearest_edge(area: Bounds<Pixels>, at: Point<Pixels>) -> Edge {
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

impl CastleApp {
    pub(in crate::ui) fn floating_ink_tools(
        &self,
        page: Page,
        tools: &Tools,
        window: &mut Window,
        cx: &mut Context<Self>,
        toggle: impl Fn(&(), &mut Window, &mut App) + 'static,
        act: impl Fn(Action, &mut Window, &mut App) + 'static,
    ) -> Option<Div> {
        let (visible, saved) = page.settings(self.library_state.preferences());
        if !visible {
            return None;
        }
        let (id, name) = match page {
            Page::Note => ("note-draw", "note-ink"),
            Page::Calendar => ("calendar-draw", "calendar-ink"),
        };
        let dock = window.use_keyed_state(name, cx, |_, _| Dock::default());
        let state = dock.read(cx);
        let edge = state.drag.map_or(saved, |drag| drag.edge);
        let horizontal = matches!(edge, Edge::Top | Edge::Bottom);
        let action = self.metrics().canvas_action;
        let size = action + px(8.);
        // Wrap the four tools to leave room for the palette and close
        // button. The margins, padding and dividers take another 50 px.
        let length = if horizontal {
            state.room.width
        } else {
            state.room.height
        };
        let along_edge = if length == px(0.) || length >= size * 6. + px(50.) {
            4
        } else if length >= size * 4. + px(50.) {
            2
        } else {
            1
        };
        let columns = if horizontal {
            along_edge
        } else {
            4 / along_edge
        };
        let button = tools::activate(
            tools::draw_button(id, tools.tool.is_some(), size),
            move |window, cx| toggle(&(), window, cx),
        );
        let (rail, palette) =
            tools::panels(tools, name, action, columns, horizontal, Some(button), act);
        let press = dock.clone();
        let rail = rail
            .debug_selector(move || name.into())
            .when(state.drag.is_some(), |rail| rail.border_color(rgb(ACCENT)))
            .capture_any_mouse_down(move |event, window, cx| {
                if event.button == MouseButton::Left && event.modifiers.alt {
                    // Claim the press before a tool or the page can use it.
                    window.prevent_default();
                    cx.stop_propagation();
                    press.update(cx, |state, cx| {
                        state.drag = Some(Drag {
                            start: event.position,
                            edge,
                        });
                        cx.notify();
                    });
                }
            });
        let area = div()
            .debug_selector(move || format!("{name}-area"))
            .absolute()
            .inset_0()
            .bottom(self.scroll_clearance())
            .when(matches!(page, Page::Calendar), |area| {
                self.clear_phone_orb(area)
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(14.));
        // The palette always opens towards the inside of the page.
        let area = match edge {
            Edge::Right => area.flex_row_reverse(),
            Edge::Left => area.flex_row(),
            Edge::Top => area.flex_col(),
            Edge::Bottom => area.flex_col_reverse(),
        };
        let dragging = state.drag.is_some();
        Some(
            area.child(rail)
                .children(palette)
                .when(dragging, |area| {
                    area.child(
                        div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .cursor(CursorStyle::ClosedHand),
                    )
                })
                .child(drag_region(page, saved, dock, cx.weak_entity())),
        )
    }
}

/// Use the actual page bounds, excluding sidebars, headers and phone tabs.
/// A drag keeps receiving the pointer after it leaves the original button.
fn drag_region(
    page: Page,
    saved: Edge,
    dock: Entity<Dock>,
    app: WeakEntity<CastleApp>,
) -> impl IntoElement {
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
            let moves = dock.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if !phase.capture() || moves.read(cx).drag.is_none() {
                    return;
                }
                cx.stop_propagation();
                moves.update(cx, |state, cx| {
                    let Some(drag) = &mut state.drag else { return };
                    if event.pressed_button != Some(MouseButton::Left) {
                        state.drag = None;
                        cx.notify();
                    } else {
                        let edge = nearest_edge(area, event.position);
                        if edge != drag.edge {
                            drag.edge = edge;
                            cx.notify();
                        }
                    }
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                let Some(drag) = dock.read(cx).drag else {
                    return;
                };
                window.prevent_default();
                cx.stop_propagation();
                dock.update(cx, |state, cx| {
                    state.drag = None;
                    cx.notify();
                });
                let edge = if (event.position - drag.start).magnitude() < 4. {
                    next_edge(saved)
                } else {
                    nearest_edge(area, event.position)
                };
                if edge != saved {
                    let _ = app.update(cx, |app, cx| app.update_preference(page.move_to(edge), cx));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
