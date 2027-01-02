//! Swiping a task row sideways, as in Mail and Reminders.
//!
//! A swipe to the right completes the task, or reopens a completed one, when
//! the finger lets go past a threshold. A swipe to the left uncovers actions.
//! Only iPhone offers a full swipe to delete with Undo. The Taptic Engine
//! taps as the finger crosses a threshold that would act on release.
//!
//! GPUI locks a touch pan to its first direction, so a sideways swipe
//! reaches the row as horizontal scroll events while the list, which only
//! scrolls vertically, never sees it.

use castle_runtime::{Task, TaskStatus};
use chrono::Local;
use gpui::{
    Anchor, AnimationExt, Context, Div, Hsla, ScrollDelta, ScrollEvent, ScrollSource, SharedString,
    SpringAnimation, SpringConfig, Stateful, TouchPhase, div, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Selectable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    menu::DropdownMenu,
};

use super::form::quick::date_choices;
use crate::{
    theme::*,
    ui::{
        CastleApp, brick,
        controls::stone_button,
        haptics::{self, Impact},
        icons::icon,
    },
};

/// How far right the finger must carry a row to complete it on release.
const COMPLETE_AT: f32 = 72.;
/// How far left it must go to leave the actions showing.
const OPEN_AT: f32 = 48.;
/// How far left it must go to delete without a tap.
const DELETE_AT: f32 = 240.;
const ACTION: f32 = 76.;
const ACTIONS: f32 = 2. * ACTION;
/// Past this the row follows the finger rightward more and more slowly.
const LEAD: f32 = 120.;
/// Settles a released row without overshooting.
const SETTLE: SpringConfig = SpringConfig::new(420.0, 41.0, 1.0);
const IDLE: u32 = 0x3a3a3c;
const DATE: u32 = 0x5e5ce6;
const DELETE: u32 = 0xff453a;

/// What letting go of a swiped row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Release {
    Close,
    Open,
    Complete,
    Delete,
}

/// What a release after `travel` does, for a row that started the swipe
/// with its actions showing when `started_open`.
pub(super) fn release(travel: f32, started_open: bool) -> Release {
    if travel <= -DELETE_AT {
        Release::Delete
    } else if travel
        <= if started_open {
            24. - ACTIONS
        } else {
            -OPEN_AT
        }
    {
        Release::Open
    } else if travel >= COMPLETE_AT && !started_open {
        Release::Complete
    } else {
        Release::Close
    }
}

/// Where the row draws for `travel`: with the finger to the left, and
/// following ever more slowly past [`LEAD`] to the right.
fn offset(travel: f32) -> f32 {
    if travel > LEAD {
        LEAD + (travel - LEAD) * 0.35
    } else {
        travel
    }
}

/// A row being swiped, or the last one swiped as it settles.
pub(in crate::ui) struct RowSwipe {
    id: String,
    /// How far the finger has carried the row from its resting place.
    travel: f32,
    started_open: bool,
    dragging: bool,
    /// What a release now would do, so a change can tap.
    armed: Release,
    /// Where a released row springs from and comes to rest.
    from: f32,
    to: f32,
    serial: u64,
}

impl RowSwipe {
    fn is_open(&self) -> bool {
        self.dragging || self.to < 0.
    }
}

impl CastleApp {
    pub(super) fn swipe_open_for(&self, id: &str) -> bool {
        self.tasks
            .swipe
            .as_ref()
            .is_some_and(|swipe| swipe.id == id && swipe.is_open())
    }

    fn can_swipe(&self, id: &str) -> bool {
        self.client.is_some() && !self.tasks.busy.contains(id) && !self.task_form_edits(id)
    }

    /// Follows a sideways pan on the row of task `id`.
    fn task_row_scroll(&mut self, id: &str, event: &ScrollEvent, cx: &mut Context<Self>) {
        let (ScrollSource::Touch, ScrollDelta::Pixels(delta)) = (event.source, event.delta) else {
            return;
        };
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        // A tablet keeps the inspector’s two-tap Trash confirmation, even
        // on a full swipe. Stop at the width of the actions.
        let confirm = self.policy().confirms_task_delete;
        let travel = |distance: f32| {
            if confirm {
                distance.max(-ACTIONS)
            } else {
                distance
            }
        };
        match event.touch_phase {
            TouchPhase::Started => {
                if dx == 0. || dy != 0. {
                    // Scrolling the list puts any open row away.
                    if dy != 0. {
                        self.close_task_swipe(cx);
                    }
                    return;
                }
                if !self.can_swipe(id) {
                    return;
                }
                cx.stop_propagation();
                let rest = self
                    .tasks
                    .swipe
                    .as_ref()
                    .filter(|swipe| swipe.id == id && !swipe.dragging)
                    .map_or(0., |swipe| swipe.to);
                let travel = travel(rest + dx);
                let started_open = rest < 0.;
                if confirm && !started_open {
                    self.tasks.pending_delete = None;
                }
                self.tasks.swipe = Some(RowSwipe {
                    id: id.to_owned(),
                    travel,
                    started_open,
                    dragging: true,
                    armed: release(travel, started_open),
                    from: 0.,
                    to: 0.,
                    serial: 0,
                });
                cx.notify();
            }
            TouchPhase::Moved | TouchPhase::Ended | TouchPhase::Cancelled => {
                let Some(swipe) = self
                    .tasks
                    .swipe
                    .as_mut()
                    .filter(|swipe| swipe.id == id && swipe.dragging)
                else {
                    return;
                };
                cx.stop_propagation();
                swipe.travel = travel(swipe.travel + dx);
                let now = release(swipe.travel, swipe.started_open);
                if now != swipe.armed {
                    let acts = |release| matches!(release, Release::Complete | Release::Delete);
                    if acts(now) || acts(swipe.armed) {
                        haptics::impact(Impact::Light, 0.7);
                    }
                    swipe.armed = now;
                }
                if event.touch_phase == TouchPhase::Cancelled {
                    swipe.armed = if swipe.started_open {
                        Release::Open
                    } else {
                        Release::Close
                    };
                }
                if event.touch_phase != TouchPhase::Moved {
                    self.release_task_swipe(cx);
                }
                cx.notify();
            }
        }
    }

    fn release_task_swipe(&mut self, cx: &mut Context<Self>) {
        self.tasks.swipe_serial += 1;
        let serial = self.tasks.swipe_serial;
        let Some(swipe) = self.tasks.swipe.as_mut() else {
            return;
        };
        swipe.dragging = false;
        swipe.from = offset(swipe.travel);
        swipe.serial = serial;
        swipe.to = match swipe.armed {
            Release::Open => -ACTIONS,
            // Slides the row on out of sight as it goes.
            Release::Delete => -2000.,
            Release::Close | Release::Complete => 0.,
        };
        let id = swipe.id.clone();
        let armed = swipe.armed;
        match armed {
            Release::Complete if self.on_tablet() => {
                if self.can_swipe(&id)
                    && let Some(task) = self
                        .library_state
                        .snapshot()
                        .and_then(|library| library.tasks.iter().find(|task| task.id == id))
                {
                    let status = if task.status == TaskStatus::Done {
                        TaskStatus::Todo
                    } else {
                        TaskStatus::Done
                    };
                    self.change_task_status(id, status, cx);
                }
            }
            Release::Complete => self.toggle_phone_task_done(id, cx),
            Release::Delete => self.request_delete_task(id, cx),
            Release::Close if self.tasks.pending_delete.as_ref() == Some(&id) => {
                self.tasks.pending_delete = None;
            }
            Release::Open | Release::Close => {}
        }
    }

    /// Slides an open row shut, returning whether one was open.
    pub(super) fn close_task_swipe(&mut self, cx: &mut Context<Self>) -> bool {
        self.tasks.swipe_serial += 1;
        let serial = self.tasks.swipe_serial;
        let Some(swipe) = self.tasks.swipe.as_mut().filter(|swipe| swipe.is_open()) else {
            return false;
        };
        swipe.from = if swipe.dragging {
            offset(swipe.travel)
        } else {
            swipe.to
        };
        if self.tasks.pending_delete.as_ref() == Some(&swipe.id) {
            self.tasks.pending_delete = None;
        }
        swipe.to = 0.;
        swipe.dragging = false;
        swipe.serial = serial;
        cx.notify();
        true
    }

    /// Puts `row` on a track that slides sideways, over the actions a swipe
    /// uncovers.
    pub(super) fn swipeable_task(
        &self,
        task: &Task,
        row: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = task.id.clone();
        let swipe = self
            .tasks
            .swipe
            .as_ref()
            .filter(|swipe| swipe.id == task.id);
        let (leading, trailing) = match swipe {
            Some(swipe) if swipe.dragging => (swipe.travel > 0., swipe.travel < 0.),
            Some(swipe) => (swipe.from > 0., swipe.from < 0. || swipe.to < 0.),
            None => (false, false),
        };
        let armed = swipe.map(|swipe| swipe.armed);
        let row = row.relative().w_full();
        let row = match swipe {
            Some(swipe) if swipe.dragging => row.left(px(offset(swipe.travel))).into_any_element(),
            Some(swipe) => row
                .with_spring(
                    SharedString::from(format!("task-swipe-settle-{}", swipe.serial)),
                    SpringAnimation::new(SETTLE)
                        .to(swipe.to)
                        .from(swipe.from)
                        .with_epsilon(0.05),
                    |row, offset: f32| row.left(px(offset)),
                )
                .into_any_element(),
            None => row.into_any_element(),
        };
        div()
            .id(SharedString::from(format!("task-swipe-{id}")))
            .relative()
            .flex_none()
            .w_full()
            .overflow_hidden()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                this.task_row_scroll(&id, event, cx);
            }))
            .when(leading, |track| {
                track.child(leading_action(
                    self.on_tablet(),
                    task.status == TaskStatus::Done,
                    armed == Some(Release::Complete),
                ))
            })
            .when(trailing, |track| {
                track.child(self.trailing_actions(task, armed == Some(Release::Delete), cx))
            })
            .child(row)
    }

    /// On iPad the actions use the existing inspector and Trash confirmation.
    /// On iPhone, a long swipe replaces the date menu with Delete.
    fn trailing_actions(&self, task: &Task, deleting: bool, cx: &mut Context<Self>) -> Div {
        let layer = div()
            .absolute()
            .inset_0()
            .flex()
            .justify_end()
            .bg(rgb(if self.on_tablet() {
                brick::GROUND
            } else {
                DELETE
            }));
        if deleting {
            return layer
                .items_center()
                .pr_6()
                .child(action_label("trash", "Delete", TEXT));
        }
        if self.on_tablet() {
            let layer = layer.gap(px(brick::GAP));
            let slot = || {
                self.brick
                    .slab()
                    .w(px(ACTION - brick::GAP))
                    .h_full()
                    .flex_none()
            };
            // While the row springs shut, paint the colors underneath it but
            // remove the covered buttons from hit testing and VoiceOver.
            if !self.swipe_open_for(&task.id) {
                return layer.child(slot()).child(slot());
            }
            let edit = task.id.clone();
            let trash = task.id.clone();
            let confirm = self.tasks.pending_delete.as_deref() == Some(&trash);
            let label = if confirm { "Confirm" } else { "Trash" };
            return layer
                .child(
                    slot().child(
                        stone_button("swipe-edit", cx)
                            .px_0()
                            .w_full()
                            .accessibility_label(format!("Edit {}", task.title))
                            .child(action_label("edit", "Edit", TEXT))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_task_swipe(cx);
                                this.open_task_form(Some(&edit), window, cx);
                            })),
                    ),
                )
                .child(
                    slot().child(
                        stone_button("swipe-trash", cx)
                            .px_0()
                            .w_full()
                            .debug_selector(|| "swipe-trash".into())
                            .accessibility_label(format!("{label} {}", task.title))
                            .child(action_label("trash", label, DANGER))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.request_delete_task(trash.clone(), cx);
                                if confirm {
                                    this.close_task_swipe(cx);
                                }
                            })),
                    ),
                );
        }
        let delete = {
            let id = task.id.clone();
            action_button("phone-swipe-delete", DELETE, cx)
                .accessibility_label(format!("Delete {}", task.title))
                .child(action_label("trash", "Delete", TEXT))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_task_swipe(cx);
                    this.request_delete_task(id.clone(), cx);
                }))
        };
        layer.child(self.swipe_date_button(task, cx)).child(delete)
    }

    /// Date: a menu of near days, or the full form for any other.
    fn swipe_date_button(&self, task: &Task, cx: &mut Context<Self>) -> impl IntoElement {
        let dropdown = self.dropdown();
        let app = cx.weak_entity();
        let id = task.id.clone();
        action_button("phone-swipe-date", DATE, cx)
            .accessibility_label(format!("Change the date of {}", task.title))
            .child(action_label("calendar", "Date", TEXT))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                let today = Local::now().date_naive();
                let menu = date_choices(today).into_iter().fold(
                    dropdown.menu(menu, window),
                    |menu, (label, date)| {
                        let app = app.clone();
                        let id = id.clone();
                        menu.item(dropdown.item(label).on_click(move |_, _, cx| {
                            let _ = app.update(cx, |view, cx| {
                                view.close_task_swipe(cx);
                                view.set_phone_task_date(&id, date, label, cx);
                            });
                        }))
                    },
                );
                let app = app.clone();
                let id = id.clone();
                menu.separator()
                    .item(
                        dropdown
                            .item("Pick a date…")
                            .on_click(move |_, window, cx| {
                                let _ = app.update(cx, |view, cx| {
                                    view.close_task_swipe(cx);
                                    view.open_phone_task_detail(
                                        &id,
                                        Some(super::phone::DetailRow::Due),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
            })
    }
}

/// Uncovered by a swipe to the right: grey until letting go would act.
fn leading_action(tablet: bool, done: bool, armed: bool) -> Div {
    let color = match (tablet, armed) {
        (true, true) => BUTTON_HOVER,
        (true, false) => RAISED,
        (false, true) => ACCENT,
        (false, false) => IDLE,
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .pl_6()
        .bg(rgb(color))
        .child(if done {
            action_label("undo", "Reopen", TEXT)
        } else {
            action_label("tick", "Done", TEXT)
        })
}

fn action_label(name: &'static str, label: &'static str, ink: u32) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_0p5()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(ink))
        .child(icon(name, 20, ink))
        .child(label)
}

fn action_button(id: impl Into<gpui::ElementId>, color: u32, cx: &mut gpui::App) -> Button {
    let fill: Hsla = rgb(color).into();
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(fill)
                .foreground(rgb(TEXT).into())
                .hover(fill)
                .active(fill),
        )
        // The Kit draws a custom fill faintly; selected, it paints `active`.
        .selected(true)
        .rounded_none()
        .w(px(ACTION))
        .h_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_swipe_springs_back() {
        assert_eq!(release(30., false), Release::Close);
        assert_eq!(release(-30., false), Release::Close);
    }

    #[test]
    fn swiping_right_completes_and_left_uncovers_or_deletes() {
        assert_eq!(release(COMPLETE_AT, false), Release::Complete);
        assert_eq!(release(-OPEN_AT, false), Release::Open);
        assert_eq!(release(-DELETE_AT, false), Release::Delete);
    }

    #[test]
    fn an_open_row_closes_when_pushed_back_and_never_completes() {
        let open = -ACTIONS;
        assert_eq!(release(open, true), Release::Open);
        assert_eq!(release(open + 30., true), Release::Close);
        assert_eq!(release(open + 400., true), Release::Close);
        assert_eq!(release(open - 100., true), Release::Delete);
    }

    #[test]
    fn the_row_resists_past_its_lead() {
        assert_eq!(offset(-300.), -300.);
        assert_eq!(offset(LEAD), LEAD);
        assert!(offset(LEAD + 100.) < LEAD + 50.);
    }
}
