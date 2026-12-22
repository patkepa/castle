//! Taps on the iPhone's Taptic Engine. Elsewhere these do nothing, so callers
//! need no platform checks.

/// How an impact feels, after UIKit's `UIImpactFeedbackStyle`.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code, reason = "mirrors every UIKit style; callers use some")]
pub(crate) enum Impact {
    Light = 0,
    Medium = 1,
    Heavy = 2,
    Soft = 3,
    Rigid = 4,
}

/// Plays one `impact` at `intensity`, from 0 to 1. Call on the main thread.
#[cfg(target_os = "ios")]
pub(crate) fn impact(impact: Impact, intensity: f64) {
    unsafe extern "C" {
        fn castle_haptic_impact(style: std::ffi::c_long, intensity: f64);
    }
    unsafe { castle_haptic_impact(impact as std::ffi::c_long, intensity.clamp(0., 1.)) };
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn impact(_: Impact, _: f64) {}

/// Plays the success notification, as after something is saved.
#[cfg(target_os = "ios")]
pub(crate) fn success() {
    unsafe extern "C" {
        fn castle_haptic_success();
    }
    unsafe { castle_haptic_success() };
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn success() {}
