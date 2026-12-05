//! Where the tab bar and the action orb sit as the phone turns.
//!
//! They stay on the phone's physical bottom edge, as the Camera app's
//! controls do. In landscape that edge is a side of the screen, so the bar
//! stands upright in a narrow column there and the screen keeps its full
//! height. The orb keeps its place beside the bar's "More" end, where it sat
//! in portrait.
//!
//! The interface turns without UIKit's animation, so neither moves on the
//! phone as it turns. Only their icons turn, from where they stood to
//! upright.

use gpui::{Pixels, Styled, Window};
use std::{
    cell::Cell,
    f32::consts::{FRAC_PI_2, PI},
    time::{Duration, Instant},
};

/// How long an icon takes to turn upright after the phone turns.
const TURN: Duration = Duration::from_millis(380);

/// The screen edge holding the tab bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Dock {
    /// Portrait: the bar runs along the bottom, slot 0 on the left.
    Bottom,
    /// Landscape with the phone's bottom on the left: slot 0 at the top.
    Left,
    /// Landscape with the phone's bottom on the right: slot 0 at the bottom.
    Right,
}

impl Dock {
    pub(in crate::ui) fn is_side(self) -> bool {
        self != Self::Bottom
    }

    /// Where slot `index` of `count` lies along the bar, from its leading
    /// end: the left in portrait, the top in landscape.
    pub(super) fn place(self, index: f32, count: f32) -> f32 {
        match self {
            Self::Right => count - 1. - index,
            Self::Bottom | Self::Left => index,
        }
    }

    /// How far the interface is turned clockwise from the phone's portrait.
    fn angle(self) -> f32 {
        match self {
            Self::Bottom => 0.,
            // The phone turned counter-clockwise, so the interface turned
            // clockwise against it.
            Self::Right => FRAC_PI_2,
            Self::Left => -FRAC_PI_2,
        }
    }

    /// Places `element` `offset` in from this dock's side edge.
    pub(super) fn inset<E: Styled>(self, element: E, offset: Pixels) -> E {
        match self {
            Self::Left => element.left(offset),
            Self::Right | Self::Bottom => element.right(offset),
        }
    }
}

/// The edge of the interface the phone's physical bottom lies along.
pub(in crate::ui) fn dock() -> Dock {
    #[cfg(target_os = "ios")]
    {
        unsafe extern "C" {
            fn castle_tab_bar_edge() -> i32;
        }
        match unsafe { castle_tab_bar_edge() } {
            1 => Dock::Left,
            2 => Dock::Right,
            _ => Dock::Bottom,
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        Dock::Bottom
    }
}

#[derive(Clone, Copy)]
struct Turning {
    dock: Dock,
    /// The icons' turn, clockwise, when the phone last turned.
    from: f32,
    at: Instant,
}

thread_local! {
    static TURNING: Cell<Option<Turning>> = const { Cell::new(None) };
}

/// How far an icon on the bar or orb has yet to turn, clockwise, to stand
/// upright after the phone turned. Asks for frames until it does.
pub(super) fn icon_turn(dock: Dock, window: &mut Window) -> f32 {
    TURNING.with(|turning| {
        let now = Instant::now();
        let current = match turning.get() {
            None => {
                turning.set(Some(Turning {
                    dock,
                    from: 0.,
                    at: now,
                }));
                return 0.;
            }
            Some(state) if state.dock != dock => {
                // An icon upright in the old interface stands at the
                // difference between the two turns in the new one.
                let from = remaining(state, now) + wrap(state.dock.angle() - dock.angle());
                let state = Turning {
                    dock,
                    from,
                    at: now,
                };
                turning.set(Some(state));
                state
            }
            Some(state) => state,
        };
        let left = remaining(current, now);
        if left != 0. {
            window.request_animation_frame();
        }
        left
    })
}

fn remaining(turning: Turning, now: Instant) -> f32 {
    let progress = (now - turning.at).as_secs_f32() / TURN.as_secs_f32();
    if progress >= 1. {
        return 0.;
    }
    // Eases out, like UIKit's rotation of the Camera app's controls.
    turning.from * (1. - progress).powi(3)
}

/// `angle` within half a turn either way, so an icon takes the short way.
fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(2. * PI) - PI
}

/// Makes the interface turn without UIKit's animation, once.
pub(super) fn hold_still_when_turning() {
    #[cfg(target_os = "ios")]
    {
        unsafe extern "C" {
            fn castle_turn_without_animation_start();
        }
        unsafe { castle_turn_without_animation_start() }
    }
}

/// The space between the screen's side edge and the bar's column. The home
/// indicator's side has no sensor housing, so the column sits inside the
/// safe area there.
pub(super) const EDGE: f32 = 12.;
/// The column holding the upright bar.
pub(super) const COLUMN: f32 = 64.;
/// The space at the column's ends.
pub(super) const END: f32 = 10.;
/// How much of the screen's width the column keeps clear.
pub(super) const GUTTER: f32 = EDGE + COLUMN + 8.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_slot_stays_at_the_phones_physical_left() {
        assert_eq!(Dock::Bottom.place(0., 5.), 0.);
        // Turned clockwise, the phone's left edge is at the top.
        assert_eq!(Dock::Left.place(0., 5.), 0.);
        // Turned counter-clockwise, it is at the bottom.
        assert_eq!(Dock::Right.place(0., 5.), 4.);
        assert_eq!(Dock::Right.place(4., 5.), 0.);
    }

    #[test]
    fn icons_turn_the_short_way_back_to_upright() {
        let at = Instant::now();
        let from = |old: Dock, new: Dock| wrap(old.angle() - new.angle());
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // Turned counter-clockwise, upright icons now lean a quarter turn
        // counter-clockwise, and turn clockwise back.
        assert!(close(from(Dock::Bottom, Dock::Right), -FRAC_PI_2));
        assert!(close(from(Dock::Bottom, Dock::Left), FRAC_PI_2));
        assert!(close(from(Dock::Right, Dock::Bottom), FRAC_PI_2));
        assert!(close(from(Dock::Left, Dock::Right).abs(), PI));
        let turning = Turning {
            dock: Dock::Right,
            from: -FRAC_PI_2,
            at,
        };
        assert_eq!(remaining(turning, at), -FRAC_PI_2);
        assert_eq!(remaining(turning, at + TURN), 0.);
    }
}
