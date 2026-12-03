//! Where the tab bar and the action orb sit as the phone turns.
//!
//! They stay on the phone's physical bottom edge, as the Camera app's
//! controls do. In landscape that edge is a side of the screen, so the bar
//! stands upright in a narrow column there and the screen keeps its full
//! height. The orb keeps its place beside the bar's "More" end, where it sat
//! in portrait. The interface still turns with the phone, so every icon
//! reads upright.

use gpui::{Pixels, Styled};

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
}
