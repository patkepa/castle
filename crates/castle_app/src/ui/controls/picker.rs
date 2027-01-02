//! A field opens one temporary editor. Only a choice changes the form, so
//! opening, paging through a month, or dismissing cannot dirty a draft.
use std::rc::Rc;

use chrono::{Datelike, Local, NaiveDate};
use gpui::{
    App, Context, Div, ElementId, FocusHandle, Focusable, IntoElement, KeyDownEvent, Pixels,
    RenderOnce, SharedString, Window, div, prelude::*, px, rgb,
};
use gpui_kit::base::{
    Calendar, CalendarEvent, CalendarItemKind, CalendarState, Date, Popover, PopoverState,
    TimeField, TimeFieldState,
};
use jiff::civil::Time;

use super::{brick, compact_button, icon, stone_button};
use crate::ui::elastic::ElasticScrollExt;
use crate::{
    theme::*,
    ui::{form_factor::Metrics, panel::afloat},
};

type Pick = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
enum Kind {
    Date,
    Time,
}

pub(in crate::ui) struct Picker {
    kind: Kind,
    id: SharedString,
    label: SharedString,
    value: String,
    initial: Option<String>,
    placeholder: &'static str,
    required: bool,
    icon_only: bool,
    focus: Option<FocusHandle>,
}

impl Picker {
    pub(in crate::ui) fn date(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
    ) -> Self {
        Self {
            kind: Kind::Date,
            id: id.into(),
            label: label.into(),
            value: value.to_owned(),
            initial: None,
            placeholder: "Set date",
            required: false,
            icon_only: false,
            focus: None,
        }
    }

    pub(in crate::ui) fn time(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
    ) -> Self {
        Self {
            kind: Kind::Time,
            placeholder: "Set time",
            ..Self::date(id, label, value)
        }
    }

    pub(in crate::ui) fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub(in crate::ui) fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = placeholder;
        self
    }

    /// Where to start choosing when the field is empty. The form keeps its
    /// empty value until the user actually chooses a day or confirms the time.
    pub(in crate::ui) fn starting_at(mut self, value: &str) -> Self {
        self.initial = Some(value.to_owned());
        self
    }

    pub(in crate::ui) fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }

    pub(in crate::ui) fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub(in crate::ui) fn on_pick(
        self,
        metrics: &'static Metrics,
        select: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Popover {
        let Self {
            kind,
            id,
            label,
            value,
            initial,
            placeholder,
            required,
            icon_only,
            focus,
        } = self;
        let height = metrics.task_relation_row;
        let display = match kind {
            Kind::Date => value
                .parse::<NaiveDate>()
                .ok()
                .map(|day| day.format("%-d %b %Y").to_string()),
            Kind::Time => None,
        }
        .unwrap_or_else(|| {
            if value.is_empty() {
                placeholder.into()
            } else {
                value.clone()
            }
        });
        let name = match kind {
            Kind::Date => "calendar",
            Kind::Time => "time",
        };
        let empty = value.is_empty();
        let raw = value.clone();
        Popover::new(SharedString::from(format!("{id}-picker")))
            .w_full()
            .offset(px(brick::GAP * 2.))
            .trigger_with(move |open, _, _| {
                let selector = id.clone();
                gpui_kit::base::Button::new(id)
                    .debug_selector(move || selector.to_string())
                    .tab_stop(true)
                    .when_some(focus, |button, focus| button.track_focus(&focus))
                    .aria_expanded(open)
                    .accessibility_label(label)
                    .aria_value(raw)
                    .rounded(brick::CORNER)
                    .hover(|button| button.bg(rgb(BUTTON)))
                    .focus_visible(|button| button.shadow(super::focus_ring()))
                    .cursor_pointer()
                    .h(height)
                    .w_full()
                    .p_0()
                    .bg(rgb(if open { BUTTON } else { FIELD }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(7.))
                            .when(!icon_only, |row| row.px(px(8.)))
                            .child(icon(name, 16, QUIET))
                            .when(!icon_only, |row| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .figures()
                                        .text_size(px(UI_SIZE))
                                        .text_color(rgb(if empty { QUIET } else { TEXT }))
                                        .child(display),
                                )
                            }),
                    )
                    .into_any_element()
            })
            .content(move |_, window, cx| {
                let popup = cx.weak_entity();
                let pick: Pick = Rc::new(move |text, window, cx| {
                    let _ = popup.update(cx, |popup, cx| popup.dismiss(window, cx));
                    select(text, window, cx);
                });
                let row = metrics.menu_row;
                let width = match kind {
                    Kind::Date => row * 7. + px(12.),
                    Kind::Time => px(246.),
                };
                let start = if empty {
                    initial.as_deref().unwrap_or("")
                } else {
                    &value
                };
                let body = match kind {
                    Kind::Date => date_panel(start, required, row, &pick, cx),
                    Kind::Time => time_panel(start, required, row, &pick, window, cx),
                };
                let viewport = window.viewport_size();
                let inset = px(6.);
                afloat(div())
                    .id("field-options")
                    .debug_selector(|| "field-options".into())
                    .w(width.min(viewport.width - px(16.)))
                    .p(inset)
                    .text_size(px(UI_SIZE))
                    .line_height(px(UI_LINE))
                    .text_color(rgb(TEXT))
                    .child(
                        div()
                            .id("field-options-scroll")
                            .max_h(viewport.height - px(24.) - inset * 2.)
                            .child(body)
                            .elastic_scroll(),
                    )
            })
    }
}

/// The same month can sit directly in a form, without an extra trigger.
#[derive(IntoElement)]
pub(in crate::ui) struct MonthPicker {
    id: ElementId,
    value: String,
    row: Pixels,
    pick: Pick,
    focus: bool,
}

impl MonthPicker {
    pub(in crate::ui) fn inline(
        id: impl Into<ElementId>,
        value: &str,
        row: Pixels,
        pick: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            value: value.to_owned(),
            row,
            pick: Rc::new(pick),
            focus: false,
        }
    }
}

impl RenderOnce for MonthPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let today = Local::now().date_naive();
        let calendar = window.use_keyed_state(self.id, cx, |window, cx| {
            let mut state = CalendarState::new(window, cx);
            state.apply_date(Date::Single(self.value.parse().ok()));
            let select = self.pick;
            window
                .subscribe(
                    &cx.entity(),
                    cx,
                    move |_, event: &CalendarEvent, window, cx| {
                        if let CalendarEvent::Selected(Date::Single(Some(day))) = event {
                            select(&day.to_string(), window, cx);
                        }
                    },
                )
                .detach();
            if self.focus {
                let focus = state.focus_handle.clone();
                window.defer(cx, move |window, cx| focus.focus(window, cx));
            }
            // Include birthdays well before Kit's default 50-year window.
            state.year_range((today.year() - 150, today.year() + 101))
        });
        month_grid(&calendar, self.row)
    }
}

fn date_panel(
    value: &str,
    required: bool,
    row: Pixels,
    pick: &Pick,
    cx: &mut Context<PopoverState>,
) -> Div {
    let day = pick.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(MonthPicker {
            id: ("month", cx.entity_id()).into(),
            value: value.to_owned(),
            row,
            pick: pick.clone(),
            focus: true,
        })
        .child(
            footer(required, row, pick).child(
                compact_button("picker-today", "Today", false)
                    .h(row)
                    .on_click(move |_, window, cx| {
                        day(&Local::now().date_naive().to_string(), window, cx)
                    }),
            ),
        )
}

/// Highlight the day reached with the arrow keys. This changes only the
/// temporary calendar selection. Enter or a click commits it to the form.
pub(in crate::ui) fn month_grid(calendar: &gpui::Entity<CalendarState>, row: Pixels) -> Div {
    let cursor = calendar.clone();
    div()
        .key_context("CastleDatePicker")
        .capture_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            if key.is_ime_in_progress()
                || key.modifiers.modified()
                || !cursor.read(cx).view().is_day()
            {
                return;
            }
            let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
            let days = match key.key.as_str() {
                "left" => {
                    if rtl {
                        1
                    } else {
                        -1
                    }
                }
                "right" => {
                    if rtl {
                        -1
                    } else {
                        1
                    }
                }
                "up" => -7,
                "down" => 7,
                _ => return,
            };
            window.prevent_default();
            cx.stop_propagation();
            cursor.update(cx, |state, cx| {
                let mut day = state.date().start().unwrap_or_else(|| state.today());
                let (year, month) = state.offset_year_month(0);
                if i32::from(day.year()) != year || day.month() as u32 != month {
                    let Ok(first) = jiff::civil::Date::new(year as i16, month as i8, 1) else {
                        return;
                    };
                    day = first;
                }
                if let Ok(next) = day.checked_add(jiff::Span::new().days(days)) {
                    state.set_date(Date::Single(Some(next)), window, cx);
                }
            });
        })
        .child(calendar_view(calendar, row))
}

fn calendar_view(calendar: &gpui::Entity<CalendarState>, row: Pixels) -> Calendar {
    use CalendarItemKind::*;
    Calendar::new("field-calendar", calendar)
        .first_day_of_week(jiff::civil::Weekday::Monday)
        .label(|kind, number| match kind {
            Previous => "Previous".into(),
            Next => "Next".into(),
            Month => chrono::Month::try_from(number as u8)
                .expect("calendar month")
                .name()[..3]
                .to_owned()
                .into(),
            MonthToggle => chrono::Month::try_from(number as u8)
                .expect("calendar month")
                .name()
                .into(),
            Weekday => ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"][number as usize].into(),
            _ => number.to_string().into(),
        })
        .item(move |item, state, window, _| {
            let kind = state.kind();
            let cell = row.min((window.viewport_size().width - px(28.)) / 7.);
            item.flex()
                .items_center()
                .justify_center()
                .h(row)
                .rounded(brick::CORNER)
                .figures()
                .text_color(rgb(if state.is_muted() { MUTED } else { TEXT }))
                .when(matches!(kind, Weekday | Day | Previous | Next), |item| {
                    item.w(cell)
                })
                .when(kind == Weekday, |item| item.h(px(24.)).text_xs())
                .when(matches!(kind, MonthToggle | YearToggle), |item| item.px_2())
                .when(matches!(kind, Previous | Next), |item| {
                    item.clear_children().child(icon(
                        if kind == Previous {
                            "chevron-left"
                        } else {
                            "chevron-right"
                        },
                        16,
                        QUIET,
                    ))
                })
                .when(!state.is_disabled(), |item| {
                    item.role(gpui::Role::Button)
                        .cursor_pointer()
                        .hover(|item| item.bg(rgb(BUTTON_HOVER)))
                })
                .when(state.is_today(), |item| {
                    item.border_1().border_color(rgb(MUTED))
                })
                .when(state.is_active(), |item| {
                    item.bg(rgb(BUTTON_HOVER))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .aria_selected(true)
                })
                .into_any_element()
        })
}

fn footer(required: bool, row: Pixels, pick: &Pick) -> Div {
    let clear = pick.clone();
    div()
        .flex()
        .items_center()
        .when(!required, |footer| {
            footer.child(
                compact_button("picker-clear", "Clear", false)
                    .h(row)
                    .on_click(move |_, window, cx| clear("", window, cx)),
            )
        })
        .child(div().flex_1())
}

fn time_panel(
    value: &str,
    required: bool,
    row: Pixels,
    pick: &Pick,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
) -> Div {
    let time = window.use_keyed_state(("clock", cx.entity_id()), cx, |window, cx| {
        let mut state = TimeFieldState::new(window, cx);
        state.set_time(
            value
                .parse()
                .unwrap_or_else(|_| jiff::civil::time(9, 0, 0, 0)),
            window,
            cx,
        );
        let focus = state.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        state
    });
    let current = time.read(cx).time();
    let step = |amount: i8| {
        div()
            .flex()
            .gap(px(10.))
            .children(["hour", "minute"].map(|part| {
                let clock = time.clone();
                let more = amount > 0;
                let name = if more { "plus" } else { "minus" };
                stone_button(SharedString::from(format!("picker-{part}-{name}")), cx)
                    .accessibility_label(format!(
                        "{} {part}",
                        if more { "Increase" } else { "Decrease" }
                    ))
                    .h(row)
                    .flex_1()
                    .bg(rgb(FIELD))
                    .child(icon(name, 16, QUIET))
                    .on_click(move |_, window, cx| {
                        clock.update(cx, |clock, cx| {
                            let time = clock.time();
                            let (h, m) = if part == "hour" {
                                ((time.hour() + amount).rem_euclid(24), time.minute())
                            } else {
                                (time.hour(), (time.minute() + amount).rem_euclid(60))
                            };
                            clock.set_time(Time::new(h, m, 0, 0).unwrap(), window, cx);
                        })
                    })
            }))
    };
    let commit = {
        let pick = pick.clone();
        let time = time.clone();
        move |window: &mut Window, cx: &mut App| {
            let value = time.read(cx).time().strftime("%H:%M").to_string();
            pick(&value, window, cx);
        }
    };
    let on_enter = commit.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(step(1))
        .child(
            div()
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" {
                        cx.stop_propagation();
                        on_enter(window, cx);
                    }
                })
                .child(
                    TimeField::new("picker-clock", &time)
                        .h(row)
                        .flex()
                        .items_center()
                        .figures()
                        .text_size(px(23.))
                        .render_segment(|segment, state, _, _| {
                            segment
                                .flex_1()
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(brick::CORNER)
                                .when(state.is_selected(), |item| item.bg(rgb(BUTTON_HOVER)))
                                .into_any_element()
                        }),
                ),
        )
        .child(step(-1))
        .child(
            div()
                .flex()
                .gap(px(brick::GAP))
                .children([0, 15, 30, 45].map(|minute| {
                    let clock = time.clone();
                    compact_button(
                        ("picker-minute", minute as usize),
                        format!(":{minute:02}"),
                        current.minute() == minute,
                    )
                    .accessibility_label(format!("{minute} minutes"))
                    .flex_1()
                    .px_0()
                    .h(row)
                    .on_click(move |_, window, cx| {
                        clock.update(cx, |clock, cx| {
                            let h = clock.time().hour();
                            clock.set_time(Time::new(h, minute, 0, 0).unwrap(), window, cx);
                        })
                    })
                })),
        )
        .child(
            footer(required, row, pick).child(
                compact_button("picker-apply", "Set time", true)
                    .h(row)
                    .on_click(move |_, window, cx| commit(window, cx)),
            ),
        )
}
