use std::sync::OnceLock;

use crate::Reading;

/// Attach once on the main thread. A missing reading signals a disconnect.
/// Returns None if another listener already owns this process's controllers.
pub fn connect() -> Option<async_channel::Receiver<Option<Reading>>> {
    // The native observers live for the process. Pass only values through
    // the callback, never a borrowed window or app pointer.
    static INPUT: OnceLock<async_channel::Sender<Option<Reading>>> = OnceLock::new();
    unsafe extern "C" {
        fn castle_controller_start(send: extern "C" fn(Reading), disconnect: extern "C" fn());
    }

    extern "C" fn receive(sample: Reading) {
        if let Some(sender) = INPUT.get() {
            let _ = sender.try_send(Some(sample));
        }
    }

    extern "C" fn disconnect() {
        if let Some(sender) = INPUT.get() {
            let _ = sender.try_send(None);
        }
    }

    let (sender, receiver) = async_channel::unbounded();
    INPUT.set(sender).ok()?;
    unsafe { castle_controller_start(receive, disconnect) };
    Some(receiver)
}
