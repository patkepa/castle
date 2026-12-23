//! An agent gets a fresh tool set and one disclosure budget per question.
//! Only values admitted here receive a clickable Castle citation.
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard},
};

use anyhow::{Context, Result, ensure};
use castle_index::{
    CastleToolService, EntityQuery, NoteContext, NoteContextRequest, RelatedNotesRequest,
    SearchMode, SearchRequest,
};
use rig_core::{
    message::ToolName,
    tool::{DynamicTool, ToolExecutionError, ToolOutput},
};
use serde_json::{Value, json};

use super::{
    ChatRequest, ChatRun, MAX_CHAT_CONTEXT_BYTES, MAX_CHAT_SOURCES, MAX_TOOL_CALLS, check_cancelled,
};

// Below this size even a minimal citation and title leave little room for text.
const MIN_PASSAGE_BYTES: usize = 128;

#[derive(Clone)]
pub(super) struct LibraryTools(Arc<Mutex<Turn>>);

struct Turn {
    service: Option<CastleToolService>,
    current_note: Option<String>,
    run: ChatRun,
    sources: Vec<NoteContext>,
    bytes_left: usize,
    calls_left: usize,
}

impl LibraryTools {
    pub fn new(service: Option<CastleToolService>, request: &ChatRequest, run: &ChatRun) -> Self {
        Self(Arc::new(Mutex::new(Turn {
            service,
            current_note: request.current_note_id.clone(),
            run: run.clone(),
            sources: Vec::new(),
            bytes_left: MAX_CHAT_CONTEXT_BYTES,
            calls_left: MAX_TOOL_CALLS,
        })))
    }

    fn turn(&self) -> MutexGuard<'_, Turn> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn take_sources(&self) -> Vec<NoteContext> {
        std::mem::take(&mut self.turn().sources)
    }

    pub fn attachments(&self, ids: &[String]) -> Result<Vec<Value>> {
        let mut turn = self.turn();
        let mut seen = HashSet::new();
        let ids = ids.iter().filter(|id| seen.insert(*id)).collect::<Vec<_>>();
        let mut sources = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            // Reserve room for every selected note, even if the first is long.
            let budget = turn.bytes_left / (ids.len() - i);
            let source = turn.read_note(id, None, budget.min(8192))?;
            sources.push(turn.admit(source, None, budget)?);
        }
        Ok(sources)
    }

    pub fn definitions(&self) -> Vec<DynamicTool> {
        let query = json!({"query":{"type":"string"}});
        let note = json!({"noteId":{"type":"string"}});
        let dates = json!({
            "dateFrom":{"type":["string","null"],"description":"First date, YYYY-MM-DD or null"},
            "dateTo":{"type":["string","null"],"description":"Last date, YYYY-MM-DD or null"},
            "personId":{"type":["string","null"]},
        });
        let mut tasks = dates.clone();
        tasks["status"] =
            json!({"type":["string","null"], "description":"Task status, or null for all"});
        [
            ("search_knowledge", "Search this Castle library for cited passages. Use short keywords.", query.clone()),
            ("read_note", "Read a Castle note by its returned noteId.", note.clone()),
            ("read_note_section", "Read an inclusive source line range from a Castle note.", json!({
                "noteId":{"type":"string"},"startLine":{"type":"integer"},"endLine":{"type":"integer"}
            })),
            ("related_notes", "Find linked notes and backlinks for a Castle note.", note),
            ("find_people", "Search Castle people by name or keyword.", query),
            ("get_person", "Read a Castle person record by ID.", json!({"id":{"type":"string"}})),
            ("query_tasks", "Look up Castle tasks by date, status or person.", tasks),
            ("query_events", "Look up Castle calendar events by date or person.", dates),
            ("query_people", "Look up Castle people by alignment or status.", json!({
                "alignment":{"type":["string","null"]}, "status":{"type":["string","null"]}
            })),
            ("query_relationships", "Find relationships in Castle by person or relation.", json!({
                "personId":{"type":["string","null"]}, "relation":{"type":["string","null"]}
            })),
        ].into_iter().map(|(name, description, properties)| {
            let tools = self.clone();
            let required = properties.as_object().unwrap().keys().collect::<Vec<_>>();
            let schema = json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false});
            DynamicTool::new(ToolName::new(name).expect("static tool name"), description, schema, move |args| {
                let tools = tools.clone();
                Box::pin(async move {
                    // The index owns a blocking Turso runtime. Never run it on
                    // the agent reactor or hold a publisher lock across an await.
                    tokio::task::spawn_blocking(move || tools.turn().call(name, args))
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .map(ToolOutput::json)
                        .ok_or_else(|| ToolExecutionError::invalid_args("Castle could not complete this lookup. Check the ID or use a narrower query."))
                })
            })
        }).collect()
    }
}

impl Turn {
    fn has_room(&self) -> bool {
        self.sources.len() < MAX_CHAT_SOURCES && self.bytes_left >= MIN_PASSAGE_BYTES
    }

    fn service(&self) -> Result<&CastleToolService> {
        self.service.as_ref().context("Library access is off.")
    }

    fn call(&mut self, name: &str, args: Value) -> Result<Value> {
        check_cancelled(&self.run)?;
        if self.calls_left == 0 || !self.has_room() {
            return Ok(json!({"limit":"Use the evidence already collected."}));
        }
        self.calls_left -= 1;
        let string = |key: &str| args[key].as_str().context("Expected text");
        let line = |key: &str| -> Result<usize> {
            Ok(args[key]
                .as_u64()
                .context("Expected a line number")?
                .try_into()?)
        };
        match name {
            "read_note" => return self.read(string("noteId")?, None, 8192, None),
            "read_note_section" => {
                let range = (line("startLine")?, line("endLine")?);
                return self.read(string("noteId")?, Some(range), 8192, None);
            }
            "get_person" => {
                self.run.record_read();
                let person = self
                    .service()?
                    .get_person(string("id")?.to_owned(), Some(self.bytes_left.min(8192)))?;
                return self.admit(person, None, self.bytes_left);
            }
            _ => {}
        }
        self.run.record_search();
        let limit = Some((MAX_CHAT_SOURCES - self.sources.len()).min(4));
        let service = self.service()?;
        let mut sources = Vec::new();
        let mut seen = HashSet::new();
        if matches!(name, "search_knowledge" | "related_notes" | "find_people") {
            let response = match name {
                "related_notes" => service.related_notes(RelatedNotesRequest {
                    note_id: string("noteId")?.to_owned(),
                    limit,
                })?,
                "find_people" => service.find_people(string("query")?.to_owned(), limit)?,
                _ => service.search_knowledge(SearchRequest {
                    query: string("query")?.to_owned(),
                    mode: SearchMode::Hybrid,
                    current_note_id: self.current_note.clone(),
                    limit,
                    ..Default::default()
                })?,
            };
            for hit in response.results {
                if !self.has_room() {
                    break;
                }
                if seen.insert(hit.note_id.clone()) {
                    let range = (name != "related_notes").then_some((hit.start_line, hit.end_line));
                    sources.push(self.read(&hit.note_id, range, 3072, None)?);
                }
            }
        } else {
            let mut query: EntityQuery = serde_json::from_value(args)?;
            query.limit = limit;
            let response = match name {
                "query_tasks" => service.query_tasks(query)?,
                "query_events" => service.query_events(query)?,
                "query_people" => service.query_people(query)?,
                "query_relationships" => service.query_relationships(query)?,
                _ => anyhow::bail!("Unknown Castle tool."),
            };
            for item in response.items {
                if !self.has_room() {
                    break;
                }
                let id = item["noteId"].as_str().or_else(|| {
                    let source = item["source"].as_str()?;
                    source
                        .strip_prefix("person:")
                        .or_else(|| source.strip_prefix("note:"))
                });
                let Some(id) = id else { continue };
                // Compiled Markdown omits frontmatter. Include only the
                // structured fields needed for scheduling and relationships.
                let mut fields = json!({});
                for key in [
                    "status",
                    "date",
                    "startTime",
                    "endTime",
                    "endDate",
                    "targetDate",
                    "targetTime",
                    "relation",
                    "target",
                    "alignment",
                ] {
                    if let Some(value) = item.get(key).and_then(Value::as_str) {
                        fields[key] = json!(value);
                    }
                }
                sources.push(self.read(id, None, 2048, Some(fields))?);
            }
        }
        Ok(json!({"sources": sources, "limited": !self.has_room() || Some(sources.len()) == limit}))
    }

    fn read(
        &mut self,
        id: &str,
        range: Option<(usize, usize)>,
        limit: usize,
        fields: Option<Value>,
    ) -> Result<Value> {
        let source = self.read_note(id, range, limit)?;
        self.admit(source, fields, self.bytes_left)
    }

    fn read_note(
        &self,
        id: &str,
        range: Option<(usize, usize)>,
        limit: usize,
    ) -> Result<NoteContext> {
        check_cancelled(&self.run)?;
        self.run.record_read();
        self.service()?.read_note(NoteContextRequest {
            note_id: id.to_owned(),
            start_line: range.map(|(start, _)| start),
            end_line: range.map(|(_, end)| end),
            max_bytes: Some(limit.min(self.bytes_left)),
        })
    }

    fn admit(
        &mut self,
        mut source: NoteContext,
        fields: Option<Value>,
        budget: usize,
    ) -> Result<Value> {
        check_cancelled(&self.run)?;
        ensure!(self.has_room(), "Castle source limit reached.");
        let mut passage = json!({
            "handle":format!("C{}", self.sources.len()+1), "title":source.title,
            "noteId":source.note_id, "text":source.markdown, "truncated":source.truncated,
            "startLine":source.start_line, "endLine":source.end_line,
        });
        if let Some(fields) = fields {
            passage["fields"] = fields;
        }
        // Count metadata and JSON escaping. Keep the clickable line range
        // in sync with the exact portion of the passage the model can see.
        let budget = budget.min(self.bytes_left);
        let mut bytes = serde_json::to_vec(&passage)?.len();
        while bytes > budget {
            let len = source.markdown.len();
            let target = len.saturating_sub(bytes - budget).max(len / 2);
            let end = source.markdown.floor_char_boundary(target);
            ensure!(end > 0, "A note’s metadata exceeds Castle’s context limit.");
            source.markdown.truncate(end);
            source.truncated = true;
            source.end_line = source.start_line + source.markdown.lines().count().saturating_sub(1);
            passage["text"] = json!(source.markdown);
            passage["endLine"] = json!(source.end_line);
            passage["truncated"] = json!(true);
            bytes = serde_json::to_vec(&passage)?.len();
        }
        self.bytes_left -= bytes;
        self.sources.push(source);
        self.run.record_source();
        Ok(passage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ChatAudit, ChatProviderKind,
        chat::tests::{fixture, request},
    };

    #[test]
    fn tools_share_the_attachment_budget_and_only_cite_returned_lines() {
        let (_folder, session, snapshot) = fixture();
        let client = session.client();
        let run = ChatAudit::default().begin(ChatProviderKind::Rig);
        let service = client.search.chat_tools(&snapshot).unwrap();
        let tools = LibraryTools::new(Some(service), &request(&[], true), &run);
        let attachments = tools
            .attachments(&["notes/selected".into(), "notes/selected".into()])
            .unwrap();
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0]["handle"], "C1");
        let mut turn = tools.turn();
        let section = turn
            .call(
                "read_note_section",
                json!({"noteId":"notes/budget","startLine":1,"endLine":1}),
            )
            .unwrap();
        assert_eq!(section["handle"], "C2");
        assert_eq!(section["endLine"], 1);
        assert_eq!(section["text"], "The juniper budget is nine tokens.");
        assert!(
            turn.call("read_note", json!({"noteId":"../outside"}))
                .is_err()
        );

        let mut source = turn.sources[0].clone();
        source.markdown = "é\"\n".repeat(3000);
        let before = turn.bytes_left;
        let result = turn.admit(source, None, 512).unwrap();
        let actual = serde_json::to_vec(&result).unwrap().len();
        assert!(actual <= 512 && actual > 128);
        assert_eq!(before - turn.bytes_left, actual);
        assert_eq!(result["truncated"], true);
        let text = result["text"].as_str().unwrap();
        assert_eq!(turn.sources[2].markdown, text);
        assert_eq!(
            turn.sources[2].end_line,
            turn.sources[2].start_line + text.lines().count() - 1
        );

        for _ in turn.sources.len()..MAX_CHAT_SOURCES {
            turn.call("read_note", json!({"noteId":"notes/budget"}))
                .unwrap();
        }
        assert!(
            turn.call("read_note", json!({"noteId":"notes/budget"}))
                .unwrap()["limit"]
                .is_string()
        );
        assert_eq!(turn.sources.len(), MAX_CHAT_SOURCES);
        drop(turn);
        session.shutdown();
    }
}
