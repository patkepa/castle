use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

pub const CHAT_AUDIT_RETENTION: usize = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatProviderKind {
    Local,
    Rig,
    ChatGpt,
    Anthropic,
}

impl ChatProviderKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "Castle local retrieval",
            Self::Rig => "OpenAI API",
            Self::ChatGpt => "ChatGPT",
            Self::Anthropic => "Anthropic API",
        }
    }

    pub fn model(self) -> &'static str {
        match self {
            Self::Local => "castle-retrieval-v1",
            Self::Rig => super::agent::MODEL,
            Self::ChatGpt => "ChatGPT plan",
            Self::Anthropic => super::agent::CLAUDE_MODEL,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatOutcome {
    Active,
    Completed,
    Cancelled,
    Error,
}

impl ChatOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Completed => "Completed",
            Self::Cancelled => "Cancelled",
            Self::Error => "Error",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChatAuditEntry {
    pub id: u64,
    pub started_at: SystemTime,
    pub finished_at: Option<SystemTime>,
    pub duration: Option<Duration>,
    pub provider: ChatProviderKind,
    pub model: String,
    pub outcome: ChatOutcome,
    pub external_dispatch: bool,
    pub source_count: usize,
    pub response_characters: usize,
    pub cited_source_count: usize,
    pub unsupported_citation_count: usize,
    pub search_calls: usize,
    pub read_calls: usize,
    pub web_enabled: bool,
}

#[derive(Clone, Default)]
pub struct ChatAudit {
    state: Arc<Mutex<AuditState>>,
}

#[derive(Default)]
struct AuditState {
    next_id: u64,
    active: BTreeMap<u64, (Instant, ChatAuditEntry)>,
    completed: VecDeque<ChatAuditEntry>,
}

#[derive(Clone)]
pub struct ChatRun {
    id: u64,
    cancelled: Arc<AtomicBool>,
    cancellation: Arc<tokio::sync::Notify>,
    audit: ChatAudit,
}

impl ChatAudit {
    pub fn begin(&self, provider: ChatProviderKind) -> ChatRun {
        let mut state = self.lock();
        state.next_id += 1;
        let id = state.next_id;
        state.active.insert(
            id,
            (
                Instant::now(),
                ChatAuditEntry {
                    id,
                    started_at: SystemTime::now(),
                    finished_at: None,
                    duration: None,
                    provider,
                    model: provider.model().into(),
                    outcome: ChatOutcome::Active,
                    external_dispatch: false,
                    source_count: 0,
                    response_characters: 0,
                    cited_source_count: 0,
                    unsupported_citation_count: 0,
                    search_calls: 0,
                    read_calls: 0,
                    web_enabled: false,
                },
            ),
        );
        ChatRun {
            id,
            cancelled: Arc::new(AtomicBool::new(false)),
            cancellation: Arc::default(),
            audit: self.clone(),
        }
    }

    pub fn entries(&self) -> Vec<ChatAuditEntry> {
        let state = self.lock();
        state
            .active
            .values()
            .rev()
            .map(|(_, entry)| entry)
            .chain(&state.completed)
            .cloned()
            .collect()
    }

    pub fn clear_completed(&self) {
        self.lock().completed.clear();
    }

    fn lock(&self) -> MutexGuard<'_, AuditState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl ChatRun {
    pub fn same_request(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.audit.state, &other.audit.state)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(super) async fn cancelled(&self) {
        if !self.is_cancelled() {
            self.cancellation.notified().await;
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.cancellation.notify_one();
        self.finish(ChatOutcome::Cancelled, 0, 0);
    }

    pub fn record_response(&self, characters: usize) {
        self.update(|entry| entry.response_characters += characters);
    }

    pub fn complete(&self, citations: usize, unsupported: usize) {
        self.finish(ChatOutcome::Completed, citations, unsupported);
    }

    pub fn fail(&self) {
        self.finish(ChatOutcome::Error, 0, 0);
    }

    pub(super) fn start_dispatch<T>(
        &self,
        spawn: impl FnOnce() -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let mut state = self.audit.lock();
        let Some((_, entry)) = state
            .active
            .get_mut(&self.id)
            .filter(|_| !self.is_cancelled())
        else {
            anyhow::bail!("Castle chat was cancelled.");
        };
        let result = spawn()?;
        entry.external_dispatch = true;
        Ok(result)
    }

    pub(super) fn record_model(&self, model: &str) {
        self.update(|entry| entry.model = model.to_owned());
    }

    pub(super) fn enable_web(&self) {
        self.update(|entry| entry.web_enabled = true);
    }

    pub(super) fn record_read(&self) {
        self.update(|entry| entry.read_calls += 1);
    }

    pub(super) fn record_search(&self) {
        self.update(|entry| entry.search_calls += 1);
    }

    pub(super) fn record_source(&self) {
        self.update(|entry| entry.source_count += 1);
    }

    fn update(&self, update: impl FnOnce(&mut ChatAuditEntry)) {
        if let Some((_, entry)) = self.audit.lock().active.get_mut(&self.id) {
            update(entry);
        }
    }

    fn finish(&self, outcome: ChatOutcome, citations: usize, unsupported: usize) {
        let mut state = self.audit.lock();
        let Some((started, mut entry)) = state.active.remove(&self.id) else {
            return;
        };
        entry.finished_at = Some(SystemTime::now());
        entry.duration = Some(started.elapsed());
        entry.outcome = outcome;
        entry.cited_source_count = citations;
        entry.unsupported_citation_count = unsupported;
        state.completed.push_front(entry);
        state.completed.truncate(CHAT_AUDIT_RETENTION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_and_trimming_keep_in_flight_requests() {
        let audit = ChatAudit::default();
        let active = audit.begin(ChatProviderKind::Rig);
        for _ in 0..=CHAT_AUDIT_RETENTION {
            audit.begin(ChatProviderKind::Local).complete(0, 0);
        }
        assert_eq!(audit.entries().len(), CHAT_AUDIT_RETENTION + 1);
        assert_eq!(audit.entries()[0].outcome, ChatOutcome::Active);
        audit.clear_completed();
        assert_eq!(audit.entries().len(), 1);
        active.cancel();
        assert!(active.start_dispatch(|| Ok(())).is_err());
        active.complete(2, 1);
        let entry = &audit.entries()[0];
        assert_eq!(entry.outcome, ChatOutcome::Cancelled);
        assert!(!entry.external_dispatch);
        assert_eq!(entry.cited_source_count, 0);
        assert!(entry.duration.is_some());
    }

    #[test]
    fn records_only_lifecycle_metadata_and_counts() {
        let audit = ChatAudit::default();
        let request = audit.begin(ChatProviderKind::Rig);
        request.record_search();
        request.record_read();
        request.record_source();
        request.start_dispatch(|| Ok(())).unwrap();
        request.record_response(12);
        request.complete(1, 2);
        let entry = &audit.entries()[0];
        assert_eq!(entry.outcome, ChatOutcome::Completed);
        assert!(entry.external_dispatch);
        assert_eq!(
            (entry.search_calls, entry.read_calls, entry.source_count),
            (1, 1, 1)
        );
        assert_eq!(
            (
                entry.response_characters,
                entry.cited_source_count,
                entry.unsupported_citation_count
            ),
            (12, 1, 2)
        );
    }

    #[test]
    fn cancellation_racing_provider_launch_keeps_the_dispatch_record() {
        use std::{sync::mpsc, thread};

        let audit = ChatAudit::default();
        let run = audit.begin(ChatProviderKind::Rig);
        let (entered, entered_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        thread::scope(|scope| {
            let dispatch = run.clone();
            scope.spawn(move || {
                dispatch
                    .start_dispatch(|| {
                        entered.send(()).unwrap();
                        release_rx.recv().unwrap();
                        Ok(())
                    })
                    .unwrap();
            });
            entered_rx.recv().unwrap();
            let cancellation = run.clone();
            scope.spawn(move || cancellation.cancel());
            while !run.is_cancelled() {
                thread::yield_now();
            }
            release.send(()).unwrap();
        });
        let entry = &audit.entries()[0];
        assert_eq!(entry.outcome, ChatOutcome::Cancelled);
        assert!(entry.external_dispatch);
    }
}
