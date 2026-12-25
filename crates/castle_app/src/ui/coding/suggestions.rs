//! Project files and skills offered while typing `@` or `$` in the composer.
use super::*;
use super::{
    actions::attachment_label,
    view::{caption, column},
};
use crate::{theme::*, ui::controls::toolbar_button};
use gpui::{App, Div, div, rgb};
use gpui_kit::component::Selectable;

#[derive(Default)]
pub(super) struct Suggestions {
    /// Typing opens the list. A choice or Escape closes it until the next edit.
    pub open: bool,
    pub selected: usize,
    scroll: ScrollHandle,
}

/// The word being typed, from its start to the cursor.
pub(super) fn term(input: &TextareaState) -> (std::ops::Range<usize>, String) {
    let text = input.value();
    let end = input.cursor();
    let word = text[..end]
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or_default();
    (end - word.len()..end, word.to_owned())
}

impl Thread {
    fn suggested(&self, cx: &App) -> Vec<Attachment> {
        if !self.suggestions.open {
            return vec![];
        }
        let (_, term) = term(self.draft.read(cx));
        if let Some(query) = term.strip_prefix('@')
            && self.query.as_deref() == Some(query)
        {
            return self.files.iter().cloned().map(Attachment::Path).collect();
        }
        let Some(query) = term.strip_prefix('$') else {
            return vec![];
        };
        self.skills
            .iter()
            .filter(|(name, _)| name.contains(query))
            .take(6)
            .map(|(name, path)| Attachment::Skill {
                name: name.clone(),
                path: path.clone(),
            })
            .collect()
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
        list.scroll.scroll_to_item(list.selected);
        cx.notify();
        true
    }

    /// Attaches a choice, or the highlighted one, in place of the typed word.
    pub(super) fn accept_suggestion(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = self.coding.current_mut();
        let mut choices = t.suggested(cx);
        if choices.is_empty() {
            return false;
        }
        let index = index.unwrap_or(t.suggestions.selected);
        let choice = choices.swap_remove(index.min(choices.len() - 1));
        if !t.options.attachments.contains(&choice) {
            t.options.attachments.push(choice);
        }
        t.draft.update(cx, |draft, cx| {
            let (range, _) = term(draft);
            let start = range.start;
            let mut text = draft.value().to_string();
            text.replace_range(range, "");
            draft.set_value(text, window, cx);
            draft.set_selected_range(start..start, cx);
        });
        t.suggestions.open = false;
        window.focus(&t.draft.focus_handle(cx), cx);
        self.coding.dirty = true;
        cx.notify();
        true
    }

    pub(super) fn dismiss_suggestions(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.coding.threads.get_mut(self.coding.selected) else {
            return false;
        };
        let shown = !t.suggested(cx).is_empty();
        t.suggestions.open = false;
        if shown {
            cx.notify();
        }
        shown
    }

    pub(super) fn code_suggestions(&self, t: &Thread, cx: &mut Context<Self>) -> Option<Div> {
        let choices = t.suggested(cx);
        if choices.is_empty() {
            return None;
        }
        let selected = t.suggestions.selected.min(choices.len() - 1);
        let root = t.folder.as_ref().map(Workspace::path);
        let mut list = column()
            .gap_0()
            .id("code-suggestions")
            .debug_selector(|| "code-suggestions".into())
            .track_scroll(&t.suggestions.scroll)
            .max_h(px(92.))
            .overflow_y_scroll();
        for (i, choice) in choices.iter().enumerate() {
            let label = match choice {
                Attachment::Path(path) => root
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(path)
                    .display()
                    .to_string(),
                _ => attachment_label(choice),
            };
            list = list.child(
                toolbar_button(("code-suggestion", i))
                    .flex_none()
                    .tooltip(label.clone())
                    .selected(i == selected)
                    .when(i == selected, |b| b.bg(rgb(ACTIVE)))
                    .child(div().min_w_0().flex_1().truncate().child(label))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.accept_suggestion(Some(i), window, cx);
                    })),
            );
        }
        Some(
            column()
                .gap_1()
                .child(list)
                .child(caption("↑↓ to choose, Return to attach, Escape to dismiss")),
        )
    }
}
