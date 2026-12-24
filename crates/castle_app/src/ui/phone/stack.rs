//! Each phone tab is a stack of screens above its root, such as a task's
//! details above the task list. This module goes back through that stack, by
//! button or by swiping from the leading edge, and returns to its root.

use super::{
    PhoneTab,
    navigation::{Arrival, PUSH_FROM},
};
use crate::{
    route::Route,
    ui::{
        CastleApp,
        route_history::{HistoryDirection, Navigation},
    },
};
use gpui::{BackGestureEvent, BackGesturePhase, Context, Window};
use std::time::Instant;

impl CastleApp {
    /// How many screens `tab` has pushed above its root.
    pub(super) fn phone_depth(&self, tab: PhoneTab) -> usize {
        match tab {
            PhoneTab::Todo => self.phone_task_depth(),
            PhoneTab::Calendar => self.phone_calendar_depth(),
            PhoneTab::Documents => self
                .phone
                .as_ref()
                .map_or(0, |phone| phone.history(PhoneTab::Documents).index()),
            PhoneTab::Chat
            | PhoneTab::Agents
            | PhoneTab::Canvas
            | PhoneTab::Search
            | PhoneTab::Settings => 0,
            PhoneTab::People => self.phone_people_depth(),
        }
    }

    /// Whether the screen beneath the active one, the one a back step
    /// returns to, scrolls beneath the tab bar.
    pub(super) fn phone_scrolls_under_tabs_beneath(&self, tab: PhoneTab) -> bool {
        match tab {
            PhoneTab::Todo | PhoneTab::Calendar => self.phone_depth(tab) == 1,
            // Folders and notes, and the profile and lists, all do.
            PhoneTab::Documents | PhoneTab::People | PhoneTab::Search | PhoneTab::Settings => true,
            PhoneTab::Chat | PhoneTab::Agents | PhoneTab::Canvas => false,
        }
    }

    /// Whether the active screen lets its content scroll beneath the tab
    /// bar. Lists do, and pad their ends to clear it; forms stop above it.
    pub(super) fn phone_scrolls_under_tabs(&self, tab: PhoneTab) -> bool {
        match tab {
            PhoneTab::Todo | PhoneTab::Calendar => self.phone_depth(tab) == 0,
            PhoneTab::Documents => {
                self.editor.is_none()
                    && matches!(self.route, Route::Library { .. } | Route::Note(_))
            }
            // The canvas keeps its controls clear of the bar.
            PhoneTab::Chat | PhoneTab::Agents | PhoneTab::Canvas => false,
            PhoneTab::People => self.phone_people_scrolls_under(),
            PhoneTab::Search | PhoneTab::Settings => true,
        }
    }

    /// Goes back one screen in the active tab, returning whether it did.
    /// Unsaved-change guards may keep the screen where it is.
    pub(super) fn phone_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.phone.as_ref().map(|phone| phone.active) else {
            return false;
        };
        let before = self.phone_depth(tab);
        if before == 0 {
            return false;
        }
        match tab {
            PhoneTab::Todo => self.close_task_overlays(cx),
            PhoneTab::Calendar => {
                self.close_calendar_details(window, cx);
            }
            PhoneTab::Documents => {
                self.traverse_route_history(HistoryDirection::Back, window, cx);
            }
            PhoneTab::Chat
            | PhoneTab::Agents
            | PhoneTab::Canvas
            | PhoneTab::Search
            | PhoneTab::Settings => {}
            PhoneTab::People => self.phone_people_back(cx),
        }
        self.phone_depth(tab) < before
    }

    /// Returns the active tab to its root screen at once, without sliding.
    /// At the root already, scrolls its list back to the top instead.
    pub(super) fn phone_pop_to_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let tab = phone.active;
        phone.back_progress = None;
        phone.popping = None;
        let depth = self.phone_depth(tab);
        if depth == 0 {
            match tab {
                PhoneTab::Todo => self.phone_tasks_to_top(),
                PhoneTab::People => self.phone_people_to_top(),
                PhoneTab::Documents if matches!(self.route, Route::Note(_)) => {
                    self.note_scroll.set_offset(gpui::Point::default());
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.screen.get_mut().arrive(Arrival::Snap);
        }
        if tab == PhoneTab::Documents {
            // One traversal, so only the root route loads.
            self.navigate_with_history(Navigation::Traverse(0), cx);
        } else {
            // Each step closes one layer; a guard that refuses stops the walk.
            while self.phone_depth(tab) > 0 && self.phone_back(window, cx) {}
        }
        cx.notify();
    }

    /// Goes back one screen the way a back button does: the top screen
    /// slides off over the one beneath, then the tab goes back.
    pub(in crate::ui) fn phone_pop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_phone_pop(0., 0., window, cx);
    }

    fn start_phone_pop(
        &mut self,
        from: f32,
        velocity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_ref() else {
            return;
        };
        let depth = self.phone_depth(phone.active);
        if phone.popping.is_some() || depth == 0 {
            return;
        }
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let pop = phone.screen.get_mut().pop(from, velocity);
        phone.popping = Some(pop);
        phone.back_progress = None;
        if cx.reduce_motion() {
            self.finish_phone_pop(pop, window, cx);
        } else {
            Self::advance_phone_pop(pop, depth, window, cx);
        }
        cx.notify();
    }

    fn advance_phone_pop(
        pop: super::navigation::Pop,
        depth: usize,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let owner = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = owner.update(cx, |this, cx| {
                let Some(phone) = this
                    .phone
                    .as_ref()
                    .filter(|phone| phone.popping == Some(pop))
                else {
                    return;
                };
                if this.phone_depth(phone.active) != depth {
                    this.phone.as_mut().unwrap().popping = None;
                } else if cx.reduce_motion() || pop.position(pop.started.elapsed()).is_none() {
                    this.finish_phone_pop(pop, window, cx);
                    return;
                } else {
                    Self::advance_phone_pop(pop, depth, window, cx);
                }
                cx.notify();
            });
        });
    }

    fn finish_phone_pop(
        &mut self,
        pop: super::navigation::Pop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self
            .phone
            .as_mut()
            .filter(|phone| phone.popping == Some(pop))
        else {
            return;
        };
        phone.popping = None;
        phone.screen.get_mut().arrive(Arrival::Snap);
        if !self.phone_back(window, cx)
            && let Some(phone) = self.phone.as_mut()
        {
            phone.screen.get_mut().arrive(Arrival::From(PUSH_FROM));
        }
        cx.notify();
    }

    /// Drives the leading-edge back swipe: the screen follows the finger,
    /// then either leaves to reveal the one beneath or springs back.
    pub(super) fn phone_back_gesture(
        &mut self,
        event: &BackGestureEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        match event.phase {
            BackGesturePhase::Started => {
                phone.back_progress = Some(0.);
                phone.back_velocity = 0.;
                phone.back_sample = Some((Instant::now(), 0.));
            }
            BackGesturePhase::Progressed => {
                if phone.back_progress.is_some() {
                    let now = Instant::now();
                    if let Some((last, previous)) = phone.back_sample.replace((now, event.progress))
                    {
                        let elapsed = now.duration_since(last).as_secs_f32().max(0.001);
                        phone.back_velocity = ((event.progress - previous) / elapsed).clamp(0., 8.);
                    }
                    phone.back_progress = Some(event.progress);
                }
            }
            BackGesturePhase::Committed => {
                // The screen slides on from where the finger let it go.
                let progress = phone.back_progress.take().unwrap_or(0.);
                let velocity = if phone
                    .back_sample
                    .take()
                    .is_some_and(|(last, _)| last.elapsed().as_millis() < 80)
                {
                    phone.back_velocity
                } else {
                    0.
                };
                self.start_phone_pop(progress, velocity, window, cx);
            }
            BackGesturePhase::Cancelled => {
                let progress = phone.back_progress.take().unwrap_or(0.);
                phone.screen.get_mut().arrive(Arrival::From(progress));
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_app::SessionLauncher;

    #[gpui::test]
    fn back_release_uses_velocity_and_reduced_motion_commits_immediately(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::ui::{form_factor::FormFactor, phone::navigation::ScreenMemo};
        use std::time::Duration;
        let mut memo = ScreenMemo::default();
        let slow = memo.pop(0.35, 0.);
        let flick = memo.pop(0.35, 4.);
        assert!(
            flick.position(Duration::from_millis(40)) > slow.position(Duration::from_millis(40))
        );
        assert!(memo.pop(0.9999, 0.).position(Duration::ZERO).is_none());
        let temp = tempfile::tempdir().unwrap();
        cx.update(crate::theme::init_kit);
        let (app, cx) = cx.add_window_view(|_, cx| {
            CastleApp::with_layout(
                SessionLauncher::new(temp.path(), temp.path().join("cache")),
                Ok(vec![]),
                Ok(None),
                FormFactor::Phone,
                cx,
            )
        });
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |this, cx| {
                this.library_chooser_visible = false;
                this.navigate(Route::Note("example".into()), cx);
                assert_eq!(this.phone_depth(PhoneTab::Documents), 1);
                this.phone_pop(window, cx);
                assert_eq!(this.phone_depth(PhoneTab::Documents), 0);
                assert!(this.phone.as_ref().unwrap().popping.is_none());
            });
        });
    }
}
