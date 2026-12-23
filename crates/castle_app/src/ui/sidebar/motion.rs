//! The slide that shows and hides a sidebar. The panel and its button in the
//! top bar read the same position, so they always move together.

use std::time::Instant;

use gpui::{Context, Div, SpringConfig, SpringState, Window, div, prelude::*, px, rgb};

use super::{super::CastleApp, SidebarApp};

/// Critically damped, so the panel never swings past its edge.
const SLIDE: SpringConfig = SpringConfig::new(600., 49., 1.);
/// About a pixel of the panel, so a slide does not creep to its end.
const REST: f32 = 0.004;

/// Where the sidebar is between hidden (0) and open (1).
#[derive(Default)]
pub(in crate::ui) struct SidebarMotion {
    /// The app on screen, and whether its sidebar covers the page.
    place: Option<(SidebarApp, bool)>,
    spring: SpringState,
    /// When the last frame of a slide was drawn. `None` at rest.
    drawn_at: Option<Instant>,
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
        let target = if open { 1. } else { 0. };
        let moved = std::mem::replace(&mut self.place, place) != place;
        let elapsed = self.drawn_at.map_or(0., |drawn| {
            now.saturating_duration_since(drawn).as_secs_f32()
        });
        self.spring = SLIDE.step(self.spring, target, elapsed);
        if moved || reduce_motion || SLIDE.is_settled(self.spring, target, REST) {
            self.spring = SpringState {
                position: target,
                velocity: 0.,
            };
            self.drawn_at = None;
            return false;
        }
        self.drawn_at = Some(now);
        true
    }

    pub(super) fn shown(&self) -> f32 {
        self.spring.position.clamp(0., 1.)
    }
}

impl CastleApp {
    pub(in crate::ui) fn animate_sidebar(&mut self, window: &Window, cx: &Context<Self>) {
        let place = self
            .sidebar_app()
            .map(|app| (app, self.view_settings.narrow));
        let open = self.sidebar_visible();
        let now = cx.background_executor().now();
        if self
            .view_settings
            .sidebar_motion
            .advance(place, open, cx.reduce_motion(), now)
        {
            window.request_animation_frame();
        }
    }
}

/// A window whose left pane is filled while the sidebar is open and narrows
/// to a line as it hides.
pub(super) fn sidebar_glyph(shown: f32, color: u32) -> Div {
    div()
        .relative()
        .flex_none()
        .w(px(16.))
        .h(px(13.))
        .rounded(px(3.5))
        .border(px(1.5))
        .border_color(rgb(color))
        .child(
            div()
                .debug_selector(|| "sidebar-glyph-pane".into())
                .absolute()
                .top(px(1.5))
                .bottom(px(1.5))
                .left(px(1.5))
                .w(px(1.5 + 3.5 * shown))
                .rounded(px(1.))
                .bg(rgb(color)),
        )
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
