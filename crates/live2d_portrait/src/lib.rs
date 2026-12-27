#![cfg_attr(feature = "attrea", doc = include_str!("../README.md"))]
#![cfg_attr(
    not(feature = "attrea"),
    doc = "Animate layered SVGs with [Motion], [Animation] and [Player]. Enable the `attrea` feature for the bundled rig."
)]
#![forbid(unsafe_code)]

mod artwork;
mod motion;
mod player;
mod pose;

#[cfg(feature = "attrea")]
pub mod attrea;

pub use artwork::Artwork;
pub use motion::Motion;
pub use player::{Animation, Player, RenderError, View};
pub use pose::Pose;
pub use resvg::tiny_skia::{self, Pixmap, Transform};
