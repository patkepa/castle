use super::*;
use gpui::{ClipboardItem, Div};
use gpui_kit::component::Disableable;

impl CastleApp {
    pub(in crate::ui::cloud) fn project_controls(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut view = div().flex().flex_col().gap_3();
        let current = panel
            .loaded_from
            .as_deref()
            .and_then(|endpoint| self.project_cloud.status.project_at(endpoint));
        if panel
            .projects
            .iter()
            .any(|p| Some(p.id.as_str()) != current)
        {
            view = view.child(div().font_weight(FontWeight::SEMIBOLD).child(
                if current.is_some() {
                    "Other synced projects"
                } else {
                    "Open a synced project"
                },
            ));
        }
        for (index, item) in panel.projects.iter().enumerate() {
            if Some(item.id.as_str()) == current {
                continue;
            }
            let id = item.id.clone();
            view = view.child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(panel.project_title(item)),
                    )
                    .child(
                        Button::new(("cloud-open", index))
                            .label("Open")
                            .disabled(panel.busy)
                            .on_click(
                                cx.listener(move |app, _, _, cx| app.cloud_open(id.clone(), cx)),
                            ),
                    ),
            );
        }
        view
    }

    pub(in crate::ui::cloud) fn sharing_controls(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut view = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Project sharing"),
            )
            .child(panel.code.clone())
            .child(
                Button::new("cloud-join")
                    .label("Join project")
                    .disabled(panel.busy)
                    .on_click(cx.listener(|app, _, _, cx| app.join_cloud_project(cx))),
            );
        for (index, item) in panel.projects.iter().enumerate() {
            let id = item.id.clone();
            let history_id = id.clone();
            let mut buttons = actions().child(
                Button::new(("cloud-history", index))
                    .label("Change history")
                    .disabled(panel.busy)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.manage_cloud(
                            Request::History {
                                project: history_id.clone(),
                                before: None,
                            },
                            cx,
                        )
                    })),
            );
            if item.role == "owner" {
                let project = item.id.clone();
                buttons = buttons.child(
                    Button::new(("cloud-members", index))
                        .label("Members")
                        .disabled(panel.busy)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.manage_cloud(
                                Request::Members {
                                    project: project.clone(),
                                },
                                cx,
                            )
                        })),
                );
            }
            view = view.child(
                section()
                    .child(format!("{} · {}", panel.project_title(item), item.role))
                    .child(buttons),
            );
        }
        view
    }

    pub(in crate::ui::cloud) fn cloud_management(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut view = div().flex().flex_col().gap_3().child(
            Button::new("cloud-overview")
                .label("Back to sync")
                .disabled(panel.busy)
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(panel) = &mut app.cloud {
                        panel.screen = Screen::Projects;
                        panel.confirm = None;
                        panel.message.clear();
                        cx.notify();
                    }
                })),
        );
        let name = |id: &str| {
            panel
                .projects
                .iter()
                .find(|p| p.id == id)
                .map_or_else(|| "Project".into(), |p| panel.project_title(p))
        };
        if let Some((prompt, request)) = &panel.confirm {
            let request = request.clone();
            return view
                .child(prompt.clone())
                .child("Previously downloaded data will remain on the device.")
                .child(
                    actions()
                        .child(
                            Button::new("cloud-cancel")
                                .label("Cancel")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    if let Some(panel) = &mut app.cloud {
                                        panel.confirm = None;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("cloud-confirm")
                                .danger()
                                .label("Confirm")
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.manage_cloud(request.clone(), cx)
                                })),
                        ),
                )
                .into_any_element();
        }
        view = view.child(panel.message.clone());
        match &panel.screen {
            Screen::Projects => unreachable!(),
            Screen::Members {
                project,
                members,
                invitation,
            } => {
                view = view.child(format!("{} · Project members", name(project)));
                let mut buttons = actions();
                for role in ["editor", "viewer"] {
                    let project = project.clone();
                    buttons = buttons.child(
                        Button::new(SharedString::from(format!("invite-{role}")))
                            .label(format!("Invite {role}"))
                            .disabled(panel.busy)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.manage_cloud(
                                    Request::Invite {
                                        project: project.clone(),
                                        role: role.to_owned(),
                                    },
                                    cx,
                                )
                            })),
                    );
                }
                view = view.child(buttons);
                if let Some((role, code)) = invitation {
                    let code = code.clone();
                    view = view.child(
                        Button::new("cloud-copy")
                            .label(format!("Copy {role} invitation code"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                                if let Some(panel) = &mut app.cloud {
                                    panel.message =
                                        "Copied the single-use invitation. Share it privately."
                                            .into();
                                    cx.notify();
                                }
                            })),
                    );
                }
                for (index, member) in members.iter().enumerate() {
                    let mut row = section().child(format!("{} · {}", member.account, member.role));
                    if member.role != "owner" {
                        let role = if member.role == "viewer" {
                            "editor"
                        } else {
                            "viewer"
                        };
                        let change = Request::SetRole {
                            project: project.clone(),
                            account: member.account.clone(),
                            role: role.into(),
                        };
                        let remove = Request::RemoveMember {
                            project: project.clone(),
                            account: member.account.clone(),
                        };
                        let prompt = format!("Remove access for {}?", member.account);
                        row = row.child(
                            actions()
                                .child(
                                    Button::new(("cloud-role", index))
                                        .label(format!("Make {role}"))
                                        .disabled(panel.busy)
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.manage_cloud(change.clone(), cx)
                                        })),
                                )
                                .child(
                                    Button::new(("cloud-remove", index))
                                        .label("Remove access")
                                        .disabled(panel.busy)
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.confirm_cloud_change(
                                                prompt.clone(),
                                                remove.clone(),
                                                cx,
                                            )
                                        })),
                                ),
                        );
                    }
                    view = view.child(row);
                }
            }
            Screen::Device(id) => {
                let Some(device) = panel.devices.iter().find(|d| &d.id == id) else {
                    return view
                        .child("This device is no longer paired.")
                        .into_any_element();
                };
                let kind = device.kind.as_deref().unwrap_or(&device.label);
                let suffix = id.get(id.len().saturating_sub(6)..).unwrap_or(id);
                view = view
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child(device.label.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(format!("{kind} · {suffix}")),
                    );
                if device.current && device.kind.is_some() {
                    view = view
                        .child(
                            "Your device name appears next to your cursor and in the device list.",
                        )
                        .child(panel.name.clone())
                        .child(
                            Button::new("sync-device-name")
                                .primary()
                                .label("Save name")
                                .disabled(panel.busy)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    let Some(panel) = &mut app.cloud else { return };
                                    let name = panel.name.read(cx).text().trim().to_owned();
                                    if name.is_empty()
                                        || name.chars().count() > 40
                                        || name.contains(char::is_control)
                                    {
                                        panel.message =
                                            "Use a name between 1 and 40 characters.".into();
                                        cx.notify();
                                        return;
                                    }
                                    app.manage_cloud(Request::RenameDevice { name }, cx);
                                })),
                        );
                } else if device.current {
                    view = view.child("Update Castle on the host to name this device.");
                }
                #[cfg(not(target_os = "ios"))]
                if !device.current
                    && !panel.busy
                    && panel.connection == Connection::Online
                    && let castle_server::HostStatus::Running(endpoint) =
                        self.launcher.host.status()
                    && panel.loaded_from.as_ref() == Some(&endpoint)
                {
                    view = view.child(self.agent_access(id, &endpoint, cx));
                }
                let (action, prompt) = if device.current {
                    ("Unpair this device", "Unpair this device?".to_owned())
                } else {
                    (
                        "Remove device",
                        format!("Remove access for {}?", panel.device_title(device)),
                    )
                };
                let device = id.clone();
                view = view.child(
                    section().child(
                        Button::new("sync-remove-device")
                            .danger()
                            .label(action)
                            .disabled(panel.busy)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.confirm_cloud_change(
                                    prompt.clone(),
                                    Request::Revoke {
                                        device: device.clone(),
                                    },
                                    cx,
                                )
                            })),
                    ),
                );
            }
            Screen::History { project, page } => {
                view = view.child(format!("{} · Change history", name(project)));
                if page.items.is_empty() {
                    view = view.child("No changes yet.");
                }
                for item in &page.items {
                    let date = chrono::DateTime::from_timestamp_nanos(item.accepted_ns)
                        .with_timezone(&chrono::Local)
                        .format("%b %-d, %Y · %H:%M");
                    let flag = if item.conflict { " · Conflict" } else { "" };
                    view = view.child(
                        section()
                            .child(item.path.clone().unwrap_or_else(|| "Deleted item".into()))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child(format!("{} · {date}{flag}", item.author)),
                            ),
                    );
                }
                if page.more
                    && let Some(last) = page.items.last()
                {
                    let older = Request::History {
                        project: project.clone(),
                        before: Some(last.cursor),
                    };
                    view = view.child(
                        Button::new("cloud-older")
                            .label("Older changes")
                            .disabled(panel.busy)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.manage_cloud(older.clone(), cx)
                            })),
                    );
                }
            }
        }
        view.into_any_element()
    }
}

fn section() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_3()
        .border_t_1()
        .border_color(rgb(LINE_SOFT))
}

fn actions() -> Div {
    div().flex().flex_wrap().gap_2()
}
