//! One visibility control, either a full sidebar row or the eye beside a
//! connection checkbox. Both use the same per-project setting.
use super::{source::Calendar, *};
use crate::ui::{controls::stone_button, icons::glyph, sidebar::sidebar_label};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Surface {
    Sidebar,
    Picker,
}

impl CastleApp {
    pub(in crate::ui::calendar) fn calendar_visibility_list(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let state = &self.connections;
        if state.choices.connected.is_empty() || state.catalog.access != Access::Granted {
            return None;
        }
        let calendars = state
            .catalog
            .calendars
            .iter()
            .filter(|calendar| state.choices.connected.contains(&calendar.id));
        let mut rows = calendars.enumerate().peekable();
        rows.peek()?;
        let mut list = div().child(sidebar_label("Calendars"));
        for (index, calendar) in rows {
            list = list.child(self.visibility_button(calendar, Surface::Sidebar, index, cx));
        }
        Some(list)
    }

    pub(super) fn visibility_button(
        &self,
        calendar: &Calendar,
        surface: Surface,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Button {
        let visible = self.connections.choices.shows(&calendar.id);
        let id = calendar.id.clone();
        let action = if visible { "Hide" } else { "Show" };
        let name = calendar.name();
        let scope = match surface {
            Surface::Sidebar => "calendar-sidebar-visibility",
            Surface::Picker => "calendar-picker-visibility",
        };
        let button = stone_button(format!("{scope}-{id}"), cx)
            .debug_selector(move || format!("{scope}-{index}"))
            .toggled(visible)
            .accessibility_label(format!("{action} {name}, {}", color::name(calendar.color)))
            .tooltip(format!("{action} {name}"))
            .on_click(cx.listener(move |app, _, _, cx| app.toggle_calendar_visibility(&id, cx)));
        let button = match surface {
            Surface::Picker => button.p_0().size(self.metrics().course),
            Surface::Sidebar => button
                .w_full()
                .h(self.metrics().sidebar_row)
                .px(px(10.))
                .gap(px(9.))
                .child(color::mark(calendar.color))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_color(rgb(if visible { TEXT } else { MUTED }))
                        .child(calendar.title.clone()),
                ),
        };
        button.child(glyph(
            if visible { "eye" } else { "eye-off" },
            16.,
            if visible { QUIET } else { MUTED },
        ))
    }
}
