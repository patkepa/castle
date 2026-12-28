use super::*;
use gpui::{TouchPhase, WeakFocusHandle};

#[derive(Default)]
pub(super) enum Gesture {
    #[default]
    Idle,
    Down(WeakFocusHandle),
    Released(WeakFocusHandle, f64),
}

impl CastleApp {
    #[cfg(target_os = "ios")]
    pub(in crate::ui) fn install_pencil_dictation(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.dictation.pencil.is_some() || !available() {
            return;
        }
        let app = cx.weak_entity();
        let owner = window.to_async(cx);
        self.dictation.pencil =
            gpui_ios::ios::pencil::listen_squeeze(window, move |phase, time| {
                let _ = owner.clone().update(|window, cx| {
                    let _ = app.update(cx, |app, cx| app.pencil_squeeze(phase, time, window, cx));
                });
            });
    }

    pub(in crate::ui) fn pencil_squeeze(
        &mut self,
        phase: TouchPhase,
        time: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if phase == TouchPhase::Moved {
            return;
        }
        let previous = std::mem::take(&mut self.dictation.squeeze);
        if let Some(session) = self.dictation.session.as_mut() {
            // A release must never finish a recording started by another control.
            if session.pencil_held && matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                session.pencil_held = false;
                if phase == TouchPhase::Cancelled || !window.is_window_active() {
                    self.cancel_dictation(cx);
                } else {
                    self.finish_dictation(cx);
                }
            }
            return;
        }
        if !window.is_window_active() || self.switching_library {
            return;
        }
        let Some(current) = window.focused(cx) else {
            return;
        };
        match (phase, previous) {
            (TouchPhase::Started, Gesture::Released(focus, released))
                if focus == current && (0.0..=0.5).contains(&(time - released)) =>
            {
                self.toggle_dictation(&ToggleDictation, window, cx);
                if let Some(session) = &mut self.dictation.session {
                    session.pencil_held = true;
                }
            }
            (TouchPhase::Started, _) => {
                self.dictation.squeeze = Gesture::Down(current.downgrade());
            }
            (TouchPhase::Ended, Gesture::Down(focus)) if focus == current => {
                self.dictation.squeeze = Gesture::Released(focus, time);
            }
            _ => {}
        }
    }
}
