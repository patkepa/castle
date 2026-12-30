//! A user-chosen color stays with an event across days and repeats.

use super::*;
use crate::ui::controls::color_button;
use CalendarEventColor::*;

pub(super) fn name(color: CalendarEventColor) -> &'static str {
    match color {
        Red => "Red",
        Amber => "Amber",
        Green => "Green",
        Blue => "Blue",
        Violet => "Violet",
    }
}

pub(super) fn ink(color: CalendarEventColor, on_white: bool) -> u32 {
    match color {
        Red => StatusTone::Danger,
        Amber => StatusTone::Waiting,
        Green => StatusTone::Success,
        Blue => StatusTone::Progress,
        Violet => StatusTone::Review,
    }
    .ink(on_white)
}

pub(super) fn mark(color: CalendarEventColor) -> Div {
    div()
        .flex_none()
        .size(px(9.))
        .rounded(px(2.))
        .bg(rgb(ink(color, false)))
}

impl CastleApp {
    pub(super) fn event_color_picker(
        &self,
        selected: Option<CalendarEventColor>,
        cx: &mut Context<Self>,
    ) -> Div {
        let choices = [
            None,
            Some(Red),
            Some(Amber),
            Some(Green),
            Some(Blue),
            Some(Violet),
        ];
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .children(choices.map(|choice| {
                let label = choice.map_or("Default", name);
                let id = format!("calendar-color-{}", label.to_ascii_lowercase());
                color_button(
                    id.into(),
                    label,
                    choice.map(|c| ink(c, false)),
                    choice == selected,
                    cx,
                )
                .size(self.metrics().task_relation_row)
                .flex_grow(1.)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.calendar.busy()
                        && let Some(form) = &mut this.calendar.form
                    {
                        form.fields.color = choice;
                        cx.notify();
                    }
                }))
            }))
    }
}
