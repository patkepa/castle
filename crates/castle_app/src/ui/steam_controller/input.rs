//! Valve Triton reports. The USB, Puck and Bluetooth layouts agree through
//! the sticks. Report 0x47 inserts a timestamp before the pads.
//! See SDL's src/joystick/hidapi/steam/controller_structs.h and
//! SDL_hidapi_steam_triton.c for the wire format and button assignments.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Command {
    Up,
    Down,
    Left,
    Right,
    Open,
    Back,
    Sidebar,
    Search,
    PreviousApp,
    NextApp,
    Scroll(f32),
    Pointer { dx: f32, dy: f32, click: bool },
}

use Command::*;

const BUTTONS: [(u32, Command); 6] = [
    (1 << 0, Open),         // A
    (1 << 1, Back),         // B
    (1 << 2, Sidebar),      // X
    (1 << 3, Search),       // Y
    (1 << 19, PreviousApp), // L1
    (1 << 9, NextApp),      // R1
];

#[derive(Default)]
pub(super) struct Input {
    previous: Option<u32>,
    direction: Option<Command>,
    repeat_at: Option<Instant>,
    last_scroll: Option<Instant>,
    pad_y: Option<i16>,
    pending_scroll: f32,
    pointer: Option<(i16, i16, Instant)>,
}

impl Input {
    // Only complete state packets prove that a controller is sending input.
    // In particular, a Puck can announce an empty slot or send status alone.
    pub(super) fn report(&mut self, bytes: &[u8], now: Instant, mut send: impl FnMut(Command)) {
        let pad = match bytes {
            [0x42 | 0x45, ..] if bytes.len() >= 46 => 18,
            [0x47, ..] if bytes.len() >= 46 => 20,
            [0x46 | 0x79, 1, ..] => {
                *self = Self::default();
                return;
            }
            _ => return,
        };
        let buttons = u32::from_le_bytes(bytes[2..6].try_into().unwrap());
        let axis = |offset: usize| i16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        let direction = direction(buttons, axis(10), axis(12), self.direction);

        // Take a baseline on connect or focus return. A button already down
        // when Castle became active shouldn't open anything.
        let Some(previous) = self.previous.replace(buttons) else {
            self.direction = direction;
            return;
        };
        for (mask, command) in BUTTONS {
            if buttons & !previous & mask != 0 {
                send(command);
            }
        }
        if direction != self.direction {
            self.direction = direction;
            self.repeat_at = direction.map(|_| now + Duration::from_millis(380));
            if let Some(command) = direction {
                send(command);
            }
        } else if let Some(command) = direction
            && self.repeat_at.is_some_and(|at| now >= at)
        {
            self.repeat_at = Some(now + Duration::from_millis(100));
            send(command);
        }

        // The pad gives absolute coordinates. Keep the cursor where it was
        // when a finger lifts and starts another stroke. Coalesce to 120 Hz.
        if buttons & (1 << 21) == 0 {
            self.pointer = None;
        } else {
            let (x, y) = (axis(pad + 6), axis(pad + 8));
            let click = buttons & !previous & (1 << 22) != 0;
            let (from_x, from_y, last) = self.pointer.unwrap_or((x, y, now));
            if self.pointer.is_none()
                || click
                || (now.duration_since(last) >= Duration::from_millis(8)
                    && (x != from_x || y != from_y))
            {
                self.pointer = Some((x, y, now));
                send(Pointer {
                    dx: (f32::from(x) - f32::from(from_x)) / 56.,
                    dy: (f32::from(from_y) - f32::from(y)) / 56.,
                    click,
                });
            }
        }

        // Right stick controls speed. The left pad tracks relative motion,
        // so lifting and replacing the finger never jumps the page.
        let touch = (buttons & (1 << 25) != 0).then(|| axis(pad + 2));
        if let (Some(from), Some(to)) = (self.pad_y, touch) {
            self.pending_scroll += (f32::from(to) - f32::from(from)) / 100.;
        }
        self.pad_y = touch;
        let y = f32::from(axis(16)) / 32768.;
        if y.abs() <= 0.2 && self.pending_scroll == 0. {
            self.last_scroll = None;
            return;
        }
        let elapsed = now.duration_since(*self.last_scroll.get_or_insert(now));
        if elapsed >= Duration::from_millis(16) {
            let speed = -y.signum() * ((y.abs() - 0.2).max(0.) / 0.8).powi(2) * 1200.;
            let delta = speed * elapsed.as_secs_f32().min(0.05) + self.pending_scroll;
            self.pending_scroll = 0.;
            self.last_scroll = Some(now);
            if delta != 0. {
                send(Scroll(delta));
            }
        }
    }

    pub(super) fn connected(&self) -> bool {
        self.previous.is_some()
    }
}

fn direction(buttons: u32, x: i16, y: i16, held: Option<Command>) -> Option<Command> {
    match (buttons >> 10) & 15 {
        1 => return Some(Down),
        2 => return Some(Right),
        4 => return Some(Left),
        8 => return Some(Up),
        0 => {}
        _ => return held, // Don't alternate between two directions on diagonals.
    }
    let (x, y) = (i32::from(x), i32::from(y));
    let (value, command) = if x.abs() > y.abs() {
        (x.abs(), if x < 0 { Left } else { Right })
    } else {
        (y.abs(), if y < 0 { Down } else { Up })
    };
    let threshold = if Some(command) == held {
        10_000
    } else {
        18_000
    };
    (value >= threshold).then_some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(id: u8, buttons: u32) -> [u8; 54] {
        let mut bytes = [0; 54];
        bytes[0] = id;
        bytes[2..6].copy_from_slice(&buttons.to_le_bytes());
        bytes
    }

    #[test]
    fn ignores_short_and_desktop_reports_and_buttons_held_during_connect() {
        let mut input = Input::default();
        let now = Instant::now();
        let mut commands = Vec::new();
        let mut send = |command| commands.push(command);
        for bytes in [&[][..], &[0x42, 0, 1], &packet(0x41, 1), &[0x79, 2]] {
            input.report(bytes, now, &mut send);
        }
        assert!(!input.connected());
        for mask in [1, 1, 0, 1, 1, 0, 2, 4, 8, 0x80000, 0x200] {
            input.report(&packet(0x42, mask), now, &mut send);
        }
        assert_eq!(
            commands,
            [Open, Back, Sidebar, Search, PreviousApp, NextApp]
        );
    }

    #[test]
    fn direction_repeats_are_timed_and_stop_at_neutral_or_disconnect() {
        let mut input = Input::default();
        let mut commands = Vec::new();
        let now = Instant::now();
        for (ms, mask) in [
            (0, 0),
            (1, 0x400),
            (380, 0x400),
            (381, 0x400),
            (481, 0x400),
            (500, 0),
            (900, 0),
            (901, 0x2000),
        ] {
            input.report(
                &packet(0x45, mask)[..46],
                now + Duration::from_millis(ms),
                |c| commands.push(c),
            );
        }
        assert_eq!(commands, [Down, Down, Down, Up]);
        input.report(&[0x46, 1], now, |_| unreachable!());
        assert!(!input.connected());
        input.report(&packet(0x45, 0x2000), now, |_| unreachable!());
        input.report(
            &packet(0x45, 0x2000),
            now + Duration::from_secs(2),
            |_| unreachable!(),
        );
    }

    #[test]
    fn left_stick_rejects_drift_and_has_a_lower_release_threshold() {
        assert_eq!(direction(0, 16000, 400, None), None);
        assert_eq!(direction(0, 16000, 400, Some(Right)), Some(Right));
        assert_eq!(direction(0, 8000, 400, Some(Right)), None);
        assert_eq!(direction(0, i16::MIN, 900, None), Some(Left));
        assert_eq!(direction(0, 4000, i16::MAX, None), Some(Up));
        assert_eq!(direction(0x0800, i16::MIN, 0, None), Some(Right));
    }

    #[test]
    fn pad_scroll_uses_the_layout_for_each_report_and_resets_after_lift() {
        for (id, offset) in [(0x42, 20), (0x45, 20), (0x47, 22)] {
            let mut input = Input::default();
            let mut commands = Vec::new();
            let now = Instant::now();
            for (ms, touched, y) in [
                (0, false, 0_i16),
                (20, true, -5000),
                (40, true, -1000),
                (60, true, 1000),
                (80, false, 0),
                (100, true, 15000),
                (120, true, 15000),
            ] {
                let mut bytes = packet(id, u32::from(touched) << 25);
                bytes[offset..offset + 2].copy_from_slice(&y.to_le_bytes());
                input.report(&bytes, now + Duration::from_millis(ms), |c| {
                    commands.push(c)
                });
            }
            assert_eq!(commands, [Scroll(60.)]);
        }
    }

    #[test]
    fn navigation_and_both_pads_share_one_input_session() {
        let mut input = Input::default();
        let now = Instant::now();
        let mut commands = Vec::new();
        let pads = (1 << 21) | (1 << 25);
        for (ms, buttons, x, y) in [
            (0, 0, 0_i16, 0_i16),
            (10, 1 << 10, 0, 0), // D-pad down
            (20, pads, 0, 0),
            (40, pads, 560, 1000),
            (60, pads | (1 << 22), 560, 2000), // click while scrolling
            (80, 2, 0, 0),                     // B
        ] {
            let mut bytes = packet(0x42, buttons);
            bytes[24..26].copy_from_slice(&x.to_le_bytes());
            bytes[20..22].copy_from_slice(&y.to_le_bytes());
            input.report(&bytes, now + Duration::from_millis(ms), |c| {
                commands.push(c)
            });
        }
        assert_eq!(
            commands,
            [
                Down,
                Pointer {
                    dx: 0.,
                    dy: 0.,
                    click: false
                },
                Pointer {
                    dx: 10.,
                    dy: 0.,
                    click: false
                },
                Pointer {
                    dx: 0.,
                    dy: 0.,
                    click: true
                },
                Scroll(20.),
                Back,
            ]
        );
    }

    #[test]
    fn right_pad_motion_is_relative_and_a_held_click_only_fires_once() {
        let mut input = Input::default();
        let now = Instant::now();
        let mut commands = Vec::new();
        for (ms, flags, x) in [
            (0, 0, 0_i16),
            (10, 1, 2000),
            (20, 3, 2560),
            (30, 3, 2560),
            (40, 0, 0),
            (50, 1, -8000),
        ] {
            let mut bytes = packet(0x47, flags << 21);
            bytes[26..28].copy_from_slice(&x.to_le_bytes());
            input.report(&bytes, now + Duration::from_millis(ms), |c| {
                commands.push(c)
            });
        }
        assert_eq!(
            commands,
            [
                Pointer {
                    dx: 0.,
                    dy: 0.,
                    click: false
                },
                Pointer {
                    dx: 10.,
                    dy: 0.,
                    click: true
                },
                Pointer {
                    dx: 0.,
                    dy: 0.,
                    click: false
                },
            ]
        );
    }
}
