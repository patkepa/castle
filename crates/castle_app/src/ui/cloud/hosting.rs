//! Desktop hosting shares a lifecycle across all windows and project switches.
use super::*;
use castle_server::HostStatus;
use gpui::Div;

impl CastleApp {
    fn project_to_host(&self) -> Option<String> {
        if self.client.is_none() || self.project_cloud.label().is_some() {
            return None;
        }
        let project = &self.library_state.snapshot()?.project_path;
        Some(project.file_stem()?.to_string_lossy().into_owned())
    }

    pub(super) fn hosting_controls(&self, panel: &CloudPanel, cx: &mut Context<Self>) -> Div {
        let mut view = page();
        let status = self.launcher.host.status();
        if matches!(status, HostStatus::Busy) {
            return view.child(statement("Starting sync…"));
        }
        if let HostStatus::Failed(reason) = &status {
            view = view.child(
                div()
                    .text_color(rgb(DANGER))
                    .child(format!("This computer can’t host right now. {reason}")),
            );
        }
        if panel.loaded_from.is_none() {
            let (label, detail) = if panel.resume_host {
                (
                    "Resume sync",
                    "Resume sync on this computer to reconnect your paired devices.".to_owned(),
                )
            } else if let Some(name) = self.project_to_host() {
                (
                    "Pair device",
                    format!(
                        "Take “{name}” with you. Scan a code with your iPad or iPhone, then approve it here."
                    ),
                )
            } else {
                (
                    "Pair device",
                    "Scan a code with your iPad or iPhone, then choose which projects to sync."
                        .to_owned(),
                )
            };
            view = view.child(statement(detail)).child(
                actions().child(
                    compact_button("cloud-host", label, true)
                        .debug_selector(|| "cloud-host".into())
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.start_hosting(cx))),
                ),
            );
        }
        view = view.child(div().text_color(rgb(MUTED)).child(
            "Keep this computer awake and Castle open. Changes save locally while offline.",
        ));
        if matches!(status, HostStatus::Running(_) | HostStatus::Failed(_)) {
            view = view.child(
                actions().child(
                    compact_button("cloud-stop-host", "Stop hosting", false)
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.stop_hosting(cx))),
                ),
            );
        }
        view
    }

    pub(super) fn reconnect_local_host(&mut self, resume: bool, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        if panel.pairing_busy() {
            return;
        }
        let back = panel.return_to_project;
        *panel = CloudPanel::new(cx);
        panel.return_to_project = back;
        panel.resume_host = resume;
        self.start_hosting(cx);
    }

    fn start_hosting(&mut self, cx: &mut Context<Self>) {
        // Capture the exact project named by the button, even if a different
        // library is opened while the server is starting.
        let publish =
            self.project_to_host().is_some() && self.cloud.as_ref().is_some_and(|p| !p.resume_host);
        let current = self.client.clone();
        let host = self.launcher.host.clone();
        let Some(panel) = &mut self.cloud else { return };
        if panel.pairing_busy() || panel.loaded_from.is_some() {
            return;
        }
        panel.busy = true;
        panel.message = "Starting sync…".into();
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
                        panel.projects = projects;
                        let resume = panel.resume_host;
                        panel.resume_host = false;
                        panel.message.clear();
                        if app.project_cloud.status.endpoint.as_ref() == Some(&endpoint) {
                            app.project_cloud.live = None;
                            app.project_cloud.peers.clear();
                        }
                        app.cloud_connect(endpoint, cx);
                        if !resume {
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
        panel.message = "Stopping sync…".into();
        let bg = cx.background_executor().clone();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { host.stop() }).await;
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = &mut app.cloud else { return };
                if local {
                    let back = panel.return_to_project;
                    *panel = CloudPanel::new(cx);
                    panel.return_to_project = back;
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
    fn host_failure_keeps_pairing_available_without_a_second_transport(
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
        app.update(cx, |app, _| {
            let panel = app.cloud.as_ref().unwrap();
            assert!(!panel.busy && !panel.message.is_empty());
            assert!(panel.monitor.is_none());
            assert!(panel.pairing.is_none() && panel.loaded_from.is_none());
        });
        assert!(cx.debug_bounds("cloud-host").is_some());
        assert!(cx.debug_bounds("cloud-connect").is_none());
        assert_eq!(
            std::fs::read_to_string(temp.path().join("server")).unwrap(),
            "occupied"
        );
    }
}
