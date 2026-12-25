//! Drawing over the days of the calendar. Ink belongs to a date and a place
//! in its column, never to an event, so nothing but the eraser removes it.
use super::*;
use crate::ui::{
    ink::{self, Action, Change, Frame, Layer, Pointer, Tool, Tools},
    text_input::{Redo, Undo},
};
use castle_runtime::DrawingPage;
use gpui::{Bounds, FocusHandle, KeyDownEvent, Point, Window, canvas};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[cfg(test)]
mod tests;

/// A part of a day's column that ink is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Strip {
    Heading,
    AllDay,
    Hours,
    /// A day in Month.
    Cell,
}

/// Sideways, ink is measured in thousandths of the column's width. In the
/// hours it is measured in minutes downwards, and elsewhere in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Pin {
    view: View,
    strip: Strip,
    #[serde(with = "date")]
    date: NaiveDate,
}

mod date {
    use chrono::NaiveDate;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub(super) fn serialize<S: Serializer>(date: &NaiveDate, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(date)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<NaiveDate, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

/// Where a strip was last drawn.
#[derive(Clone, Copy)]
struct Region {
    /// The part of it that is in view.
    area: Bounds<Pixels>,
    frame: Frame,
}

type Regions = Rc<RefCell<HashMap<Pin, Region>>>;

pub(in crate::ui) struct CalendarInk {
    tools: Tools,
    layer: Layer<Pin>,
    regions: Regions,
    /// The months that were read, or are being read.
    months: HashSet<String>,
    shown: Option<CalendarPeriod>,
    focus: FocusHandle,
}

fn month_of(date: NaiveDate) -> String {
    date.format("%Y-%m").to_string()
}

impl CalendarInk {
    pub(in crate::ui) fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            tools: Tools::default(),
            layer: Layer::default(),
            regions: Regions::default(),
            months: HashSet::new(),
            shown: None,
            focus: cx.focus_handle(),
        }
    }

    fn on(&self) -> bool {
        self.tools.tool.is_some()
    }

    pub(super) fn stop(&mut self) {
        self.tools.close();
        self.layer.cancel();
        self.layer.forget_steps();
    }

    pub(super) fn holds(&self, view: View, strip: Strip, date: NaiveDate) -> bool {
        let place = Pin { view, strip, date };
        self.layer.any(|pin| *pin == place)
    }

    fn frame_of(&self) -> impl Fn(&Pin) -> Option<Frame> + use<> {
        let regions = self.regions.clone();
        move |pin| regions.borrow().get(pin).map(|region| region.frame)
    }

    /// The strip under a point, or the closest one.
    fn nearest(&self, view: View, at: Point<Pixels>) -> Option<(Pin, Frame)> {
        let distance = |area: Bounds<Pixels>| {
            let x = (area.left() - at.x).max(at.x - area.right()).max(px(0.));
            let y = (area.top() - at.y).max(at.y - area.bottom()).max(px(0.));
            point(x, y).magnitude()
        };
        let regions = self.regions.borrow();
        regions
            .iter()
            .filter(|(pin, region)| {
                pin.view == view
                    && region.area.size.width > px(0.)
                    && region.area.size.height > px(0.)
            })
            .min_by(|(_, a), (_, b)| distance(a.area).total_cmp(&distance(b.area)))
            .map(|(pin, region)| (*pin, region.frame))
    }

    /// Fills a strip to measure it.
    pub(super) fn region(
        &self,
        view: View,
        strip: Strip,
        date: NaiveDate,
    ) -> impl IntoElement + use<> {
        let regions = self.regions.clone();
        let height = if strip == Strip::Hours {
            f64::from(HOUR_HEIGHT) / 60.
        } else {
            1.
        };
        canvas(
            move |bounds, window, _| {
                let clip = window.content_mask().bounds;
                let frame = Frame {
                    origin: bounds.origin,
                    scale: (
                        f64::from(f32::from(bounds.size.width)).max(1.) / 1000.,
                        height,
                    ),
                    clip,
                };
                let area = bounds.intersect(&clip);
                let pin = Pin { view, strip, date };
                regions.borrow_mut().insert(pin, Region { area, frame });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// Lies over all strips and draws their ink, so a stroke can run from one
    /// into the next. Only what is in the hours scrolls out of sight.
    pub(super) fn overlay(&self, view: View) -> impl IntoElement + use<> {
        let picture = self.layer.picture(|pin| pin.view == view);
        let regions = self.regions.clone();
        let frame_of = self.frame_of();
        canvas(
            move |bounds, window, _| {
                let clip = bounds.intersect(&window.content_mask().bounds);
                for (pin, region) in regions.borrow_mut().iter_mut() {
                    if pin.view == view && pin.strip != Strip::Hours {
                        region.frame.clip = clip;
                    }
                }
            },
            move |_, (), window, _| picture.paint(frame_of, window),
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

impl CastleApp {
    /// Reads the ink of the days in view, and puts the pen away when the
    /// calendar is left.
    pub(in crate::ui) fn ensure_calendar_ink(&mut self, cx: &mut Context<Self>) {
        let period = matches!(self.route, Route::Calendar { .. }).then(|| self.calendar.period());
        if self.calendar_ink.shown != period {
            self.calendar_ink.shown = period;
            // Undo would change ink that is no longer in view.
            self.calendar_ink.layer.forget_steps();
        }
        // What an earlier frame drew may not be there in the next.
        self.calendar_ink.regions.borrow_mut().clear();
        let days = match period.map(|period| (period.view, period.anchor)) {
            Some((View::Day, day)) => vec![day],
            Some((View::Week, day)) => week_days(day),
            Some((View::Month, day)) => month_days(day, false),
            Some((View::Year, _)) | None => {
                self.calendar_ink.stop();
                return;
            }
        };
        if self.ink_saves.pending() {
            return;
        }
        let Some(client) = &self.client else {
            return;
        };
        for month in days.into_iter().map(month_of) {
            if !self.calendar_ink.months.insert(month.clone()) {
                continue;
            }
            let client = client.clone();
            let page = DrawingPage::Calendar(month.clone());
            let version = self.ink_saves.version();
            let read = cx.background_spawn(async move { client.drawings(page) });
            cx.spawn(async move |this, cx| {
                let result = read.await;
                let _ = this.update(cx, |this, cx| {
                    let ink = &mut this.calendar_ink;
                    if this.ink_saves.version() != version {
                        // Something was drawn or received since. Read again.
                        ink.months.remove(&month);
                    } else {
                        match result {
                            Ok(file) => ink.layer.load(|pin| month_of(pin.date) == month, &file),
                            Err(error) => {
                                let message = || format!("{error:#}");
                                this.calendar.error.get_or_insert_with(message);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Other devices may have changed the files.
    pub(in crate::ui) fn read_calendar_ink_again(&mut self) {
        self.ink_saves.invalidate();
        self.calendar_ink.months.clear();
    }

    pub(in crate::ui) fn reload_calendar_ink(&mut self, month: &str, message: String) {
        self.calendar_ink.months.remove(month);
        self.calendar_ink.layer.forget_steps();
        self.calendar.error = Some(message);
    }

    pub(super) fn toggle_calendar_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar_ink.on() {
            self.calendar_ink.stop();
            self.focus_shell(window, cx);
        } else {
            if self.calendar.busy() || !self.can_leave_calendar_form(cx) {
                return;
            }
            self.dismiss_calendar_details(window, cx);
            self.calendar.hovered_slot = None;
            self.calendar.error = None;
            self.calendar_ink.tools.tool = Some(Tool::Draw(ink::Kind::Pen));
            self.calendar_ink.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Drops an unfinished stroke, or else ends drawing.
    pub(in crate::ui) fn escape_calendar_ink(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.route, Route::Calendar { .. }) || !self.calendar_ink.on() {
            return false;
        }
        if !self.calendar_ink.layer.cancel() {
            self.toggle_calendar_drawing(window, cx);
        }
        cx.notify();
        true
    }

    /// The pencil button, with the tools beside it while drawing.
    pub(super) fn calendar_ink_tools(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.calendar.view == View::Year {
            return None;
        }
        let on = self.calendar_ink.on();
        let app = cx.weak_entity();
        let tools = on.then(|| {
            ink::row(
                &self.calendar_ink.tools,
                "calendar-ink",
                self.metrics().canvas_action,
                move |action, window, cx| {
                    let _ = app.update(cx, |this, cx| {
                        this.use_calendar_ink_tools(action, window, cx);
                    });
                },
            )
        });
        Some(div().flex().items_center().gap_1().children(tools).child(
            ink::draw_button("calendar-draw", on, self.metrics().canvas_action).on_click(
                cx.listener(|this, _, window, cx| this.toggle_calendar_drawing(window, cx)),
            ),
        ))
    }

    fn use_calendar_ink_tools(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calendar_ink.layer.cancel();
        self.calendar_ink.tools.apply(action);
        self.calendar_ink.focus.focus(window, cx);
        cx.notify();
    }

    /// Takes the drawing keys while drawing is on.
    pub(super) fn draws_on_calendar(&self, page: Div, cx: &mut Context<Self>) -> Div {
        page.when(self.calendar_ink.on(), |page| {
            page.track_focus(&self.calendar_ink.focus)
                .key_context("CastleInk")
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if !event.keystroke.modifiers.modified()
                        && let Some(tool) = Tool::shortcut(&event.keystroke.key)
                    {
                        this.use_calendar_ink_tools(Action::Tool(tool), window, cx);
                        cx.stop_propagation();
                    }
                }))
                .on_action(cx.listener(|this, _: &Undo, _, cx| this.step_calendar_ink(false, cx)))
                .on_action(cx.listener(|this, _: &Redo, _, cx| this.step_calendar_ink(true, cx)))
        })
    }

    pub(super) fn calendar_ink_surface(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let app = cx.weak_entity();
        self.calendar_ink.on().then(|| {
            ink::surface(move |pointer, at, window, cx| {
                app.update(cx, |this, cx| {
                    this.draw_on_calendar(pointer, at, window, cx)
                })
                .unwrap_or(false)
            })
        })
    }

    fn draw_on_calendar(
        &mut self,
        pointer: Pointer,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.calendar.view;
        let ink = &mut self.calendar_ink;
        let frame_of = ink.frame_of();
        match pointer {
            Pointer::Down => {
                ink.tools.styles_open = false;
                ink.focus.focus(window, cx);
                if let Some(start) = ink.nearest(view, at) {
                    ink.layer.begin(&ink.tools, at, start, frame_of);
                }
            }
            _ if !ink.layer.is_drawing() => return false,
            Pointer::Move => ink.layer.extend(at, false, frame_of),
            Pointer::Up => {
                let change = ink.layer.finish(at, frame_of);
                self.save_calendar_ink(change, cx);
            }
            Pointer::Cancel => {
                ink.layer.cancel();
            }
        }
        cx.notify();
        true
    }

    fn step_calendar_ink(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.calendar_ink.layer.cancel();
        let change = self.calendar_ink.layer.step(forward);
        self.save_calendar_ink(change, cx);
        cx.notify();
    }

    fn save_calendar_ink(&mut self, change: Option<Change<Pin>>, cx: &mut Context<Self>) {
        let pages =
            change.map(|change| change.by_page(|pin| DrawingPage::Calendar(month_of(pin.date))));
        for (page, change) in pages.into_iter().flatten() {
            self.save_ink(page, change, cx);
        }
    }
}
