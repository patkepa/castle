//! One recording per window. Preview speech outside the document, then commit
//! once to the original selection, even if recognition takes time to finish.
mod fields;
mod provider;
mod settings;
mod view;

use std::time::{Duration, Instant};

use castle_runtime::SessionEpoch;
use gpui::{Context, FocusHandle, KeyDownEvent, KeyUpEvent, Subscription, Task, Window};

use super::CastleApp;
use crate::route::Route;
pub(super) use fields::{Field, at_caret};
pub(super) use provider::available;
use provider::{Event, Microphone};
use settings::Preferences;
pub(super) use view::microphone;

gpui::actions!(castle, [ToggleDictation]);

pub(super) fn install(cx: &mut gpui::App) {
    if available() {
        fields::install(cx);
    }
}

#[derive(Default)]
pub(super) struct Dictation {
    pub(super) preferences: Preferences,
    session: Option<Session>,
    pressed: Option<Press>,
}

#[derive(Clone, Copy)]
enum Press {
    Keyboard(Instant),
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    PushToTalk,
}

impl Dictation {
    pub(super) fn new(root: &std::path::Path) -> Self {
        Self {
            preferences: Preferences::load(root),
            ..Default::default()
        }
    }
}

struct Session {
    focus: FocusHandle,
    route: Route,
    epoch: Option<SessionEpoch>,
    thread: Option<u64>,
    commit: fields::Commit,
    phase: Phase,
    preview: String,
    agent: bool,
    mic: Microphone,
    _subscriptions: [Subscription; 3],
    _events: Task<()>,
    timeout: Option<Task<()>>,
    clock: Option<Task<()>>,
}

enum Phase {
    Preparing(String),
    Listening(Instant),
    Finishing,
}

impl Session {
    fn valid(&self, app: &CastleApp, window: &Window) -> bool {
        self.focus.is_focused(window)
            && !app.switching_library
            && self.route == app.route
            && self.epoch == app.library_state.active_epoch()
            && self.thread == app.coding.selected_thread_key()
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl CastleApp {
    pub(super) fn start_push_to_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dictation.session.is_some() {
            return;
        }
        if !available() {
            self.show_context_feedback("On-device dictation is unavailable.", cx);
            return;
        }
        self.toggle_dictation(&ToggleDictation, window, cx);
        if self.dictation.session.is_some() {
            self.dictation.pressed = Some(Press::PushToTalk);
        }
    }

    pub(super) fn end_push_to_talk(&mut self, cancel: bool, cx: &mut Context<Self>) {
        if !matches!(self.dictation.pressed, Some(Press::PushToTalk)) {
            return;
        }
        self.dictation.pressed = None;
        if cancel {
            self.cancel_dictation(cx);
        } else {
            self.finish_dictation(cx);
        }
    }
}

impl CastleApp {
    pub(super) fn check_dictation(&mut self, window: &Window) {
        if self
            .dictation
            .session
            .as_ref()
            .is_some_and(|s| !s.valid(self, window))
        {
            self.dictation.session = None;
            self.dictation.pressed = None;
        }
    }

    pub(super) fn dictation_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if !self.dictation.preferences.matches(key) || !available() {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if event.is_held || self.dictation.pressed.is_some() {
            return;
        }
        self.toggle_dictation(&ToggleDictation, window, cx);
        if self.dictation.session.is_some() {
            self.dictation.pressed = Some(Press::Keyboard(Instant::now()));
        }
    }

    pub(super) fn dictation_up(
        &mut self,
        event: &KeyUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event
            .keystroke
            .key
            .eq_ignore_ascii_case(self.dictation.preferences.key())
            && let Some(Press::Keyboard(started)) = self.dictation.pressed
        {
            self.dictation.pressed = None;
            if started.elapsed() >= Duration::from_millis(350) {
                self.finish_dictation(cx);
            }
        }
    }

    pub(super) fn toggle_dictation(
        &mut self,
        _: &ToggleDictation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dictation.session.is_some() {
            self.finish_dictation(cx);
            return;
        }
        let Some(focus) = window.focused(cx) else {
            return;
        };
        let Some(commit) = fields::capture(&focus, window, cx) else {
            self.show_context_feedback("Choose an editable, non-private text field first.", cx);
            return;
        };
        let agent = self.coding.is_agent_draft(&focus, cx);
        let hints = if agent && self.dictation.preferences.agent_terms {
            self.coding.dictation_hints()
        } else {
            String::new()
        };
        let (sender, receiver) = async_channel::unbounded();
        let Some(mic) = Microphone::start(self.dictation.preferences.language(), &hints, sender)
        else {
            self.show_context_feedback(
                "On-device dictation is unavailable. Try keyboard dictation.",
                cx,
            );
            return;
        };
        let blur = cx.on_blur(&focus, window, |app, _, cx| app.cancel_dictation(cx));
        let activation = cx.observe_window_activation(window, |app, window, cx| {
            if !window.is_window_active() {
                app.cancel_dictation(cx);
            }
        });
        // Escape and Return must win over popovers, note actions and Send.
        let owner = window.window_handle();
        let app = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if owner == window.window_handle() && matches!(key, "escape" | "enter") {
                let _ = app.update(cx, |app, cx| {
                    if app.dictation.session.is_some() {
                        cx.stop_propagation();
                        window.prevent_default();
                        if key == "escape" {
                            app.cancel_dictation(cx)
                        } else {
                            app.finish_dictation(cx)
                        }
                    }
                });
            }
        });
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                let terminal = matches!(event, Event::Final(_) | Event::Error(_));
                if this
                    .update_in(cx, |app, window, cx| app.dictation_event(event, window, cx))
                    .is_err()
                    || terminal
                {
                    break;
                }
            }
        });
        self.dictation.session = Some(Session {
            focus,
            route: self.route.clone(),
            epoch: self.library_state.active_epoch(),
            thread: self.coding.selected_thread_key(),
            commit,
            agent,
            mic,
            phase: Phase::Preparing("Checking speech support…".into()),
            preview: String::new(),
            _subscriptions: [blur, activation, keys],
            _events: events,
            timeout: None,
            clock: None,
        });
        cx.notify();
    }

    fn finish_dictation(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.dictation.session else {
            return;
        };
        match session.phase {
            Phase::Preparing(_) => return self.cancel_dictation(cx),
            Phase::Finishing => return,
            Phase::Listening(_) => {}
        }
        session.phase = Phase::Finishing;
        session.clock = None;
        session.mic.finish();
        let timer = cx.background_executor().timer(Duration::from_secs(15));
        session.timeout = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |app, cx| {
                app.cancel_dictation(cx);
                app.show_context_feedback("Dictation timed out. No text was inserted.", cx);
            });
        }));
        cx.notify();
    }

    fn cancel_dictation(&mut self, cx: &mut Context<Self>) {
        self.dictation.pressed = None;
        self.dictation.session = None;
        cx.notify();
    }

    fn dictation_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        self.check_dictation(window);
        let Some(session) = &mut self.dictation.session else {
            return;
        };
        match event {
            Event::Preparing(message) => session.phase = Phase::Preparing(message),
            Event::Listening => {
                session.phase = Phase::Listening(Instant::now());
                session.clock = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                }));
            }
            Event::Preview(text) => session.preview = text,
            Event::Error(message) => {
                self.cancel_dictation(cx);
                self.show_context_feedback(message, cx);
            }
            Event::Final(text) => {
                let session = self.dictation.session.take().unwrap();
                self.dictation.pressed = None;
                if !matches!(session.phase, Phase::Finishing) {
                    return;
                }
                let text = self.dictation.preferences.transcript(&text, session.agent);
                if text.is_empty() {
                    self.show_context_feedback("No speech detected.", cx);
                } else if !(session.commit)(&text, window, cx) {
                    self.show_context_feedback(
                        "The text or selection changed. Nothing was inserted.",
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
pub(in crate::ui) use provider::Event as TestEvent;

#[cfg(test)]
impl CastleApp {
    pub(in crate::ui) fn speech_events(&self) -> async_channel::Sender<Event> {
        self.dictation
            .session
            .as_ref()
            .expect("active dictation")
            .mic
            .0
            .clone()
    }
}
