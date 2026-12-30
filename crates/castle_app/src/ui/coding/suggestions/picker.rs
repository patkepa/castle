//! The search term stays in the composer. Only choosing Files asks a CLI
//! for suggestions. Multi-word Castle queries stay in the local library.
use super::{Choice, *};
use crate::ui::{canvas::board_title, tasks::readable_status};
use castle_runtime::{SessionEpoch, is_library_section, normalize_search_text};
use library::Source;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Category {
    Files,
    Library(ContextKind),
}

impl Category {
    pub(in crate::ui) const ALL: [Self; 6] = [
        Self::Files,
        Self::Library(ContextKind::Task),
        Self::Library(ContextKind::Canvas),
        Self::Library(ContextKind::Note),
        Self::Library(ContextKind::Event),
        Self::Library(ContextKind::Person),
    ];

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Library(ContextKind::Task) => "Tasks",
            Self::Library(ContextKind::Canvas) => "Canvas",
            Self::Library(ContextKind::Note) => "Notes",
            Self::Library(ContextKind::Event) => "Events",
            Self::Library(ContextKind::Person) => "People",
        }
    }

    pub(in crate::ui) fn icon(self) -> &'static str {
        match self {
            Self::Files => "folder-open",
            Self::Library(ContextKind::Task) => "tick-circle",
            Self::Library(ContextKind::Canvas) => "grid-view",
            Self::Library(ContextKind::Note) => "document",
            Self::Library(ContextKind::Event) => "calendar",
            Self::Library(ContextKind::Person) => "person",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Picker {
    at: usize,
    tail: usize,
    pub category: Option<Category>,
    epoch: Option<SessionEpoch>,
}

impl Picker {
    fn range(self, input: &TextareaState) -> Option<Range<usize>> {
        let end = input.cursor();
        let text = input.value();
        let term = text.get(self.at..end)?.strip_prefix('@')?;
        (end + self.tail == text.len()
            && input.selected_range().is_empty()
            && !term.contains(['\n', '@'])
            && (self.category.is_some() || !term.contains(char::is_whitespace)))
        .then_some(self.at..end)
    }

    pub(super) fn query(self, input: &TextareaState) -> String {
        input.value()[self.at + 1..input.cursor()].to_owned()
    }
}

impl Thread {
    pub(super) fn picker(&self, cx: &App) -> Option<Picker> {
        self.suggestions
            .picker
            .filter(|p| self.suggestions.open && p.range(self.draft.read(cx)).is_some())
    }

    pub(in crate::ui::coding) fn picking(&self, cx: &App) -> bool {
        self.loading_context != 0 || self.picker(cx).is_some()
    }

    pub(super) fn replace_range(
        &mut self,
        range: Range<usize>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        self.draft.update(cx, |draft, cx| {
            let at = range.start + value.len();
            let mut text = draft.value().to_string();
            text.replace_range(range, value);
            draft.set_value(text, window, cx);
            draft.set_selected_range(at..at, cx);
        });
    }

    pub(super) fn clear_term(&mut self, window: &mut Window, cx: &mut Context<CastleApp>) {
        let draft = self.draft.read(cx);
        let range = self
            .picker(cx)
            .and_then(|p| p.range(draft))
            .unwrap_or_else(|| term(draft).0);
        self.replace_range(range, "", window, cx);
        self.suggestions.close();
        self.query = None;
        self.files.clear();
    }
}

impl CastleApp {
    pub(in crate::ui::coding) fn code_suggest(
        &mut self,
        input: Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.coding.threads.iter_mut().find(|t| t.draft == input) else {
            return;
        };
        let Some(folder) = t.folder.clone() else {
            return;
        };
        let draft = input.read(cx);
        let value = draft.value();
        let branch = commands::branch_query(&value);
        let command = branch.is_some() || Setting::parse(&value).is_some();
        if branch == Some("") {
            t.repo.refresh = true;
        }
        let (range, word) = term(draft);
        t.preview = None;
        t.suggestions.reset();
        t.suggestions.picker = if command {
            None
        } else {
            t.picker(cx).or_else(|| {
                word.starts_with('@').then_some(Picker {
                    at: range.start,
                    tail: draft.value().len() - draft.cursor(),
                    category: None,
                    epoch: self.library_state.active_epoch(),
                })
            })
        };

        let backend = match t.agent {
            Agent::Codex => &self.coding.codex,
            Agent::Claude => &self.coding.claude,
        };
        let query = t
            .picker(cx)
            .filter(|p| p.category == Some(Category::Files))
            .map(|p| p.query(draft))
            .filter(|q| q.is_empty() || backend.ready());
        let key = t.key();
        let skills = backend.ready()
            && !command
            && t.picker(cx).is_none()
            && word.starts_with('$')
            && t.skills.is_empty();
        if t.query != query {
            t.files.clear();
            t.suggestions.project_root = None;
            t.query = query.clone();
            if query.as_deref() == Some("") {
                self.list_project_root(key, folder.clone(), cx);
            } else if let Some(query) = query {
                self.coding.send(Action::Files {
                    key,
                    folder: folder.clone(),
                    query,
                });
            }
        }
        if skills {
            self.coding.send(Action::Skills { key, folder });
        }
    }

    // Both agents can return no suggestions for an empty search. Give the
    // user a stable first list even while their CLI is connecting.
    fn list_project_root(&mut self, key: Key, folder: Workspace, cx: &mut Context<Self>) {
        let path = folder.path().to_owned();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    folder.verify()?;
                    let mut entries = std::fs::read_dir(folder.path())?
                        .flatten()
                        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
                        .filter_map(|entry| {
                            let kind = entry.file_type().ok()?;
                            (kind.is_file() || kind.is_dir()).then(|| (kind.is_dir(), entry.path()))
                        })
                        .take(256)
                        .collect::<Vec<_>>();
                    entries.sort_unstable();
                    Ok::<_, anyhow::Error>(entries)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) else {
                    return;
                };
                if t.query.as_deref() != Some("")
                    || t.folder.as_ref().map(Workspace::path) != Some(&path)
                {
                    return;
                }
                let entries = result.unwrap_or_else(|err| {
                    t.notice = Some(format!("Couldn’t read this folder. {err}"));
                    Vec::new()
                });
                t.suggestions.project_root = Some(
                    entries
                        .into_iter()
                        .map(|(dir, path)| {
                            if dir {
                                Choice::Folder(path)
                            } else {
                                Choice::Attach(Attachment::Path(path))
                            }
                        })
                        .collect(),
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// The + menu can enter the second level without a typed trigger.
    pub(in crate::ui::coding) fn pick_category(
        &mut self,
        category: Option<Category>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current_mut();
        let draft = t.draft.read(cx);
        let range = t
            .picker(cx)
            .and_then(|p| p.range(draft))
            .unwrap_or(draft.cursor()..draft.cursor());
        let at = range.start;
        let tail = draft.value().len() - range.end;
        t.replace_range(range, "@", window, cx);
        t.suggestions.reset();
        t.suggestions.picker = Some(Picker {
            at,
            tail,
            category,
            epoch: self.library_state.active_epoch(),
        });
        let input = t.draft.clone();
        window.focus(&input.focus_handle(cx), cx);
        if category == Some(Category::Library(ContextKind::Canvas)) {
            self.refresh_canvas_catalog(cx);
        }
        self.code_suggest(input, cx);
        self.coding.dirty = true;
        cx.notify();
    }

    pub(super) fn code_picker_choices(&self, t: &Thread, picker: Picker, cx: &App) -> Rc<[Choice]> {
        let query = picker.query(t.draft.read(cx));
        let kind = match picker.category {
            None => {
                let query = query.to_lowercase();
                return Category::ALL
                    .into_iter()
                    .filter(|cat| cat.label().to_lowercase().contains(&query))
                    .map(Choice::Category)
                    .collect();
            }
            Some(Category::Files) if query.is_empty() => {
                return t.suggestions.project_root.clone().unwrap_or_default();
            }
            Some(Category::Files) => {
                return t
                    .files
                    .iter()
                    .filter(|_| t.query.as_deref() == Some(&query))
                    .map(|path| Choice::Attach(Attachment::Path(path.clone())))
                    .collect();
            }
            Some(Category::Library(kind)) => kind,
        };
        let Some(library) = self
            .library_state
            .snapshot()
            .filter(|l| Some(l.epoch()) == picker.epoch)
        else {
            return Rc::default();
        };
        let sequence = library.sequence();
        if let Some(found) = t.suggestions.matches.borrow().as_ref()
            && found.sequence == sequence
        {
            return found.choices.clone();
        }
        let choices = self.library_choices(library, kind, &query, cx);
        // The live selection and Canvas catalog change independently of the library.
        if kind != ContextKind::Canvas {
            t.suggestions.matches.replace(Some(Matches {
                sequence,
                choices: choices.clone(),
            }));
        }
        choices
    }

    pub(in crate::ui) fn remote_library_choices(
        &self,
        kind: ContextKind,
        query: &str,
        cx: &App,
    ) -> Vec<(String, String, Source)> {
        let Some(library) = self.library_state.snapshot() else {
            return vec![];
        };
        self.library_choices(library, kind, query, cx)
            .iter()
            .filter_map(|row| match row {
                Choice::Library {
                    title,
                    detail,
                    source,
                } => Some((title.clone(), detail.clone(), source.clone())),
                _ => None,
            })
            .take(80)
            .collect()
    }

    fn library_choices(
        &self,
        library: &castle_runtime::AppSnapshot,
        kind: ContextKind,
        query: &str,
        cx: &App,
    ) -> Rc<[Choice]> {
        let query = normalize_search_text(query);
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        let mut rows = vec![];
        let mut add = |title: &str, detail: String, source: Source| {
            let score = if query.is_empty() {
                0
            } else {
                let name = normalize_search_text(title);
                if name == query {
                    0
                } else if name.starts_with(&query) {
                    1
                } else if tokens.iter().all(|s| name.contains(s)) {
                    2
                } else {
                    let extra = normalize_search_text(&detail);
                    if !tokens.iter().all(|s| name.contains(s) || extra.contains(s)) {
                        return;
                    }
                    3
                }
            };
            rows.push((
                score,
                Choice::Library {
                    title: title.into(),
                    detail,
                    source,
                },
            ));
        };
        match kind {
            ContextKind::Task => {
                for task in &library.tasks {
                    let status = readable_status(task.status);
                    let detail = if task.target_date.is_empty() {
                        status.into()
                    } else {
                        format!("{status} · {}", task.target_date)
                    };
                    add(&task.title, detail, Source::Record(task.note_id.clone()));
                }
            }
            ContextKind::Event => {
                for event in &library.calendar_events {
                    add(
                        &event.title,
                        format!("{} · {}", event.date, event.start_time),
                        Source::Record(event.note_id.clone()),
                    );
                }
            }
            ContextKind::Note | ContextKind::Person => {
                for note in &library.notes {
                    let detail = match kind {
                        ContextKind::Person if note.section == "people" => library::company(note),
                        ContextKind::Note if is_library_section(&note.section) => {
                            note.source_file.clone()
                        }
                        _ => continue,
                    };
                    add(&note.title, detail, Source::Record(note.id.clone()));
                }
            }
            ContextKind::Canvas => {
                if let Some((board, count)) = self.code_canvas_selection() {
                    let title = Document::Canvas(board.clone()).label(self, cx).1;
                    add(
                        &title,
                        format!(
                            "Selection · {count} {}",
                            if count == 1 { "card" } else { "cards" }
                        ),
                        Source::Board {
                            board,
                            selection: true,
                        },
                    );
                }
                for file in self.code_canvas_catalog().unwrap_or_default() {
                    add(
                        &board_title(&file.name),
                        "Entire canvas".into(),
                        Source::Board {
                            board: file.relative_path.clone(),
                            selection: false,
                        },
                    );
                }
            }
        }
        rows.sort_by_key(|r| r.0);
        rows.into_iter().map(|(_, choice)| choice).collect()
    }
}
