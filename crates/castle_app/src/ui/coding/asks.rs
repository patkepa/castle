//! What an agent asks before it goes on. It takes the message box's place, and
//! each answer is a stone.
use gpui::{
    Context, Div, Focusable, SharedString, Window, div, prelude::*, px, relative, rgb, rgba,
};
use gpui_kit::component::{Disableable, button::Button, input::Textarea};

use super::{
    Action, Activity, Approval, CastleApp, Thread,
    composer::{FIELD_INSET, tool},
    patch,
    transcript::code,
    view::{caption, chat_text, column, row},
};
use crate::{
    theme::*,
    ui::{
        brick::{INK, Place},
        controls::{TINT, primary_action, stone_button, words},
    },
};

/// How much brighter an answer is than other stones.
const ANSWER: f32 = 12.;

impl CastleApp {
    /// One of the answers, side by side. Return gives the one with the white.
    fn code_pick(
        &self,
        id: &'static str,
        label: &'static str,
        main: bool,
        cx: &Context<Self>,
        set_up: impl FnOnce(Button) -> Button,
    ) -> Div {
        let place = main.then(|| Place::Choice(id.into()));
        let on_white = place.as_ref().is_some_and(|place| self.brick.is_on(place));
        let button = stone_button(id, cx)
            .debug_selector(move || id.into())
            .w_full()
            .accessibility_label(label)
            .child(words(label).text_color(rgb(if on_white { INK } else { TEXT })));
        div()
            .relative()
            .flex_1()
            .min_w(px(88.))
            .h(px(46.))
            .child(self.brick.stone(place).base(ANSWER))
            .child(set_up(button))
    }

    pub(super) fn code_approval(
        &self,
        thread: &Thread,
        approval: &Approval,
        (inset, in_corner): (f32, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let key = thread.key();
        let request = approval.request;
        let interrupted = thread.interrupted_draft(cx);
        let choose = |decision| {
            cx.listener(move |this, _, window, cx| {
                match decision {
                    Some(allow) => this.decide_code(key, request, allow),
                    None => this.stop_code(key, window, cx),
                }
                // A keyboard choice moved focus onto the button. Hand it back
                // to the page so sync_focus can restore the interrupted draft.
                let thread = this.coding.current();
                if interrupted
                    && thread.key() == key
                    && thread.page_focus.contains_focused(window, cx)
                {
                    window.focus(&thread.page_focus, cx);
                }
                cx.notify();
            })
        };
        let stopping = thread.activity == Activity::Stopping;
        let answers = row()
            .flex_none()
            .gap(px(crate::ui::brick::GAP))
            .mt(px(8.))
            .child(self.code_pick("code-stop", "Stop", false, cx, |button| {
                button.disabled(stopping).on_click(choose(None))
            }))
            .child(
                self.code_pick("code-decline", "Decline", false, cx, |button| {
                    button.on_click(choose(Some(false)))
                }),
            )
            .child(
                self.code_pick("code-allow", "Allow once", !interrupted, cx, |button| {
                    button.on_click(choose(Some(true)))
                }),
            );
        let contents = column()
            .pt(px(20.))
            .pb(px(20.))
            .child(
                div()
                    .flex_none()
                    .map(chat_text)
                    .text_color(rgb(WAITING))
                    .child(approval.title),
            )
            .child(caption("This may allow access outside the workspace sandbox.").flex_none())
            .child(
                div()
                    .id(("code-approval", request))
                    .mt(px(4.))
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(if approval.diff {
                        patch::view("approval-patch", &approval.detail, true)
                    } else {
                        code(&approval.detail)
                    }),
            )
            .when(interrupted, |contents| {
                contents.child(
                    caption("Your draft will return after you choose. Use Tab to select a button.")
                        .debug_selector(|| "code-approval-draft".into())
                        .mt(px(8.))
                        .flex_none(),
                )
            })
            .child(answers);
        // As tall as the request, up to a point. The conversation keeps the rest.
        self.code_foot(inset, in_corner, contents)
            .max_h(relative(0.6))
    }

    pub(super) fn code_questions(
        &self,
        t: &Thread,
        (inset, in_corner): (f32, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let q = &t.questions[0];
        let request = q.request;
        let key = t.key();
        let i = q.answers.len();
        let Some(question) = q.questions.get(i) else {
            let sending = column().py(px(20.)).child(caption("Sending answers…"));
            return self.code_foot(inset, in_corner, sending);
        };
        let several = q.questions.len() > 1;
        let mut answers = column()
            .id(("code-questions", request))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .gap(px(crate::ui::brick::GAP))
            .children(
                several.then(|| caption(format!("Question {} of {}", i + 1, q.questions.len()))),
            )
            .child(
                div()
                    .pb(px(14.))
                    .map(chat_text)
                    .text_color(rgb(WAITING))
                    .child(question.text.clone()),
            );
        for (j, (label, description)) in question.options.iter().enumerate() {
            let value = label.clone();
            answers = answers.child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .child(self.brick.stone(None).base(ANSWER))
                    .child(
                        stone_button(("code-answer", j), cx)
                            .debug_selector(move || format!("code-question-option-{j}"))
                            .h_auto()
                            .min_h(px(46.))
                            .w_full()
                            .py(px(10.))
                            .accessibility_label(label.clone())
                            .when(j < 9, |button| {
                                button.child(
                                    caption((j + 1).to_string())
                                        .figures()
                                        .flex_none()
                                        .mr(px(10.)),
                                )
                            })
                            .child(answer(label.clone(), description.clone()))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.answer_code((key, request, i), Some(value.clone()), window, cx)
                            })),
                    ),
            );
        }
        let cursor = self.brick.cursor(&t.answer, 19., window, cx);
        let field = Textarea::new(&t.answer)
            .aria_label("Your answer")
            .appearance(false)
            .bordered(false)
            .w_full()
            .p_0()
            .text_size(px(14.))
            .line_height(px(22.));
        let field = div()
            .flex_none()
            .px(px(18. - FIELD_INSET))
            .py(px(6.))
            .rounded(px(5.))
            .bg(rgba(TINT))
            .child(div().relative().w_full().child(field).children(cursor));
        let contents = column()
            .pt(px(20.))
            .pb(px(12.))
            .child(answers)
            .child(
                caption(if t.answer.focus_handle(cx).is_focused(window) {
                    "⌘ Return or Ctrl Return to send"
                } else {
                    "0  Write your own answer"
                })
                .py(px(6.)),
            )
            .child(field)
            .child(
                row()
                    .flex_none()
                    .child(
                        tool("code-stop")
                            .debug_selector(|| "code-stop".into())
                            .ml(px(-8.))
                            .label("Stop")
                            .tooltip("Stop (⌘.)")
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.stop_code(key, window, cx)
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        tool("code-skip")
                            .debug_selector(|| "code-skip".into())
                            .label("Skip")
                            .on_click(cx.listener(move |app, _, _, _| {
                                app.coding.send(Action::Answer {
                                    key,
                                    request,
                                    answers: vec![],
                                });
                            })),
                    )
                    .child(
                        primary_action("code-answer-send", "Answer", cx)
                            .disabled(t.answer.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.answer_code((key, request, i), None, window, cx)
                            })),
                    ),
            );
        self.code_foot(inset, in_corner, contents)
            .max_h(relative(0.75))
    }
}

/// An answer with what it would mean below it.
fn answer(label: impl Into<SharedString>, description: String) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .whitespace_normal()
        .child(words(label).text_color(rgb(TEXT)))
        .children((!description.is_empty()).then(|| {
            div()
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(rgb(MUTED))
                .child(description)
        }))
}
