#[cfg(not(test))]
use std::collections::BTreeSet;

#[cfg(all(target_vendor = "apple", not(test)))]
pub(super) fn read(
    ids: &BTreeSet<String>,
    spans: Vec<[String; 2]>,
    prompt: bool,
) -> async_channel::Receiver<Vec<u8>> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn castle_read_calendars(
            bytes: *const u8,
            len: usize,
            prompt: bool,
            context: *mut c_void,
            callback: extern "C" fn(*mut c_void, *const u8, usize),
        );
    }

    extern "C" fn complete(context: *mut c_void, bytes: *const u8, len: usize) {
        // The bridge calls once and owns the buffer until this callback returns.
        let sender = unsafe { Box::from_raw(context.cast::<async_channel::Sender<Vec<u8>>>()) };
        let reply = if bytes.is_null() {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(bytes, len).to_vec() }
        };
        let _ = sender.try_send(reply);
    }

    let (sender, receiver) = async_channel::bounded(1);
    let request = serde_json::json!({"ids": ids, "spans": spans}).to_string();
    let context = Box::into_raw(Box::new(sender));
    // The bridge copies the request before returning.
    unsafe {
        castle_read_calendars(
            request.as_ptr(),
            request.len(),
            prompt,
            context.cast(),
            complete,
        )
    };
    receiver
}

#[cfg(test)]
pub(super) use super::tests::read;

#[cfg(all(not(target_vendor = "apple"), not(test)))]
pub(super) fn read(
    _: &BTreeSet<String>,
    _: Vec<[String; 2]>,
    _: bool,
) -> async_channel::Receiver<Vec<u8>> {
    let (sender, receiver) = async_channel::bounded(1);
    let _ = sender.try_send(br#"{"access":"ask"}"#.to_vec());
    receiver
}

pub(super) fn open_permissions(cx: &gpui::App) {
    #[cfg(target_os = "macos")]
    cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars");
    #[cfg(target_os = "ios")]
    cx.open_url("app-settings:");
    #[cfg(not(target_vendor = "apple"))]
    let _ = cx;
}

pub(super) fn open_accounts(cx: &gpui::App) {
    cx.open_url("x-apple.systempreferences:com.apple.Internet-Accounts-Settings.extension");
}
