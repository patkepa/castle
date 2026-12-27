//! The slide that shows and hides a sidebar. The panel and its button in the
//! top bar read the same position, so they always move together.

use std::time::Instant;

use gpui::{Context, Window};

use super::{super::CastleApp, SidebarApp};
use crate::ui::motion::{PANEL_SLIDE, Reveal};

/// Where the sidebar is between hidden (0) and open (1).
#[derive(Default)]
pub(in crate::ui) struct SidebarMotion {
    /// The app on screen, and whether its sidebar covers the page.
    place: Option<(SidebarApp, bool)>,
    slide: Reveal,
}

impl SidebarMotion {
    /// Moves towards `open` and returns whether the slide needs another frame.
    /// A sidebar that belongs to another page starts at rest.
    fn advance(
        &mut self,
        place: Option<(SidebarApp, bool)>,
        open: bool,
        reduce_motion: bool,
        now: Instant,
    ) -> bool {
        let moved = std::mem::replace(&mut self.place, place) != place;
        self.slide
            .advance(PANEL_SLIDE, open, moved || reduce_motion, now)
    }

    pub(super) fn shown(&self) -> f32 {
        self.slide.shown()
    }
}

impl CastleApp {
    pub(in crate::ui) fn animate_sidebar(&mut self, window: &Window, cx: &Context<Self>) {
        let place = self
            .sidebar_app()
            .map(|app| (app, self.view_settings.narrow));
        let open = self.sidebar_visible();
        let now = cx.background_executor().now();
        if let Some(shown) = self.sidebar_drag().filter(|_| !cx.reduce_motion()) {
            self.view_settings.sidebar_motion.slide.seek(shown);
            return;
        }
        if self
            .view_settings
            .sidebar_motion
            .advance(place, open, cx.reduce_motion(), now)
        {
            window.request_animation_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const TASKS: Option<(SidebarApp, bool)> = Some((SidebarApp::Tasks, false));
    const FRAME: Duration = Duration::from_millis(16);

    fn open_at(now: Instant) -> SidebarMotion {
        let mut motion = SidebarMotion::default();
        assert!(!motion.advance(TASKS, true, false, now));
        assert_eq!(motion.shown(), 1.);
        motion
    }

    #[test]
    fn a_slide_starts_where_it_rested_and_comes_to_rest_hidden() {
        let mut now = Instant::now();
        let mut motion = open_at(now);
        // Time spent at rest is not part of the slide.
        now += Duration::from_secs(5);
        assert!(motion.advance(TASKS, false, false, now));
        assert_eq!(motion.shown(), 1.);
        let mut last = 1.;
        let started = now;
        loop {
            now += FRAME;
            let moving = motion.advance(TASKS, false, false, now);
            assert!(motion.shown() < last);
            last = motion.shown();
            if !moving {
                break;
            }
        }
        assert_eq!(last, 0.);
        assert!(now - started < Duration::from_millis(500));
    }

    #[test]
    fn a_second_toggle_turns_the_slide_around_without_a_jump() {
        let mut now = Instant::now();
        let mut motion = open_at(now);
        for _ in 0..5 {
            motion.advance(TASKS, false, false, now);
            now += FRAME;
        }
        let before = motion.shown();
        assert!(motion.advance(TASKS, true, false, now));
        assert!((motion.shown() - before).abs() < 0.25);
        assert!(motion.shown() < 1.);
    }

    #[test]
    fn another_page_and_reduced_motion_skip_the_slide() {
        let now = Instant::now();
        let mut motion = open_at(now);
        assert!(!motion.advance(Some((SidebarApp::Canvas, false)), false, false, now));
        assert_eq!(motion.shown(), 0.);
        assert!(!motion.advance(Some((SidebarApp::Canvas, false)), true, true, now));
        assert_eq!(motion.shown(), 1.);
    }
}
