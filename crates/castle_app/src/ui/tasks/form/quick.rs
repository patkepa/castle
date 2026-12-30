//! The iPhone's quick task entry: a sheet that rises with the keyboard,
//! holding the title and a row of chips for the due date, time, group and
//! tags. "More" opens the full form with what was typed. Add, or
//! Return, saves the task and clears the title for the next one; a tap
//! above the sheet or a swipe down closes it.

use std::{cell::Cell, collections::BTreeMap, rc::Rc};

use castle_runtime::AppSnapshot;
use chrono::{Datelike, Duration, Local, NaiveDate};
use gpui::{
    AnimationExt, AnyElement, Context, ElementId, Focusable, FontWeight, Hsla, ScrollDelta,
    ScrollEvent, ScrollSource, SharedString, SpringAnimation, SpringConfig, TouchPhase, Window,
    div, prelude::*, px, relative, rgb, rgba,
};
use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
};

use super::{
    CastleApp, FieldInput, is_reserved,
    parse::{Parsed, parse_quick},
};
use crate::{
    theme::*,
    ui::{brick, controls::Picker as FieldPicker, icons::icon, tasks::presentation::custom_groups},
};

const TITLE: usize = 0;
const DATE: usize = 2;
const TIME: usize = 3;
const TAGS: usize = 6;
const GROUP: usize = 7;
/// The inputs the sheet draws as bare text rather than framed fields.
pub(super) const PLAIN: [usize; 2] = [TITLE, TAGS];

/// The sheet's placeholder for the input at `index`, where it differs from
/// the full form's.
pub(super) fn placeholder(index: usize) -> Option<&'static str> {
    match index {
        TITLE => Some("What would you like to do?"),
        TAGS => Some("Add tags, separated by commas"),
        _ => None,
    }
}

const SHEET: u32 = RAISED;
/// How far the sheet's color reaches below it, past a keyboard's corners.
const BACKING: f32 = 120.;
/// Raises the sheet like a UIKit sheet: quickly, without overshooting.
const SHEET_RISE: SpringConfig = SpringConfig::new(600.0, 49.0, 1.0);
/// How far below the screen's edge the sheet starts, enough to hide it.
const SHEET_START: f32 = -160.;
/// How far a swipe down must carry the sheet to close it.
const DISMISS_AT: f32 = 70.;
/// Times a task is most often due at.
const TIMES: [&str; 5] = ["09:00", "12:00", "15:00", "18:00", "21:00"];

/// Where the sheet's bottom edge sits above the screen's bottom, as it
/// springs after the keyboard.
#[derive(Default)]
pub(super) struct Lift {
    /// The keyboard height the sheet is heading for.
    target: Cell<Option<f32>>,
    /// The height it last drew at, where a new spring starts.
    current: Rc<Cell<f32>>,
    /// How far a finger has pulled the sheet down, while it does.
    drag: Option<f32>,
}
/// A chip's fill while its choices show, and a choice's resting fill.
const TINT: u32 = 0xffffff14;
const ACCENT_TINT: u32 = 0xffffff22;
const CHIP: f32 = 44.;
const CHOICE: f32 = 44.;
/// How many of the library's tags the tag choices offer.
const KNOWN_TAGS: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Picker {
    Date,
    Time,
    Group,
    Tags,
}

impl super::TaskForm {
    pub(super) fn choose_value(&mut self, index: usize, value: &str, cx: &mut Context<CastleApp>) {
        // Consume suggestions before an explicit choice, so parsing on Save
        // cannot undo it. A full form's title is always literal.
        if self.is_quick() || self.is_entry() {
            apply_typed_details(self, cx);
        }
        let date_empty = self.inputs[DATE].text(cx).trim().is_empty();
        if let Some((other, text)) =
            paired_value(index, value, date_empty, Local::now().date_naive())
        {
            self.inputs[other].set_text(text, cx);
        }
        if index == DATE && value.is_empty() {
            self.reminder_minutes = None;
            self.recurrence = None;
        }
        self.inputs[index].set_text(value, cx);
        cx.notify();
    }
}

impl CastleApp {
    /// Opens the quick entry sheet for a new task in the current list.
    pub(in crate::ui) fn open_quick_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_task_form(None, super::FormMode::PhoneQuick, window, cx);
    }

    fn quick_task_form(&mut self) -> Option<&mut super::TaskForm> {
        self.tasks
            .form
            .as_mut()
            .filter(|form| form.is_quick() && !form.busy)
    }

    fn dismiss_quick_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_task_form().is_some() {
            self.tasks.form = None;
            self.focus_shell(window, cx);
            cx.notify();
        }
    }

    /// Turns the sheet into the full form, keeping what was typed.
    fn expand_quick_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.quick_task_form() else {
            return;
        };
        apply_typed_details(form, cx);
        form.mode = super::FormMode::Full;
        form.picker = None;
        for index in PLAIN {
            if let FieldInput::Plain(input) = &form.inputs[index] {
                input.update(cx, |input, cx| {
                    input.set_plain(false);
                    cx.notify();
                });
            }
        }
        let title = form.inputs[TITLE].focus_handle(cx);
        window.focus(&title, cx);
        cx.notify();
    }

    fn toggle_quick_picker(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.quick_task_form() else {
            return;
        };
        form.picker = (form.picker != Some(picker)).then_some(picker);
        let target = if form.picker == Some(Picker::Tags) {
            TAGS
        } else {
            TITLE
        };
        let focus = form.inputs[target].focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Fills the field at `index` with a chosen value and closes the choices.
    fn choose_quick_value(
        &mut self,
        index: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.quick_task_form() else {
            return;
        };
        form.choose_value(index, &value, cx);
        form.picker = None;
        let title = form.inputs[TITLE].focus_handle(cx);
        window.focus(&title, cx);
        cx.notify();
    }

    fn toggle_quick_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        let Some(form) = self.quick_task_form() else {
            return;
        };
        apply_typed_details(form, cx);
        let text = toggle_tag(form.inputs[TAGS].text(cx), tag);
        form.inputs[TAGS].set_text(text, cx);
        cx.notify();
    }

    /// Follows a finger pulling the sheet down, and closes it once let go
    /// far enough. Pulled up, it stays where it is.
    fn drag_quick_sheet(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (ScrollSource::Touch, ScrollDelta::Pixels(delta)) = (event.source, event.delta) else {
            return;
        };
        let Some(form) = self.quick_task_form() else {
            return;
        };
        let dy = f32::from(delta.y);
        match event.touch_phase {
            TouchPhase::Started if dy != 0. && delta.x == px(0.) => {
                form.lift.drag = Some(dy.max(0.));
            }
            TouchPhase::Moved => {
                let Some(drag) = form.lift.drag.as_mut() else {
                    return;
                };
                *drag = (*drag + dy).max(0.);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let Some(drag) = form.lift.drag.take() else {
                    return;
                };
                if event.touch_phase == TouchPhase::Ended && drag + dy >= DISMISS_AT {
                    self.dismiss_quick_task(window, cx);
                    return;
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The quick entry sheet and the dimmed list behind it, while one is open.
    pub(in crate::ui) fn render_phone_quick_task(
        &self,
        library: &AppSnapshot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.tasks.form.as_ref().filter(|form| form.is_quick())?;
        let today = Local::now().date_naive();
        let value = |index: usize| form.inputs[index].text(cx).trim().to_owned();
        let (title, date, time, group, tags) = (
            value(TITLE),
            value(DATE),
            value(TIME),
            value(GROUP),
            value(TAGS),
        );
        // What the title says about the date, time and tags shows on the
        // chips as it is typed, and is taken from the title on saving.
        let typed = parse_quick(&title, today);
        let (date, time) = typed_when(&typed, date, time, today);
        let tags = typed_tags(&typed, &tags);
        let tag_count = split_tags(&tags).count();
        let ready = !title.is_empty();
        let insets = window.insets();
        let keyboard = insets.ime.bottom > insets.safe_area.bottom;

        let toolbar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(self.quick_chip(
                Picker::Date,
                "calendar",
                "Due date",
                (!date.is_empty()).then(|| date_label(&date, today)),
                form.picker,
                cx,
            ))
            .child(self.quick_chip(
                Picker::Time,
                "time",
                "Time",
                (!time.is_empty()).then(|| time.clone()),
                form.picker,
                cx,
            ))
            .child(self.quick_chip(
                Picker::Group,
                "folder-close",
                "Group",
                (!group.is_empty()).then(|| group.clone()),
                form.picker,
                cx,
            ))
            .child(self.quick_chip(
                Picker::Tags,
                "tag",
                "Tags",
                match tag_count {
                    0 => None,
                    1 => Some(tags.trim_matches(',').trim().to_owned()),
                    count => Some(format!("{count} tags")),
                },
                form.picker,
                cx,
            ))
            .child(
                chip_button("quick-task-more", false, cx)
                    .accessibility_label("More options")
                    .w(px(CHIP))
                    .child(icon("more", 22, MUTED))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.expand_quick_task(window, cx);
                    })),
            );
        let save = Button::new("quick-task-save")
            .custom(if ready {
                ButtonCustomVariant::new(cx)
                    .color(rgb(BUTTON).into())
                    .foreground(rgb(TEXT).into())
                    .hover(rgb(BUTTON_HOVER).into())
                    .active(rgb(BUTTON_HOVER).into())
            } else {
                ButtonCustomVariant::new(cx)
                    .color(rgba(TINT).into())
                    .foreground(rgb(MUTED).into())
            })
            .when(ready, |b| b.bg(rgb(BUTTON)))
            .accessibility_label("Add task")
            .label(if form.error.is_some() { "Retry" } else { "Add" })
            .h(px(CHIP))
            .min_w(px(54.))
            .rounded(brick::CORNER)
            .disabled(!ready || form.busy)
            .loading(form.busy)
            .on_click(cx.listener(|this, _, window, cx| {
                this.submit_task_form(window, cx);
            }));

        let choices = form.picker.map(|picker| match picker {
            Picker::Date => self.quick_date_choices(&date, today, cx),
            Picker::Time => self.quick_time_choices(&time, cx),
            Picker::Group => self.quick_group_choices(&group, library, cx),
            Picker::Tags => self.quick_tag_choices(form, &tags, library, cx),
        });

        let sheet = div()
            .id("quick-task-sheet")
            .absolute()
            .left_0()
            .right_0()
            // Keep touches on the sheet from reaching the backdrop.
            .occlude()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                this.drag_quick_sheet(event, window, cx);
            }))
            .flex()
            .flex_col()
            .gap_2()
            .max_h_full()
            .p_3()
            .rounded(brick::CORNER)
            .bg(rgb(SHEET))
            .child(self.brick.cover())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        crate::ui::phone::text_action("quick-task-done", "Done").on_click(
                            cx.listener(|this, _, window, cx| this.dismiss_quick_task(window, cx)),
                        ),
                    )
                    .child(div().font_family(HEAD_FONT).child("New task"))
                    .child(save),
            )
            // Runs on beneath the sheet, behind the keyboard, so the
            // keyboard's rounded top corners sit on the sheet's color.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(1.))
                    .h(px(BACKING))
                    .bg(rgb(SHEET)),
            )
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::MEDIUM)
                    .child(form.inputs[TITLE].clone()),
            )
            .when_some(
                form.saved_outside
                    .as_ref()
                    .filter(|_| !ready && !form.busy && form.error.is_none()),
                |sheet, (id, name)| {
                    let task = id.clone();
                    let available = library.tasks.iter().any(|t| t.id == *id);
                    sheet.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_sm()
                                    .child(format!("Added to All tasks · {name}")),
                            )
                            .child(
                                crate::ui::phone::text_action("quick-view-saved", "View")
                                    .disabled(!available)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.quick_task_form().is_some_and(|form| {
                                            form.inputs[TITLE].text(cx).trim().is_empty()
                                        }) {
                                            this.dismiss_quick_task(window, cx);
                                            this.select_task(&task, window, cx);
                                        }
                                    })),
                            ),
                    )
                },
            )
            .when_some(form.error.clone(), |sheet, error| {
                sheet.child(div().text_sm().text_color(rgb(DANGER)).child(error))
            })
            .child(
                div()
                    .id("quick-task-options")
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(choices)
                    .child(toolbar),
            );
        // Keyed by the form, so each new entry rises again.
        let serial = form.status_picker.entity_id();
        // The shell stops above the keyboard at once, while the keyboard
        // slides in; the sheet instead follows the keyboard from where it is.
        let target = if keyboard {
            f32::from(insets.ime.bottom)
        } else {
            0.
        };
        let from = if cx.reduce_motion() {
            target
        } else {
            match form.lift.target.replace(Some(target)) {
                None => SHEET_START,
                Some(_) => form.lift.current.get(),
            }
        };
        let current = form.lift.current.clone();
        let drag = form.lift.drag.unwrap_or(0.);
        let sheet = sheet.with_spring(
            SharedString::from(format!("quick-task-lift-{serial}-{target}")),
            SpringAnimation::new(SHEET_RISE)
                .to(target)
                .from(from)
                .with_epsilon(0.5),
            move |sheet, lift: f32| {
                current.set(lift);
                // Measured from the shell's bottom, which sits on the keyboard.
                sheet.bottom(px(lift - target - drag))
            },
        );
        let reduced = cx.reduce_motion();
        let rise = || {
            SpringAnimation::new(SHEET_RISE)
                .to(1.0_f32)
                .from(if reduced { 1.0 } else { 0.0 })
                .with_epsilon(0.001)
        };

        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("quick-task-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x00000099))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dismiss_quick_task(window, cx);
                        }))
                        .with_spring(("quick-task-dim", serial), rise(), |dim, shown: f32| {
                            dim.opacity(shown.clamp(0., 1.))
                        }),
                )
                .child(sheet)
                .into_any_element(),
        )
    }

    /// A toolbar chip: an icon that shows its value beside it once set.
    fn quick_chip(
        &self,
        picker: Picker,
        icon_name: &'static str,
        label: &'static str,
        value: Option<String>,
        open: Option<Picker>,
        cx: &mut Context<Self>,
    ) -> Button {
        let color = if value.is_some() { ACCENT_HOVER } else { MUTED };
        let id = match picker {
            Picker::Date => "quick-task-date",
            Picker::Time => "quick-task-time",
            Picker::Group => "quick-task-group",
            Picker::Tags => "quick-task-tags",
        };
        let accessibility = match &value {
            Some(value) => format!("{label}: {value}"),
            None => label.to_owned(),
        };
        chip_button(id, open == Some(picker), cx)
            .accessibility_label(accessibility)
            .aria_expanded(open == Some(picker))
            .min_w(px(CHIP))
            .when(value.is_some(), |chip| chip.px_2())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(icon(icon_name, 22, color))
                    .when_some(value, |row, value| {
                        row.child(
                            div()
                                .max_w(px(84.))
                                .truncate()
                                .text_base()
                                .text_color(rgb(color))
                                .child(value),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle_quick_picker(picker, window, cx);
            }))
    }

    fn quick_date_choices(
        &self,
        current: &str,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let choices = date_choices(today)
            .into_iter()
            .enumerate()
            .map(|(index, (label, date))| {
                let value = date.map_or_else(String::new, |date| date.to_string());
                let selected = value == current;
                choice_button(("quick-task-date-choice", index), label, selected, cx).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.choose_quick_value(DATE, value.clone(), window, cx);
                    }),
                )
            });
        let choices = choice_row("quick-task-date-choices", choices);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                FieldPicker::date("quick-date-picker", "Due date", current)
                    .placeholder("Choose a date")
                    .on_pick(
                        self.metrics(),
                        cx.listener(|this, date: &str, window, cx| {
                            this.choose_quick_value(DATE, date.to_owned(), window, cx);
                        }),
                    ),
            )
            .child(choices)
            .into_any_element()
    }

    fn quick_time_choices(&self, current: &str, cx: &mut Context<Self>) -> AnyElement {
        let choices = TIMES
            .into_iter()
            .map(str::to_owned)
            .chain([String::new()])
            .enumerate()
            .map(|(index, time)| {
                let label = if time.is_empty() {
                    "No time".to_owned()
                } else {
                    time.clone()
                };
                choice_button(
                    ("quick-task-time-choice", index),
                    label,
                    time == current,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_quick_value(TIME, time.clone(), window, cx);
                }))
            });
        let choices = choice_row("quick-task-time-choices", choices);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                FieldPicker::time("quick-time-picker", "Due time", current)
                    .placeholder("Choose a time")
                    .on_pick(
                        self.metrics(),
                        cx.listener(|this, time: &str, window, cx| {
                            this.choose_quick_value(TIME, time.to_owned(), window, cx);
                        }),
                    ),
            )
            .child(choices)
            .into_any_element()
    }

    /// After a quick entry saves, empties the title for the next task and
    /// keeps the chips, so a run of tasks can share a day or group.
    pub(super) fn ready_next_quick_task(
        &mut self,
        saved_outside: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.tasks.form.as_mut().filter(|form| form.is_quick()) else {
            return;
        };
        form.busy = false;
        form.saved_outside = saved_outside;
        form.error = None;
        form.picker = None;
        form.inputs[TITLE].set_text("", cx);
        let title = form.inputs[TITLE].focus_handle(cx);
        window.focus(&title, cx);
    }

    fn quick_group_choices(
        &self,
        current: &str,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let saved = self
            .library_state
            .preferences()
            .task_groups
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        let tasks = library.tasks.iter().collect::<Vec<_>>();
        let groups = std::iter::once(String::new()).chain(custom_groups(&saved, &tasks));
        let choices = groups.enumerate().map(|(index, group)| {
            let selected = group.eq_ignore_ascii_case(current);
            let label = if group.is_empty() {
                "No group".to_owned()
            } else {
                group.clone()
            };
            choice_button(("quick-task-group-choice", index), label, selected, cx).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.choose_quick_value(GROUP, group.clone(), window, cx);
                }),
            )
        });
        choice_row("quick-task-group-choices", choices)
    }

    fn quick_tag_choices(
        &self,
        form: &super::TaskForm,
        current: &str,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = split_tags(current)
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let known = known_tags(library);
        let choices = known
            .into_iter()
            .take(KNOWN_TAGS)
            .enumerate()
            .map(|(index, (key, tag))| {
                let selected = chosen.contains(&key);
                choice_button(
                    ("quick-task-tag-choice", index),
                    format!("#{tag}"),
                    selected,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_quick_tag(&tag, cx)))
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(rgba(TINT))
                    .text_sm()
                    .child(form.inputs[TAGS].clone()),
            )
            .child(choice_row("quick-task-tag-choices", choices))
            .into_any_element()
    }
}

/// A borderless round button for the sheet's toolbar.
fn chip_button(id: impl Into<ElementId>, open: bool, cx: &mut gpui::App) -> Button {
    let clear: Hsla = rgba(0x00000000).into();
    let tint: Hsla = rgba(TINT).into();
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(if open { tint } else { clear })
                .foreground(rgb(MUTED).into())
                .hover(tint)
                .active(tint),
        )
        .h(px(CHIP))
        .rounded(brick::CORNER)
}

fn choice_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &mut gpui::App,
) -> Button {
    let fill: Hsla = rgba(if selected { ACCENT_TINT } else { TINT }).into();
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(fill)
                .foreground(
                    rgb(if selected {
                        ACCENT_HOVER
                    } else {
                        TEXT_SECONDARY
                    })
                    .into(),
                )
                .hover(rgba(ACCENT_TINT).into())
                .active(rgba(ACCENT_TINT).into()),
        )
        .toggled(selected)
        .label(label)
        .h(px(CHOICE))
        .px_3()
        .rounded(brick::CORNER)
        .flex_none()
}

/// Show the same effective date and time that Save will use, in place of
/// a second, conflicting date field while the title contains a schedule.
pub(super) fn suggested_schedule(
    form: &super::TaskForm,
    typed: &Parsed,
    today: NaiveDate,
    cx: &gpui::App,
) -> Option<String> {
    if typed.date.is_none() && typed.time.is_none() {
        return None;
    }
    let value = |i: usize| form.inputs[i].text(cx).trim().to_owned();
    let (date, time) = typed_when(typed, value(DATE), value(TIME), today);
    let date = date_label(&date, today);
    Some(if time.is_empty() {
        date
    } else {
        format!("{date} · {time}")
    })
}

/// The date and time a task gets, with what the title names taking the
/// place of the chips'. A time names today when no date is set.
fn typed_when(typed: &Parsed, date: String, time: String, today: NaiveDate) -> (String, String) {
    let time = typed.time.clone().unwrap_or(time);
    let date = match typed.date {
        Some(date) => date.to_string(),
        None if date.is_empty() && !time.is_empty() => today.to_string(),
        None => date,
    };
    (date, time)
}

pub(super) fn tag_preview(typed: &Parsed, form: &super::TaskForm, cx: &gpui::App) -> String {
    let tags = typed_tags(typed, form.inputs[TAGS].text(cx));
    split_tags(&tags)
        .map(|name| format!("#{name}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The tags field with the title's tags added.
fn typed_tags(typed: &Parsed, tags: &str) -> String {
    typed.tags.iter().fold(tags.trim().to_owned(), |all, tag| {
        if split_tags(&all).any(|known| known.eq_ignore_ascii_case(tag)) {
            all
        } else if all.trim_matches(',').trim().is_empty() {
            tag.clone()
        } else {
            format!("{}, {tag}", all.trim_end_matches([',', ' ']))
        }
    })
}

/// Moves what the title names into the date, time and tags fields, leaving
/// the title without it.
pub(super) fn apply_typed_details(form: &super::TaskForm, cx: &mut Context<CastleApp>) {
    let today = Local::now().date_naive();
    let read =
        |index: usize, cx: &Context<CastleApp>| form.inputs[index].text(cx).trim().to_owned();
    let typed = parse_quick(&read(TITLE, cx), today);
    if !typed.found() {
        return;
    }
    let (date, time) = typed_when(&typed, read(DATE, cx), read(TIME, cx), today);
    let tags = typed_tags(&typed, &read(TAGS, cx));
    for (index, text) in [
        (TITLE, typed.title.clone()),
        (DATE, date),
        (TIME, time),
        (TAGS, tags),
    ] {
        form.inputs[index].set_text(text, cx);
    }
}

/// What choosing `value` for the field at `index` does to its partner: a
/// time needs a day, so it sets an undated task's to today, and a task with
/// no day keeps no time.
fn paired_value(
    index: usize,
    value: &str,
    date_empty: bool,
    today: NaiveDate,
) -> Option<(usize, String)> {
    match index {
        TIME if !value.is_empty() && date_empty => Some((DATE, today.to_string())),
        DATE if value.is_empty() => Some((TIME, String::new())),
        _ => None,
    }
}

fn choice_row(id: &'static str, choices: impl IntoIterator<Item = Button>) -> AnyElement {
    div()
        .id(id)
        .flex()
        .gap_2()
        .overflow_x_scroll()
        .children(choices)
        .into_any_element()
}

pub(in crate::ui) fn date_choices(today: NaiveDate) -> [(&'static str, Option<NaiveDate>); 4] {
    // Next Monday; a week from today when today is Monday.
    let next_week = today + Duration::days(7 - i64::from(today.weekday().num_days_from_monday()));
    [
        ("Today", Some(today)),
        ("Tomorrow", Some(today + Duration::days(1))),
        ("Next week", Some(next_week)),
        ("No date", None),
    ]
}

/// "Today", "Tomorrow" or a short date such as "Mon 7 Dec"; text that is
/// not a date shows as typed.
pub(in crate::ui::tasks) fn date_label(text: &str, today: NaiveDate) -> String {
    let Ok(date) = NaiveDate::parse_from_str(text, "%Y-%m-%d") else {
        return text.to_owned();
    };
    match (date - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        _ if date.year() == today.year() => date.format("%a %-d %b").to_string(),
        _ => date.format("%-d %b %Y").to_string(),
    }
}

pub(super) fn known_tags(library: &AppSnapshot) -> BTreeMap<String, String> {
    library
        .tasks
        .iter()
        .flat_map(|task| &task.tags)
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty() && !is_reserved(tag))
        .map(|tag| (tag.to_lowercase(), tag.to_owned()))
        .collect::<BTreeMap<_, _>>()
}

pub(super) fn split_tags(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|tag| !tag.is_empty())
}

/// Adds `tag` to a comma-separated list, or removes it, ignoring case.
pub(super) fn toggle_tag(text: &str, tag: &str) -> String {
    let mut tags = split_tags(text).map(str::to_owned).collect::<Vec<_>>();
    match tags.iter().position(|item| item.eq_ignore_ascii_case(tag)) {
        Some(index) => {
            tags.remove(index);
        }
        None => tags.push(tag.to_owned()),
    }
    tags.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_details_take_the_place_of_the_chips() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let typed = parse_quick("Buy milk tomorrow #errands #Home", today);
        assert_eq!(
            typed_when(&typed, "2026-12-05".into(), "18:00".into(), today),
            ("2026-12-06".into(), "18:00".into())
        );
        assert_eq!(typed_tags(&typed, "home, "), "home, errands");
        assert_eq!(typed_tags(&typed, ""), "errands, Home");
        let typed = parse_quick("Buy milk 9am", today);
        assert_eq!(
            typed_when(&typed, String::new(), String::new(), today),
            ("2026-12-05".into(), "09:00".into())
        );
    }

    #[test]
    fn a_time_dates_an_undated_task_and_no_date_clears_the_time() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert_eq!(
            paired_value(TIME, "09:00", true, today),
            Some((DATE, "2026-12-05".to_owned()))
        );
        assert_eq!(paired_value(TIME, "09:00", false, today), None);
        assert_eq!(paired_value(TIME, "", true, today), None);
        assert_eq!(
            paired_value(DATE, "", false, today),
            Some((TIME, String::new()))
        );
        assert_eq!(paired_value(DATE, "2026-12-06", false, today), None);
    }

    #[test]
    fn date_labels_name_near_days_and_keep_unparsed_text() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        assert_eq!(date_label("2026-12-03", today), "Today");
        assert_eq!(date_label("2026-12-04", today), "Tomorrow");
        assert_eq!(date_label("2026-12-07", today), "Mon 7 Dec");
        assert_eq!(date_label("2027-01-15", today), "15 Jan 2027");
        assert_eq!(date_label("soon", today), "soon");
        assert_eq!(
            date_choices(today)[2].1,
            NaiveDate::from_ymd_opt(2026, 12, 7)
        );
        let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        assert_eq!(
            date_choices(monday)[2].1,
            NaiveDate::from_ymd_opt(2026, 12, 14)
        );
    }

    #[test]
    fn toggling_a_tag_adds_it_or_removes_it_ignoring_case() {
        assert_eq!(toggle_tag("", "home"), "home");
        assert_eq!(toggle_tag("work, home", "Home"), "work");
        assert_eq!(toggle_tag(" work ,", "errands"), "work, errands");
    }
}
