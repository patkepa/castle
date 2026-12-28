//! Extended-gamepad input for Castle. The state machine can be driven by
//! synthetic readings without a window or a physical controller.
//! Enable the `gpui` feature to route input to an active window.

mod input;
pub use input::{Command, Event, Pad, Reading};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use apple::connect;

#[cfg(feature = "gpui")]
mod integration;
#[cfg(feature = "gpui")]
pub use integration::{Target, bind_focus, listen};
