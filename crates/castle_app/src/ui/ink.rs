//! Pens, strokes and their toolbar, shared by Canvas, the calendar and notes.
//! Each page decides what a stroke is attached to and where it is kept.
mod dock;
mod layer;
pub(super) mod mark;
mod nib;
pub(super) mod pencil;
mod saving;
mod surface;
mod tools;

pub(super) use dock::{Dock, Page, next_edge};
pub(super) use layer::{Change, Frame, Layer};
pub(super) use mark::{Erasure, Kind, Mark, Position};
pub(super) use nib::Nib;
pub(super) use saving::Saves;
pub(super) use surface::{Pointer, keys, surface};
pub(super) use tools::{Action, Eraser, Tool, Toolbar, Tools, activate, swatch};
