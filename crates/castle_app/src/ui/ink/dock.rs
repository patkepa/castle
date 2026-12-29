//! The floating pencil on notes and the calendar. Only the chosen edge is
//! saved. The drag belongs to the page and disappears when the page does.
mod drag;
use super::{Action, Tools, tools};
use crate::ui::CastleApp;
use castle_runtime::{DrawingEdge as Edge, UpdateViewPreference, ViewPreferences};
pub(in crate::ui) use drag::Dock;
use gpui::{App, Context, Div, Pixels, Window, div, prelude::*, px};

const MARGIN: Pixels = px(14.);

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

impl CastleApp {
    /// Keep small targets clear of the pencil even when the tools are closed.
    pub(in crate::ui) fn beside_ink_tools(&self, page: Page, body: Div) -> Div {
        let (visible, edge) = page.settings(self.library_state.preferences());
        if !visible {
            return body;
        }
        // One button, the panel's padding and the margin at the edge.
        let inset = self.ink_button_size() + px(8.) + MARGIN;
        match edge {
            Edge::Left => body.ml(inset),
            Edge::Right => body.mr(inset),
            Edge::Top => body.mt(inset),
            Edge::Bottom => body.mb(inset),
        }
    }

    fn ink_button_size(&self) -> Pixels {
        self.metrics().canvas_action + px(8.)
    }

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
        let dock = window.use_keyed_state(name, cx, Dock::new);
        let state = dock.read(cx);
        let edge = state.edge(saved);
        let horizontal = matches!(edge, Edge::Top | Edge::Bottom);
        let action = self.metrics().canvas_action;
        let size = self.ink_button_size();
        // Wrap the four tools to leave room for color, size and the close
        // button. The margins, padding and dividers take another 50 px.
        let length = if horizontal {
            state.room.width
        } else {
            state.room.height
        };
        let along_edge = if length == px(0.) || length >= size * 7. + px(50.) {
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
            tools::draw_button(
                id,
                tools.tool.is_some(),
                size,
                self.policy().hold_to_move_tools,
            ),
            move |window, cx| toggle(&(), window, cx),
        );
        let bar = tools::Toolbar::new(tools, name, action, act);
        let rail = bar.rail(columns, horizontal, Some(button));
        let mut room = state.room - gpui::size(MARGIN * 2., MARGIN * 2.);
        let inset = size * (4 / along_edge) as f32 + px(16.);
        if horizontal {
            room.height -= inset;
        } else {
            room.width -= inset;
        }
        let palette = bar.settings(
            room,
            &self.library_state.preferences().saved_drawing_colors,
            cx,
        );
        let rail = Dock::rail(
            &dock,
            rail.debug_selector(move || name.into()),
            saved,
            None,
            self,
            cx,
        );
        let area = div()
            .debug_selector(move || format!("{name}-area"))
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(MARGIN);
        // The palette always opens towards the inside of the page.
        let area = match edge {
            Edge::Right => area.flex_row_reverse(),
            Edge::Left => area.flex_row(),
            Edge::Top => area.flex_col(),
            Edge::Bottom => area.flex_col_reverse(),
        };
        Some(area.child(rail).children(palette).child(Dock::region(
            dock,
            cx,
            move |app, drag, cx| {
                app.update_preference(page.move_to(drag.destination(saved)), cx);
            },
        )))
    }
}
