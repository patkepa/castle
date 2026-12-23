//! The bar above a note, when its file needs a decision.

use gpui::{AnyElement, Context, Role, SharedString, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
};

use super::saving::Phase;
use crate::{theme::*, ui::CastleApp};

/// What the bar offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    TryAgain,
    SaveAnyway,
    KeepMine,
    UseTheirs,
    KeepBoth,
    SaveAsNew,
    Discard,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Self::TryAgain => "Try again",
            Self::SaveAnyway => "Save anyway",
            Self::KeepMine => "Keep mine",
            Self::UseTheirs => "Use the other version",
            Self::KeepBoth => "Keep both",
            Self::SaveAsNew => "Save as a new note",
            Self::Discard => "Discard",
        }
    }
}

fn question(phase: &Phase) -> Option<(SharedString, &'static [Choice])> {
    Some(match phase {
        Phase::Quiet => return None,
        Phase::Failed(reason) => (
            format!("This note is not saved. {reason}").into(),
            &[Choice::TryAgain],
        ),
        Phase::Unfaithful => (
            "Saved like this, the note would look different the next time it is opened. \
             It is not saved yet."
                .into(),
            &[Choice::SaveAnyway],
        ),
        Phase::Changed(_) => (
            "This note was changed somewhere else while you were editing it.".into(),
            &[Choice::KeepMine, Choice::UseTheirs, Choice::KeepBoth],
        ),
        Phase::Deleted => (
            "This note was deleted somewhere else. Your version is only here.".into(),
            &[Choice::SaveAsNew, Choice::Discard],
        ),
    })
}

impl CastleApp {
    pub(super) fn render_note_bar(
        &self,
        phase: &Phase,
        problem: Option<&str>,
        is_busy: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (question, choices) = question(phase)?;
        let text = match problem {
            Some(problem) => format!("{question} {problem}").into(),
            None => question,
        };
        let buttons = choices.iter().enumerate().map(|(index, choice)| {
            let choice = *choice;
            let button = Button::new(choice.label())
                .small()
                .label(choice.label())
                .disabled(is_busy)
                .on_click(cx.listener(move |app, _, _, cx| app.choose_for_note(choice, cx)));
            div()
                .debug_selector(move || choice.label().into())
                .child(if index == 0 { button.primary() } else { button })
        });
        let bar = div()
            .id("note-bar")
            .role(Role::Alert)
            .aria_label(text.clone())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px(self.metrics().reader_inset_x)
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .text_sm()
            .text_color(rgb(TEXT))
            .child(div().flex_1().min_w(px(240.)).child(text))
            .children(buttons.collect::<Vec<_>>());
        Some(bar.into_any_element())
    }
}
