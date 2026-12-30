//! Suggestions for commands, review bases, project files, library items and skills.
mod picker;
use super::*;
use super::{
    actions::attachment_label,
    commands::{self, REVIEW},
    settings::{Setting, SettingChoice},
    view::{caption, column, row},
};
use crate::{
    theme::*,
    ui::{controls::toolbar_button, icons::icon},
};
use gpui::{App, Div, ScrollStrategy, UniformListScrollHandle, div, rgb, uniform_list};
use gpui_kit::component::Selectable;
pub(in crate::ui) use picker::Category;
use std::{cell::RefCell, ops::Range, rc::Rc};

struct Matches {
    sequence: u64,
    choices: Rc<[Choice]>,
}

#[derive(Default)]
pub(super) struct Suggestions {
    /// Typing opens the list. A choice or Escape closes it until the next edit.
    pub open: bool,
    picker: Option<picker::Picker>,
    project_root: Option<Rc<[Choice]>>,
    // Discard on edit. Reuse local results while moving the highlight or
    // redrawing for another thread's activity.
    matches: RefCell<Option<Matches>>,
    selected: usize,
    scroll: UniformListScrollHandle,
}

impl Suggestions {
    pub(super) fn close(&mut self) {
        self.open = false;
        self.picker = None;
        self.project_root = None;
        self.matches.get_mut().take();
    }

    pub(super) fn reset(&mut self) {
        self.open = true;
        self.selected = 0;
        self.matches.get_mut().take();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Choice {
    Category(Category),
    Library {
        title: String,
        detail: String,
        source: library::Source,
    },
    Attach(Attachment),
    Folder(PathBuf),
    Command(&'static str, &'static str),
    Setting(SettingChoice),
    Base(String),
}

/// The word being typed, from its start to the cursor.
pub(super) fn term(input: &TextareaState) -> (Range<usize>, String) {
    let text = input.value();
    let end = input.cursor();
    let word = text[..end]
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or_default();
    (end - word.len()..end, word.to_owned())
}

impl Thread {
    pub(super) fn choose_base(&mut self, window: &mut Window, cx: &mut Context<CastleApp>) {
        self.set_draft(format!("{REVIEW} "), window, cx);
        self.suggestions.reset();
        self.repo.refresh = true;
        window.focus(&self.draft.focus_handle(cx), cx);
        cx.notify();
    }

    fn bases(&self, query: &str) -> Rc<[Choice]> {
        let Some(status) = &self.repo.status else {
            return Rc::default();
        };
        let query = query.to_lowercase();
        let mut matches: Vec<_> = status
            .review_bases()
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .collect();
        matches.sort_by_key(|&name| {
            (
                name != query,
                name == status.branch,
                !name.starts_with(&query),
                !matches!(name, "main" | "master" | "origin/main" | "origin/master"),
            )
        });
        matches
            .into_iter()
            .map(|name| Choice::Base(name.into()))
            .collect()
    }

    fn suggested(&self, app: &CastleApp, cx: &App) -> Rc<[Choice]> {
        if !self.suggestions.open {
            return Rc::default();
        }
        let input = self.draft.read(cx);
        let text = input.value();
        // Only offer commands for the entire draft, never for a path in prose.
        if input.cursor() == text.len() && text.starts_with('/') {
            if !text.contains(char::is_whitespace) {
                return commands::COMMANDS
                    .iter()
                    .filter(|(name, _)| name.starts_with(text.as_ref()))
                    .map(|&(name, help)| Choice::Command(name, help))
                    .collect();
            }
            if let Some(query) = commands::branch_query(&text) {
                return self.bases(query);
            }
            if let Some((setting, query)) = Setting::parse(&text) {
                return setting
                    .choices(&app.coding, query)
                    .into_iter()
                    .map(Choice::Setting)
                    .collect();
            }
        }
        if let Some(picker) = self.picker(cx) {
            return app.code_picker_choices(self, picker, cx);
        }
        let (_, term) = term(input);
        let Some(query) = term.strip_prefix('$') else {
            return Rc::default();
        };
        self.skills
            .iter()
            .filter(|(name, _)| name.contains(query))
            .take(6)
            .map(|(name, path)| {
                Choice::Attach(Attachment::Skill {
                    name: name.clone(),
                    path: path.clone(),
                })
            })
            .collect()
    }

    fn empty_command(&self, coding: &Coding, cx: &App) -> Option<&'static str> {
        let input = self.draft.read(cx);
        let text = input.value();
        if !self.suggestions.open || input.cursor() != text.len() {
            return None;
        }
        if let Some((setting, _)) = Setting::parse(&text) {
            return Some(setting.empty_message(coding));
        }
        let query = commands::branch_query(&text)?;
        Some(if self.place()?.git_root.is_none() {
            "Choose a Git project to review changes."
        } else if self.repo.loading || self.repo.refresh {
            "Reading branches…"
        } else if query.is_empty() {
            "No branches available to review against."
        } else {
            "No matching branches."
        })
    }

    fn attach_choice(
        &mut self,
        choice: Attachment,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        if !self.options.attachments.contains(&choice) {
            self.options.attachments.push(choice);
        }
        self.clear_term(window, cx);
    }
}

impl CastleApp {
    /// Moves the highlight. Returns false when nothing is offered, so the key
    /// can do its usual job.
    pub(super) fn move_suggestion(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let t = self.coding.current();
        let count = t.suggested(self, cx).len();
        if count == 0 {
            return t.picker(cx).is_some();
        }
        let list = &mut self.coding.current_mut().suggestions;
        let current = list.selected.min(count - 1) as isize;
        list.selected = (current + step).rem_euclid(count as isize) as usize;
        list.scroll
            .scroll_to_item(list.selected, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    /// Tab only completes command text. Return or a click accepts a value.
    /// Commands without arguments still require the normal send key.
    pub(super) fn accept_suggestion(
        &mut self,
        clicked: Option<(usize, &Choice)>,
        submit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = self.coding.current();
        let choices = t.suggested(self, cx);
        if choices.is_empty() {
            return t.picker(cx).is_some();
        }
        let choice = if let Some((index, shown)) = clicked {
            // A late catalog or file result can replace a row under the pointer.
            if choices.get(index) != Some(shown) {
                return true;
            }
            shown
        } else {
            &choices[t.suggestions.selected.min(choices.len() - 1)]
        };
        let t = self.coding.current_mut();
        match choice.clone() {
            Choice::Category(category) => {
                self.pick_category(Some(category), window, cx);
                return true;
            }
            Choice::Library { source, .. } => {
                t.clear_term(window, cx);
                window.focus(&t.draft.focus_handle(cx), cx);
                self.coding.dirty = true;
                self.attach_source(source, cx);
                return true;
            }
            Choice::Attach(attachment) => t.attach_choice(attachment, window, cx),
            Choice::Folder(path) => t.attach_choice(Attachment::Path(path), window, cx),
            Choice::Command(REVIEW, _) => t.choose_base(window, cx),
            Choice::Command(name, _) if Setting::parse(name).is_some() => {
                t.set_draft(format!("{name} "), window, cx);
                t.suggestions.reset();
            }
            Choice::Command(name, _) => {
                if submit && clicked.is_none() && t.draft.read(cx).value() == name {
                    return false;
                }
                t.set_draft(name.into(), window, cx);
            }
            Choice::Setting(choice) => {
                t.set_draft(
                    format!("{} {}", choice.setting.name(), choice.value),
                    window,
                    cx,
                );
                if submit {
                    self.send_code(window, cx);
                    return true;
                }
            }
            Choice::Base(branch) => {
                t.set_draft(format!("{REVIEW} {branch}"), window, cx);
                if submit {
                    self.send_code(window, cx);
                    return true;
                }
            }
        }
        window.focus(&t.draft.focus_handle(cx), cx);
        self.coding.dirty = true;
        cx.notify();
        true
    }

    pub(super) fn dismiss_suggestions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(t) = self.coding.threads.get(self.coding.selected) else {
            return false;
        };
        if let Some(picker) = t.picker(cx) {
            if picker.category.is_some() {
                self.pick_category(None, window, cx);
            } else {
                let t = self.coding.current_mut();
                if picker.query(t.draft.read(cx)).is_empty() {
                    t.clear_term(window, cx);
                    self.coding.dirty = true;
                } else {
                    t.suggestions.close();
                }
            }
        } else if t.preview.is_some() {
            self.coding.current_mut().preview = None;
        } else if !t.suggested(self, cx).is_empty() || t.empty_command(&self.coding, cx).is_some() {
            self.coding.current_mut().suggestions.close();
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn code_suggestions(&self, t: &Thread, cx: &mut Context<Self>) -> Option<Div> {
        let choices = t.suggested(self, cx);
        let picker = t.picker(cx);
        let category = picker.and_then(|p| p.category);
        let mut view = column()
            .gap_1()
            .debug_selector(|| "code-suggestions".into());
        if let Some(cat) = category {
            let label = cat.label();
            view = view.child(
                row()
                    .child(
                        toolbar_button("code-picker-back")
                            .debug_selector(|| "code-picker-back".into())
                            .accessibility_label("Back to attachment types")
                            .child(icon("chevron-left", 14, MUTED))
                            .child(label)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.pick_category(None, window, cx)
                            })),
                    )
                    .child(icon("search", 13, MUTED))
                    .child(caption(format!("Type to search {}…", label.to_lowercase())).truncate()),
            );
        }
        let Some(first) = choices.first() else {
            if picker.is_none() {
                return t
                    .empty_command(&self.coding, cx)
                    .map(|message| view.child(caption(message).px_2()));
            }
            let status = match category {
                None => "No matching attachment types.",
                Some(Category::Files) if t.query.is_none() => {
                    "File search will be available when the agent connects."
                }
                Some(Category::Files)
                    if t.query.as_deref() == Some("") && t.suggestions.project_root.is_none() =>
                {
                    "Reading project folder…"
                }
                Some(Category::Files) => "Type part of a project path to find files.",
                Some(Category::Library(_)) if self.library_state.snapshot().is_none() => {
                    "Open a library to attach an item."
                }
                Some(Category::Library(ContextKind::Canvas)) => self
                    .code_canvas_catalog()
                    .err()
                    .unwrap_or("No matching canvases."),
                _ => "No matching items.",
            };
            return Some(view.child(caption(status).px_2()));
        };
        let selected = t.suggestions.selected.min(choices.len() - 1);
        let root = t.folder.as_ref().map(|f| f.path().to_owned());
        let current = t.repo.status.as_ref().map(|s| s.branch.clone());
        let hint = match first {
            Choice::Category(_) => "↑↓ Choose    Return Open    Esc Close",
            Choice::Library { .. } | Choice::Attach(_) | Choice::Folder(_) => {
                if category.is_some() {
                    "↑↓ Choose    Return Attach    Esc Back"
                } else {
                    "↑↓ Choose    Return Attach    Esc Close"
                }
            }
            Choice::Base(_) => {
                "Base branch   ·   ↑↓ Choose    Tab Complete    Return Review    Esc Close"
            }
            Choice::Setting(_) => "↑↓ Choose    Tab Complete    Return Apply    Esc Close",
            Choice::Command(..) => "↑↓ Choose    Tab Complete    Return Select    Esc Close",
        };
        let rows = if picker.is_some() || matches!(first, Choice::Command(..) | Choice::Setting(_))
        {
            6
        } else {
            4
        };
        let height = px(28. * choices.len().min(rows) as f32);
        let key = t.key();
        let list = uniform_list(
            "code-suggestions",
            choices.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (label, detail) = match &choices[i] {
                            Choice::Category(cat) => (cat.label().to_string(), None),
                            Choice::Library { title, detail, .. } => {
                                (title.clone(), Some(detail.as_str()))
                            }
                            Choice::Command(name, help) => (name.to_string(), Some(*help)),
                            Choice::Setting(choice) => (
                                choice.value.clone(),
                                (!choice.detail.is_empty()).then_some(choice.detail.as_str()),
                            ),
                            Choice::Base(name) => (
                                name.clone(),
                                (current.as_ref() == Some(name)).then_some("Current"),
                            ),
                            Choice::Folder(path) | Choice::Attach(Attachment::Path(path)) => (
                                root.as_ref()
                                    .and_then(|root| path.strip_prefix(root).ok())
                                    .unwrap_or(path)
                                    .display()
                                    .to_string(),
                                matches!(choices[i], Choice::Folder(_)).then_some("Folder"),
                            ),
                            Choice::Attach(a) => (attachment_label(a), None),
                        };
                        let is_category = matches!(choices[i], Choice::Category(_));
                        let glyph = match &choices[i] {
                            Choice::Category(cat) => Some(cat.icon()),
                            Choice::Library { .. } => category.map(Category::icon),
                            Choice::Folder(_) => Some("folder-open"),
                            Choice::Attach(Attachment::Path(_)) => Some("document"),
                            _ => None,
                        };
                        let description =
                            detail.map_or_else(|| label.clone(), |d| format!("{label}  {d}"));
                        let shown = choices[i].clone();
                        toolbar_button(("code-suggestion", i))
                            .debug_selector(move || format!("code-suggestion-{i}"))
                            .w_full()
                            .accessibility_label(description.clone())
                            .tooltip(description)
                            .selected(i == selected)
                            .when(i == selected, |b| b.bg(rgb(BUTTON)))
                            .child(
                                row()
                                    .w_full()
                                    .when_some(glyph, |r, glyph| {
                                        r.child(icon(glyph, 15, TEXT_SECONDARY))
                                    })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .when(matches!(choices[i], Choice::Command(..)), |d| {
                                                d.w(px(104.)).flex_none()
                                            })
                                            .when(picker.is_some(), |d| d.flex_1())
                                            .child(label),
                                    )
                                    .when(is_category, |r| {
                                        r.child(icon("chevron-right", 14, MUTED))
                                    })
                                    .when_some(detail, |r, detail| {
                                        r.child(
                                            caption(detail)
                                                .min_w_0()
                                                .truncate()
                                                .max_w(gpui::relative(0.5)),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if app.coding.current().key() == key {
                                    app.accept_suggestion(Some((i, &shown)), true, window, cx);
                                }
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h(height)
        .track_scroll(&t.suggestions.scroll);
        Some(view.child(list).child(caption(hint).px_2().truncate()))
    }
}
