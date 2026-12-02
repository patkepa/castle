use super::*;
use castle_runtime::{CloudClient, CloudProjectInfo};
use gpui_kit::component::button::{Button, ButtonVariants};

pub(super) struct CloudPanel {
    endpoint: Entity<TextInput>,
    ticket: Entity<TextInput>,
    projects: Vec<CloudProjectInfo>,
    reviews: Vec<castle_runtime::CloudConflict>,
    loaded_from: Option<String>,
    busy: bool,
    message: String,
}
impl CloudPanel {
    pub fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            endpoint: cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("cloud-server"),
                    "https://castle.example.com",
                )
            }),
            ticket: cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("cloud-ticket"),
                    "One-time sign-in ticket",
                )
            }),
            projects: Vec::new(),
            reviews: Vec::new(),
            loaded_from: None,
            busy: false,
            message: String::new(),
        }
    }
}

impl CastleApp {
    pub(super) fn cloud_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(panel) = &self.cloud else {
            return div().into_any_element();
        };
        let mut view = div()
            .flex()
            .flex_col()
            .gap_3()
            .child("Cloud projects")
            .child("Server URL")
            .child(panel.endpoint.clone())
            .child("Sign-in ticket")
            .child(panel.ticket.clone())
            .child(
                Button::new("cloud-connect")
                    .primary()
                    .label("Connect")
                    .on_click(cx.listener(|app, _, _, cx| app.cloud_connect(cx))),
            );
        if panel.loaded_from.is_some() && self.client.is_some() {
            view = view.child(
                Button::new("cloud-enable")
                    .label("Enable sync for this project")
                    .on_click(cx.listener(|app, _, _, cx| app.cloud_enable(cx))),
            );
        }
        if self.cloud_project.is_some() {
            view = view.child(
                Button::new("cloud-conflicts")
                    .label("Review conflicts")
                    .on_click(cx.listener(|app, _, _, cx| app.review_conflicts(cx))),
            );
        }
        for review in &panel.reviews {
            let incoming = review.clone();
            let shared = review.clone();
            let describe = |entry: &Option<castle_runtime::CloudEntry>| match entry {
                Some(e) => format!(
                    "{}\n{}",
                    e.path,
                    match &e.content {
                        castle_runtime::CloudContent::Text { source } => source.clone(),
                        _ => "Attachment or folder".into(),
                    }
                ),
                None => "Deleted".into(),
            };
            view = view
                .child(format!(
                    "Shared version\n{}",
                    describe(&review.revision.result)
                ))
                .child(format!(
                    "Incoming version\n{}",
                    describe(&review.revision.change.entry)
                ))
                .child(
                    Button::new(SharedString::from(format!(
                        "shared-{}",
                        review.revision.cursor
                    )))
                    .label("Keep shared version")
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.resolve_review(shared.clone(), false, cx)
                    })),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "incoming-{}",
                        review.revision.cursor
                    )))
                    .label("Use incoming version")
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.resolve_review(incoming.clone(), true, cx)
                    })),
                );
        }
        for item in &panel.projects {
            let id = item.id.clone();
            view = view.child(
                Button::new(SharedString::from(format!("cloud-open-{id}")))
                    .label(format!("Open {}", item.name))
                    .on_click(cx.listener(move |app, _, _, cx| app.cloud_open(id.clone(), cx))),
            );
        }
        view.child(panel.message.clone())
            .child(
                Button::new("cloud-back")
                    .label("Back")
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.cloud = None;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
    fn cloud_connect(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        if panel.busy {
            return;
        }
        let endpoint = panel.endpoint.read(cx).text().trim().to_owned();
        let ticket = panel.ticket.read(cx).text().trim().to_owned();
        panel.ticket.update(cx, |field, cx| field.set_text("", cx));
        panel.busy = true;
        panel.message = "Connecting…".into();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let client = if ticket.is_empty() {
                        CloudClient::saved(&endpoint)?
                    } else {
                        CloudClient::sign_in(&endpoint, ticket, "Castle".into())?
                    };
                    Ok::<_, anyhow::Error>((client.endpoint().to_owned(), client.projects()?))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(panel) = &mut this.cloud {
                    panel.busy = false;
                    match result {
                        Ok((endpoint, items)) => {
                            panel.loaded_from = Some(endpoint);
                            panel.projects = items;
                            panel.message = if panel.projects.is_empty() {
                                "No cloud projects yet.".into()
                            } else {
                                "Signed in".into()
                            };
                        }
                        Err(e) => {
                            panel.loaded_from = None;
                            panel.projects.clear();
                            panel.message = format!("{e:#}");
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn cloud_enable(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(panel) = &mut self.cloud else { return };
        let Some(endpoint) = panel.loaded_from.clone() else {
            return;
        };
        if panel.busy {
            return;
        }
        panel.busy = true;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { client.enable_cloud(endpoint) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(panel) = &mut this.cloud {
                    panel.busy = false;
                    panel.message = result
                        .map(|_| "Sync enabled".into())
                        .unwrap_or_else(|e| format!("{e:#}"));
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn cloud_open(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.cloud else { return };
        let Some(endpoint) = panel.loaded_from.clone() else {
            return;
        };
        if panel.busy {
            return;
        }
        panel.busy = true;
        panel.message = "Opening project…".into();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let client = CloudClient::saved(&endpoint)?;
                    let dest = client.replica_path(&id)?;
                    if !dest.try_exists()? {
                        castle_runtime::open_cloud_replica(&endpoint, &id, &dest)?;
                    }
                    Ok::<_, anyhow::Error>(dest)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(path) => {
                        this.cloud = None;
                        this.begin_library_switch(path, cx);
                    }
                    Err(e) => {
                        if let Some(panel) = &mut this.cloud {
                            panel.busy = false;
                            panel.message = format!("{e:#}");
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl CastleApp {
    pub(super) fn observe_cloud(cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_secs(2)).await;
                let Ok(client) = this.update(cx, |app, _| app.client.clone()) else {
                    break;
                };
                let Some(client) = client else { continue };
                let result = bg.spawn(async move { client.cloud_status() }).await;
                let Ok(status) = result else { continue };
                let enabled = status["enabled"].as_bool().unwrap_or(false);
                let label = if !enabled {
                    String::new()
                } else if status["conflicts"].as_u64().unwrap_or(0) > 0 {
                    "Review sync conflicts".into()
                } else if status["error"].is_string() {
                    "Offline · saved on device".into()
                } else if status["pending"].as_u64().unwrap_or(0) > 0 {
                    "Saved on this device".into()
                } else {
                    "Synced".into()
                };
                if this
                    .update(cx, |app, cx| {
                        app.cloud_endpoint = status["endpoint"].as_str().map(str::to_owned);
                        app.cloud_project = status["project"].as_str().map(str::to_owned);
                        if app.cloud_label != label {
                            app.cloud_label = label;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn show_cloud(&mut self, cx: &mut Context<Self>) {
        let panel = CloudPanel::new(cx);
        if let Some(endpoint) = &self.cloud_endpoint {
            panel
                .endpoint
                .update(cx, |field, cx| field.set_text(endpoint, cx));
        }
        self.cloud = Some(panel);
        self.library_chooser_visible = true;
        if self.cloud_endpoint.is_some() {
            self.cloud_connect(cx);
        }
        cx.notify();
    }

    fn review_conflicts(&mut self, cx: &mut Context<Self>) {
        let (Some(endpoint), Some(project)) =
            (self.cloud_endpoint.clone(), self.cloud_project.clone())
        else {
            return;
        };
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move { CloudClient::saved(&endpoint)?.conflicts(&project) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(panel) = &mut app.cloud {
                    match result {
                        Ok(reviews) => {
                            panel.message = format!("{} conflicts", reviews.len());
                            panel.reviews = reviews;
                        }
                        Err(e) => panel.message = format!("{e:#}"),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn resolve_review(
        &mut self,
        review: castle_runtime::CloudConflict,
        incoming: bool,
        cx: &mut Context<Self>,
    ) {
        let (Some(endpoint), Some(project)) =
            (self.cloud_endpoint.clone(), self.cloud_project.clone())
        else {
            return;
        };
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    CloudClient::saved(&endpoint)?.resolve(&project, &review, incoming)
                })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(_) => app.review_conflicts(cx),
                Err(e) => {
                    if let Some(p) = &mut app.cloud {
                        p.message = format!("{e:#}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn cloud_trigger(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("cloud-status")
            .label(
                if self.cloud_label.is_empty() {
                    "Cloud projects"
                } else {
                    self.cloud_label.as_str()
                }
                .to_owned(),
            )
            .on_click(cx.listener(|app, _, _, cx| app.show_cloud(cx)))
            .into_any_element()
    }
}
