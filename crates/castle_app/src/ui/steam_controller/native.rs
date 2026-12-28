use std::{collections::BTreeMap, ffi::c_void, ptr::NonNull, time::Instant};

use async_channel::Sender;

use super::{Event, Status, Transport, input::Input};

unsafe extern "C" {
    fn castle_steam_has_access() -> bool;
    fn castle_steam_request_access();
    fn castle_steam_start(
        capture: bool,
        context: *mut c_void,
        device: unsafe extern "C" fn(*mut c_void, usize, u32, bool),
        report: unsafe extern "C" fn(*mut c_void, usize, *const u8, usize),
    ) -> *mut c_void;
    fn castle_steam_stop(handle: *mut c_void);
}

pub(super) fn has_access() -> bool {
    unsafe { castle_steam_has_access() }
}

pub(super) fn request_access() {
    unsafe { castle_steam_request_access() }
}

pub(super) struct Monitor {
    handle: NonNull<c_void>,
    _callbacks: Box<Callbacks>,
}

impl Monitor {
    pub(super) fn start(capture: bool, events: Sender<Event>) -> Option<Self> {
        let mut callbacks = Box::new(Callbacks {
            capture,
            slots: BTreeMap::new(),
            events,
        });
        let context = (&mut *callbacks as *mut Callbacks).cast();
        let handle = unsafe { castle_steam_start(capture, context, device, report) };
        Some(Self {
            handle: NonNull::new(handle)?,
            _callbacks: callbacks,
        })
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // Unschedule every callback on the main run loop before freeing its context.
        unsafe { castle_steam_stop(self.handle.as_ptr()) };
    }
}

struct Slot {
    transport: Transport,
    opened: bool,
    input: Input,
}

struct Callbacks {
    capture: bool,
    slots: BTreeMap<usize, Slot>,
    events: Sender<Event>,
}

impl Callbacks {
    fn status(&self) -> Status {
        if let Some(slot) = self.slots.values().find(|slot| slot.input.connected()) {
            Status::Connected(slot.transport)
        } else if let Some(slot) = self.slots.values().find(|slot| slot.opened) {
            Status::Waiting(slot.transport)
        } else if let Some(slot) = self.slots.values().next() {
            if self.capture {
                Status::Unavailable
            } else {
                Status::Detected(slot.transport)
            }
        } else {
            Status::Disconnected
        }
    }

    fn device(&mut self, id: usize, product: u32, opened: bool) {
        let transport = match product {
            0 => {
                self.slots.remove(&id);
                return;
            }
            0x1302 => Transport::Usb,
            0x1303 => Transport::Bluetooth,
            0x1304 | 0x1305 => Transport::Puck,
            _ => return,
        };
        self.slots.insert(
            id,
            Slot {
                transport,
                opened,
                input: Input::default(),
            },
        );
    }

    fn report(&mut self, id: usize, bytes: &[u8]) {
        let Some(slot) = self.slots.get_mut(&id).filter(|slot| slot.opened) else {
            return;
        };
        let connected = slot.input.connected();
        // Keep the 250 Hz stream out of the GPUI event queue.
        slot.input.report(bytes, Instant::now(), |command| {
            let _ = self.events.try_send(Event::Command(command));
        });
        if connected != slot.input.connected() {
            let _ = self.events.try_send(Event::Status(self.status()));
        }
    }
}

// IOKit calls these serially on the main run loop. The buffer belongs to
// the device and is used only for the duration of this callback.
unsafe extern "C" fn device(ctx: *mut c_void, id: usize, product: u32, opened: bool) {
    let callbacks = unsafe { &mut *ctx.cast::<Callbacks>() };
    callbacks.device(id, product, opened);
    let _ = callbacks.events.try_send(Event::Status(callbacks.status()));
}

unsafe extern "C" fn report(ctx: *mut c_void, id: usize, bytes: *const u8, length: usize) {
    let callbacks = unsafe { &mut *ctx.cast::<Callbacks>() };
    callbacks.report(id, unsafe { std::slice::from_raw_parts(bytes, length) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::steam_controller::Command;

    #[test]
    fn puck_slots_remain_independent_through_sleep_reconnect_and_unplug() {
        let (events, rx) = async_channel::unbounded();
        let mut monitor = Callbacks {
            capture: true,
            slots: BTreeMap::new(),
            events,
        };
        for id in 1..=4 {
            monitor.device(id, 0x1304, true);
        }
        assert_eq!(monitor.status(), Status::Waiting(Transport::Puck));
        let mut bytes = [0; 54];
        bytes[0] = 0x42;
        monitor.report(2, &bytes);
        assert_eq!(monitor.status(), Status::Connected(Transport::Puck));
        bytes[2] = 1;
        monitor.report(2, &bytes);
        monitor.report(4, &bytes);
        monitor.report(2, &[0x79, 1]);
        assert_eq!(monitor.status(), Status::Connected(Transport::Puck));
        monitor.report(4, &[0x79, 1]);
        assert_eq!(monitor.status(), Status::Waiting(Transport::Puck));
        monitor.report(2, &bytes);
        for id in 1..=4 {
            monitor.device(id, 0, false);
        }
        monitor.report(2, &bytes);
        assert_eq!(monitor.status(), Status::Disconnected);
        let commands: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|event| match event {
                Event::Command(c) => Some(c),
                Event::Status(_) => None,
            })
            .collect();
        assert_eq!(commands, [Command::Open]);
    }

    #[test]
    fn detection_never_treats_denied_or_unrelated_devices_as_live_pads() {
        let (events, _) = async_channel::unbounded();
        let mut monitor = Callbacks {
            capture: false,
            slots: BTreeMap::new(),
            events,
        };
        monitor.device(1, 0x1205, true);
        assert_eq!(monitor.status(), Status::Disconnected);
        monitor.device(2, 0x1303, false);
        assert_eq!(monitor.status(), Status::Detected(Transport::Bluetooth));
        monitor.capture = true;
        assert_eq!(monitor.status(), Status::Unavailable);
        monitor.device(3, 0x1302, true);
        assert_eq!(monitor.status(), Status::Waiting(Transport::Usb));
    }
}
