use super::*;
use castle_runtime::PairingLink;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScanError {
    #[cfg_attr(not(any(target_os = "ios", test)), expect(dead_code))]
    Denied,
    Unavailable,
}

type ScanResult = Result<Option<PairingLink>, ScanError>;

impl CastleApp {
    pub(super) fn scan_controls(&self, panel: &CloudPanel, cx: &mut Context<Self>) -> Div {
        let mut buttons = actions().child(
            controls::primary_action("cloud-scan", "Scan QR code", cx)
                .h(self.metrics().menu_row)
                .disabled(panel.busy)
                .on_click(cx.listener(|app, _, _, cx| app.scan_pairing_code(scan(), cx))),
        );
        let Some(error) = panel.scan_error else {
            return buttons;
        };
        let message = match error {
            ScanError::Denied => {
                buttons = buttons.child(
                    compact_button("cloud-camera-settings", "Open Settings", false)
                        .debug_selector(|| "cloud-camera-settings".into())
                        .h(self.metrics().menu_row)
                        .on_click(|_, _, cx| cx.open_url("app-settings:")),
                );
                "Allow camera access for Castle in Settings, or scan the code with the Camera app."
            }
            ScanError::Unavailable => {
                "The scanner is unavailable. Try again or scan the code with the Camera app."
            }
        };
        page().child(message).child(buttons)
    }

    fn scan_pairing_code(
        &mut self,
        camera: impl Future<Output = ScanResult> + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.cloud else { return };
        if panel.busy || panel.pairing.is_some() {
            return;
        }
        panel.busy = true;
        panel.scan_error = None;
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = camera.await;
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = &mut app.cloud else { return };
                panel.busy = false;
                match result {
                    Ok(Some(link)) => app.review_pairing(link, cx),
                    Ok(None) => {}
                    Err(error) => panel.scan_error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(any(not(target_os = "ios"), test))]
async fn scan() -> ScanResult {
    Err(ScanError::Unavailable)
}

#[cfg(any(target_os = "ios", test))]
mod camera {
    use super::*;
    use async_channel::Sender;
    use std::ffi::c_void;

    // Matches PairingScanner.Status. The native camera stays open on a false
    // reply, so unrelated QR codes never enter the general URL handler.
    unsafe extern "C" fn receive(
        context: *const c_void,
        status: i32,
        bytes: *const u8,
        len: usize,
    ) -> bool {
        let result = match status {
            0 => Ok(None),
            1 => Err(ScanError::Denied),
            3 => {
                if bytes.is_null() {
                    return false;
                }
                // Swift lends the full UTF-8 payload for this call only.
                let raw = unsafe { std::slice::from_raw_parts(bytes, len) };
                let Some(link) = std::str::from_utf8(raw).ok().and_then(PairingLink::parse) else {
                    return false;
                };
                Ok(Some(link))
            }
            _ => Err(ScanError::Unavailable),
        };
        let sender = unsafe { &*context.cast::<Sender<ScanResult>>() };
        let _ = sender.try_send(result);
        true
    }

    #[cfg(all(target_os = "ios", not(test)))]
    pub(super) async fn scan() -> ScanResult {
        unsafe extern "C" {
            fn castle_pairing_scan(
                context: *const c_void,
                reply: unsafe extern "C" fn(*const c_void, i32, *const u8, usize) -> bool,
            ) -> *mut c_void;
            fn castle_pairing_scan_release(handle: *mut c_void);
        }

        struct Camera(*mut c_void);
        impl Drop for Camera {
            fn drop(&mut self) {
                // GPUI polls and drops this task on the main thread. Release
                // stops callbacks before the borrowed sender goes away.
                unsafe { castle_pairing_scan_release(self.0) };
            }
        }

        let (sender, receiver) = async_channel::bounded::<ScanResult>(1);
        // Swift borrows this address across the await below.
        let sender = std::pin::pin!(sender);
        let _camera =
            Camera(unsafe { castle_pairing_scan(std::ptr::from_ref(&*sender).cast(), receive) });
        receiver.recv().await.unwrap_or(Err(ScanError::Unavailable))
    }

    #[test]
    fn only_a_complete_castle_pairing_code_stops_the_camera() {
        let link =
            PairingLink::new(&format!("iroh://58{}", "66".repeat(31)), "a".repeat(32)).unwrap();
        let (sender, receiver) = async_channel::bounded::<ScanResult>(1);
        let code = |raw: &str| unsafe {
            receive(
                std::ptr::from_ref(&sender).cast(),
                3,
                raw.as_ptr(),
                raw.len(),
            )
        };
        for raw in [
            "https://example.com",
            "castle://app/tasks",
            "castle://pair/bad",
            &format!("{}\0extra", link.url()),
        ] {
            assert!(!code(raw));
        }
        assert!(receiver.is_empty());
        assert!(code(&link.url()));
        assert!(matches!(receiver.try_recv(), Ok(Ok(Some(found))) if found == link));
    }
}

#[cfg(all(target_os = "ios", not(test)))]
use camera::scan;

#[cfg(test)]
mod tests;
