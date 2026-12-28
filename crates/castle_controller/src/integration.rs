//! GPUI routing. The host resolves its own root view and screen-specific
//! actions. No controller events are posted to the operating system.
use std::time::{Duration, Instant};

use gpui::{
    Action, AnyView, App, Context, Entity, KeyBinding, KeyDownEvent, KeyUpEvent, Keystroke, Pixels,
    PlatformInput, Point, ScrollDelta, ScrollEvent, Window, point, px,
};

use crate::{Command, Event, Pad, Reading, input};

/// The only window-specific behavior required of a host.
pub trait Target: Sized + 'static {
    fn from_root(root: AnyView, cx: &App) -> Option<Entity<Self>>;
    fn scroll_target(&self, window: &Window, cx: &App) -> Point<Pixels>;
    fn handle(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>);
}

/// Use non-text keys to show GPUI focus rings without typing a Tab into
/// an editor or accepting an autocomplete suggestion.
pub fn bind_focus(
    cx: &mut App,
    context: &str,
    previous: impl Action,
    next: impl Action,
    sidebar: impl Action,
    main: impl Action,
) {
    cx.bind_keys([
        KeyBinding::new(input::PREVIOUS, previous, Some(context)),
        KeyBinding::new(input::NEXT, next, Some(context)),
        KeyBinding::new(input::SIDEBAR, sidebar, Some(context)),
        KeyBinding::new(input::MAIN, main, Some(context)),
    ]);
}

/// Route readings from a native controller or a simulated input channel.
pub fn listen<T: Target>(receiver: async_channel::Receiver<Option<Reading>>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut pad = Pad::default();
        loop {
            // Sleep indefinitely at rest. During motion, apply releases before
            // repeating and never replay missed ticks after a slow frame.
            let moving = pad.moving();
            let first = if moving {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                receiver.try_recv().ok()
            } else {
                receiver.recv().await.ok()
            };
            if first.is_none() && receiver.is_closed() {
                break;
            }
            let now = Instant::now();
            let mut active = true;
            let mut send = |cmd| active &= cx.update(|cx| route::<T>(cmd, cx));
            if let Some(sample) = first {
                pad.read(sample, now, &mut send);
                while let Ok(sample) = receiver.try_recv() {
                    pad.read(sample, now, &mut send);
                }
            }
            if moving {
                pad.tick(now, &mut send);
            }
            if !active {
                pad.stop_motion();
            }
        }
    })
    .detach();
}

fn route<T: Target>(event: Event, cx: &mut App) -> bool {
    // App::active_window is unavailable on iOS. Use GPUI's per-window flag,
    // which also tracks the scene moving to the background.
    for handle in cx.windows() {
        let handled = handle.update(cx, |root, window, cx| {
            if !window.is_window_active() {
                return false;
            }
            let Some(view) = T::from_root(root, cx) else {
                return false;
            };
            dispatch(event, &view, window, cx);
            true
        });
        if matches!(handled, Ok(true)) {
            return true;
        }
    }
    false
}

fn dispatch<T: Target>(event: Event, view: &Entity<T>, window: &mut Window, cx: &mut App) {
    match event {
        Event::Key(key) => {
            let keystroke = Keystroke::parse(key).expect("controller key");
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        }
        Event::Scroll([x, y]) => {
            let position = view.read(cx).scroll_target(window, cx);
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(-x * 18.), px(y * 18.))),
                    ..Default::default()
                }),
                cx,
            );
        }
        Event::Command(command) => view.update(cx, |view, cx| view.handle(command, window, cx)),
    }
}
