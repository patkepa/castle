use super::*;
use anyhow::Result;
use castle_runtime::{
    CloudRequest as Request, PAIRING_SECONDS, PairingDevice, PairingLink, PairingStatus,
};
use gpui::RenderImage;
use qrcodegen_no_heap::{QrCode, QrCodeEcc, Version};
use std::time::{Duration, Instant};

pub(super) struct Pairing {
    link: PairingLink,
    // Receiving a link only opens the review screen. Do not send anything
    // (including saved credentials) until the user chooses this server.
    peer: Option<Arc<Peer>>,
    status: PairingStatus,
    remaining: u64,
}

enum Peer {
    Host(CloudClient, Arc<RenderImage>),
    Device(PairingDevice),
}

impl Peer {
    fn start(
        scanned: Option<PairingLink>,
        endpoint: Option<String>,
        device: &str,
    ) -> Result<Option<(PairingLink, Arc<Self>)>> {
        let (link, peer) = if let Some(link) = scanned {
            let Some(candidate) = PairingDevice::begin(&link, device.into())? else {
                return Ok(None);
            };
            (link, Self::Device(candidate))
        } else {
            let client =
                CloudClient::saved(&endpoint.ok_or_else(|| anyhow::anyhow!("Sign in first."))?)?;
            let link = client.start_pairing()?;
            let qr = qr_image(&link)?;
            (link, Self::Host(client, qr))
        };
        Ok(Some((link, Arc::new(peer))))
    }

    fn poll(&self, id: String) -> Result<PairingStatus> {
        match self {
            Self::Host(client, _) => client.call(&Request::CheckPairing { id }),
            Self::Device(device) => device.poll(),
        }
    }

    fn cancel(&self, id: String) -> Result<bool> {
        match self {
            Self::Host(client, _) => client.call(&Request::CancelPairing { id }),
            Self::Device(device) => device.cancel(id),
        }
    }
}

fn qr_image(link: &PairingLink) -> Result<Arc<RenderImage>> {
    let len = Version::MAX.buffer_len();
    let mut output = vec![0; len];
    let code = QrCode::encode_text(
        &link.url(),
        &mut vec![0; len],
        &mut output,
        QrCodeEcc::Medium,
        Version::MIN,
        Version::MAX,
        None,
        true,
    )
    .map_err(|_| anyhow::anyhow!("The server address is too long for a QR code."))?;
    // Keep four white modules on each side, even in dark mode.
    let side = (code.size() + 8) as u32 * 12;
    let pixels = image::RgbaImage::from_fn(side, side, |x, y| {
        let value = if code.get_module((x / 12) as i32 - 4, (y / 12) as i32 - 4) {
            0
        } else {
            255
        };
        image::Rgba([value, value, value, 255])
    });
    Ok(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

fn failure(error: &anyhow::Error) -> String {
    match error.downcast_ref::<ureq::Error>() {
        Some(ureq::Error::StatusCode(410)) => "This code expired, was cancelled or was already scanned. Show a new code on the computer.".into(),
        Some(ureq::Error::StatusCode(400 | 404)) => "Update Castle Server to use pairing, or sign in with a ticket.".into(),
        Some(ureq::Error::StatusCode(401)) => "Sign in again on the computer to pair a device.".into(),
        Some(_) => "Can't reach Castle Server. Check that the server is running and both devices are online.".into(),
        None => format!("{error:#}"),
    }
}

// Group the entire public ID so it can wrap and be checked even on a phone.
pub(super) fn server_label(endpoint: &str) -> String {
    if let Some(id) = endpoint.strip_prefix("iroh://") {
        let groups = id
            .as_bytes()
            .chunks(8)
            .map(String::from_utf8_lossy)
            .collect::<Vec<_>>()
            .join(" ");
        return format!("Iroh · {groups}");
    }
    endpoint.to_owned()
}

fn connection_hint(endpoint: &str) -> &'static str {
    if endpoint.starts_with("iroh://") {
        "Iroh tries a direct connection and can use an encrypted relay. Keep Castle Server running on your computer."
    } else if url::Url::parse(endpoint)
        .ok()
        .is_some_and(|url| url.host_str().is_some_and(|name| name.ends_with(".ts.net")))
    {
        "Connect both devices to the same Tailscale network."
    } else {
        "Castle will use HTTPS to connect to this server."
    }
}

impl CloudPanel {
    pub(in crate::ui) fn pairing_busy(&self) -> bool {
        self.busy || self.pairing.as_ref().is_some_and(|p| p.peer.is_some())
    }
}

impl CastleApp {
    pub(in crate::ui) fn review_pairing(&mut self, link: PairingLink, cx: &mut Context<Self>) {
        let mut panel = CloudPanel::new(cx);
        panel
            .endpoint
            .update(cx, |field, cx| field.set_text(link.endpoint(), cx));
        panel.pairing = Some(Pairing {
            link,
            peer: None,
            status: PairingStatus::Waiting,
            remaining: PAIRING_SECONDS,
        });
        self.trash = None;
        self.cloud = Some(panel);
        self.library_chooser_visible = true;
        cx.notify();
    }

    pub(super) fn device_name(&self) -> &'static str {
        if self.on_phone() {
            "iPhone"
        } else if cfg!(target_os = "ios") {
            "iPad"
        } else {
            "Computer"
        }
    }

    pub(super) fn begin_pairing(&mut self, cx: &mut Context<Self>) {
        let device = self.device_name();
        let Some(panel) = &mut self.cloud else { return };
        if panel.pairing_busy() {
            return;
        }
        let scanned = panel.pairing.as_ref().map(|p| p.link.clone());
        let endpoint = panel.loaded_from.clone();
        let bg = cx.background_executor().clone();
        panel.busy = true;
        panel.message = "Preparing pairing…".into();
        cx.notify();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let start = Instant::now();
            let result = bg
                .spawn(async move { Peer::start(scanned, endpoint, device) })
                .await;
            let (link, peer) = match result {
                Ok(Some(pair)) => pair,
                Ok(None) => {
                    let _ = this.update(cx, |app, cx| {
                        if let Some(panel) = &mut app.cloud {
                            panel.busy = false;
                            panel.pairing = None;
                            app.cloud_connect(cx);
                        }
                    });
                    return;
                }
                Err(error) => {
                    let _ = this.update(cx, |app, cx| {
                        if let Some(panel) = &mut app.cloud {
                            panel.busy = false;
                            panel.message = failure(&error);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(panel) = &mut app.cloud {
                    panel.busy = false;
                    panel.message.clear();
                    panel.pairing = Some(Pairing {
                        link: link.clone(),
                        peer: Some(peer.clone()),
                        status: PairingStatus::Waiting,
                        remaining: PAIRING_SECONDS,
                    });
                    cx.notify();
                }
            });
            loop {
                let id = link.id().to_owned();
                let worker = peer.clone();
                let result = bg.spawn(async move { worker.poll(id) }).await;
                let remaining = PAIRING_SECONDS.saturating_sub(start.elapsed().as_secs());
                let again = this.update(cx, |app, cx| {
                    let Some(panel) = &mut app.cloud else {
                        return false;
                    };
                    let Some(pair) = &mut panel.pairing else {
                        return false;
                    };
                    pair.remaining = remaining;
                    cx.notify();
                    match result {
                        Ok(PairingStatus::Paired) => {
                            panel.pairing = None;
                            app.cloud_connect(cx);
                            return false;
                        }
                        Err(ref e)
                            if matches!(
                                e.downcast_ref::<ureq::Error>(),
                                Some(ureq::Error::StatusCode(400..=499)) | None
                            ) =>
                        {
                            panel.message = failure(e);
                            panel.pairing = None;
                            return false;
                        }
                        _ if remaining == 0 => {
                            panel.pairing = None;
                            panel.message =
                                "Pairing timed out. Show a new code on the computer.".into();
                            return false;
                        }
                        Ok(status) => {
                            panel.message.clear();
                            pair.status = status;
                        }
                        Err(e) => panel.message = format!("{} Retrying…", failure(&e)),
                    }
                    true
                });
                if !matches!(again, Ok(true)) {
                    return;
                }
                bg.timer(Duration::from_secs(2)).await;
            }
        }));
    }

    fn approve_pairing(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        let Some(pair) = &panel.pairing else { return };
        let Some(peer) = pair.peer.clone() else {
            return;
        };
        let PairingStatus::Confirm { code, .. } = &pair.status else {
            return;
        };
        if panel.busy || !matches!(&*peer, Peer::Host(..)) {
            return;
        }
        let request = Request::ApprovePairing {
            id: pair.link.id().into(),
            code: code.clone(),
        };
        let bg = cx.background_executor().clone();
        panel.busy = true;
        panel.message = "Approving…".into();
        cx.notify();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let Peer::Host(client, _) = &*peer else {
                        unreachable!()
                    };
                    client.call::<bool>(&request)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(panel) = &mut app.cloud {
                    panel.busy = false;
                    panel.pairing = None;
                    panel.message = match result {
                        Ok(true) => "Device paired. Open a project on the new device.".into(),
                        _ => {
                            "Couldn't confirm approval. Check Manage devices before pairing again."
                                .into()
                        }
                    };
                    cx.notify();
                }
            });
        }));
    }

    fn cancel_pairing(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        let Some(pair) = panel.pairing.take() else {
            return;
        };
        panel.job = None;
        panel.busy = false;
        panel.message.clear();
        if let Some(peer) = pair.peer {
            cx.background_executor()
                .spawn(async move {
                    let _ = peer.cancel(pair.link.id().to_owned());
                })
                .detach();
        }
        if panel.loaded_from.is_none() {
            self.cloud = None;
            self.library_chooser_visible = self.library_state.snapshot().is_none();
        }
        cx.notify();
    }

    pub(super) fn pairing_view(
        &self,
        panel: &CloudPanel,
        pair: &Pairing,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let peer = pair.peer.as_deref();
        let host = matches!(peer, Some(Peer::Host(..)));
        let title = match peer {
            None => "Connect to Castle Server?",
            Some(Peer::Host(..)) => "Pair a device",
            Some(Peer::Device(_)) => "Approve on your computer",
        };
        let mut view = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_2xl().font_weight(FontWeight::BOLD).child(title))
            .child(
                div()
                    .text_color(rgb(ACCENT_HOVER))
                    .text_sm()
                    .child(server_label(pair.link.endpoint())),
            );
        match (peer, &pair.status) {
            (None, _) => {
                view = view
                    .child("Check that the server matches your computer. Pairing gives this device access to your entire Castle account.")
                    .child(connection_hint(pair.link.endpoint()))
                    .child(Button::new("cloud-request-pairing").primary().label("Request pairing")
                        .disabled(panel.busy).on_click(cx.listener(|app, _, _, cx| app.begin_pairing(cx))));
            }
            (Some(Peer::Host(_, qr)), PairingStatus::Waiting) => {
                view = view
                    .child("Scan with Camera on your iPhone or iPad, then open Castle.")
                    .child(gpui::img(qr.clone()).size(px(264.)).flex_none())
                    .child("Keep this screen open. Only approve a device when both codes match.");
            }
            (_, PairingStatus::Confirm { code, device }) => {
                view = view.child(
                    div()
                        .text_3xl()
                        .font_weight(FontWeight::BOLD)
                        .child(code.clone()),
                );
                if host {
                    view = view.child(format!("Does the code on your {device} match? Approving gives it access to your entire Castle account."))
                        .child(Button::new("cloud-approve").primary().label("Codes match · Approve")
                            .disabled(panel.busy).on_click(cx.listener(|app, _, _, cx| app.approve_pairing(cx))));
                } else {
                    view = view.child("Compare this code with the one on the computer. If they match, approve there. Keep Castle open.");
                }
            }
            _ => view = view.child("Requesting a code…"),
        }
        if host {
            view = view.child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!(
                        "Expires in {}:{:02}",
                        pair.remaining / 60,
                        pair.remaining % 60
                    )),
            );
        }
        view.child(panel.message.clone())
            .child(
                Button::new("cloud-cancel-pairing")
                    .label("Cancel")
                    .disabled(panel.busy && host)
                    .on_click(cx.listener(|app, _, _, cx| app.cancel_pairing(cx))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
