use std::collections::HashSet;

use castle_runtime::{CatalogNote, MAX_CHAT_SOURCES, locale_compare};
use gpui::{App, Context, Div, Focusable, KeyBinding, Window, div, prelude::*, px, rgb};

use super::{CastleApp, SubmitAiChat};
use crate::{
    theme::*,
    ui::{
        actions::{AiComposerEnter, AiPickerDown, AiPickerUp, AttachChatCurrentNote},
        text_input::Newline,
    },
};

const COMPOSER: &str = "CastleAiComposer > CastleTextInput";
const PICKER: &str = "CastleAiPicker > CastleTextInput";
const MAX_MATCHES: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalCommand {
    AttachCurrent,
    Search,
    Summarize,
    Clear,
}

const COMMANDS: &[(LocalCommand, &str, &str)] = &[
    (
        LocalCommand::AttachCurrent,
        "/attach-current",
        "Add the note you are reading",
    ),
    (LocalCommand::Search, "/search", "Find a note to add with @"),
    (
        LocalCommand::Summarize,
        "/summarize",
        "Prepare a summary prompt",
    ),
    (
        LocalCommand::Clear,
        "/clear",
        "Clear this local conversation",
    ),
];

#[derive(Clone)]
enum Choice {
    Note {
        id: String,
        title: String,
        location: String,
    },
    Command {
        command: LocalCommand,
        label: &'static str,
        description: &'static str,
    },
}

enum Query<'a> {
    Mention { at: usize, query: &'a str },
    Command(&'a str),
}

pub(in crate::ui) fn bind_composer_keys(cx: &mut App) {
    cx.bind_keys(composer_bindings());
}

fn composer_bindings() -> [KeyBinding; 6] {
    [
        KeyBinding::new("enter", AiComposerEnter, Some(COMPOSER)),
        KeyBinding::new("shift-enter", Newline, Some(COMPOSER)),
        KeyBinding::new("up", AiPickerUp, Some(PICKER)),
        KeyBinding::new("down", AiPickerDown, Some(PICKER)),
        KeyBinding::new("cmd-enter", AttachChatCurrentNote, Some(COMPOSER)),
        KeyBinding::new("ctrl-enter", AttachChatCurrentNote, Some(COMPOSER)),
    ]
}

fn query(draft: &str) -> Option<Query<'_>> {
    if let Some(at) = draft.rfind('@') {
        let query = &draft[at + 1..];
        if !query.contains(char::is_whitespace) {
            return Some(Query::Mention { at, query });
        }
    }
    draft
        .strip_prefix('/')
        .filter(|query| !query.contains(char::is_whitespace))
        .map(Query::Command)
}

fn named_command(text: &str) -> Option<(LocalCommand, String)> {
    let mut parts = text.split_whitespace();
    let first = parts.next()?;
    let (command, _, _) = COMMANDS.iter().find(|(_, label, _)| *label == first)?;
    Some((*command, parts.collect::<Vec<_>>().join(" ")))
}

fn note_score(note: &CatalogNote, query: &str) -> usize {
    if query.is_empty() {
        return 1;
    }
    let title = note.title.to_lowercase();
    let path = note.relative_path.to_lowercase();
    let section = format!("{} {}", note.section, note.section_label).to_lowercase();
    let searchable = format!("{title} {path} {section}");
    let mut cursor = 0;
    let mut score = 0;
    for character in query.chars() {
        let Some(next) = searchable[cursor..].find(character) else {
            return 0;
        };
        score += if next == 0 { 4 } else { 1 };
        cursor += next + character.len_utf8();
    }
    score
        + if title.starts_with(query) {
            100
        } else if path.starts_with(query) {
            60
        } else if section.starts_with(query) {
            40
        } else if searchable.contains(query) {
            20
        } else {
            0
        }
}

fn location(note: &CatalogNote) -> String {
    let path = note
        .relative_path
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent);
    let prefix = format!("{}/", note.section);
    let path = path.strip_prefix(&prefix).unwrap_or(path);
    if path.is_empty() {
        note.section_label.clone()
    } else {
        format!("{} / {}", note.section_label, path.replace('/', " / "))
    }
}

fn replace_mention(draft: &str, title: &str) -> String {
    match query(draft) {
        Some(Query::Mention { at, .. }) => format!("{}@{title} ", &draft[..at]),
        _ => draft.to_owned(),
    }
}

impl CastleApp {
    fn picker_choices(&self, query: &Query<'_>) -> Vec<Choice> {
        match query {
            Query::Command(query) => {
                let query = query.to_lowercase();
                COMMANDS
                    .iter()
                    .filter(|(_, label, description)| {
                        format!("{label} {description}")
                            .to_lowercase()
                            .contains(&query)
                    })
                    .map(|(command, label, description)| Choice::Command {
                        command: *command,
                        label,
                        description,
                    })
                    .collect()
            }
            Query::Mention { query, .. } => {
                let Some(library) = self.library_state.snapshot() else {
                    return Vec::new();
                };
                if self.ai_chat.attached.len() >= MAX_CHAT_SOURCES {
                    return Vec::new();
                }
                let query = query.to_lowercase();
                let attached = self
                    .ai_chat
                    .attached
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<HashSet<_>>();
                let mut matches = library
                    .notes
                    .iter()
                    .filter(|note| !attached.contains(note.id.as_str()))
                    .map(|note| (note_score(note, &query), note))
                    .filter(|(score, _)| *score > 0)
                    .collect::<Vec<_>>();
                matches.sort_by(|(left_score, left), (right_score, right)| {
                    right_score
                        .cmp(left_score)
                        .then_with(|| locale_compare(&left.title, &right.title))
                });
                matches
                    .into_iter()
                    .take(MAX_MATCHES)
                    .map(|(_, note)| Choice::Note {
                        id: note.id.clone(),
                        title: note.title.clone(),
                        location: location(note),
                    })
                    .collect()
            }
        }
    }

    fn selected_choice(&self, cx: &Context<Self>) -> Option<Choice> {
        let draft = self.ai_chat.draft.read(cx).text();
        let choices = self.picker_choices(&query(draft)?);
        choices
            .get(
                self.ai_chat
                    .picker_index
                    .min(choices.len().saturating_sub(1)),
            )
            .cloned()
    }

    fn step_ai_picker(&mut self, forward: bool, cx: &mut Context<Self>) {
        let draft = self.ai_chat.draft.read(cx).text();
        let Some(query) = query(draft) else { return };
        let count = self.picker_choices(&query).len();
        if count == 0 {
            return;
        }
        let current = self.ai_chat.picker_index.min(count - 1);
        self.ai_chat.picker_index = if forward {
            (current + 1) % count
        } else {
            current.checked_sub(1).unwrap_or(count - 1)
        };
        self.ai_chat
            .picker_scroll
            .scroll_to_item(self.ai_chat.picker_index);
        cx.notify();
    }

    fn choose_ai_item(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::Command { command, .. } => self.run_local_chat_command(command, "", window, cx),
            Choice::Note { id, title, .. } => {
                let draft = self.ai_chat.draft.read(cx).text();
                let replacement = replace_mention(draft, &title);
                self.attach_chat_note(id, title);
                self.set_chat_draft(replacement, window, cx);
            }
        }
    }

    pub(super) fn attach_chat_note(&mut self, id: String, title: String) {
        let attached = &mut self.ai_chat.attached;
        if attached.len() < MAX_CHAT_SOURCES
            && !attached.iter().any(|(existing, _)| existing == &id)
        {
            attached.push((id, title));
        }
    }

    fn attach_current_chat_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let crate::route::Route::Note(id) = self.chat_context_route()
            && let Some(library) = self.library_state.snapshot()
            && let Some(note) = library.note_by_id(id)
        {
            let id = note.id.clone();
            let title = note.title.clone();
            let replacement = replace_mention(self.ai_chat.draft.read(cx).text(), &title);
            self.attach_chat_note(id, title);
            self.set_chat_draft(replacement, window, cx);
        }
    }

    fn set_chat_draft(
        &mut self,
        draft: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai_chat
            .draft
            .update(cx, |input, cx| input.set_text_at_end(draft, cx));
        window.focus(&self.ai_chat.draft.focus_handle(cx), cx);
        cx.notify();
    }

    fn run_local_chat_command(
        &mut self,
        command: LocalCommand,
        argument: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            LocalCommand::AttachCurrent => {
                self.attach_current_chat_note(window, cx);
                self.set_chat_draft("", window, cx);
            }
            LocalCommand::Search => self.set_chat_draft(format!("@{argument}"), window, cx),
            LocalCommand::Summarize => {
                self.set_chat_draft("Summarize the selected notes.", window, cx)
            }
            LocalCommand::Clear => {
                self.ai_chat.clear_conversation();
                self.ai_chat.attached.clear();
                self.ai_chat.reset_scope();
                self.set_chat_draft("", window, cx);
            }
        }
    }

    pub(super) fn try_local_chat_command(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((command, argument)) = named_command(text) {
            self.run_local_chat_command(command, &argument, window, cx);
            true
        } else {
            false
        }
    }

    pub(in crate::ui) fn dismiss_ai_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.chat_visible() || !self.ai_chat.composing() {
            return false;
        }
        let draft = self.ai_chat.draft.read(cx).text();
        let replacement = match query(draft) {
            Some(Query::Mention { at, .. }) => draft[..at].to_owned(),
            Some(Query::Command(_)) => String::new(),
            None => return false,
        };
        self.set_chat_draft(replacement, window, cx);
        true
    }

    pub(super) fn render_ai_composer(&self, cx: &mut Context<Self>) -> Div {
        let draft = self.ai_chat.draft.read(cx).text();
        let query = query(draft);
        let choices = query
            .as_ref()
            .map(|query| self.picker_choices(query))
            .unwrap_or_default();
        let selected = self
            .ai_chat
            .picker_index
            .min(choices.len().saturating_sub(1));
        div()
            .key_context(if choices.is_empty() {
                "CastleAiComposer"
            } else {
                "CastleAiComposer CastleAiPicker"
            })
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .on_action(cx.listener(|this, _: &AiComposerEnter, window, cx| {
                cx.stop_propagation();
                if let Some(choice) = this.selected_choice(cx) {
                    this.choose_ai_item(choice, window, cx);
                } else {
                    this.start_ai_chat(&SubmitAiChat, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AiPickerUp, _, cx| {
                cx.stop_propagation();
                this.step_ai_picker(false, cx);
            }))
            .on_action(cx.listener(|this, _: &AiPickerDown, _, cx| {
                cx.stop_propagation();
                this.step_ai_picker(true, cx);
            }))
            .on_action(cx.listener(|this, _: &AttachChatCurrentNote, window, cx| {
                cx.stop_propagation();
                this.attach_current_chat_note(window, cx);
            }))
            .when_some(query, |composer, query| {
                let empty = match query {
                    Query::Command(_) => "No matching commands.",
                    Query::Mention { .. } if self.ai_chat.attached.len() >= MAX_CHAT_SOURCES => {
                        "The attachment limit has been reached."
                    }
                    Query::Mention { .. } => "No matching unselected notes.",
                };
                composer.child(
                    div()
                        .id("ai-composer-picker")
                        .track_scroll(&self.ai_chat.picker_scroll)
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(PANEL))
                        .when(choices.is_empty(), |picker| {
                            picker.child(div().p_2().text_xs().text_color(rgb(MUTED)).child(empty))
                        })
                        .children(choices.into_iter().enumerate().map(|(index, choice)| {
                            let (caption, detail) = match &choice {
                                Choice::Note {
                                    title, location, ..
                                } => (title.as_str(), location.as_str()),
                                Choice::Command {
                                    label, description, ..
                                } => (*label, *description),
                            };
                            div()
                                .id(("ai-picker-item", index))
                                .tab_index(0)
                                .cursor_pointer()
                                .flex()
                                .flex_col()
                                .flex_none()
                                .px_2()
                                .py_1()
                                .text_sm()
                                .when(index == selected, |item| item.bg(rgb(ACTIVE)))
                                .hover(|item| item.bg(rgb(HOVER)))
                                .focus(|item| item.bg(rgb(ACTIVE)))
                                .child(caption.to_owned())
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(detail.to_owned()),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose_ai_item(choice.clone(), window, cx)
                                }))
                        })),
                )
            })
            .child(
                div()
                    .h(px(76.))
                    .flex_none()
                    .child(self.ai_chat.draft.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text_input::Up;
    use gpui::{KeyContext, Keymap, Keystroke};

    #[test]
    fn parses_unicode_mentions_and_only_replaces_the_last_suffix() {
        assert!(matches!(
            query("Review @plan and @żół"),
            Some(Query::Mention {
                query: "żół", ..
            })
        ));
        assert_eq!(
            replace_mention("Review @plan and @żół", "Żółta idea"),
            "Review @plan and @Żółta idea "
        );
        assert!(query("Review @plan tomorrow").is_none());
        assert!(matches!(query("/su"), Some(Query::Command("su"))));
        assert!(named_command("/summarize").is_some());
        assert_eq!(named_command("/search   roadmap").unwrap().1, "roadmap");
        assert!(named_command("/unknown").is_none());
    }

    #[test]
    fn picker_navigation_takes_precedence_only_inside_chat() {
        let mut keymap = Keymap::new(vec![
            KeyBinding::new("enter", Newline, Some("CastleTextInput")),
            KeyBinding::new("up", Up, Some("CastleTextInput")),
        ]);
        keymap.add_bindings(composer_bindings());
        let input = KeyContext::parse("CastleTextInput").unwrap();
        let plain_composer = KeyContext::parse("CastleAiComposer").unwrap();
        let picker = KeyContext::parse("CastleAiComposer CastleAiPicker").unwrap();
        let keys = |stroke: &'static str, contexts: &[KeyContext]| {
            keymap
                .bindings_for_input(&[Keystroke::parse(stroke).unwrap()], contexts)
                .0
        };
        assert!(
            keys("enter", std::slice::from_ref(&input))[0]
                .action()
                .as_any()
                .is::<Newline>()
        );
        assert!(
            keys("enter", &[plain_composer.clone(), input.clone()])[0]
                .action()
                .as_any()
                .is::<AiComposerEnter>()
        );
        assert!(
            keys("up", &[plain_composer, input.clone()])[0]
                .action()
                .as_any()
                .is::<Up>()
        );
        assert!(
            keys("up", &[picker, input])[0]
                .action()
                .as_any()
                .is::<AiPickerUp>()
        );
    }
}
