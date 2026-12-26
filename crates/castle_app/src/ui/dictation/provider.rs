//! A session owns the microphone until finish or drop. The provider sends
//! complete previews, never text edits. Only a final event may change a field.
use async_channel::Sender;

#[cfg_attr(
    not(any(test, target_os = "macos", target_os = "ios")),
    allow(dead_code)
)]
pub(in crate::ui) enum Event {
    Preparing(String),
    Listening,
    Preview(String),
    Final(String),
    Error(String),
}

#[cfg(all(not(test), any(target_os = "macos", target_os = "ios")))]
mod apple {
    use super::{Event, Sender};
    use std::{
        ffi::{CStr, CString, c_char, c_void},
        ptr::NonNull,
    };

    unsafe extern "C" {
        fn castle_dictation_available() -> bool;
        fn castle_dictation_start(
            context: *mut c_void,
            send: unsafe extern "C" fn(*mut c_void, i32, *const c_char),
            language: *const c_char,
            hints: *const c_char,
        ) -> *mut c_void;
        fn castle_dictation_finish(session: *mut c_void);
        fn castle_dictation_release(session: *mut c_void);
    }

    pub(in crate::ui) fn available() -> bool {
        unsafe { castle_dictation_available() }
    }

    // All callbacks are synchronous on the main actor. Swift copies the
    // arguments at start and stops callbacks before release returns.
    unsafe extern "C" fn receive(context: *mut c_void, kind: i32, text: *const c_char) {
        let context = context.cast::<Sender<Event>>();
        if kind == -1 {
            drop(unsafe { Box::from_raw(context) });
            return;
        }
        let text = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        let event = match kind {
            0 => Event::Preparing(text),
            1 => Event::Listening,
            2 => Event::Preview(text),
            3 => Event::Final(text),
            _ => Event::Error(text),
        };
        let _ = unsafe { &*context }.try_send(event);
    }

    pub(in crate::ui::dictation) struct Microphone(NonNull<c_void>);

    impl Microphone {
        pub(in crate::ui::dictation) fn start(
            language: &str,
            hints: &str,
            sender: Sender<Event>,
        ) -> Option<Self> {
            let language = CString::new(language).ok()?;
            let hints = CString::new(hints).ok()?;
            let context = Box::into_raw(Box::new(sender));
            let handle = unsafe {
                castle_dictation_start(context.cast(), receive, language.as_ptr(), hints.as_ptr())
            };
            if handle.is_null() {
                drop(unsafe { Box::from_raw(context) });
            }
            NonNull::new(handle).map(Self)
        }

        pub(in crate::ui::dictation) fn finish(&self) {
            unsafe { castle_dictation_finish(self.0.as_ptr()) }
        }
    }

    impl Drop for Microphone {
        fn drop(&mut self) {
            unsafe { castle_dictation_release(self.0.as_ptr()) }
        }
    }
}

#[cfg(all(not(test), any(target_os = "macos", target_os = "ios")))]
pub(super) use apple::Microphone;
#[cfg(all(not(test), any(target_os = "macos", target_os = "ios")))]
pub(in crate::ui) use apple::available;

#[cfg(not(any(test, target_os = "macos", target_os = "ios")))]
pub(in crate::ui) fn available() -> bool {
    false
}

#[cfg(not(any(test, target_os = "macos", target_os = "ios")))]
pub(super) struct Microphone;
#[cfg(not(any(test, target_os = "macos", target_os = "ios")))]
impl Microphone {
    pub(super) fn start(_: &str, _: &str, _: Sender<Event>) -> Option<Self> {
        None
    }
    pub(super) fn finish(&self) {}
}

// UI tests drive the same event channel without touching a microphone or TCC.
#[cfg(test)]
pub(in crate::ui) fn available() -> bool {
    true
}

#[cfg(test)]
pub(super) struct Microphone(pub(super) Sender<Event>);

#[cfg(test)]
impl Microphone {
    pub(super) fn start(_: &str, _: &str, sender: Sender<Event>) -> Option<Self> {
        sender
            .try_send(Event::Preparing("Loading…".into()))
            .unwrap();
        sender.try_send(Event::Listening).unwrap();
        Some(Self(sender))
    }
    pub(super) fn finish(&self) {}
}
