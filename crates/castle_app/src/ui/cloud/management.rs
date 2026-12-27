use super::*;
use castle_runtime::{CloudDevice, CloudHistory, CloudMember, CloudRequest as Request};
mod view;

#[derive(Default)]
pub(super) enum Screen {
    #[default]
    Projects,
    Device(String),
    Members {
        project: String,
        members: Vec<CloudMember>,
        invitation: Option<(String, String)>,
    },
    History {
        project: String,
        page: CloudHistory,
    },
}

enum Update {
    Joined(Vec<CloudProjectInfo>),
    Devices(Vec<CloudDevice>),
    Members(String, Vec<CloudMember>),
    Invitation(String, String),
    Revoked(String),
    History(String, CloudHistory),
}

fn perform(client: &CloudClient, request: Request) -> anyhow::Result<Update> {
    Ok(match &request {
        Request::Accept { .. } => {
            client.call::<bool>(&request)?;
            Update::Joined(client.projects()?)
        }
        Request::RenameDevice { .. } => {
            client.call::<bool>(&request)?;
            Update::Devices(client.call(&Request::Devices)?)
        }
        Request::Revoke { device } => {
            client.call::<bool>(&request)?;
            Update::Revoked(device.clone())
        }
        Request::Invite { role, .. } => Update::Invitation(role.clone(), client.call(&request)?),
        Request::Members { project }
        | Request::SetRole { project, .. }
        | Request::RemoveMember { project, .. } => {
            if !matches!(request, Request::Members { .. }) {
                client.call::<bool>(&request)?;
            }
            Update::Members(
                project.clone(),
                client.call(&Request::Members {
                    project: project.clone(),
                })?,
            )
        }
        Request::History { project, .. } => {
            Update::History(project.clone(), client.call(&request)?)
        }
        _ => anyhow::bail!("Unsupported project setting"),
    })
}

impl CloudPanel {
    fn apply(&mut self, update: Update, cx: &mut Context<CastleApp>) {
        self.message.clear();
        match update {
            Update::Joined(projects) => {
                self.projects = projects;
                self.code.update(cx, |field, cx| field.clear(cx));
                self.message = "Project joined.".into();
            }
            Update::Devices(devices) => {
                self.devices = devices;
                self.screen = Screen::Projects;
                self.message = "Device name updated.".into();
            }
            Update::Revoked(id) => {
                self.screen = Screen::Projects;
                if self.devices.iter().any(|d| d.id == id && d.current) {
                    self.monitor = None;
                    self.loaded_from = None;
                    self.devices.clear();
                    self.projects.clear();
                    self.message =
                        "This device has been unpaired. Your local projects are still available."
                            .into();
                } else {
                    self.devices.retain(|d| d.id != id);
                    self.message = "Device removed.".into();
                }
            }
            Update::Members(project, members) => {
                self.screen = Screen::Members {
                    project,
                    members,
                    invitation: None,
                };
            }
            Update::Invitation(role, ticket) => {
                if let Screen::Members { invitation, .. } = &mut self.screen {
                    *invitation = Some((role, ticket));
                }
            }
            Update::History(project, mut page) => {
                if let Screen::History {
                    project: active,
                    page: current,
                } = &mut self.screen
                    && project == *active
                {
                    current.items.append(&mut page.items);
                    current.more = page.more;
                } else {
                    self.screen = Screen::History { project, page };
                }
            }
        }
    }
}

impl CastleApp {
    fn manage_cloud(&mut self, request: Request, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        let Some(endpoint) = panel.loaded_from.clone() else {
            return;
        };
        if panel.busy {
            return;
        }
        panel.confirm = None;
        panel.busy = true;
        panel.message = "Working…".into();
        let background = cx.background_executor().clone();
        // Closing the panel drops this task. A reply must never populate a
        // new panel connected to a different server or account.
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { perform(&CloudClient::saved(&endpoint)?, request) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = &mut app.cloud else { return };
                panel.busy = false;
                match result {
                    Ok(update) => panel.apply(update, cx),
                    Err(error) => panel.message = format!("{error:#}"),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn join_cloud_project(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        let ticket = panel.code.read(cx).text().trim().to_owned();
        if ticket.is_empty() {
            panel.message = "Enter an invitation code.".into();
            cx.notify();
            return;
        }
        self.manage_cloud(Request::Accept { ticket }, cx);
    }

    fn confirm_cloud_change(&mut self, prompt: String, request: Request, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.cloud
            && !panel.busy
        {
            panel.confirm = Some((prompt, request));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form_factor::FormFactor;
    use gpui_kit::test::TestWindowExt;

    #[gpui::test]
    fn project_access_and_sign_out_work_in_both_layouts(cx: &mut gpui::TestAppContext) {
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        for layout in [FormFactor::Desktop, FormFactor::Phone] {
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
                        id: "team".into(),
                        name: "Team".into(),
                        role: "owner".into(),
                    });
                    app
                });
                handle = Some(app.clone());
                gpui_kit::base::Root::new(app, window, cx)
            });
            let app = handle.unwrap();
            cx.simulate_resize(gpui::size(
                px(if layout.is_phone() { 390. } else { 1024. }),
                px(820.),
            ));
            cx.update(|window, cx| {
                window.render_frame(cx);
                app.update(cx, |app, cx| {
                    let panel = app.cloud.as_mut().unwrap();
                    panel.apply(
                        Update::Members(
                            "team".into(),
                            vec![CloudMember {
                                account: "alice".into(),
                                role: "viewer".into(),
                            }],
                        ),
                        cx,
                    );
                    panel.apply(Update::Invitation("editor".into(), "ticket".into()), cx);
                    cx.notify();
                });
                window.render_frame(cx);
                window.click("cloud-overview", cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let panel = app.cloud.as_mut().unwrap();
                    assert!(matches!(panel.screen, Screen::Projects));
                    panel.apply(
                        Update::Devices(vec![CloudDevice {
                            id: "device".into(),
                            label: "Castle".into(),
                            current: true,
                            online: Some(true),
                            kind: Some("Mac".into()),
                        }]),
                        cx,
                    );
                    panel.screen = Screen::Device("device".into());
                    app.confirm_cloud_change(
                        "Sign out?".into(),
                        Request::Revoke {
                            device: "device".into(),
                        },
                        cx,
                    );
                });
                window.render_frame(cx);
                window.click("cloud-cancel", cx);
            });
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                let panel = app.cloud.as_mut().unwrap();
                assert!(panel.confirm.is_none());
                assert!(matches!(panel.screen, Screen::Device(_)));
                panel.apply(Update::Revoked("device".into()), cx);
                assert!(panel.projects.is_empty() && panel.loaded_from.is_none());
            });
        }
    }
}
