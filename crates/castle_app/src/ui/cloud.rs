mod devices;
#[cfg(not(target_os = "ios"))]
mod hosting;
pub(super) mod live;
mod management;
mod pairing;

use super::*;
use castle_runtime::{CloudClient, CloudDevice, CloudProjectInfo, CloudRequest};
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use management::Screen;

/// Sync information belongs to the project and outlives the settings panel.
#[derive(Default)]
pub(super) struct ProjectCloud {
    status: SyncStatus,
    pub(super) replica_title: Option<String>,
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
    legacy: bool,
    conflicts: bool,
}

impl SyncStatus {
    fn project_at(&self, endpoint: &str) -> Option<&str> {
        if self.endpoint.as_deref() == Some(endpoint) {
            self.project.as_deref()
        } else {
            None
        }
    }

    fn from_response(status: &serde_json::Value) -> Self {
        if !status["enabled"].as_bool().unwrap_or(false) {
            return Self::default();
        }
        if status["endpoint"]
            .as_str()
            .is_some_and(|endpoint| !CloudClient::valid_endpoint(endpoint))
        {
            return Self {
                label: Some("Saved locally"),
                legacy: true,
                ..Default::default()
            };
        }
        let conflicts = status["conflicts"].as_u64().unwrap_or(0) > 0;
        let label = if conflicts {
            "Review sync conflicts"
        } else if status["signInRequired"] == true {
            "Pair again"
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
            legacy: false,
            conflicts,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    Loading,
    Online,
    Offline,
    Unpaired,
}

pub(super) struct CloudPanel {
    devices: Vec<CloudDevice>,
    name: Entity<TextInput>,
    monitor: Option<Task<()>>,
    connection: Connection,
    more: bool,
    return_to_project: bool,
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
    fn project_title(&self, project: &CloudProjectInfo) -> String {
        if self
            .projects
            .iter()
            .any(|other| other.name == project.name && other.id != project.id)
        {
            let short = project.id.get(..7).unwrap_or(&project.id);
            format!("{} · {short}", project.name)
        } else {
            project.name.clone()
        }
    }

    pub fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            devices: Vec::new(),
            name: cx.new(|cx| {
                TextInput::new(cx, TextInputKind::FormField("device-name"), "Device name")
                    .fill_width()
            }),
            monitor: None,
            connection: Connection::Loading,
            more: false,
            return_to_project: false,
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
    // Older installations only recorded the replica's on-disk ID. Update
    // its local display name when the synced project list becomes available.
    fn refresh_replica_title(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.cloud else { return };
        let Some(active) = self.library_state.snapshot() else {
            return;
        };
        let Some(id) = panel
            .loaded_from
            .as_deref()
            .and_then(|endpoint| self.project_cloud.status.project_at(endpoint))
        else {
            return;
        };
        if active.project_path.file_stem().and_then(|s| s.to_str()) != Some(id) {
            return;
        }
        let Some(project) = panel.projects.iter().find(|p| p.id == id) else {
            return;
        };
        let title = panel.project_title(project);
        if !title.trim().is_empty() && self.default_project_name() != Some(&title) {
            self.project_cloud.replica_title = Some(title);
            self.remember_library(active.project_path.clone(), cx);
        }
    }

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
        let mut view = div().flex().flex_col().gap_4().pt_2().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .child("Sync & devices"),
                )
                .child(
                    Button::new("cloud-back")
                        .ghost()
                        .label(if panel.return_to_project {
                            "Done"
                        } else {
                            "Back"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            if app.cloud.as_ref().is_some_and(|p| p.return_to_project) {
                                app.hide_library_chooser(cx);
                            } else {
                                app.cloud = None;
                                cx.notify();
                            }
                        })),
                ),
        );
        if self.project_cloud.status.legacy && panel.loaded_from.is_none() {
            return view
                .child("This project uses an older connection. Your local edits are safe. Save an independent copy and open it to start syncing with Iroh.")
                .child(Button::new("local-sync-copy").primary().label("Save a copy").on_click(cx.listener(
                    |app, _, _, cx| app.save_project_as(ProjectSave::Copy, cx))))
                .child(self.export_edits_button(cx))
                .child(panel.message.clone()).into_any_element();
        }
        if !panel.message.is_empty() {
            view = view.child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(panel.message.clone()),
            );
        }
        if panel.loaded_from.is_none() {
            #[cfg(not(target_os = "ios"))]
            {
                view = view.child(self.hosting_controls(panel, cx));
            }
            #[cfg(target_os = "ios")]
            {
                view = view.child("On your computer, open Sync & devices and choose Pair device. Scan the QR code with Camera, then open Castle.");
            }
            return view.into_any_element();
        }
        let current = panel.loaded_from == self.project_cloud.status.endpoint;
        let connected = panel.connection == Connection::Online;
        view = view.child(self.device_overview(panel, cx));
        #[cfg(not(target_os = "ios"))]
        if matches!(panel.connection, Connection::Unpaired | Connection::Offline) {
            let own = panel
                .loaded_from
                .as_deref()
                .is_some_and(|id| self.launcher.host.owns(id));
            if own || !current {
                let label = if own {
                    "Reconnect this computer"
                } else {
                    "Start sync on this computer"
                };
                view = view.child(
                    Button::new("reconnect-host")
                        .primary()
                        .label(label)
                        .disabled(panel.busy)
                        .on_click(
                            cx.listener(move |app, _, _, cx| app.reconnect_local_host(own, cx)),
                        ),
                );
            }
        }
        if current && self.project_cloud.status.conflicts {
            view = view
                .child(
                    Button::new("cloud-conflicts")
                        .label("Review conflicts")
                        .on_click(cx.listener(|app, _, _, cx| app.review_conflicts(cx))),
                )
                .child(self.cloud_review_rows(None, cx));
        }
        if connected {
            view = view.child(self.project_controls(panel, cx));
            if self.client.is_some() && self.project_cloud.label().is_none() {
                let name = self
                    .library_state
                    .snapshot()
                    .and_then(|lib| lib.project_path.file_stem())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                view = view.child(
                    Button::new("cloud-enable")
                        .label(format!("Sync local project “{name}”"))
                        .disabled(panel.busy)
                        .on_click(cx.listener(|app, _, _, cx| app.cloud_enable(cx))),
                );
            }
        }
        view = view.child(
            Button::new("sync-options")
                .ghost()
                .child(icon(
                    if panel.more {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    16,
                    MUTED,
                ))
                .label(if panel.more {
                    "Fewer options"
                } else {
                    "More options"
                })
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(panel) = &mut app.cloud {
                        panel.more = !panel.more;
                        cx.notify();
                    }
                })),
        );
        if !panel.more {
            return view.into_any_element();
        }
        if connected {
            view = view.child(self.sharing_controls(panel, cx));
        }
        if current {
            view = view.child(self.export_edits_button(cx)).child(
                Button::new("offline-files")
                    .label("Offline attachments")
                    .on_click(cx.listener(|app, _, _, cx| app.cloud_attachments(cx))),
            );
        }
        #[cfg(not(target_os = "ios"))]
        if panel
            .loaded_from
            .as_deref()
            .is_some_and(|addr| self.launcher.host.owns(addr))
        {
            view = view.child(self.hosting_controls(panel, cx));
        }
        for path in &panel.attachments {
            let name = path.clone();
            view = view.child(
                Button::new(SharedString::from(format!("pin-{name}")))
                    .label(format!("Keep offline · {path}"))
                    .on_click(cx.listener(move |app, _, _, cx| app.cloud_pin(name.clone(), cx))),
            );
        }
        view.into_any_element()
    }

    fn export_edits_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("recover-edits")
            .label("Export pending edits")
            .on_click(
                cx.listener(|app, _, _, cx| app.save_project_as(ProjectSave::ExportPending, cx)),
            )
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
        let Some(project) = panel.projects.iter().find(|p| p.id == id) else {
            return;
        };
        let title = panel.project_title(project);
        panel.busy = true;
        panel.message = format!("Opening “{title}”…");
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
                        this.begin_library_switch(path, cx);
                        if this.switching_library {
                            this.project_cloud.replica_title = Some(title);
                        }
                    }
                    Err(e) => {
                        if let Some(panel) = &mut this.cloud {
                            panel.busy = false;
                            panel.message = format!("Couldn’t open “{title}”. {e:#}");
                        }
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl CastleApp {
    /// Keep project status current and resume transfers after network changes.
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

    pub(super) fn agent_endpoint(&self) -> Option<String> {
        let status = &self.project_cloud.status;
        status.endpoint.clone().or_else(|| {
            if status.legacy {
                return None;
            }
            std::fs::read_to_string(
                self.launcher
                    .cache_root()
                    .join("desktop-state/cloud-server"),
            )
            .ok()
            .filter(|address| CloudClient::valid_endpoint(address))
        })
    }

    pub(super) fn show_cloud(&mut self, cx: &mut Context<Self>) {
        let mut panel = CloudPanel::new(cx);
        panel.return_to_project =
            !self.library_chooser_visible && self.library_state.snapshot().is_some();
        let mut endpoint = self.project_cloud.status.endpoint.clone();
        if endpoint.is_none() && !self.project_cloud.status.legacy {
            #[cfg(not(target_os = "ios"))]
            if let castle_server::HostStatus::Running(host) = self.launcher.host.status() {
                endpoint = Some(host);
            }
            endpoint = endpoint.or_else(|| {
                std::fs::read_to_string(
                    self.launcher
                        .cache_root()
                        .join("desktop-state/cloud-server"),
                )
                .ok()
                .filter(|address| CloudClient::valid_endpoint(address))
            });
        }
        #[cfg(not(target_os = "ios"))]
        if endpoint
            .as_deref()
            .is_some_and(|id| self.launcher.host.owns(id))
            && !matches!(
                self.launcher.host.status(),
                castle_server::HostStatus::Running(_)
            )
        {
            panel.resume_host = true;
            endpoint = None;
        }
        self.trash = None;
        self.cloud = Some(panel);
        self.library_chooser_visible = true;
        if let Some(endpoint) = endpoint {
            self.cloud_connect(endpoint, cx);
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
            .label("Sync & devices")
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
