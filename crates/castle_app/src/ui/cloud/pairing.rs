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

pub(super) struct ScannedCode {
    pub id: String,
    pub newly_paired: bool,
}

enum Peer {
    Host {
        client: CloudClient,
        qr: Arc<RenderImage>,
        project: Option<String>,
    },
    Device(PairingDevice),
}

impl Peer {
    fn start(
        scanned: Option<PairingLink>,
        endpoint: Option<String>,
        library: Option<LibraryClient>,
        device: &str,
    ) -> Result<Option<(PairingLink, Arc<Self>)>> {
        let (link, peer) = if let Some(link) = scanned {
            let Some(candidate) = PairingDevice::begin(&link, device.into())? else {
                return Ok(None);
            };
            (link, Self::Device(candidate))
        } else {
            let client = CloudClient::saved(
                &endpoint.ok_or_else(|| anyhow::anyhow!("Pair this device first."))?,
            )?;
            // The first QR can appear before the UI's next sync status poll.
            // Ask the project owner after enable_cloud has finished.
            let project = library
                .map(|library| library.cloud_status())
                .transpose()?
                .and_then(|status| {
                    let status = SyncStatus::from_response(&status);
                    status.project_at(client.endpoint()).map(str::to_owned)
                });
            let link = client.start_pairing_for(project.clone())?;
            let qr = qr_image(&link)?;
            (
                link,
                Self::Host {
                    client,
                    qr,
                    project,
                },
            )
        };
        Ok(Some((link, Arc::new(peer))))
    }

    fn poll(&self, id: String) -> Result<PairingStatus> {
        match self {
            Self::Host { client, .. } => client.call(&Request::CheckPairing { id }),
            Self::Device(device) => device.poll(),
        }
    }

    fn cancel(&self, id: String) -> Result<bool> {
        match self {
            Self::Host { client, .. } => client.call(&Request::CancelPairing { id }),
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
    match castle_runtime::cloud_response_status(error) {
        Some(410) => {
            "This code is no longer available. Show a new code on the other device.".into()
        }
        Some(400 | 404) => "Update Castle on the other device and try again.".into(),
        Some(401) => "Pair this device again to continue.".into(),
        _ => format!("Couldn’t pair. {error:#}"),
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

impl CloudPanel {
    pub(in crate::ui) fn pairing_busy(&self) -> bool {
        self.busy || self.pairing.as_ref().is_some_and(|p| p.peer.is_some())
    }
}

impl CastleApp {
    pub(in crate::ui) fn review_pairing(&mut self, link: PairingLink, cx: &mut Context<Self>) {
        let mut panel = CloudPanel::new(cx);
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
        let library = self.client.clone();
        let bg = cx.background_executor().clone();
        panel.busy = true;
        panel.message = "Preparing pairing…".into();
        cx.notify();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let start = Instant::now();
            let result = bg
                .spawn(async move { Peer::start(scanned, endpoint, library, device) })
                .await;
            let (link, peer) = match result {
                Ok(Some(pair)) => pair,
                Ok(None) => {
                    let _ = this.update(cx, |app, cx| {
                        app.paired(cx);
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
                            app.paired(cx);
                            return false;
                        }
                        Err(ref e)
                            if matches!(
                                castle_runtime::cloud_response_status(e),
                                Some(400..=499)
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

    fn paired(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        let Some(pair) = panel.pairing.take() else {
            return;
        };
        let endpoint = pair.link.endpoint();
        let scan = ScannedCode {
            id: pair.link.id().into(),
            newly_paired: matches!(pair.peer.as_deref(), Some(Peer::Device(_))),
        };
        if scan.newly_paired && self.project_cloud.status.endpoint.as_deref() == Some(endpoint) {
            self.project_cloud.live = None;
            self.project_cloud.peers.clear();
            if let Some(client) = &self.client {
                let _ = client.reconnect_cloud();
            }
        }
        panel.busy = false;
        panel.return_to_project = self.library_state.snapshot().is_some();
        panel.message = "Paired. Finding the shared project…".into();
        self.watch_account(endpoint.into(), Some(scan), cx);
    }

    /// Only the device which scanned the code follows the project. A normal
    /// roster refresh, reconnect or approval on the host never switches it.
    pub(super) fn open_after_pairing(
        &mut self,
        target: Option<String>,
        newly_paired: bool,
        cx: &mut Context<Self>,
    ) {
        let can_leave = self.may_close(cx);
        let Some(panel) = self.cloud.as_mut() else {
            return;
        };
        let Some(endpoint) = panel.loaded_from.as_deref() else {
            return;
        };
        let project = match (target, panel.projects.as_slice()) {
            (Some(id), projects) => projects.iter().find(|p| p.id == id),
            // Only follow an account-wide code automatically on first pairing.
            (None, [only]) if newly_paired => Some(only),
            _ => None,
        };
        let Some(project) = project else {
            panel.message = if panel.projects.is_empty() {
                "Paired. On your computer, open a project and turn on sync to share it here.".into()
            } else {
                "Paired. Choose a synced project to open on this device.".into()
            };
            return;
        };
        if self.project_cloud.status.project_at(endpoint) == Some(&project.id) {
            // A rescan reuses the saved sign-in, so paired() hasn't woken the
            // project worker. Keep the current view and retry the connection.
            if !newly_paired
                && let Some(client) = &self.client
                && let Err(error) = client.reconnect_cloud()
            {
                panel.message = format!("Couldn’t restart sync. {error:#}");
                return;
            }
            let title = panel.project_title(project);
            self.refresh_replica_title(cx);
            self.hide_library_chooser(cx);
            self.show_context_feedback(format!("Checking “{title}” for changes…"), cx);
        } else if !can_leave {
            panel.message = format!(
                "Paired. Save your changes, then open “{}” in Sync & devices.",
                panel.project_title(project)
            );
        } else {
            let id = project.id.clone();
            self.cloud_open(id, cx);
        }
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
        if panel.busy || !matches!(&*peer, Peer::Host { .. }) {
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
                    let Peer::Host { client, .. } = &*peer else {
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
                        Ok(true) => "Device paired.".into(),
                        _ => {
                            "Couldn’t confirm approval. Check the device list before pairing again."
                                .into()
                        }
                    };
                    if let Some(endpoint) = panel.loaded_from.clone() {
                        app.cloud_connect(endpoint, cx);
                    }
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
        let host = matches!(peer, Some(Peer::Host { .. }));
        let title = match peer {
            None => "Pair this device?",
            Some(Peer::Host { .. }) => "Pair device",
            Some(Peer::Device(_)) => "Confirm on the other device",
        };
        let host_id = || {
            div()
                .figures()
                .text_color(rgb(MUTED))
                .child(server_label(pair.link.endpoint()))
        };
        let mut view = page().child(
            div()
                .font_family(TITLE_FONT)
                .text_size(px(28.))
                .line_height(px(34.))
                .text_color(rgb(TEXT))
                .child(title),
        );
        let mut buttons = actions();
        match (peer, &pair.status) {
            (None, _) => {
                view = view
                    .child("Check that this Iroh ID matches the other screen. Pairing gives this device access to all projects on the account. On a hosting Mac, it also lets you control Agents and approve requests.")
                    .child(host_id());
                buttons = buttons.child(
                    compact_button("cloud-request-pairing", "Continue", true)
                        .h(self.metrics().menu_row)
                        .debug_selector(|| "cloud-request-pairing".into())
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.begin_pairing(cx))),
                );
            }
            (Some(Peer::Host { qr, project, .. }), PairingStatus::Waiting) => {
                view = view
                    .child("On your iPhone or iPad, open Sync & devices in Castle and tap Scan QR code.")
                    .child(
                        gpui::img(qr.clone())
                            .size(px(264.))
                            .flex_none()
                            .rounded(px(brick::GAP)),
                    );
                if let Some(project) = panel
                    .projects
                    .iter()
                    .find(|p| Some(&p.id) == project.as_ref())
                {
                    view = view.child(format!(
                        "“{}” will open on the other device after approval.",
                        panel.project_title(project)
                    ));
                }
                view = view.child(host_id());
            }
            (_, PairingStatus::Confirm { code, device }) => {
                view = view.child(
                    div()
                        .figures()
                        .font_family(TITLE_FONT)
                        .text_size(px(44.))
                        .line_height(px(52.))
                        .text_color(rgb(TEXT))
                        .child(code.clone()),
                );
                if host {
                    view = view.child(format!("Does the code on your {device} match? Pairing gives it access to your entire Castle account. On a hosting Mac, it can also start agent work and approve requests."));
                    buttons = buttons.child(
                        compact_button("cloud-approve", "Codes match, approve", true)
                            .h(self.metrics().menu_row)
                            .disabled(panel.busy)
                            .on_click(cx.listener(|app, _, _, cx| app.approve_pairing(cx))),
                    );
                } else {
                    view = view.child("Confirm these digits on the device that showed the QR code. Keep Castle open.");
                }
            }
            _ => view = view.child("Requesting a code…"),
        }
        if host {
            view = view.child(div().figures().text_color(rgb(MUTED)).child(format!(
                "Expires in {}:{:02}",
                pair.remaining / 60,
                pair.remaining % 60
            )));
        }
        buttons = buttons.child(
            compact_button("cloud-cancel-pairing", "Cancel", false)
                .h(self.metrics().menu_row)
                .debug_selector(|| "cloud-cancel-pairing".into())
                .disabled(panel.busy && host)
                .on_click(cx.listener(|app, _, _, cx| app.cancel_pairing(cx))),
        );
        view.when(!panel.message.is_empty(), |view| {
            view.child(div().text_color(rgb(TEXT)).child(panel.message.clone()))
        })
        .child(buttons)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests;
