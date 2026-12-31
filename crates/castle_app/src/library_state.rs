use std::sync::Arc;

use castle_runtime::{
    AppSnapshot, DrawingEdge, RuntimeEvent, ServiceStatusKind, SessionEpoch, ViewPreferences,
};

pub(crate) struct LibraryState {
    active_epoch: Option<SessionEpoch>,
    snapshot: Option<Arc<AppSnapshot>>,
    error: Option<String>,
    checkpoint_pending: bool,
    status: String,
    preferences: ViewPreferences,
    /// `sidebar_hidden_apps` as last read from the project. `preferences` can
    /// be ahead of it while a change is being saved.
    saved_sidebar_hidden_apps: Vec<String>,
    /// Keep a drop visible while the project saves it, including rapid swaps.
    pending_canvas_tool_edges: Option<[DrawingEdge; 2]>,
    pending_canvas_tools_visible: Option<[bool; 2]>,
    /// Settings sent to the project that it has not answered yet.
    queued_preferences: usize,
    preferences_error: Option<String>,
}

impl LibraryState {
    pub(crate) fn new(active_epoch: Option<SessionEpoch>, error: Option<String>) -> Self {
        Self {
            active_epoch,
            snapshot: None,
            error,
            checkpoint_pending: false,
            status: "Opening project…".into(),
            preferences: ViewPreferences::default(),
            saved_sidebar_hidden_apps: Vec::new(),
            pending_canvas_tool_edges: None,
            pending_canvas_tools_visible: None,
            queued_preferences: 0,
            preferences_error: None,
        }
    }

    pub(crate) fn apply(&mut self, event: RuntimeEvent) -> bool {
        if Some(event.epoch()) != self.active_epoch {
            return false;
        }
        match event {
            RuntimeEvent::FilesSynced { .. } | RuntimeEvent::CloudStatusChanged { .. } => {}
            RuntimeEvent::CheckpointChanged { pending, .. } => self.checkpoint_pending = pending,
            RuntimeEvent::LibraryReady {
                snapshot,
                preferences,
                ..
            } => {
                self.snapshot = Some(snapshot);
                self.error = None;
                self.apply_preferences(preferences);
            }
            RuntimeEvent::ContentChanged { snapshot, .. } => {
                self.snapshot = Some(snapshot);
                self.error = None;
            }
            RuntimeEvent::ViewPreferencesChanged { preferences, .. } => {
                self.queued_preferences = self.queued_preferences.saturating_sub(1);
                self.apply_preferences(preferences);
            }
            RuntimeEvent::ServiceStatus { status, .. } => {
                self.status = status.message.clone();
                match status.kind {
                    ServiceStatusKind::Unavailable => self.error = Some(status.message),
                    ServiceStatusKind::Ready | ServiceStatusKind::Opening => self.error = None,
                    ServiceStatusKind::Stopped => {}
                }
            }
        }
        true
    }

    pub(crate) fn begin_switch(&mut self, library: &str) {
        self.checkpoint_pending = false;
        self.active_epoch = None;
        self.snapshot = None;
        self.error = None;
        self.preferences = ViewPreferences::default();
        self.saved_sidebar_hidden_apps.clear();
        self.pending_canvas_tool_edges = None;
        self.pending_canvas_tools_visible = None;
        self.preferences_error = None;
        self.status = format!("Opening {library}…");
    }

    pub(crate) fn activate(&mut self, epoch: SessionEpoch) {
        self.active_epoch = Some(epoch);
        self.queued_preferences = 0;
        self.snapshot = None;
        self.error = None;
    }

    pub(crate) fn fail_switch(&mut self, reason: String) {
        self.active_epoch = None;
        self.snapshot = None;
        self.status = reason.clone();
        self.error = Some(reason);
    }

    pub(crate) fn snapshot(&self) -> Option<&Arc<AppSnapshot>> {
        self.snapshot.as_ref()
    }

    pub(crate) fn active_epoch(&self) -> Option<SessionEpoch> {
        self.active_epoch
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn checkpoint_pending(&self) -> bool {
        self.checkpoint_pending
    }

    pub(crate) fn status(&self) -> &str {
        &self.status
    }

    fn apply_preferences(&mut self, result: Result<ViewPreferences, String>) {
        match result {
            Ok(preferences) => {
                let shown = std::mem::replace(&mut self.preferences, preferences);
                self.saved_sidebar_hidden_apps = std::mem::replace(
                    &mut self.preferences.sidebar_hidden_apps,
                    shown.sidebar_hidden_apps,
                );
                self.preferences_error = None;
            }
            Err(error) => self.preferences_error = Some(error),
        }
        // An answer to an earlier change must not undo a later one.
        if self.queued_preferences == 0 {
            self.preferences.sidebar_hidden_apps = self.saved_sidebar_hidden_apps.clone();
            self.pending_canvas_tool_edges = None;
            self.pending_canvas_tools_visible = None;
        }
    }

    /// Notes a setting the project will answer with `ViewPreferencesChanged`.
    pub(crate) fn preference_queued(&mut self) {
        self.queued_preferences += 1;
    }

    pub(crate) fn canvas_tool_edges(&self) -> [DrawingEdge; 2] {
        self.pending_canvas_tool_edges
            .unwrap_or(self.preferences.canvas_tool_edges)
    }

    pub(crate) fn move_canvas_tools(&mut self, edges: [DrawingEdge; 2]) {
        self.pending_canvas_tool_edges = Some(edges);
    }

    pub(crate) fn canvas_tools_visible(&self) -> [bool; 2] {
        self.pending_canvas_tools_visible
            .unwrap_or(self.preferences.canvas_tools_visible)
    }

    pub(crate) fn set_canvas_tools_visible(&mut self, visible: [bool; 2]) {
        self.pending_canvas_tools_visible = Some(visible);
    }

    /// Shows or hides an app's sidebar without waiting for it to be saved.
    pub(crate) fn toggle_app_sidebar(&mut self, app: &str) {
        let hidden = &mut self.preferences.sidebar_hidden_apps;
        let count = hidden.len();
        hidden.retain(|hidden| hidden != app);
        if hidden.len() == count {
            hidden.push(app.into());
        }
    }

    pub(crate) fn preferences(&self) -> &ViewPreferences {
        &self.preferences
    }

    pub(crate) fn preferences_error(&self) -> Option<&str> {
        self.preferences_error.as_deref()
    }

    pub(crate) fn set_preferences_error(&mut self, error: String) {
        self.preferences_error = Some(error);
    }
}

#[cfg(test)]
mod tests {
    use castle_runtime::{RuntimeServiceStatus, ServiceStatusKind};

    use super::*;

    fn status_event(epoch: SessionEpoch, message: &str) -> RuntimeEvent {
        RuntimeEvent::ServiceStatus {
            epoch,
            status: RuntimeServiceStatus {
                kind: ServiceStatusKind::Ready,
                message: message.into(),
            },
        }
    }

    #[test]
    fn checkpoint_warnings_survive_ready_events_and_stay_with_their_project() {
        let epoch = SessionEpoch::next();
        let mut state = LibraryState::new(Some(epoch), None);
        let pending = RuntimeEvent::CheckpointChanged {
            epoch,
            pending: true,
        };
        assert!(state.apply(pending.clone()));
        assert!(state.apply(status_event(epoch, "ready")));
        assert!(state.error().is_none());
        assert!(state.checkpoint_pending());
        assert!(state.apply(RuntimeEvent::CheckpointChanged {
            epoch,
            pending: false,
        }));
        assert!(!state.checkpoint_pending());
        state.apply(pending.clone());
        state.begin_switch("other");
        assert!(!state.apply(pending));
        assert!(!state.checkpoint_pending());
    }

    #[test]
    fn ignores_events_from_a_retired_session_epoch() {
        let retired = SessionEpoch::next();
        let mut state = LibraryState::new(Some(retired), None);
        state.begin_switch("another library");

        assert!(!state.apply(status_event(retired, "retired")));
        assert_eq!(state.status(), "Opening another library…");
        assert!(state.snapshot().is_none());
    }

    #[test]
    fn accepts_events_from_the_active_session_epoch() {
        let retired = SessionEpoch::next();
        let active = SessionEpoch::next();
        let mut state = LibraryState::new(Some(retired), Some("startup failure".into()));
        state.begin_switch("another library");
        state.activate(active);

        assert!(!state.apply(status_event(retired, "retired")));
        assert!(state.apply(status_event(active, "ready")));
        assert_eq!(state.status(), "ready");
        assert!(state.error().is_none());
    }

    fn hidden_sidebars(epoch: SessionEpoch, apps: &[&str]) -> RuntimeEvent {
        RuntimeEvent::ViewPreferencesChanged {
            epoch,
            preferences: Ok(ViewPreferences {
                sidebar_hidden_apps: apps.iter().map(|app| (*app).into()).collect(),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn answers_to_earlier_toggles_do_not_undo_the_latest_one() {
        let epoch = SessionEpoch::next();
        let mut state = LibraryState::new(Some(epoch), None);
        for expected in [vec!["tasks"], vec![], vec!["tasks"]] {
            state.preference_queued();
            state.toggle_app_sidebar("tasks");
            assert_eq!(state.preferences().sidebar_hidden_apps, expected);
        }
        for saved in [&["tasks"][..], &[], &["tasks"]] {
            state.apply(hidden_sidebars(epoch, saved));
            assert_eq!(state.preferences().sidebar_hidden_apps, ["tasks"]);
        }
        // With nothing left to save, the project has the last word.
        state.apply(hidden_sidebars(epoch, &[]));
        assert!(state.preferences().sidebar_hidden_apps.is_empty());
    }

    #[test]
    fn a_saved_canvas_drop_does_not_override_a_pending_visibility_change() {
        use DrawingEdge::{Bottom, Left};
        let epoch = SessionEpoch::next();
        let mut state = LibraryState::new(Some(epoch), None);
        state.preference_queued();
        state.move_canvas_tools([Left, Bottom]);
        state.preference_queued();
        state.set_canvas_tools_visible([false, true]);
        state.apply(RuntimeEvent::ViewPreferencesChanged {
            epoch,
            preferences: Ok(ViewPreferences {
                canvas_tool_edges: [Left, Bottom],
                ..Default::default()
            }),
        });
        assert_eq!(state.canvas_tools_visible(), [false, true]);
        state.apply(RuntimeEvent::ViewPreferencesChanged {
            epoch,
            preferences: Err("The disk is full".into()),
        });
        assert_eq!(state.canvas_tool_edges(), [Left, Bottom]);
        assert_eq!(state.canvas_tools_visible(), [true; 2]);
    }

    #[test]
    fn a_sidebar_returns_to_its_saved_state_when_saving_fails() {
        let epoch = SessionEpoch::next();
        let mut state = LibraryState::new(Some(epoch), None);
        state.apply(hidden_sidebars(epoch, &["people"]));
        state.preference_queued();
        state.toggle_app_sidebar("tasks");
        state.apply(RuntimeEvent::ViewPreferencesChanged {
            epoch,
            preferences: Err("The disk is full".into()),
        });
        assert_eq!(state.preferences().sidebar_hidden_apps, ["people"]);
        assert_eq!(state.preferences_error(), Some("The disk is full"));
    }

    #[test]
    fn settings_from_a_previous_library_do_not_leak_into_a_new_session() {
        let old = SessionEpoch::next();
        let mut state = LibraryState::new(Some(old), None);
        let settings_event = RuntimeEvent::ViewPreferencesChanged {
            epoch: old,
            preferences: Ok(ViewPreferences {
                sidebar_hidden_apps: vec!["people".into()],
                ..Default::default()
            }),
        };
        assert!(state.apply(settings_event.clone()));
        assert_eq!(state.preferences().sidebar_hidden_apps, ["people"]);
        state.begin_switch("another library");
        state.activate(SessionEpoch::next());
        assert!(!state.apply(settings_event));
        assert_eq!(state.preferences(), &ViewPreferences::default());
    }
}
