//! The paired device list belongs to the account. Only the current
//! project's presence may supply a location for one of those devices.
use super::*;
use castle_runtime::LivePeer;
use gpui::Div;
use std::time::Duration;

const ONLINE: u32 = 0x69d5a5;

impl CloudPanel {
    /// Two freshly paired iPads can have identical names. Use the same
    /// short ID as the details page to distinguish them before removal.
    pub(super) fn device_title(&self, device: &CloudDevice) -> String {
        if self
            .devices
            .iter()
            .any(|d| d.id != device.id && d.label == device.label)
        {
            let suffix = device
                .id
                .get(device.id.len().saturating_sub(6)..)
                .unwrap_or(&device.id);
            format!("{} · {suffix}", device.label)
        } else {
            device.label.clone()
        }
    }
}

impl CastleApp {
    pub(super) fn cloud_connect(&mut self, endpoint: String, cx: &mut Context<Self>) {
        self.watch_account(endpoint, None, cx);
    }

    /// Keep a single refresh in flight while the panel is open. Replacing
    /// the panel drops the task, including its access to the previous account.
    pub(super) fn watch_account(
        &mut self,
        endpoint: String,
        mut pairing: Option<pairing::ScannedCode>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.cloud else { return };
        if !CloudClient::valid_endpoint(&endpoint) {
            return;
        }
        panel.loaded_from = Some(endpoint.clone());
        panel.connection = Connection::Loading;
        let saved = self
            .launcher
            .cache_root()
            .join("desktop-state/cloud-server");
        let bg = cx.background_executor().clone();
        panel.monitor = Some(cx.spawn(async move |this, cx| {
            let mut connection = None;
            let mut remember = Some(saved);
            loop {
                let address = endpoint.clone();
                let file = remember.clone();
                let request = pairing.as_ref().map(|scan| scan.id.clone());
                let result = bg
                    .spawn(async move {
                        let client = match connection.take() {
                            Some(c) => c,
                            None => CloudClient::saved(&address)?,
                        };
                        let devices: Vec<CloudDevice> = client.call(&CloudRequest::Devices)?;
                        let target = match request {
                            Some(id) => client.pairing_project(&id)?,
                            None => None,
                        };
                        let projects = client.projects()?;
                        if let Some(path) = file
                            && let Some(parent) = path.parent()
                            && std::fs::create_dir_all(parent).is_ok()
                        {
                            let _ = std::fs::write(path, client.endpoint());
                        }
                        Ok::<_, anyhow::Error>((client, devices, projects, target))
                    })
                    .await;
                let (state, data) = match result {
                    Ok((client, devices, projects, target)) => {
                        connection = Some(client);
                        remember = None;
                        (Connection::Online, Some((devices, projects, target)))
                    }
                    Err(error) => {
                        connection = None;
                        let denied = castle_runtime::cloud_response_status(&error) == Some(401);
                        (
                            if denied {
                                Connection::Unpaired
                            } else {
                                Connection::Offline
                            },
                            None,
                        )
                    }
                };
                if !matches!(
                    this.update(cx, |app, cx| {
                        let Some(panel) = &mut app.cloud else {
                            return false;
                        };
                        if panel.loaded_from.as_ref() != Some(&endpoint) {
                            return false;
                        }
                        if !panel.busy && panel.pairing.is_none() {
                            panel.connection = state;
                            if let Some((devices, projects, target)) = data {
                                panel.devices = devices;
                                panel.projects = projects;
                                if let Some(scan) = pairing.take() {
                                    app.open_after_pairing(target, scan.newly_paired, cx);
                                } else {
                                    app.refresh_replica_title(cx);
                                }
                            } else if state == Connection::Unpaired {
                                panel.devices.clear();
                                panel.projects.clear();
                                panel.screen = Screen::Projects;
                                panel.confirm = None;
                                panel.message.clear();
                                if app.project_cloud.status.endpoint.as_ref() == Some(&endpoint) {
                                    app.project_cloud.peers.clear();
                                }
                            }
                            cx.notify();
                            if state == Connection::Unpaired {
                                return false;
                            }
                        }
                        true
                    }),
                    Ok(true)
                ) {
                    break;
                }
                bg.timer(Duration::from_secs(if state == Connection::Online {
                    4
                } else {
                    6
                }))
                .await;
            }
        }));
        cx.notify();
    }

    pub(super) fn device_overview(&self, panel: &CloudPanel, cx: &mut Context<Self>) -> Div {
        let project = panel
            .loaded_from
            .as_deref()
            .and_then(|endpoint| self.project_cloud.status.project_at(endpoint));
        let peers = if project.is_some() && panel.connection == Connection::Online {
            self.project_cloud.peers.as_slice()
        } else {
            &[]
        };
        let mut others: Vec<&LivePeer> = peers.iter().collect();
        let mut devices: Vec<_> = panel
            .devices
            .iter()
            .map(|d| {
                let peer = project.and_then(|project| {
                    let id = d.peer_id(project);
                    let index = others.iter().position(|p| p.id == id)?;
                    Some(others.remove(index))
                });
                let online = panel.connection == Connection::Online
                    && (d.current || d.online == Some(true) || peer.is_some());
                (d, peer, online)
            })
            .collect();
        devices.sort_by_key(|(d, _, online)| (!d.current, !online, d.label.to_lowercase()));
        let connected = devices.iter().filter(|(_, _, online)| *online).count();
        let description = match panel.connection {
            Connection::Loading => "Connecting over Iroh…".into(),
            Connection::Unpaired => "This device is no longer paired. Scan a new code to reconnect.".into(),
            Connection::Offline => "Host unavailable. Changes stay on this device. Castle will reconnect automatically.".into(),
            Connection::Online => {
                let name = panel.projects.iter().find(|p| Some(p.id.as_str()) == project);
                match name {
                    Some(p) => format!("{} · {} · Iroh", panel.project_title(p), self.project_cloud.label().unwrap_or("Syncing")),
                    None if self.client.is_some() && self.project_cloud.label().is_none() => "Connected over Iroh. This project is local to this device.".into(),
                    None => "Connected over Iroh".into(),
                }
            }
        };
        let mut view = div().flex().flex_col().gap_3().child(
            div()
                .text_sm()
                .text_color(rgb(TEXT_SECONDARY))
                .child(description),
        );
        if panel.connection == Connection::Online {
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Devices · {connected} online")),
                    )
                    .child(
                        Button::new("cloud-pair-device")
                            .debug_selector(|| "cloud-pair-device".into())
                            .primary()
                            .label("Pair device")
                            .disabled(panel.busy)
                            .on_click(cx.listener(|app, _, _, cx| app.begin_pairing(cx))),
                    ),
            );
        }
        let mut rows = div()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .overflow_hidden();
        for (index, &(device, peer, online)) in devices.iter().enumerate() {
            let id = device.id.clone();
            let label = device.label.clone();
            let title = panel.device_title(device);
            let kind = device.kind.as_deref().unwrap_or(&device.label);
            let details = if device.current && kind == label {
                "This device".into()
            } else if device.current {
                format!("This device · {kind}")
            } else if let Some(peer) = peer
                && kind == label
            {
                live::place(peer).to_owned()
            } else if let Some(peer) = peer {
                format!("{kind} · {}", live::place(peer))
            } else if kind != label {
                kind.to_owned()
            } else {
                "Paired".into()
            };
            let (status, color) = if panel.connection != Connection::Online {
                ("Unknown", MUTED)
            } else if online {
                ("Online", ONLINE)
            } else if device.online.is_none() {
                ("Paired", MUTED)
            } else {
                ("Offline", MUTED)
            };
            let accent = peer.map_or(color, live::peer_color);
            rows = rows.child(
                Button::new(gpui::SharedString::from(format!("sync-device-{index}")))
                    .debug_selector(move || format!("sync-device-{index}"))
                    .ghost()
                    .w_full()
                    .h(px(66.))
                    .rounded_none()
                    .accessibility_label(format!("{title}, {details}, {status}"))
                    .disabled(panel.busy || panel.connection != Connection::Online)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap_3()
                            .child(device_icon(kind, accent))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(MUTED))
                                            .child(details),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(rgb(color))
                                    .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                                    .child(status),
                            )
                            .child(icon("chevron-right", 16, MUTED)),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(panel) = &mut app.cloud {
                            panel
                                .name
                                .update(cx, |input, cx| input.set_text(label.clone(), cx));
                            panel.screen = Screen::Device(id.clone());
                            panel.message.clear();
                            cx.notify();
                        }
                    })),
            );
        }
        if !devices.is_empty() {
            view = view.child(rows);
        }
        // Never offer account revocation controls for another member.
        if !others.is_empty() {
            view = view
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Also in this project"),
                )
                .children(others.into_iter().map(|peer| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon("person", 16, live::peer_color(peer)))
                        .child(live::describe(peer))
                }));
        }
        view
    }
}

fn device_icon(kind: &str, color: u32) -> Div {
    let (width, height) = match kind {
        "iPad" => (17., 22.),
        "iPhone" => (12., 22.),
        _ => (23., 16.),
    };
    div()
        .size(px(32.))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .child(
            div()
                .w(px(width))
                .h(px(height))
                .rounded(px(3.))
                .border_2()
                .border_color(rgb(color)),
        )
        .when(width > height, |icon| {
            icon.child(div().w(px(14.)).h(px(2.)).rounded_full().bg(rgb(color)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form_factor::FormFactor;
    use gpui_kit::test::TestWindowExt;

    #[gpui::test]
    fn device_list_is_the_first_screen_and_works_at_phone_width(cx: &mut gpui::TestAppContext) {
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        for (layout, width) in [
            (FormFactor::Desktop, 1024.),
            (FormFactor::Tablet, 820.),
            (FormFactor::Phone, 375.),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let mut handle = None;
            let (_, cx) = cx.add_window_view(|window, cx| {
                let app = cx.new(|cx| {
                    let mut app = CastleApp::with_layout(
                        SessionLauncher::new(temp.path(), temp.path()),
                        Ok(vec![]),
                        Ok(None),
                        layout,
                        cx,
                    );
                    app.show_cloud(cx);
                    let panel = app.cloud.as_mut().unwrap();
                    panel.loaded_from = Some(
                        "iroh://5866666666666666666666666666666666666666666666666666666666666666"
                            .into(),
                    );
                    panel.connection = Connection::Online;
                    panel.devices = [
                        ("Offline phone", "iPhone", false, false),
                        ("Drawing tablet", "iPad", true, false),
                        ("Studio", "Mac", true, true),
                    ]
                    .into_iter()
                    .map(|(name, kind, online, current)| CloudDevice {
                        label: name.into(),
                        id: kind.into(),
                        kind: Some(kind.into()),
                        online: Some(online),
                        current,
                    })
                    .collect();
                    let mut duplicate = panel.devices[1].clone();
                    duplicate.id = "abcdef123456".into();
                    duplicate.online = Some(false);
                    panel.devices.push(duplicate);
                    assert_eq!(
                        panel.device_title(&panel.devices[3]),
                        "Drawing tablet · 123456"
                    );
                    app
                });
                handle = Some(app.clone());
                gpui_kit::base::Root::new(app, window, cx)
            });
            cx.simulate_resize(gpui::size(px(width), px(810.)));
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
            let app = handle.unwrap();
            for id in [
                "sync-device-0",
                "sync-device-1",
                "sync-device-2",
                "sync-device-3",
                "cloud-pair-device",
            ] {
                let row = cx
                    .debug_bounds(id)
                    .unwrap_or_else(|| panic!("missing {id}"));
                assert!(
                    row.left() >= px(0.) && row.right() <= px(width) && row.bottom() <= px(810.),
                    "{id}: {row:?}"
                );
            }
            assert!(cx.debug_bounds("cloud-join").is_none());
            assert!(cx.debug_bounds("cloud-connect").is_none());
            cx.update(|window, cx| window.click("sync-device-0", cx));
            cx.run_until_parked();
            app.read_with(cx, |app, cx| {
                let panel = app.cloud.as_ref().unwrap();
                assert!(matches!(&panel.screen,Screen::Device(id) if id=="Mac"));
                assert_eq!(panel.name.read(cx).text(), "Studio");
            });
            cx.update(|window, cx| window.click("cloud-overview", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.click("sync-device-1", cx));
            cx.run_until_parked();
            app.read_with(cx, |app, _| {
                assert!(
                    matches!(&app.cloud.as_ref().unwrap().screen,Screen::Device(id) if id=="iPad")
                )
            });
            cx.update(|window, cx| window.click("sync-remove-device", cx));
            cx.run_until_parked();
            app.read_with(cx, |app, _| {
                let (message, request) = app.cloud.as_ref().unwrap().confirm.as_ref().unwrap();
                assert!(message.contains("Drawing tablet · iPad"));
                assert!(matches!(request, CloudRequest::Revoke { device } if device == "iPad"));
            });
        }
    }
}
