//! Pens, strokes and their toolbar, shared by Canvas, the calendar and notes.
//! Each page decides what a stroke is attached to and where it is kept.
pub(super) mod mark;
mod tools;

pub(super) use mark::{Kind, Mark, Position};
pub(super) use tools::{Action, Tool, ToolbarLayout, Tools, toolbar};

/// How far around the pointer the eraser reaches, in pixels.
pub(super) const ERASER_RADIUS: f64 = 8.;
