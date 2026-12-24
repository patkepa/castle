mod agent;
mod audit;
pub mod chatgpt;
mod tools;
pub use agent::{ChatUpdate, RigProvider, development};
pub use audit::{
    CHAT_AUDIT_RETENTION, ChatAudit, ChatAuditEntry, ChatOutcome, ChatProviderKind, ChatRun,
};

use std::collections::HashSet;

use anyhow::{Result, ensure};
use castle_index::{KnowledgeIndex, NoteContext, NoteContextRequest, SearchMode, SearchRequest};

use crate::{AppSnapshot, LibraryClient};

pub const MAX_CHAT_SOURCES: usize = 8;
pub const MAX_CHAT_CONTEXT_BYTES: usize = 32_000;
const MAX_TOOL_CALLS: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExternalConsent {
    Denied,
    Granted,
}

pub struct ChatRequest {
    pub question: String,
    pub current_note_id: Option<String>,
    pub attached_note_ids: Vec<String>,
    pub search_library: bool,
    pub web_search: bool,
}

pub struct ChatAnswer {
    pub text: String,
    pub citations: Vec<ChatCitation>,
    pub web_citations: Vec<WebCitation>,
    pub unsupported_citation_handles: Vec<String>,
}

pub struct WebCitation {
    pub title: String,
    pub url: String,
}

pub struct ChatCitation {
    pub handle: String,
    pub note_id: String,
    pub title: String,
    pub start_line: usize,
    pub end_line: usize,
    pub source_revision: String,
}

impl LibraryClient {
    pub fn local_chat(
        &self,
        snapshot: &AppSnapshot,
        request: ChatRequest,
        run: &ChatRun,
    ) -> Result<ChatAnswer> {
        self.validate_chat(snapshot, &request, run)?;
        let sources = if request.search_library || !request.attached_note_ids.is_empty() {
            self.search
                .with_index(snapshot, |index| retrieve(index, &request, run))?
        } else {
            Vec::new()
        };
        check_cancelled(run)?;
        Ok(summarize(request.question.trim(), sources))
    }

    pub fn external_chat(
        &self,
        snapshot: &AppSnapshot,
        request: ChatRequest,
        provider: &RigProvider,
        consent: ExternalConsent,
        run: &ChatRun,
        update: impl FnMut(ChatUpdate),
    ) -> Result<ChatAnswer> {
        ensure!(consent == ExternalConsent::Granted, "Request wasn’t sent.");
        self.validate_chat(snapshot, &request, run)?;
        let tools = (request.search_library || !request.attached_note_ids.is_empty())
            .then(|| self.search.chat_tools(snapshot))
            .transpose()?;
        provider.answer(request, tools, run, update)
    }

    fn validate_chat(
        &self,
        snapshot: &AppSnapshot,
        request: &ChatRequest,
        run: &ChatRun,
    ) -> Result<()> {
        let question = request.question.trim();
        ensure!(
            !question.is_empty() && question.encode_utf16().count() <= 8_000,
            "Enter a question of up to 8,000 characters."
        );
        ensure!(
            request.attached_note_ids.len() <= MAX_CHAT_SOURCES,
            "Castle chat accepts up to {MAX_CHAT_SOURCES} attached notes."
        );
        ensure!(
            snapshot.epoch() == self.epoch(),
            "The library changed before chat started."
        );
        check_cancelled(run)
    }
}

fn retrieve(
    index: &impl KnowledgeIndex,
    request: &ChatRequest,
    run: &ChatRun,
) -> Result<Vec<NoteContext>> {
    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    let mut bytes = 0;
    let mut tools = 0;
    for note in &request.attached_note_ids {
        if sources.len() == MAX_CHAT_SOURCES || bytes >= MAX_CHAT_CONTEXT_BYTES {
            break;
        }
        if !seen.insert(note.clone()) {
            continue;
        }
        check_cancelled(run)?;
        run.record_read();
        let context = index.read_note(NoteContextRequest {
            note_id: note.clone(),
            start_line: None,
            end_line: None,
            max_bytes: Some(8_192.min(MAX_CHAT_CONTEXT_BYTES - bytes)),
        })?;
        bytes += context.markdown.len();
        sources.push(context);
        run.record_source();
        tools += 1;
    }
    if request.search_library && sources.len() < MAX_CHAT_SOURCES && bytes < MAX_CHAT_CONTEXT_BYTES
    {
        check_cancelled(run)?;
        run.record_search();
        let matches = index.search(SearchRequest {
            query: request.question.clone(),
            mode: SearchMode::Hybrid,
            attached_note_ids: request.attached_note_ids.clone(),
            current_note_id: request.current_note_id.clone(),
            limit: Some(MAX_CHAT_SOURCES * 2),
            ..SearchRequest::default()
        })?;
        tools += 1;
        for result in matches.results {
            if sources.len() == MAX_CHAT_SOURCES
                || bytes >= MAX_CHAT_CONTEXT_BYTES
                || tools == MAX_TOOL_CALLS
            {
                break;
            }
            if !seen.insert(result.note_id.clone()) {
                continue;
            }
            check_cancelled(run)?;
            run.record_read();
            let context = index.read_note(NoteContextRequest {
                note_id: result.note_id,
                start_line: Some(result.start_line),
                end_line: Some(result.end_line),
                max_bytes: Some(4_096.min(MAX_CHAT_CONTEXT_BYTES - bytes)),
            })?;
            bytes += context.markdown.len();
            sources.push(context);
            run.record_source();
            tools += 1;
        }
    }
    Ok(sources)
}

fn check_cancelled(run: &ChatRun) -> Result<()> {
    ensure!(!run.is_cancelled(), "Castle chat was cancelled.");
    Ok(())
}

fn summarize(question: &str, sources: Vec<NoteContext>) -> ChatAnswer {
    if sources.is_empty() {
        return ChatAnswer {
            text: "I couldn’t find supporting Castle context for that question. Try naming a note, person, project, or a more specific phrase.".into(),
            citations: Vec::new(),
            web_citations: Vec::new(),
            unsupported_citation_handles: Vec::new(),
        };
    }
    let count = sources.len();
    let noun = if count == 1 { "source" } else { "sources" };
    let mut text = format!("I found {count} relevant Castle {noun} for “{question}”.");
    let mut citations = Vec::new();
    for (index, source) in sources.into_iter().take(5).enumerate() {
        let excerpt = source
            .markdown
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let mut characters = excerpt.chars();
        let preview = characters.by_ref().take(420).collect::<String>();
        let ellipsis = if characters.next().is_some() {
            "…"
        } else {
            ""
        };
        let handle = index + 1;
        text.push_str(&format!(
            "\n\n- {}: {preview}{ellipsis} [C{handle}]",
            source.title
        ));
        citations.push(citation(format!("C{handle}"), source));
    }
    text.push_str("\n\nThis is a local retrieval summary, not a model-generated interpretation.");
    ChatAnswer {
        text,
        citations,
        web_citations: Vec::new(),
        unsupported_citation_handles: Vec::new(),
    }
}

fn citation(handle: String, source: NoteContext) -> ChatCitation {
    ChatCitation {
        handle,
        note_id: source.note_id,
        title: source.title,
        start_line: source.start_line,
        end_line: source.end_line,
        source_revision: source.source_revision,
    }
}

fn cite_external_answer(text: String, sources: Vec<NoteContext>) -> ChatAnswer {
    let mut referenced = HashSet::new();
    let mut handles = Vec::new();
    for candidate in text.split('[').skip(1) {
        let Some((handle, _)) = candidate.split_once(']') else {
            continue;
        };
        if let Some(digits) = handle.strip_prefix('C')
            && !digits.is_empty()
            && digits.bytes().all(|byte| byte.is_ascii_digit())
            && referenced.insert(handle)
        {
            handles.push(handle);
        }
    }
    let valid = (1..=sources.len())
        .map(|index| format!("C{index}"))
        .collect::<Vec<_>>();
    let unsupported_citation_handles = handles
        .into_iter()
        .filter(|handle| !valid.iter().any(|allowed| allowed == handle))
        .map(str::to_owned)
        .collect();
    let citations = valid
        .into_iter()
        .zip(sources)
        .filter(|(handle, _)| referenced.contains(handle.as_str()))
        .map(|(handle, source)| citation(handle, source))
        .collect();
    ChatAnswer {
        text,
        citations,
        web_citations: Vec::new(),
        unsupported_citation_handles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
    use std::{fs, path::Path, time::Duration};

    pub(super) fn fixture() -> (
        tempfile::TempDir,
        LibrarySession,
        std::sync::Arc<AppSnapshot>,
    ) {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(
            library.join("notes/selected.md"),
            "# Selected\n\nSelected-only detail.\n",
        )
        .unwrap();
        fs::write(
            library.join("notes/budget.md"),
            "# Juniper budget\n\nThe juniper budget is nine tokens.\nSeparate second line.\n",
        )
        .unwrap();
        let project = library.with_extension("castle");
        castle_project::Project::import(&library, &project).unwrap();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository,
            temporary.path().join("cache"),
        ));
        let snapshot = loop {
            if let RuntimeEvent::LibraryReady { snapshot, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                break snapshot;
            }
        };
        (temporary, session, snapshot)
    }

    pub(super) fn request(attached_note_ids: &[&str], search_library: bool) -> ChatRequest {
        ChatRequest {
            question: "juniper budget".into(),
            current_note_id: Some("notes/budget".into()),
            attached_note_ids: attached_note_ids.iter().map(|id| (*id).into()).collect(),
            search_library,
            web_search: false,
        }
    }

    #[test]
    fn local_chat_reads_only_the_requested_scope_and_cites_the_snapshot() {
        let (_folder, session, snapshot) = fixture();
        let client = session.client();
        let audit = ChatAudit::default();
        let empty_run = audit.begin(ChatProviderKind::Local);
        let empty = client
            .local_chat(&snapshot, request(&[], false), &empty_run)
            .unwrap();
        empty_run.complete(0, 0);
        assert!(empty.citations.is_empty());
        assert!(!empty.text.contains("nine tokens"));

        let selected_run = audit.begin(ChatProviderKind::Local);
        let selected = client
            .local_chat(
                &snapshot,
                request(&["notes/selected"], false),
                &selected_run,
            )
            .unwrap();
        selected_run.complete(selected.citations.len(), 0);
        assert!(selected.text.contains("Selected-only detail."));
        assert!(!selected.text.contains("nine tokens"));
        assert_eq!(selected.citations[0].note_id, "notes/selected");
        assert!(!selected.citations[0].source_revision.is_empty());

        let searched_run = audit.begin(ChatProviderKind::Local);
        let searched = client
            .local_chat(&snapshot, request(&["notes/selected"], true), &searched_run)
            .unwrap();
        searched_run.complete(searched.citations.len(), 0);
        assert!(searched.text.contains("nine tokens"));
        assert!(
            searched
                .citations
                .iter()
                .any(|citation| citation.note_id == "notes/budget")
        );
        assert_eq!(searched.citations[0].note_id, "notes/selected");
        let entries = audit.entries();
        assert_eq!(entries[0].search_calls, 1);
        assert_eq!(entries[0].read_calls, 2);
        assert_eq!(entries[0].source_count, 2);
        assert_eq!(entries[1].search_calls, 0);
        assert_eq!(entries[1].read_calls, 1);
        assert_eq!(entries[2].read_calls, 0);

        let cancelled = audit.begin(ChatProviderKind::Local);
        cancelled.cancel();
        assert!(
            client
                .local_chat(&snapshot, request(&[], true), &cancelled)
                .is_err()
        );
        session.shutdown();
    }
}
