//! Mobile scene lifetime and system energy signals.
use super::*;
use gpui::{App, AppLifecyclePhase, Global, Subscription};

pub(super) struct Constrained(pub bool);
impl Global for Constrained {}

pub(super) fn constrained(cx: &App) -> bool {
    cx.try_global::<Constrained>().is_some_and(|state| state.0)
}

impl CastleApp {
    pub(super) fn observe_lifecycle(cx: &mut Context<Self>) -> Subscription {
        #[cfg(target_os = "ios")]
        ios::observe(cx);
        let app = cx.weak_entity();
        cx.on_app_lifecycle(move |phase, cx| {
            let _ = app.update(cx, |app, cx| app.lifecycle_changed(phase, cx));
        })
    }

    pub(super) fn lifecycle_changed(&mut self, phase: AppLifecyclePhase, cx: &mut Context<Self>) {
        let hidden = match phase {
            AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected => true,
            AppLifecyclePhase::Foreground | AppLifecyclePhase::Active => false,
            // A visible split-screen scene can lose focus without going away.
            AppLifecyclePhase::Inactive => return,
        };
        if self.backgrounded == hidden {
            return;
        }
        self.backgrounded = hidden;
        if let Some(session) = &self.session {
            session.set_cloud_paused(hidden);
        }
        self.monitor_network();
        if hidden {
            self.suspend_presence();
            self.save_open_note(cx);
            self.save_canvas(cx);
        } else {
            // Returning from Settings can change calendar access even if
            // the suspended scene never rendered a background frame.
            self.connections.invalidate();
            if self.search_index_pending {
                self.update_search_index(false, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn monitor_network(&self) {
        #[cfg(target_os = "ios")]
        ios::monitor_network(!self.backgrounded && self.project_cloud.linked());
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use super::*;
    use std::cell::RefCell;

    enum Change {
        Network,
        Clock,
        Power(bool),
    }

    // Castle has one UIKit scene. Native observers always dispatch to the
    // main queue and hold no Rust object pointers across scene changes.
    thread_local! {
        static EVENTS: RefCell<Option<async_channel::Sender<Change>>> = const { RefCell::new(None) };
    }

    fn send(event: Change) {
        EVENTS.with_borrow(|slot| {
            if let Some(events) = slot {
                let _ = events.try_send(event);
            }
        });
    }

    extern "C" fn network() {
        send(Change::Network);
    }
    extern "C" fn clock() {
        send(Change::Clock);
    }
    extern "C" fn power(constrained: bool) {
        send(Change::Power(constrained));
    }

    unsafe extern "C" {
        fn castle_observe_system(clock: extern "C" fn(), power: extern "C" fn(bool)) -> bool;
        fn castle_monitor_network(enabled: bool, network: extern "C" fn());
    }

    pub(super) fn monitor_network(enabled: bool) {
        unsafe { castle_monitor_network(enabled, network) }
    }

    pub(super) fn observe(cx: &mut Context<CastleApp>) {
        let (send, receive) = async_channel::unbounded();
        EVENTS.set(Some(send));
        let initial = unsafe { castle_observe_system(clock, power) };
        cx.set_global(Constrained(initial));
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receive.recv().await {
                let result = this.update(cx, |app, cx| match event {
                    Change::Network => {
                        if !app.backgrounded
                            && app.project_cloud.linked()
                            && let Some(client) = &app.client
                        {
                            let _ = client.reconnect_cloud();
                        }
                    }
                    Change::Clock => {
                        app.sync_task_reminders(true, cx);
                        cx.notify();
                    }
                    Change::Power(value) => {
                        if constrained(cx) != value {
                            cx.set_global(Constrained(value));
                            cx.refresh_windows();
                        }
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}
