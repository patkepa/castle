//! Desktop hosting shares a lifecycle across all windows and project switches.
use super::*;
use castle_server::HostStatus;
use gpui::Div;

impl CastleApp {
    fn project_to_host(&self) -> Option<String> {
        if self.client.is_none() || self.project_cloud.status.endpoint.is_some() {
            return None;
        }
        let project = &self.library_state.snapshot()?.project_path;
        Some(project.file_stem()?.to_string_lossy().into_owned())
    }

    pub(super) fn hosting_controls(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let status = self.launcher.host.status();
        let mut view = div().flex().flex_col().gap_2();
        let can_stop = matches!(status, HostStatus::Running(_) | HostStatus::Failed(_));
        match &status {
            HostStatus::Busy => return Some(view.child("Updating hosting…")),
            HostStatus::Stopped if panel.loaded_from.is_some() => return None,
            HostStatus::Stopped => {
                view = view.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Host on this computer"),
                );
            }
            HostStatus::Running(_) => {
                view = view.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(ACCENT_HOVER))
                        .child("Hosting on this computer"),
                );
            }
            HostStatus::Failed(reason) => {
                view = view.child(format!("Hosting unavailable. {reason}"))
            }
        }
        if panel.loaded_from.is_none() {
            let (label, detail) = if panel.resume_host {
                ("Resume hosting", "Reconnect your paired devices to this workspace. They can keep their existing sign-ins.".into())
            } else if let Some(name) = self.project_to_host() {
                (
                    "Host this project and pair",
                    format!(
                        "Sync “{name}” with your devices over Iroh. Scan the QR code and approve each device here."
                    ),
                )
            } else if matches!(status, HostStatus::Running(_)) {
                (
                    "Open hosted projects and pair",
                    "Pair a device with this computer’s hosted account.".into(),
                )
            } else {
                (
                    "Start hosting and pair",
                    "Pair a device over Iroh, then enable sync for the projects you want to share."
                        .into(),
                )
            };
            view = view.child(detail).child(
                Button::new("cloud-host")
                    .primary()
                    .label(label)
                    .disabled(panel.busy)
                    .on_click(cx.listener(|app, _, _, cx| app.start_hosting(cx))),
            );
        }
        view = view.child(div().text_sm().text_color(rgb(TEXT_SECONDARY)).child(
            "Keep Castle open and this computer awake. Hosting resumes when Castle launches. Iroh can use encrypted relays."
        ));
        if can_stop {
            view = view.child(
                Button::new("cloud-stop-host")
                    .label("Stop hosting")
                    .disabled(panel.busy)
                    .on_click(cx.listener(|app, _, _, cx| app.stop_hosting(cx))),
            );
        }
        Some(view)
    }

    fn start_hosting(&mut self, cx: &mut Context<Self>) {
        // Capture the exact project named by the button, even if a different
        // library is opened while the server is starting.
        let publish = self.project_to_host().is_some();
        let current = self.client.clone();
        let host = self.launcher.host.clone();
        let Some(panel) = &mut self.cloud else { return };
        if panel.pairing_busy() || panel.loaded_from.is_some() {
            return;
        }
        panel.ticket.update(cx, |field, cx| field.clear(cx));
        panel.busy = true;
        panel.message = "Starting Castle Server…".into();
        let bg = cx.background_executor().clone();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let owner = host.connect()?;
                    let endpoint = owner.endpoint().to_owned();
                    if let Some(client) = current {
                        let status = client.cloud_status()?;
                        if publish && status["enabled"] == false {
                            client.enable_cloud(endpoint.clone())?;
                        } else if status["endpoint"].as_str() == Some(&endpoint) {
                            client.reconnect_cloud()?;
                        }
                    }
                    Ok::<_, anyhow::Error>((endpoint, owner.projects()?))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = &mut app.cloud else { return };
                panel.busy = false;
                match result {
                    Ok((endpoint, projects)) => {
                        panel
                            .endpoint
                            .update(cx, |field, cx| field.set_text(endpoint.clone(), cx));
                        panel.loaded_from = Some(endpoint);
                        panel.projects = projects;
                        panel.code.update(cx, |field, cx| field.clear(cx));
                        if panel.resume_host {
                            panel.resume_host = false;
                            panel.message = "Hosting resumed.".into();
                        } else {
                            app.begin_pairing(cx);
                        }
                    }
                    Err(e) => panel.message = format!("{e:#}"),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn stop_hosting(&mut self, cx: &mut Context<Self>) {
        let host = self.launcher.host.clone();
        let Some(panel) = &mut self.cloud else { return };
        if panel.pairing_busy() {
            return;
        }
        let local = panel.loaded_from.as_deref().is_some_and(|id| host.owns(id));
        panel.busy = true;
        panel.message = "Stopping Castle Server…".into();
        let bg = cx.background_executor().clone();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { host.stop() }).await;
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = &mut app.cloud else { return };
                if local {
                    *panel = CloudPanel::new(cx);
                    panel.resume_host = true;
                }
                panel.busy = false;
                panel.message = match result {
                    Ok(()) => "Hosting stopped. Your projects and paired devices are saved.".into(),
                    Err(e) => format!("{e:#}"),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form_factor::FormFactor;
    use gpui_kit::test::TestWindowExt;

    #[gpui::test]
    fn host_failure_leaves_manual_connection_available_and_clears_ticket(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        let temp = tempfile::tempdir().unwrap();
        // Prevent any real networking or keychain writes during the UI test.
        std::fs::write(temp.path().join("server"), "occupied").unwrap();
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| {
                let mut app = CastleApp::with_layout(
                    SessionLauncher::new(temp.path(), temp.path()),
                    Ok(vec![]),
                    Ok(None),
                    FormFactor::Desktop,
                    cx,
                );
                app.show_cloud(cx);
                let panel = app.cloud.as_ref().unwrap();
                panel
                    .ticket
                    .update(cx, |field, cx| field.set_text("unrelated", cx));
                app
            });
            handle = Some(app.clone());
            gpui_kit::base::Root::new(app, window, cx)
        });
        cx.simulate_resize(gpui::size(px(1024.), px(840.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("cloud-host", cx);
        });
        cx.run_until_parked();
        let app = handle.unwrap();
        app.update(cx, |app, cx| {
            let panel = app.cloud.as_ref().unwrap();
            assert!(!panel.busy && !panel.message.is_empty());
            assert!(panel.ticket.read(cx).text().is_empty());
            assert!(panel.pairing.is_none() && panel.loaded_from.is_none());
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("cloud-local", cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            let panel = app.cloud.as_ref().unwrap();
            assert_eq!(panel.endpoint.read(cx).text(), "http://127.0.0.1:8941");
        });
        assert_eq!(
            std::fs::read_to_string(temp.path().join("server")).unwrap(),
            "occupied"
        );
    }
}
