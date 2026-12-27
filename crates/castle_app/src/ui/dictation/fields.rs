//! GPUI keeps the platform input handler private. Observe each editor type once
//! and keep weak handles only. No per-form wiring or simulated keystrokes.
use std::{collections::HashMap, ops::Range, rc::Rc};

use gpui::{
    App, Context, EntityId, EntityInputHandler, FocusHandle, Focusable, Global, WeakFocusHandle,
    Window,
};
use gpui_kit::base::input::{
    EditorState, InputBaseState, InputModeKind, InputState, Rope, TextareaState,
};

use super::super::{note_editor::NoteEditor, text_input::TextInput};

/// Add the missing word boundary on either side of a spoken phrase. Preserve
/// exact replacements, code, and languages that do not use spaces between words.
pub(in crate::ui) fn at_caret(text: &str, before: &str, after: &str) -> String {
    let word = |c: char| c.is_alphanumeric() && (c as u32) < 0x3000;
    let left = before.ends_with(word) || before.ends_with(['.', ',', '?', '!', ':', ';']);
    let mut phrase = String::new();
    if left && text.starts_with(word) {
        phrase.push(' ');
    }
    phrase.push_str(text);
    if after.starts_with(word)
        && (text.ends_with(word) || text.ends_with(['.', ',', '?', '!', ':', ';']))
    {
        phrase.push(' ');
    }
    phrase
}

pub(in crate::ui) trait Field:
    EntityInputHandler + Focusable + Sized + 'static
{
    type Anchor: PartialEq;

    /// A snapshot of the selection and document. None for protected fields.
    fn anchor(&self) -> Option<Self::Anchor>;

    fn sensitive(&self) -> bool {
        false
    }

    fn insert_dictation(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, text, window, cx);
    }
}

impl<M: InputModeKind> Field for InputBaseState<M> {
    type Anchor = (Rope, Vec<(Range<usize>, bool)>);

    fn sensitive(&self) -> bool {
        self.presentation().is_masked()
    }

    fn anchor(&self) -> Option<Self::Anchor> {
        (self.is_editable() && !self.sensitive()).then(|| (self.text().clone(), self.selections()))
    }

    fn insert_dictation(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let spaced;
        let text = if !self.is_code_editor()
            && self.selected_range().is_empty()
            && self.selections().len() == 1
        {
            let value = self.value();
            let (before, after) = value.split_at(self.cursor());
            spaced = at_caret(text, before, after);
            &spaced
        } else {
            text
        };
        self.begin_undo_group();
        self.replace_text_in_range(None, text, window, cx);
        self.end_undo_group();
    }
}

pub(super) type Commit = Box<dyn FnOnce(&str, &mut Window, &mut App) -> bool>;
type Capture = Rc<dyn Fn(&mut Window, &mut App) -> Option<Commit>>;

#[derive(Default)]
struct Fields(HashMap<EntityId, (WeakFocusHandle, Capture)>);
impl Global for Fields {}

pub(super) fn install(cx: &mut App) {
    if cx.has_global::<Fields>() {
        return;
    }
    cx.set_global(Fields::default());
    register::<TextInput>(cx);
    register::<NoteEditor>(cx);
    register::<InputState>(cx);
    register::<TextareaState>(cx);
    register::<EditorState>(cx);
}

fn register<T: Field>(cx: &App) {
    cx.observe_new::<T>(|field, _, cx| {
        // Revealing a password later must not make it a dictation target.
        if field.sensitive() {
            return;
        }
        let handle = field.focus_handle(cx).downgrade();
        let id = cx.entity_id();
        let entity = cx.weak_entity();
        let capture: Capture = Rc::new(move |window, cx| {
            let anchor = entity
                .update(cx, |field, cx| {
                    if field.marked_text_range(window, cx).is_some() {
                        return None;
                    }
                    field.anchor()
                })
                .ok()??;
            let entity = entity.clone();
            Some(Box::new(move |text, window, cx| {
                entity
                    .update(cx, |field, cx| {
                        if !field.focus_handle(cx).is_focused(window)
                            || field.marked_text_range(window, cx).is_some()
                            || field.anchor().as_ref() != Some(&anchor)
                        {
                            return false;
                        }
                        field.insert_dictation(text, window, cx);
                        true
                    })
                    .unwrap_or(false)
            }))
        });
        cx.global_mut::<Fields>().0.insert(id, (handle, capture));
        cx.on_release(move |_, cx| {
            cx.global_mut::<Fields>().0.remove(&id);
        })
        .detach();
    })
    .detach();
}

pub(super) fn capture(handle: &FocusHandle, window: &mut Window, cx: &mut App) -> Option<Commit> {
    let capture = cx
        .try_global::<Fields>()?
        .0
        .values()
        .find(|(focus, _)| focus == handle)?
        .1
        .clone();
    capture(window, cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::TextInputKind;
    use gpui::{AppContext, TestAppContext};

    #[test]
    fn dictation_spaces_words_without_separating_punctuation() {
        assert_eq!(at_caret("Next.", "Done.", "Later"), " Next. ");
        assert_eq!(at_caret("żółć", "word ", "."), "żółć");
        assert_eq!(at_caret("次", "前", "後"), "次");
    }

    #[gpui::test]
    fn dictation_checks_focus_selection_and_content_before_inserting(cx: &mut TestAppContext) {
        cx.update(install);
        let (input, cx) = cx.add_window_view(|_, cx| TextInput::new(cx, TextInputKind::Search, ""));
        cx.update(|window, cx| {
            let focus = input.focus_handle(cx);
            focus.focus(window, cx);
            input.update(cx, |field, cx| field.set_text("😀abc", cx));
            let stale = capture(&focus, window, cx).unwrap();
            input.update(cx, |field, cx| {
                field.set_selected_text_range(2..5, window, cx)
            });
            assert!(!stale("no", window, cx));
            let stale = capture(&focus, window, cx).unwrap();
            input.update(cx, |field, cx| {
                field.set_text("😀def", cx);
                field.set_selected_text_range(2..5, window, cx);
            });
            assert!(!stale("no", window, cx));
            let stale = capture(&focus, window, cx).unwrap();
            let other = cx.focus_handle();
            other.focus(window, cx);
            assert!(!stale("no", window, cx));
            focus.focus(window, cx);
            let commit = capture(&focus, window, cx).unwrap();
            assert!(commit("A\nB", window, cx));
            assert_eq!(input.read(cx).text(), "😀A B");
            input.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "に", None, window, cx)
            });
            assert!(capture(&focus, window, cx).is_none());
        });
    }

    #[gpui::test]
    fn dictation_skips_credentials_and_locked_inputs(cx: &mut TestAppContext) {
        cx.update(crate::theme::init_kit);
        cx.update(install);
        let (ticket, cx) = cx.add_window_view(|_, cx| {
            TextInput::new(cx, TextInputKind::FormField("cloud-invitation"), "")
        });
        let (secret, locked, plain) = cx.update(|window, cx| {
            (
                cx.new(|cx| InputState::new(window, cx).masked(true)),
                cx.new(|cx| InputState::new(window, cx)),
                cx.new(|cx| InputState::new(window, cx)),
            )
        });
        cx.update(|window, cx| {
            locked.update(cx, |field, cx| field.set_readonly(true, cx));
            for focus in [
                ticket.focus_handle(cx),
                secret.focus_handle(cx),
                locked.focus_handle(cx),
            ] {
                focus.focus(window, cx);
                assert!(capture(&focus, window, cx).is_none());
            }
            let focus = plain.focus_handle(cx);
            focus.focus(window, cx);
            let commit = capture(&focus, window, cx).unwrap();
            assert!(commit("Warszawa", window, cx));
            assert_eq!(plain.read(cx).value().as_ref(), "Warszawa");
        });
    }
}
