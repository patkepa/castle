//! Pens, strokes and their toolbar, shared by Canvas, the calendar and notes.
//! Each page decides what a stroke is attached to and where it is kept.
mod dock;
mod edit;
mod layer;
pub(super) mod mark;
mod nib;
pub(super) mod pencil;
mod saving;
mod surface;
mod task;
mod tools;

pub(super) use dock::{Dock, Page, next_edge};
pub(super) use edit::{Edit, Key, Link, Selection, Target};
pub(super) use layer::{Change, Frame, Layer};
pub(super) use mark::{Erasure, Kind, Mark, Position, Trace};
pub(super) use mark::{LASER_TIME, Lasers};
pub(super) use nib::Nib;
pub(super) use saving::Saves;
pub(super) use surface::{Pointer, keys, surface};
pub(super) use tools::{
    Action, Brush, Eraser, Shape, Styles, Tool, Toolbar, Tools, activate, swatch,
};
