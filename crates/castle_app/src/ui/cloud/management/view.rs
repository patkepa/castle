use super::*;
use gpui::{ClipboardItem, Div};
use gpui_kit::component::Disableable;

impl CastleApp {
    pub(in crate::ui::cloud) fn project_controls(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = panel
            .loaded_from
            .as_deref()
            .and_then(|endpoint| self.project_cloud.status.project_at(endpoint));
        let others = panel.projects.iter().enumerate();
        let others = others.filter(|(_, project)| Some(project.id.as_str()) != current);
        let rows: Vec<_> = others
            .map(|(index, item)| {
                let id = item.id.clone();
                self.detail_row(format!("cloud-project-{index}"))
                    .text_color(rgb(TEXT))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(panel.project_title(item)),
                    )
                    .child(
                        compact_button(("cloud-open", index), "Open", false)
                            .h(px(28.))
                            .disabled(panel.busy)
                            .on_click(
                                cx.listener(move |app, _, _, cx| app.cloud_open(id.clone(), cx)),
                            ),
                    )
            })
            .collect();
        div().when(!rows.is_empty(), |view| {
            view.mt(px(10.))
                .child(heading(if current.is_some() {
                    "Other synced projects"
                } else {
                    "Open a synced project"
                }))
                .child(div().mt(px(6.)).children(rows))
        })
    }

    pub(in crate::ui::cloud) fn sharing_controls(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut view = page().child(heading("Sharing")).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(field(panel.code.clone()))
                .child(
                    compact_button("cloud-join", "Join project", true)
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.join_cloud_project(cx))),
                ),
        );
        for (index, item) in panel.projects.iter().enumerate() {
            let id = item.id.clone();
            let history_id = id.clone();
            let mut buttons = actions().child(
                compact_button(("cloud-history", index), "Change history", false)
                    .h(px(28.))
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
                    compact_button(("cloud-members", index), "Members", false)
                        .h(px(28.))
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
            view = view.child(line(panel.project_title(item), item.role.clone()).child(buttons));
        }
        view
    }

    pub(in crate::ui::cloud) fn cloud_management(
        &self,
        panel: &CloudPanel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut view = page();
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
                .child(statement(prompt.clone()))
                .child("What it has already downloaded stays there.")
                .child(
                    actions()
                        .child(compact_button("cloud-cancel", "Cancel", false).on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(panel) = &mut app.cloud {
                                    panel.confirm = None;
                                    cx.notify();
                                }
                            }),
                        ))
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
        if !panel.message.is_empty() {
            view = view.child(div().text_color(rgb(TEXT)).child(panel.message.clone()));
        }
        match &panel.screen {
            Screen::Projects => unreachable!(),
            Screen::Members {
                project,
                members,
                invitation,
            } => {
                view = view.child(statement(format!("Who can open “{}”", name(project))));
                let mut buttons = actions();
                for role in ["editor", "viewer"] {
                    let project = project.clone();
                    buttons = buttons.child(
                        compact_button(
                            SharedString::from(format!("invite-{role}")),
                            format!("Invite {role}"),
                            true,
                        )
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
                        actions().child(
                            compact_button(
                                "cloud-copy",
                                format!("Copy {role} invitation code"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                                    if let Some(panel) = &mut app.cloud {
                                        panel.message =
                                            "Copied the single-use invitation. Share it privately."
                                                .into();
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                    );
                }
                for (index, member) in members.iter().enumerate() {
                    let mut row = line(member.account.clone(), member.role.clone());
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
                                    compact_button(
                                        ("cloud-role", index),
                                        format!("Make {role}"),
                                        false,
                                    )
                                    .h(px(28.))
                                    .disabled(panel.busy)
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| app.manage_cloud(change.clone(), cx),
                                    )),
                                )
                                .child(
                                    compact_button(("cloud-remove", index), "Remove access", false)
                                        .h(px(28.))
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
                            .font_family(TITLE_FONT)
                            .text_size(px(28.))
                            .line_height(px(34.))
                            .text_color(rgb(TEXT))
                            .child(device.label.clone()),
                    )
                    .child(
                        div()
                            .mt(px(-10.))
                            .text_color(rgb(MUTED))
                            .child(format!("{kind}, ending in {suffix}")),
                    );
                if device.current && device.kind.is_some() {
                    view = view
                        .child("Its name appears next to your cursor and in the device list.")
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(field(panel.name.clone()))
                                .child(
                                    compact_button("sync-device-name", "Save name", true)
                                        .disabled(panel.busy)
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            let Some(panel) = &mut app.cloud else { return };
                                            let name = panel.name.read(cx).text().trim().to_owned();
                                            if name.is_empty()
                                                || name.chars().count() > 40
                                                || name.contains(char::is_control)
                                            {
                                                panel.message =
                                                    "Use a name between 1 and 40 characters."
                                                        .into();
                                                cx.notify();
                                                return;
                                            }
                                            app.manage_cloud(Request::RenameDevice { name }, cx);
                                        })),
                                ),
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
                    actions().child(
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
                view = view.child(statement(format!("What changed in “{}”", name(project))));
                if page.items.is_empty() {
                    view = view.child("Nothing yet.");
                }
                for item in &page.items {
                    let time = chrono::DateTime::from_timestamp_nanos(item.accepted_ns)
                        .with_timezone(&chrono::Local);
                    let today = chrono::Local::now().date_naive();
                    let mut about = format!(
                        "{}, {} at {}",
                        item.author,
                        crate::ui::sentence::day(time.date_naive(), today),
                        time.format("%-H:%M"),
                    );
                    if item.conflict {
                        about.push_str(", in conflict");
                    }
                    let path = item.path.clone().unwrap_or_else(|| "Deleted item".into());
                    view = view.child(line(path, about));
                }
                if page.more
                    && let Some(last) = page.items.last()
                {
                    let older = Request::History {
                        project: project.clone(),
                        before: Some(last.cursor),
                    };
                    view = view.child(
                        actions().child(
                            compact_button("cloud-older", "Older changes", false)
                                .disabled(panel.busy)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.manage_cloud(older.clone(), cx)
                                })),
                        ),
                    );
                }
            }
        }
        view.into_any_element()
    }
}

/// A name with a quiet word about it below, and room for more at the right.
fn line(name: impl Into<SharedString>, about: impl Into<SharedString>) -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.)).child(
        div()
            .flex_1()
            .min_w(px(160.))
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT))
                    .child(name.into()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(rgb(MUTED))
                    .child(about.into()),
            ),
    )
}

/// A text field that takes the room there is.
fn field(input: Entity<TextInput>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .h(px(32.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(rgb(FIELD))
        .child(input)
}
