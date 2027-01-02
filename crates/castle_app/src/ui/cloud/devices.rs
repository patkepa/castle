//! The paired device list belongs to the account. Only the current
//! project's presence may supply a location for one of those devices.
use super::*;
use castle_runtime::LivePeer;
use gpui::Div;
use std::time::Duration;

/// How a synced project stands, in a sentence.
fn standing(project: &str, status: Option<&str>) -> String {
    match status {
        Some("Synced") => format!("“{project}” is in sync."),
        Some("Saved on this device") => {
            format!("“{project}” is saved on this device and still syncing.")
        }
        Some("Offline · saved on device") => {
            format!("“{project}” is saved on this device. It syncs once you’re back online.")
        }
        Some("Review sync conflicts") => format!("“{project}” has conflicting edits to review."),
        Some("Pair again") => format!("Pair this device again to sync “{project}”."),
        _ => format!("Syncing “{project}”…"),
    }
}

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
                    && (d.current || d.online || peer.is_some());
                (d, peer, online)
            })
            .collect();
        devices.sort_by_key(|(d, _, online)| (!d.current, !online, d.label.to_lowercase()));
        let connected = devices.iter().filter(|(_, _, online)| *online).count();
        let description = match panel.connection {
            Connection::Loading => "Connecting…".into(),
            Connection::Unpaired => {
                "This device is no longer paired. Scan a new code to reconnect.".into()
            }
            Connection::Offline => {
                "The host can’t be reached. Changes stay on this device, and Castle keeps trying to reconnect.".into()
            }
            Connection::Online => {
                let current = panel.projects.iter().find(|p| Some(p.id.as_str()) == project);
                let status = self.project_cloud.label();
                match current {
                    Some(p) => standing(&panel.project_title(p), status),
                    None if self.client.is_some() && status.is_none() => {
                        "Connected. This project is only on this device so far.".into()
                    }
                    None => "Connected.".into(),
                }
            }
        };
        let mut view = page().child(statement(description));
        if self.policy().scans_pairing_codes {
            view = view.child(self.scan_controls(panel, cx));
        }
        if panel.connection == Connection::Online {
            view = view.child(
                div()
                    .mt(px(10.))
                    .mb(px(-8.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(heading("Devices"))
                    .child(
                        div()
                            .flex_1()
                            .figures()
                            .text_color(rgb(MUTED))
                            .child(format!("{connected} online")),
                    )
                    .child(
                        compact_button("cloud-pair-device", "Pair device", true)
                            .debug_selector(|| "cloud-pair-device".into())
                            .h(self.metrics().menu_row)
                            .disabled(panel.busy)
                            .on_click(cx.listener(|app, _, _, cx| app.begin_pairing(cx))),
                    ),
            );
        }
        let mut rows = div().flex().flex_col().mx(px(-ROW_INSET));
        for (index, &(device, peer, online)) in devices.iter().enumerate() {
            let id = device.id.clone();
            let label = device.label.clone();
            let title = panel.device_title(device);
            let kind = device.kind.as_str();
            let details = if device.current && kind == label {
                "This device".into()
            } else if device.current {
                format!("This {kind}")
            } else if let Some(peer) = peer
                && kind == label
            {
                format!("In {}", live::place(peer))
            } else if let Some(peer) = peer {
                format!("{kind}, in {}", live::place(peer))
            } else if kind != label {
                kind.to_owned()
            } else {
                "Paired".into()
            };
            let (status, color) = if panel.connection != Connection::Online {
                ("Unknown", MUTED)
            } else if online {
                ("Online", SUCCESS)
            } else {
                ("Offline", WAITING)
            };
            rows = rows.child(
                stone_button(gpui::SharedString::from(format!("sync-device-{index}")), cx)
                    .debug_selector(move || format!("sync-device-{index}"))
                    .w_full()
                    .h(px(60.))
                    .px(px(ROW_INSET))
                    .rounded(px(7.))
                    .accessibility_label(format!("{title}, {details}, {status}"))
                    .disabled(panel.busy || panel.connection != Connection::Online)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(12.))
                            .text_size(px(UI_SIZE))
                            .line_height(px(UI_LINE))
                            .child(device_icon(kind, if online { TEXT } else { STILL }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(TEXT))
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .line_height(px(18.))
                                            .text_color(rgb(MUTED))
                                            .child(details),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .text_color(rgb(color))
                                    .child(status)
                                    .child(div().size(px(7.)).rounded(px(1.5)).bg(rgb(color))),
                            ),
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
                .child(heading("Also in this project"))
                .children(others.into_iter().map(|peer| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon("person", 16, QUIET))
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
                .border(px(1.5))
                .border_color(rgb(color)),
        )
        .when(width > height, |icon| {
            icon.child(div().w(px(27.)).h(px(1.5)).rounded_full().bg(rgb(color)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form_factor::FormFactor;

    #[test]
    fn every_sync_status_has_a_sentence_of_its_own() {
        let sentences = [
            "Synced",
            "Saved on this device",
            "Offline · saved on device",
            "Review sync conflicts",
            "Pair again",
        ]
        .map(|status| standing("Fieldwork", Some(status)));
        for (index, sentence) in sentences.iter().enumerate() {
            assert!(sentence.contains("“Fieldwork”"), "{sentence}");
            assert!(!sentence.starts_with("Syncing"), "{sentence}");
            assert!(!sentences[..index].contains(sentence), "{sentence}");
        }
        assert_eq!(standing("Fieldwork", None), "Syncing “Fieldwork”…");
    }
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
                    panel.projects.push(CloudProjectInfo {
                        id: "a".repeat(32),
                        name: "Fieldwork".into(),
                        role: "owner".into(),
                    });
                    panel.devices = [
                        ("Offline phone", "iPhone", false, false),
                        ("Drawing tablet", "iPad", true, false),
                        ("Studio", "Mac", true, true),
                    ]
                    .into_iter()
                    .map(|(name, kind, online, current)| CloudDevice {
                        label: name.into(),
                        id: kind.into(),
                        kind: kind.into(),
                        online,
                        current,
                    })
                    .collect();
                    let mut duplicate = panel.devices[1].clone();
                    duplicate.id = "abcdef123456".into();
                    duplicate.online = false;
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
            assert_eq!(
                cx.debug_bounds("cloud-scan").is_some(),
                layout != FormFactor::Desktop
            );
            for id in [
                "sync-device-0",
                "sync-device-1",
                "sync-device-2",
                "sync-device-3",
                "cloud-pair-device",
                "cloud-open-0",
            ] {
                let row = cx
                    .debug_bounds(id)
                    .unwrap_or_else(|| panic!("missing {id}"));
                assert!(
                    row.left() >= px(0.) && row.right() <= px(width) && row.bottom() <= px(810.),
                    "{id}: {row:?}"
                );
                if layout != FormFactor::Desktop {
                    assert!(row.size.height >= px(44.), "{id}: {row:?}");
                }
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
