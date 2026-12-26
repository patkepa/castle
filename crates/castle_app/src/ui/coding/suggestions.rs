//! Suggestions for commands, review bases, project files and skills.
use super::*;
use super::{
    actions::attachment_label,
    commands::{self, COMMIT, REVIEW},
    view::{caption, column, row},
};
use crate::{theme::*, ui::controls::toolbar_button};
use gpui::{App, Div, ScrollStrategy, UniformListScrollHandle, div, rgb, uniform_list};
use gpui_kit::component::Selectable;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Suggestions {
    /// Typing opens the list. A choice or Escape closes it until the next edit.
    pub open: bool,
    selected: usize,
    scroll: UniformListScrollHandle,
}

impl Suggestions {
    pub(super) fn reset(&mut self) {
        self.open = true;
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}

enum Choice {
    Attach(Attachment),
    Command(&'static str, &'static str),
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

    fn bases(&self, query: &str) -> Vec<Choice> {
        let Some(status) = &self.repo.status else {
            return vec![];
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

    fn suggested(&self, cx: &App) -> Vec<Choice> {
        if !self.suggestions.open {
            return vec![];
        }
        let input = self.draft.read(cx);
        let text = input.value();
        // Only offer commands for the entire draft, never for a path in prose.
        if input.cursor() == text.len()
            && let Some(query) = commands::branch_query(&text)
        {
            return self.bases(query);
        }
        if input.cursor() == text.len()
            && text.starts_with('/')
            && !text.contains(char::is_whitespace)
        {
            return commands::COMMANDS
                .iter()
                .filter(|(name, _)| name.starts_with(text.as_ref()))
                .map(|&(name, help)| Choice::Command(name, help))
                .collect();
        }
        let (_, term) = term(input);
        if let Some(query) = term.strip_prefix('@')
            && self.query.as_deref() == Some(query)
        {
            return self
                .files
                .iter()
                .cloned()
                .map(|path| Choice::Attach(Attachment::Path(path)))
                .collect();
        }
        let Some(query) = term.strip_prefix('$') else {
            return vec![];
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

    fn empty_bases(&self, cx: &App) -> Option<&'static str> {
        let input = self.draft.read(cx);
        let text = input.value();
        if !self.suggestions.open || input.cursor() != text.len() {
            return None;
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
        self.draft.update(cx, |draft, cx| {
            let (range, _) = term(draft);
            let start = range.start;
            let mut text = draft.value().to_string();
            text.replace_range(range, "");
            draft.set_value(text, window, cx);
            draft.set_selected_range(start..start, cx);
        });
        self.suggestions.open = false;
    }
}

impl CastleApp {
    /// Moves the highlight. Returns false when nothing is offered, so the key
    /// can do its usual job.
    pub(super) fn move_suggestion(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let t = self.coding.current_mut();
        let count = t.suggested(cx).len();
        if count == 0 {
            return false;
        }
        let list = &mut t.suggestions;
        let current = list.selected.min(count - 1) as isize;
        list.selected = (current + step).rem_euclid(count as isize) as usize;
        list.scroll
            .scroll_to_item(list.selected, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    /// Tab only completes text. Return on a base starts the review. A commit
    /// requires submitting the complete command with the normal send key.
    pub(super) fn accept_suggestion(
        &mut self,
        index: Option<usize>,
        submit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = self.coding.current_mut();
        let mut choices = t.suggested(cx);
        if choices.is_empty() {
            return false;
        }
        let selected = index.unwrap_or(t.suggestions.selected);
        let choice = choices.swap_remove(selected.min(choices.len() - 1));
        match choice {
            Choice::Attach(attachment) => t.attach_choice(attachment, window, cx),
            Choice::Command(REVIEW, _) => t.choose_base(window, cx),
            Choice::Command(name, _) => {
                if submit && index.is_none() && t.draft.read(cx).value() == COMMIT {
                    return false;
                }
                t.set_draft(name.into(), window, cx);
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

    pub(super) fn dismiss_suggestions(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.coding.threads.get_mut(self.coding.selected) else {
            return false;
        };
        let shown = !t.suggested(cx).is_empty() || t.empty_bases(cx).is_some();
        t.suggestions.open = false;
        if shown {
            cx.notify();
        }
        shown
    }

    pub(super) fn code_suggestions(&self, t: &Thread, cx: &mut Context<Self>) -> Option<Div> {
        let choices = t.suggested(cx);
        let Some(first) = choices.first() else {
            return t.empty_bases(cx).map(caption);
        };
        let selected = t.suggestions.selected.min(choices.len() - 1);
        let root = t.folder.as_ref().map(|f| f.path().to_owned());
        let current = t.repo.status.as_ref().map(|s| s.branch.clone());
        let hint = match first {
            Choice::Attach(_) => "↑↓ to choose, Return to attach, Escape to dismiss",
            Choice::Base(_) => {
                "Base branch   ·   ↑↓ Choose    Tab Complete    Return Review    Esc Close"
            }
            Choice::Command(..) => "↑↓ Choose    Tab Complete    Return Select    Esc Close",
        };
        let height = px(28. * choices.len().min(4) as f32);
        let list = uniform_list(
            "code-suggestions",
            choices.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (label, detail) = match &choices[i] {
                            Choice::Command(name, help) => (name.to_string(), Some(*help)),
                            Choice::Base(name) => (
                                name.clone(),
                                (current.as_ref() == Some(name)).then_some("Current"),
                            ),
                            Choice::Attach(Attachment::Path(path)) => (
                                root.as_ref()
                                    .and_then(|root| path.strip_prefix(root).ok())
                                    .unwrap_or(path)
                                    .display()
                                    .to_string(),
                                None,
                            ),
                            Choice::Attach(a) => (attachment_label(a), None),
                        };
                        let description =
                            detail.map_or_else(|| label.clone(), |d| format!("{label}  {d}"));
                        toolbar_button(("code-suggestion", i))
                            .debug_selector(move || format!("code-suggestion-{i}"))
                            .w_full()
                            .accessibility_label(description.clone())
                            .tooltip(description)
                            .selected(i == selected)
                            .when(i == selected, |b| b.bg(rgb(ACTIVE)))
                            .child(
                                row()
                                    .w_full()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .when(matches!(choices[i], Choice::Command(..)), |d| {
                                                d.w(px(72.)).flex_none()
                                            })
                                            .child(label),
                                    )
                                    .when_some(detail, |r, detail| {
                                        r.child(caption(detail).min_w_0().truncate())
                                    }),
                            )
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.accept_suggestion(Some(i), true, window, cx);
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h(height)
        .track_scroll(&t.suggestions.scroll);
        Some(
            column()
                .debug_selector(|| "code-suggestions".into())
                .gap_1()
                .child(list)
                .child(caption(hint).px_2().truncate()),
        )
    }
}
