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
        let Some(endpoint) = &panel.loaded_from else {
            return view;
        };
        view = view
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!("Connected to {}", pairing::server_label(endpoint))),
            )
            .child(panel.code.clone())
            .child(
                actions()
                    .child(
                        Button::new("cloud-join")
                            .label("Join project")
                            .disabled(panel.busy)
                            .on_click(cx.listener(|app, _, _, cx| app.join_cloud_project(cx))),
                    )
                    .child(
                        Button::new("cloud-devices")
                            .label("Manage devices")
                            .disabled(panel.busy)
                            .on_click(
                                cx.listener(|app, _, _, cx| app.manage_cloud(Request::Devices, cx)),
                            ),
                    ),
            );
        for (index, item) in panel.projects.iter().enumerate() {
            let id = item.id.clone();
            let history_id = id.clone();
            let mut buttons = actions()
                .child(
                    Button::new(("cloud-open", index))
                        .label("Open")
                        .primary()
                        .disabled(panel.busy)
                        .on_click(cx.listener(move |app, _, _, cx| app.cloud_open(id.clone(), cx))),
                )
                .child(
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
                    .child(format!("{} · {}", item.name, item.role))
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
                .label("Back to projects")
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
                .map_or("Project", |p| p.name.as_str())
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
            Screen::Devices(devices) => {
                view = view.child("Manage devices");
                for (index, device) in devices.iter().enumerate() {
                    let id = device.id.clone();
                    let suffix = id.get(id.len().saturating_sub(6)..).unwrap_or(&id);
                    let label = format!("{} · {suffix}", device.label);
                    let (action, prompt) = if device.current {
                        ("Sign out here", "Sign out on this device?".to_owned())
                    } else {
                        ("Revoke access", format!("Revoke access for {label}?"))
                    };
                    view = view.child(
                        section().child(label).child(
                            Button::new(("cloud-revoke", index))
                                .label(action)
                                .disabled(panel.busy)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.confirm_cloud_change(
                                        prompt.clone(),
                                        Request::Revoke { device: id.clone() },
                                        cx,
                                    )
                                })),
                        ),
                    );
                }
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
