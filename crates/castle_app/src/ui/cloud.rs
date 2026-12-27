#[cfg(not(target_os = "ios"))]
mod hosting;
pub(super) mod live;
mod management;
mod pairing;
#[cfg(not(target_os = "ios"))]
mod tailscale;

use super::*;
use castle_runtime::{CloudClient, CloudProjectInfo};
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use management::Screen;

/// Sync information belongs to the project and outlives the settings panel.
#[derive(Default)]
pub(super) struct ProjectCloud {
    status: SyncStatus,
    live: Option<live::Session>,
    pub(super) peers: Vec<castle_runtime::LivePeer>,
    reviews: Vec<castle_runtime::CloudConflict>,
    reviews_more: bool,
}

#[derive(Default, PartialEq, Eq)]
struct SyncStatus {
    label: Option<&'static str>,
    tasks: Vec<String>,
    endpoint: Option<String>,
    project: Option<String>,
    offline: bool,
}

impl SyncStatus {
    fn from_response(status: &serde_json::Value) -> Self {
        if !status["enabled"].as_bool().unwrap_or(false) {
            return Self::default();
        }
        let label = if status["conflicts"].as_u64().unwrap_or(0) > 0 {
            "Review sync conflicts"
        } else if status["signInRequired"] == true {
            "Sign in again"
        } else if status["error"].is_string() {
            "Offline · saved on device"
        } else if status["pending"].as_u64().unwrap_or(0) > 0 {
            "Saved on this device"
        } else {
            "Synced"
        };
        Self {
            label: Some(label),
            tasks: status["taskConflicts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
            endpoint: status["endpoint"].as_str().map(str::to_owned),
            project: status["project"].as_str().map(str::to_owned),
            offline: status["error"].is_string(),
        }
    }
}

impl ProjectCloud {
    #[cfg(test)]
    pub(super) fn simulate_linked_project(&mut self) {
        self.update(SyncStatus::from_response(
            &serde_json::json!({"enabled": true, "project": "test"}),
        ));
    }

    fn update(&mut self, status: SyncStatus) -> bool {
        if self.status == status {
            return false;
        }
        if self.status.endpoint != status.endpoint || self.status.project != status.project {
            self.reviews.clear();
            self.reviews_more = false;
            self.live = None;
            self.peers.clear();
        }
        self.status = status;
        true
    }

    pub(super) fn label(&self) -> Option<&'static str> {
        self.status.label
    }

    pub(super) fn linked(&self) -> bool {
        self.status.project.is_some()
    }

    pub(super) fn task_has_conflict(&self, id: &str) -> bool {
        self.status.tasks.iter().any(|task| task == id)
    }
}

pub(super) struct CloudPanel {
    endpoint: Entity<TextInput>,
    ticket: Entity<TextInput>,
    code: Entity<TextInput>,
    screen: Screen,
    pairing: Option<pairing::Pairing>,
    #[cfg(not(target_os = "ios"))]
    resume_host: bool,
    confirm: Option<(String, castle_runtime::CloudRequest)>,
    job: Option<Task<()>>,
    projects: Vec<CloudProjectInfo>,
    attachments: Vec<String>,
    loaded_from: Option<String>,
    busy: bool,
    pub(super) message: String,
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
                .fill_width()
            }),
            ticket: cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("cloud-ticket"),
                    "One-time sign-in ticket",
                )
                .fill_width()
            }),
            code: cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("cloud-invitation"),
                    "Invitation code",
                )
                .fill_width()
            }),
            screen: Screen::Projects,
            pairing: None,
            #[cfg(not(target_os = "ios"))]
            resume_host: false,
            confirm: None,
            job: None,
            projects: Vec::new(),
            attachments: Vec::new(),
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
        if let Some(pair) = &panel.pairing {
            return self.pairing_view(panel, pair, cx);
        }
        if !matches!(panel.screen, Screen::Projects) {
            return self.cloud_management(panel, cx);
        }
        let mut view = div().flex().flex_col().gap_3().child(
            div()
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .child("Cloud projects"),
        );
        #[cfg(not(target_os = "ios"))]
        if let Some(controls) = self.hosting_controls(panel, cx) {
            view = view.child(controls);
        }
        if panel.loaded_from.is_some() {
            view = view
                .child(
                    Button::new("cloud-pair-device")
                        .primary()
                        .label("Pair a device")
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.begin_pairing(cx))),
                )
                .child(
                    Button::new("cloud-change-server")
                        .label("Connect to another server")
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.cloud = Some(CloudPanel::new(cx));
                            cx.notify();
                        })),
                );
        } else {
            #[cfg(target_os = "ios")]
            {
                view = view.child("To pair an iPhone or iPad, choose Pair a device on your signed-in computer and scan the QR code with Camera.");
            }
            #[cfg(not(target_os = "ios"))]
            {
                view = view
                    .child(div().mt_2().font_weight(FontWeight::SEMIBOLD).child("Connect to an existing server"))
                    .child(Button::new("cloud-local").label("Use local CLI server").disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            let Some(panel) = &mut app.cloud else { return };
                            panel.ticket.update(cx, |input,cx| input.clear(cx));
                            panel.endpoint.update(cx, |input,cx| input.set_text("http://127.0.0.1:8941",cx));
                            panel.message = "Enter a ticket from your local Castle Server the first time you connect.".into();
                            cx.notify();
                        })))
                    .child(self.tailscale_button(panel, cx));
            }
            view = view
                .child("Server URL")
                .child(panel.endpoint.clone())
                .child("Sign-in ticket")
                .child(panel.ticket.clone())
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Leave blank to use your saved sign-in."),
                )
                .child(
                    Button::new("cloud-connect")
                        .primary()
                        .label("Connect")
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.cloud_connect(cx))),
                );
        }
        if panel.loaded_from.is_some()
            && self.client.is_some()
            && self.project_cloud.status.project.is_none()
        {
            view = view.child(
                Button::new("cloud-enable")
                    .label("Enable sync for this project")
                    .disabled(panel.busy)
                    .on_click(cx.listener(|app, _, _, cx| app.cloud_enable(cx))),
            );
        }
        if self.project_cloud.status.project.is_some() {
            view = view
                .child(
                    div()
                        .mt_2()
                        .text_sm()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Changes save on this device and sync automatically."),
                )
                .children(self.project_cloud.peers.iter().map(|peer| {
                    div()
                        .text_sm()
                        .text_color(rgb(live::peer_color(peer)))
                        .child(live::describe(peer))
                }));
            if self.project_cloud.status.offline {
                view = view.child(Button::new("cloud-sync-now").label("Retry sync").on_click(
                    cx.listener(|app, _, _, cx| {
                        if let (Some(client), Some(panel)) = (&app.client, &mut app.cloud) {
                            panel.message = match client.reconnect_cloud() {
                                Ok(()) => "Sync requested".into(),
                                Err(e) => e.to_string(),
                            };
                            cx.notify();
                        }
                    }),
                ));
            }
            view = view.child(
                Button::new("cloud-conflicts")
                    .label("Review conflicts")
                    .on_click(cx.listener(|app, _, _, cx| app.review_conflicts(cx))),
            );
            view = view
                .child(
                    Button::new("recover-edits")
                        .label("Export pending edits")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.save_project_as(ProjectSave::ExportPending, cx)
                        })),
                )
                .child(
                    Button::new("offline-files")
                        .label("Offline attachments")
                        .on_click(cx.listener(|app, _, _, cx| app.cloud_attachments(cx))),
                );
        }
        for path in &panel.attachments {
            let name = path.clone();
            view = view.child(
                Button::new(SharedString::from(format!("pin-{name}")))
                    .label(format!("Keep offline · {path}"))
                    .on_click(cx.listener(move |app, _, _, cx| app.cloud_pin(name.clone(), cx))),
            );
        }
        view = view.child(self.cloud_review_rows(None, cx));
        view.child(panel.message.clone())
            .child(self.project_controls(panel, cx))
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
    pub(super) fn cloud_review_rows(
        &self,
        task: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut view = div().flex().flex_col().gap_2();
        if task.is_some() {
            view = view.child(
                Button::new("review-task-conflict")
                    .label("Review conflicting edits")
                    .on_click(cx.listener(|app, _, _, cx| app.review_conflicts(cx))),
            );
        }
        for review in self
            .project_cloud
            .reviews
            .iter()
            .filter(|r| task.is_none_or(|id| r.task.as_deref() == Some(id)))
        {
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
                .child(format!("Shared version\n{}", describe(&review.current)))
                .child(format!(
                    "Incoming version\n{}",
                    describe(&review.change.entry)
                ))
                .child(
                    Button::new(SharedString::from(format!("shared-{}", review.cursor)))
                        .label("Keep shared version")
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.resolve_review(shared.clone(), false, cx)
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("incoming-{}", review.cursor)))
                        .label(
                            review
                                .recovery_path
                                .as_ref()
                                .map(|path| format!("Save incoming as {path}"))
                                .unwrap_or_else(|| "Use incoming version".into()),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.resolve_review(incoming.clone(), true, cx)
                        })),
                );
        }
        if self.project_cloud.reviews_more
            && let Some(last) = self.project_cloud.reviews.last()
        {
            let after = last.cursor;
            view = view.child(
                Button::new("next-conflicts")
                    .label("Next conflicts")
                    .on_click(
                        cx.listener(move |app, _, _, cx| app.review_conflict_page(after, cx)),
                    ),
            );
        }
        view.into_any_element()
    }
    fn cloud_connect(&mut self, cx: &mut Context<Self>) {
        let device = self.device_name();
        let Some(panel) = &mut self.cloud else { return };
        if panel.busy {
            return;
        }
        let endpoint = panel.endpoint.read(cx).text().trim().to_owned();
        let ticket = panel.ticket.read(cx).text().trim().to_owned();
        let signing_in = !ticket.is_empty();
        let server_file = self
            .launcher
            .cache_root()
            .join("desktop-state/cloud-server");
        panel.ticket.update(cx, |field, cx| field.set_text("", cx));
        panel.busy = true;
        panel.loaded_from = None;
        panel.projects.clear();
        panel.code.update(cx, |field, cx| field.clear(cx));
        panel.message = "Connecting…".into();
        cx.notify();
        let bg = cx.background_executor().clone();
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let client = if ticket.is_empty() {
                        CloudClient::saved(&endpoint)?
                    } else {
                        CloudClient::sign_in(&endpoint, ticket, device.into())?
                    };
                    let items = client.projects()?;
                    // Remember only the address. Tickets and device secrets never go in recents.
                    if let Some(parent) = server_file.parent()
                        && std::fs::create_dir_all(parent).is_ok()
                        && (client.endpoint().starts_with("iroh://")
                            || url::Url::parse(client.endpoint())
                                .is_ok_and(|url| url.path() == "/"))
                    {
                        let _ = std::fs::write(server_file, client.endpoint());
                    }
                    Ok::<_, anyhow::Error>((client.endpoint().to_owned(), items))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(panel) = &mut this.cloud {
                    panel.busy = false;
                    match result {
                        Ok((endpoint, items)) => {
                            if this.project_cloud.status.endpoint.as_ref() == Some(&endpoint)
                                && let Some(client) = &this.client
                            {
                                if signing_in {
                                    this.project_cloud.live = None;
                                    this.project_cloud.peers.clear();
                                }
                                let _ = client.reconnect_cloud();
                            }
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
        }));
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
        panel.job = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    client.enable_cloud(endpoint.clone())?;
                    CloudClient::saved(&endpoint)?.projects()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(panel) = &mut this.cloud {
                    panel.busy = false;
                    match result {
                        Ok(projects) => {
                            panel.projects = projects;
                            panel.message = "Sync enabled".into();
                        }
                        Err(e) => panel.message = format!("{e:#}"),
                    }
                }
                cx.notify();
            });
        }));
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
        panel.job = Some(cx.spawn(async move |this, cx| {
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
        }));
    }
}

impl CastleApp {
    /// Xcode device launches can enroll in the pinned local development server.
    #[cfg(target_os = "ios")]
    pub(super) fn open_provisioned_project(cx: &mut Context<Self>) {
        let (Some(endpoint), Ok(id)) = (
            option_env!("CASTLE_LOCAL_TLS_ENDPOINT"),
            std::env::var("CASTLE_LOCAL_PROJECT"),
        ) else {
            return;
        };
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let ticket_path = std::env::home_dir()
                        .ok_or_else(|| anyhow::anyhow!("Missing app container"))?
                        .join("Documents/castle-local.ticket");
                    let client = if ticket_path.try_exists()? {
                        let ticket = std::fs::read_to_string(&ticket_path)?;
                        let client = CloudClient::sign_in(
                            endpoint,
                            ticket.trim().to_owned(),
                            "Castle iPhone".into(),
                        )?;
                        std::fs::remove_file(ticket_path)?;
                        client
                    } else {
                        CloudClient::saved(endpoint)?
                    };
                    let dest = client.replica_path(&id)?;
                    if !dest.try_exists()? {
                        castle_runtime::open_cloud_replica(endpoint, &id, &dest)?;
                    }
                    Ok::<_, anyhow::Error>(dest)
                })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(path) => app.begin_library_switch(path, cx),
                Err(error) => {
                    app.library_notice = Some(format!("Local server setup: {error:#}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn observe_cloud(cx: &mut Context<Self>) {
        #[cfg(target_os = "ios")]
        let mut network_revision = 0;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let mut first = true;
            loop {
                if !first {
                    bg.timer(std::time::Duration::from_secs(2)).await;
                }
                first = false;
                let Ok(client) = this.update(cx, |app, _| app.client.clone()) else {
                    break;
                };
                let Some(client) = client else { continue };
                #[cfg(target_os = "ios")]
                if this
                    .update(cx, |app, _| app.project_cloud.status.endpoint.is_some())
                    .unwrap_or(false)
                {
                    unsafe extern "C" {
                        fn castle_cloud_network_revision() -> u64;
                    }
                    // Called by the GPUI foreground executor on the main queue.
                    let current = unsafe { castle_cloud_network_revision() };
                    if current != network_revision && client.reconnect_cloud().is_ok() {
                        network_revision = current;
                    }
                }
                let epoch = client.epoch();
                let result = bg.spawn(async move { client.cloud_status() }).await;
                let Ok(status) = result else { continue };
                let status = SyncStatus::from_response(&status);
                if this
                    .update(cx, |app, cx| {
                        if app.library_state.active_epoch() != Some(epoch) {
                            return;
                        }
                        if app.project_cloud.update(status) {
                            cx.notify();
                        }
                        app.schedule_presence(cx);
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
        let endpoint = self.project_cloud.status.endpoint.clone().or_else(|| {
            let file = self
                .launcher
                .cache_root()
                .join("desktop-state/cloud-server");
            let saved = std::fs::read_to_string(file).ok()?;
            let client = CloudClient::new(&saved, String::new()).ok()?;
            Some(client.endpoint().to_owned())
        });
        if let Some(endpoint) = endpoint {
            panel
                .endpoint
                .update(cx, |field, cx| field.set_text(endpoint, cx));
        }
        self.trash = None;
        self.cloud = Some(panel);
        self.library_chooser_visible = true;
        #[cfg(not(target_os = "ios"))]
        if self
            .project_cloud
            .status
            .endpoint
            .as_deref()
            .is_some_and(|id| self.launcher.host.owns(id))
            && !matches!(
                self.launcher.host.status(),
                castle_server::HostStatus::Running(_)
            )
        {
            if let Some(panel) = &mut self.cloud {
                panel.resume_host = true;
            }
        } else if self.project_cloud.status.endpoint.is_some() {
            self.cloud_connect(cx);
        }
        #[cfg(target_os = "ios")]
        if self.project_cloud.status.endpoint.is_some() {
            self.cloud_connect(cx);
        }
        cx.notify();
    }

    fn cloud_review_origin(&self) -> Option<(castle_runtime::SessionEpoch, String, String)> {
        Some((
            self.library_state.active_epoch()?,
            self.project_cloud.status.endpoint.clone()?,
            self.project_cloud.status.project.clone()?,
        ))
    }

    fn review_conflicts(&mut self, cx: &mut Context<Self>) {
        self.review_conflict_page(0, cx);
    }

    fn review_conflict_page(&mut self, after: i64, cx: &mut Context<Self>) {
        let Some(origin) = self.cloud_review_origin() else {
            return;
        };
        let (_, endpoint, project) = origin.clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move { CloudClient::saved(&endpoint)?.conflict_page(&project, after) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.cloud_review_origin().as_ref() != Some(&origin) {
                    return;
                }
                match result {
                    Ok(reviews) => {
                        app.project_cloud.reviews_more = reviews.more;
                        app.project_cloud.reviews = reviews.items;
                        if let Some(p) = &mut app.cloud {
                            p.message = format!(
                                "{} conflicts on this page",
                                app.project_cloud.reviews.len()
                            );
                        }
                    }
                    Err(e) => {
                        let message = format!("{e:#}");
                        if let Some(p) = &mut app.cloud {
                            p.message = message;
                        } else {
                            app.library_notice = Some(message);
                        }
                    }
                }
                cx.notify();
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
        let Some(origin) = self.cloud_review_origin() else {
            return;
        };
        let (_, endpoint, project) = origin.clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    CloudClient::saved(&endpoint)?.resolve(&project, &review, incoming)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.cloud_review_origin().as_ref() != Some(&origin) {
                    return;
                }
                match result {
                    Ok(_) => app.review_conflicts(cx),
                    Err(e) => {
                        if let Some(p) = &mut app.cloud {
                            p.message = format!("{e:#}");
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn cloud_trigger(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("cloud-status")
            .label(
                self.project_cloud
                    .label()
                    .unwrap_or("Cloud projects")
                    .to_owned(),
            )
            .on_click(cx.listener(|app, _, _, cx| app.show_cloud(cx)))
            .into_any_element()
    }
}

impl CastleApp {
    fn cloud_attachments(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { client.cloud_attachments() }).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(panel) = &mut app.cloud {
                    match result {
                        Ok(paths) => panel.attachments = paths,
                        Err(e) => panel.message = format!("{e:#}"),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn cloud_pin(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { client.pin_attachment(path) }).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(panel) = &mut app.cloud {
                    panel.message = result
                        .map(|_| "Available offline".into())
                        .unwrap_or_else(|e| format!("{e:#}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{ProjectCloud, SyncStatus};
    use serde_json::json;

    #[test]
    fn changing_projects_clears_the_previous_conflict_page() {
        let mut cloud = ProjectCloud::default();
        let status = |project| {
            SyncStatus::from_response(&json!({
                "enabled": true, "project": project, "conflicts": 1, "taskConflicts": ["task_1"]
            }))
        };
        assert!(cloud.update(status("first")));
        cloud.reviews_more = true;
        assert!(!cloud.update(status("first")));
        assert!(cloud.reviews_more);
        assert!(cloud.update(status("second")));
        assert!(!cloud.reviews_more);
        assert!(cloud.task_has_conflict("task_1"));
        assert!(cloud.update(SyncStatus::from_response(&json!({"enabled": false}))));
        assert!(!cloud.task_has_conflict("task_1"));
        assert_eq!(cloud.label(), None);
    }
}
