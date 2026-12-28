use std::time::{Duration, Instant};

// Mirrors Reading in platform/controller.m. Positive Y points up.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Reading {
    pub dpad: [f32; 2],
    pub left: [f32; 2],
    pub right: [f32; 2],
    pub south: bool,
    pub east: bool,
    pub west: bool,
    pub north: bool,
    pub l1: bool,
    pub r1: bool,
    pub l2: bool,
    pub r2: bool,
    pub l3: bool,
    pub r3: bool,
    pub menu: bool,
    pub options: bool,
}

/// Actions whose meaning depends on the active screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Search,
    PreviousApp,
    NextApp,
    PreviousDocument,
    NextDocument,
    ToggleSidebar,
    Back,
    StartPushToTalk,
    FinishPushToTalk,
    CancelPushToTalk,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Key(&'static str),
    Command(Command),
    Scroll([f32; 2]),
}

// These non-text keys request focus without typing a Tab in an editor.
pub(crate) const PREVIOUS: &str = "padprev";
pub(crate) const NEXT: &str = "padnext";
pub(crate) const SIDEBAR: &str = "padsidebar";
pub(crate) const MAIN: &str = "padmain";

#[derive(Default)]
pub struct Pad {
    last: Reading,
    repeat: Option<(&'static str, Instant)>,
    scroll: [f32; 2],
}

impl Pad {
    pub fn moving(&self) -> bool {
        self.repeat.is_some() || self.scroll != [0., 0.]
    }

    pub fn stop_motion(&mut self) {
        self.repeat = None;
        self.scroll = [0., 0.];
    }

    pub fn read(&mut self, sample: Option<Reading>, now: Instant, mut send: impl FnMut(Event)) {
        let Some(pad) = sample else {
            *self = Self::default();
            send(Event::Command(Command::CancelPushToTalk));
            return;
        };
        let old = std::mem::replace(&mut self.last, pad);
        // A disconnect cancels a hold instead of synthesizing a release.
        if pad.north != old.north {
            send(if pad.north {
                Event::Command(Command::StartPushToTalk)
            } else {
                Event::Command(Command::FinishPushToTalk)
            });
        }
        for (down, was_down, command) in [
            (pad.south, old.south, Event::Key("enter")),
            (pad.east, old.east, Event::Key("escape")),
            (pad.west, old.west, Event::Command(Command::Search)),
            (pad.l1, old.l1, Event::Command(Command::PreviousApp)),
            (pad.r1, old.r1, Event::Command(Command::NextApp)),
            (pad.l2, old.l2, Event::Command(Command::PreviousDocument)),
            (pad.r2, old.r2, Event::Command(Command::NextDocument)),
            (pad.l3, old.l3, Event::Key(SIDEBAR)),
            (pad.r3, old.r3, Event::Key(MAIN)),
            (pad.menu, old.menu, Event::Command(Command::ToggleSidebar)),
            (pad.options, old.options, Event::Command(Command::Back)),
        ] {
            if down && !was_down {
                send(command);
            }
        }

        let held = self.repeat.map(|(key, _)| key);
        let direction = direction(pad.dpad, held, ["left", "right", "up", "down"])
            .or_else(|| direction(pad.left, held, [PREVIOUS, NEXT, PREVIOUS, NEXT]));
        if direction != held {
            self.repeat = direction.map(|key| {
                send(Event::Key(key));
                (key, now + Duration::from_millis(380))
            });
        }
        self.scroll = pad.right.map(|axis| {
            let travel = ((axis.abs() - 0.2) / 0.8).max(0.);
            axis.signum() * travel * travel
        });
    }

    pub fn tick(&mut self, now: Instant, mut send: impl FnMut(Event)) {
        if let Some((key, due)) = &mut self.repeat
            && now >= *due
        {
            send(Event::Key(key));
            *due = now + Duration::from_millis(100);
        }
        if self.scroll != [0., 0.] {
            send(Event::Scroll(self.scroll));
        }
    }
}

// Use one axis at a time. Require a stronger tilt to start moving or to
// change axes than to stay on the current one, especially near diagonals.
fn direction(
    [x, y]: [f32; 2],
    held: Option<&str>,
    [left, right, up, down]: [&'static str; 4],
) -> Option<&'static str> {
    let horizontal = if x < 0. { left } else { right };
    let vertical = if y < 0. { down } else { up };
    let (x, y) = (x.abs(), y.abs());
    if held == Some(horizontal) && x >= 0.35 && x + 0.15 >= y {
        Some(horizontal)
    } else if held == Some(vertical) && y >= 0.35 && y + 0.15 >= x {
        Some(vertical)
    } else if x.max(y) < 0.55 {
        None
    } else if x > y {
        Some(horizontal)
    } else {
        Some(vertical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::{Key, Scroll};

    #[test]
    fn held_buttons_fire_once_and_disconnect_never_finishes_speech() {
        let now = Instant::now();
        let mut pad = Pad::default();
        let mut events = Vec::new();
        let held = Reading {
            north: true,
            r1: true,
            ..Default::default()
        };
        for sample in [
            Some(held),
            Some(held),
            None,
            Some(held),
            Some(Reading::default()),
        ] {
            pad.read(sample, now, |cmd| events.push(cmd));
        }
        assert_eq!(
            events,
            [
                Command::StartPushToTalk,
                Command::NextApp,
                Command::CancelPushToTalk,
                Command::StartPushToTalk,
                Command::NextApp,
                Command::FinishPushToTalk
            ]
            .map(Event::Command)
        );
    }

    #[test]
    fn sticks_ignore_drift_and_diagonal_jitter_and_repeat_only_while_held() {
        let mut pad = Pad::default();
        let now = Instant::now();
        let mut events = Vec::new();
        let mut record = |event| events.push(event);
        let sample = |left| {
            Some(Reading {
                left,
                right: [0.09, -0.08],
                ..Default::default()
            })
        };
        pad.read(sample([0.3, 0.1]), now, &mut record);
        assert!(!pad.moving());
        pad.read(sample([0.7, 0.63]), now, &mut record);
        pad.read(sample([0.68, 0.72]), now, &mut record);
        pad.tick(now + Duration::from_millis(220), &mut record);
        pad.tick(now + Duration::from_millis(400), &mut record);
        pad.read(sample([0.1, 0.9]), now, &mut record);
        pad.read(sample([0., 0.]), now, &mut record);
        pad.tick(now + Duration::from_secs(2), &mut record);
        assert_eq!(events, [Key("padnext"), Key("padnext"), Key("padprev")]);
        assert!(!pad.moving());
    }

    #[test]
    fn scroll_scales_with_tilt_and_stops_on_disconnect() {
        let mut pad = Pad::default();
        let now = Instant::now();
        let mut events = Vec::new();
        let mut record = |event| events.push(event);
        pad.read(
            Some(Reading {
                right: [0., -1.],
                ..Default::default()
            }),
            now,
            &mut record,
        );
        pad.tick(now, &mut record);
        pad.read(None, now, &mut record);
        pad.tick(now, &mut record);
        assert_eq!(
            events,
            [Scroll([0., -1.]), Event::Command(Command::CancelPushToTalk)]
        );
        assert!(!pad.moving());
    }
}
