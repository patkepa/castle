//! Events and tasks on the stones of their days.

use gpui::Corners;

use super::{
    grid::{Sheet, time_label},
    *,
};
use crate::ui::{
    brick::{CORNER, HELD, INK, Place, SOFT_INK, pointed},
    controls::focus_ring,
    panel::edge,
    tasks::stone::task_mark,
};

/// All entries answer to this name, so what lies on them can too.
pub(super) const ENTRY: &str = "calendar-entry";
/// How bright entries are, those that are over, and other days of the
/// selected event.
const BASE: f32 = 18.;
const OVER: f32 = 6.;
const SELECTED: f32 = 32.;
const OVER_WORDS: u32 = 0x8f8f8f;
const OVER_DETAIL: u32 = 0x6c6c6c;
/// The height of an entry without a time of day.
const ALL_DAY: f32 = 27.;
const LINE: f32 = 18.;
/// Less room than this holds a single line.
const LOW: f32 = 34.;

/// The colors of the words on an entry.
#[derive(Clone, Copy)]
pub(super) struct Words {
    pub title: u32,
    pub detail: u32,
}

/// Room for the lines of a title in an entry that is `height` high.
fn title_lines(height: f32, padding: f32) -> usize {
    (((height - 2. * padding + 3.) / LINE).floor() as usize).max(1)
}

impl CastleApp {
    pub(super) fn shows_event(&self, item: &Item<'_>) -> bool {
        item.kind == ItemKind::Event
            && self.calendar.selected_event.as_deref() == Some(item.note_id)
    }

    /// Keeps presses on what lies over a day from starting an event beneath
    /// it. A drag already under way passes through.
    pub(super) fn covers_spots<E: InteractiveElement>(&self, element: E) -> E {
        if self.calendar.selection.is_some() || self.calendar.event_drag.is_some() {
            element
        } else {
            element.block_mouse_except_scroll()
        }
    }

    /// The day on which a selected or new event has the white.
    fn day_in_hand(&self) -> NaiveDate {
        self.calendar
            .selection
            .map_or(self.calendar.popover.day, Selection::pointer_day)
    }

    /// Where the white rests while this entry is selected or being made.
    fn entry_place(&self, item: &Item<'_>, day: NaiveDate, sheet: Sheet) -> Option<Place> {
        let selected = item.kind == ItemKind::Draft || self.shows_event(item);
        if !selected || !sheet.live || day != self.day_in_hand() {
            return None;
        }
        Some(Place::Event(match item.kind {
            // It stays the same one while it is dragged over other days.
            ItemKind::Draft => item.note_id.to_owned().into(),
            _ => format!("{day}-{}", item.note_id).into(),
        }))
    }

    /// Whether the pointer is moving this event, or one of its ends.
    fn held(&self, item: &Item<'_>) -> bool {
        self.calendar
            .event_drag
            .as_ref()
            .is_some_and(|drag| !drag.pending_click() && drag.original.note_id == item.note_id)
    }

    /// An entry that opens its event or task, or a draft, which does nothing.
    /// It lies in its place, without a look of its own.
    fn calendar_entry(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let note_id = item.note_id.to_owned();
        let is_event = item.kind == ItemKind::Event;
        let label = SharedString::from(item.label(day));
        let id = SharedString::from(format!("calendar-entry-{day}-{note_id}"));
        let entry = self
            .covers_spots(div())
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .group(ENTRY)
            .relative()
            .w_full()
            .when(
                self.calendar.uses_popover()
                    && day == self.calendar.popover.day
                    && (item.kind == ItemKind::Draft || self.shows_event(&item)),
                |entry| entry.child(self.calendar.popover.measure()),
            );
        if item.kind == ItemKind::Draft
            || self
                .calendar
                .event_drag
                .as_ref()
                .is_some_and(|drag| !drag.pending_click())
        {
            return entry;
        }
        entry
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .when(self.shows_event(&item), |entry| entry.aria_selected(true))
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .tab_index(0)
            .cursor_pointer()
            .rounded(CORNER)
            .focus_visible(|entry| entry.shadow(focus_ring()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_event {
                    if let Some(drag) = &this.calendar.event_drag {
                        if !drag.pending_click() {
                            return;
                        }
                        this.calendar.event_drag = None;
                    }
                    this.edit_calendar_event(note_id.clone(), day, window, cx);
                } else {
                    this.show_task_in_tasks(&note_id, window, cx);
                }
            }))
    }

    /// The stone of an entry, without its words, and the colors for them.
    pub(super) fn calendar_stone(
        &self,
        item: &Item<'_>,
        day: NaiveDate,
        sheet: Sheet,
    ) -> (Div, Words) {
        let place = self.entry_place(item, day, sheet);
        let over = item.over(day, sheet.now);
        let held = self.held(item) || self.touch_selected(item);
        let faded = over && place.is_none() && !held;
        let color = item.color;
        let on_white = place.as_ref().is_some_and(|place| self.brick.is_on(place));
        let words = if on_white {
            Words {
                title: INK,
                detail: SOFT_INK,
            }
        } else if color.is_some() {
            Words {
                title: if faded { TEXT_SECONDARY } else { TEXT },
                detail: TEXT_SECONDARY,
            }
        } else if faded {
            Words {
                title: OVER_WORDS,
                detail: OVER_DETAIL,
            }
        } else {
            Words {
                title: TEXT,
                detail: QUIET,
            }
        };
        let corners = Corners::all(CORNER);
        let stone = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(px(GAP))
            .overflow_hidden()
            .rounded(CORNER);
        let stone = if held {
            stone.bg(rgb(HELD)).shadow(vec![edge()])
        } else {
            // Today is brighter, and so is what is on it.
            let base = grid::day_base(day, sheet.now.date()).max(0.)
                + match () {
                    () if self.shows_event(item) => SELECTED,
                    () if over => OVER,
                    () => BASE,
                };
            let face = self.brick.stone(place).corners(corners);
            let face = match color {
                // Allow for the tint and hover without washing out the time.
                Some(color) => face
                    .base(base * 0.3)
                    .share(grid::DAY_SHARE)
                    .tint(Some(color::ink(color, false))),
                None => face.base(base),
            };
            stone.child(face).child(pointed(ENTRY, corners))
        };
        // The tint gives way to the white during selection. Keep the colored edge
        // on both surfaces and while the event is in the user's hand.
        let stone = stone.when_some(color, |stone, color| {
            stone.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(4.))
                    .rounded_l(CORNER)
                    .bg(rgb(color::ink(color, on_white))),
            )
        });
        (stone.text_color(rgb(words.title)), words)
    }

    /// An entry in a column of hours, `height` high, or above them.
    pub(super) fn calendar_note(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        height: Option<Pixels>,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Keep consecutive quarter hours separate at compact spacing. The
        // smallest entries still have their tooltip and accessible name.
        let minimum = (self.calendar.hour_height / 4.).min(14.);
        let full = height.map_or(ALL_DAY + GAP, f32::from).max(minimum);
        let (stone, words) = self.calendar_stone(&item, day, sheet);
        let room = full - GAP;
        // The exact times matter while they are being changed.
        let selected = self.touch_selected(&item);
        let changing = item.kind == ItemKind::Draft || self.held(&item) || selected;
        let on_white = words.title == INK;
        let mark = item.task.map(|task| task_mark(task, on_white));
        let time = |time: String| {
            div()
                .flex_none()
                .figures()
                .text_size(px(12.5))
                .line_height(px(16.))
                .text_color(rgb(words.detail))
                .child(time)
        };
        let title = || {
            div()
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .child(item.heading())
        };
        let content = if room < 10. {
            div()
        } else if room < LOW {
            let tiny = room < 16.;
            div()
                .size_full()
                .px(px(if selected && full < 24. {
                    20.
                } else if item.task.is_some() {
                    9.
                } else {
                    10.
                }))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(if tiny { 11. } else { UI_SIZE }))
                .line_height(px(room.min(LINE)))
                .children(mark.filter(|_| !tiny))
                .when(!selected || self.calendar.view != View::Week, |line| {
                    line.child(title().flex_1().truncate())
                })
                .when(changing, |line| line.child(time(item.time())))
        } else {
            let padding = if room < 50. { 4. } else { 7. };
            let start = if changing || item.kind == ItemKind::Task {
                item.time()
            } else {
                time_label(item.start)
            };
            let title = title()
                .line_height(px(LINE))
                .line_clamp(title_lines(room, padding))
                .text_ellipsis();
            div()
                .size_full()
                .px(px(10.))
                .py(px(padding))
                .flex()
                .gap(px(8.))
                .children(mark.map(|mark| div().flex_none().pt(px(2.)).child(mark)))
                .child(
                    // The time goes to another column, out of sight, when it
                    // has no room below the title.
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .flex_wrap()
                        .overflow_hidden()
                        .child(title.w_full())
                        .child(time(start).w_full().truncate()),
                )
        };
        let entry = self
            .calendar_entry(item, day, cx)
            .h(px(full))
            .child(stone.child(content));
        let entry = if height.is_some() && item.editable_event() {
            self.event_drag_targets(entry, item, day, px(full), on_white, cx)
        } else {
            entry
        };
        self.calendar_entry_menu(entry, item, day, cx)
    }

    /// An entry in a day of the month, which has a single line.
    pub(super) fn month_note(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        height: f32,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (stone, words) = self.calendar_stone(&item, day, sheet);
        let mark = item.task.map(|task| task_mark(task, words.title == INK));
        let line = div()
            .size_full()
            .px(px(if self.touch_selected(&item) { 20. } else { 7. }))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(12.5))
            .line_height(px(LINE))
            .children(mark)
            .child(div().min_w_0().truncate().child(item.heading()));
        let entry = self
            .calendar_entry(item, day, cx)
            .h(px(height))
            .child(stone.child(line));
        self.calendar_entry_menu(entry, item, day, cx)
    }

    /// Add the event menu and touch controls to both timed and Month entries.
    fn calendar_entry_menu(
        &self,
        entry: Stateful<Div>,
        item: Item<'_>,
        day: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !item.editable_event() {
            return entry.into_any_element();
        }
        let entry = entry.when(self.touch_selected(&item), |entry| {
            entry.aria_selected(true)
        });
        let note_id = item.note_id.to_owned();
        let app = cx.weak_entity();
        let entry = entry
            .key_context("CastleCalendarEntry")
            .context_menu(move |menu, _, cx| {
                let Some(app) = app.upgrade() else {
                    return menu;
                };
                let Some(event) = app.read(cx).library_state.snapshot().and_then(|library| {
                    library
                        .calendar_events
                        .iter()
                        .find(|event| event.note_id == note_id)
                }) else {
                    return menu;
                };
                let note = event.note_id.clone();
                let mut details = format!("{}\n{} · {}", event.title, event.date, event.start_time);
                if let Some(end) = &event.end_time {
                    details.push('–');
                    details.push_str(end);
                }
                if !event.description.is_empty() {
                    details.push('\n');
                    details.push_str(&event.description);
                }
                menu.item(popup_item(
                    &app,
                    cx,
                    "Edit event",
                    move |view, window, cx| {
                        view.edit_calendar_event(note.clone(), day, window, cx);
                    },
                ))
                .separator()
                .item(popup_copy(
                    &app,
                    cx,
                    "Copy Castle link",
                    castle_link(&crate::route::calendar_event_path(day, &event.id)),
                    "Castle link copied",
                ))
                .item(popup_copy(
                    &app,
                    cx,
                    "Copy event details",
                    details,
                    "Event details copied",
                ))
                .item(popup_copy(
                    &app,
                    cx,
                    "Copy record ID",
                    event.id.clone(),
                    "Event ID copied",
                ))
            })
            .into_any_element();
        if self.policy().hold_to_move_events && !self.calendar_ink.on() {
            self.touch_calendar_entry(entry, item, day, cx)
        } else {
            entry
        }
    }
}

#[cfg(test)]
mod tests {
    use super::title_lines;

    #[test]
    fn a_title_has_as_many_lines_as_fit_its_entry() {
        assert_eq!(title_lines(25., 4.), 1);
        // An hour, an hour and a half, and three hours.
        assert_eq!(title_lines(53., 7.), 2);
        assert_eq!(title_lines(81., 7.), 3);
        assert_eq!(title_lines(165., 7.), 8);
    }
}
