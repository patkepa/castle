//! Comments on a diff. They wait in the composer, like attachments, and go out
//! as text with the next message.
use super::*;
use super::{
    transcript::code,
    view::{caption, column, row},
};
use crate::{
    theme::*,
    ui::{
        controls::{button, toolbar_button},
        icons::icon,
    },
};
use gpui::{App, Bounds, Div, FocusHandle, Pixels, div, rgb};
use gpui_kit::component::{
    button::Button,
    input::{Enter, Textarea},
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, PartialEq)]
pub(super) struct Target {
    pub path: String,
    /// The hunk's header, without the leading `@@`. None is the whole file.
    pub hunk: Option<String>,
}

#[derive(Clone)]
pub(super) struct Comment {
    pub target: Target,
    pub text: String,
}

struct Editor {
    target: Target,
    /// The saved comment being changed. None is a new one.
    index: Option<usize>,
}

pub(super) struct Review {
    pub comments: Vec<Comment>,
    pub scroll: ScrollHandle,
    editor: Option<Editor>,
    /// Set until the opened editor has been scrolled into view.
    reveal: Rc<Cell<bool>>,
    input: Entity<TextareaState>,
}

/// The new side of a header such as `-12,7 +12,9 @@ fn main()`.
fn lines(header: &str) -> Option<String> {
    let range = header.split(' ').find_map(|part| part.strip_prefix('+'))?;
    let (start, count) = range.split_once(',').unwrap_or((range, "1"));
    let (start, count): (usize, usize) = (start.parse().ok()?, count.parse().ok()?);
    Some(match count {
        0 => format!("after line {start}"),
        1 => format!("line {start}"),
        _ => format!("lines {start}–{}", start + count - 1),
    })
}

/// Scrolls just far enough to show `children` with their padding.
fn show(scroll: &ScrollHandle, children: &[Bounds<Pixels>]) {
    let (Some(first), Some(last)) = (children.first(), children.last()) else {
        return;
    };
    let view = scroll.bounds();
    let below = last.bottom() + px(12.) - view.bottom();
    let above = first.top() - px(12.) - view.top();
    let mut offset = scroll.offset();
    offset.y -= below.max(px(0.)).min(above);
    if above < px(0.) || below > px(0.) {
        scroll.set_offset(offset);
    }
}

impl Target {
    pub(super) fn lines(&self) -> Option<String> {
        self.hunk.as_deref().and_then(lines)
    }

    fn label(&self) -> String {
        match self.lines() {
            Some(lines) => format!("{}, {lines}", self.path),
            None => self.path.clone(),
        }
    }

    fn short_label(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        match self.lines() {
            Some(lines) => format!("{name}, {lines}"),
            None => name.to_owned(),
        }
    }
}

impl Review {
    pub(super) fn new(window: &mut Window, cx: &mut Context<CastleApp>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("What should change here?")
        });
        cx.subscribe(&input, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                app.coding.dirty = true;
            }
            cx.notify();
        })
        .detach();
        Self {
            comments: vec![],
            scroll: ScrollHandle::new(),
            editor: None,
            reveal: Default::default(),
            input,
        }
    }

    fn typed(&self, cx: &App) -> Option<(&Editor, String)> {
        let text = self.input.read(cx).value().trim().to_owned();
        Some((self.editor.as_ref()?, text)).filter(|(_, text)| !text.is_empty())
    }

    /// Saved comments along with the one still being typed.
    fn pending(&self, cx: &App) -> Vec<Comment> {
        let mut comments = self.comments.clone();
        if let Some((editor, text)) = self.typed(cx) {
            match editor.index {
                Some(index) => comments[index].text = text,
                None => comments.push(Comment {
                    target: editor.target.clone(),
                    text,
                }),
            }
        }
        comments
    }

    pub(super) fn is_empty(&self, cx: &App) -> bool {
        self.comments.is_empty() && self.typed(cx).is_none()
    }

    /// Keeps what was typed. An emptied comment goes back to its saved text.
    fn save(&mut self, cx: &App) {
        self.comments = self.pending(cx);
        self.editor = None;
    }

    /// Out of sight, a comment being typed becomes a chip like the others.
    pub(super) fn settle(
        &mut self,
        panel: Panel,
        page: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if panel == Panel::Changes || self.editor.is_none() {
            return;
        }
        self.save(cx);
        if self.input.focus_handle(cx).is_focused(window) {
            window.focus(page, cx);
        }
    }

    pub(super) fn clear(&mut self) {
        self.comments.clear();
        self.editor = None;
    }

    fn editing(&self, target: &Target) -> bool {
        self.editor.as_ref().is_some_and(|e| e.target == *target)
    }
}

impl Thread {
    /// The next message as Codex will read it, with any comments below the note.
    pub(super) fn message_text(&self, cx: &App) -> String {
        let mut text = self.draft.read(cx).value().trim().to_owned();
        let comments = self.review.pending(cx);
        if !comments.is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str("Review comments");
        }
        for comment in comments {
            text.push_str(&format!("\n\n{}\n{}", comment.target.label(), comment.text));
        }
        text
    }
}

impl CastleApp {
    pub(super) fn comment_on(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let review = &self.coding.current().review;
        if review.editing(&target) {
            window.focus(&review.input.focus_handle(cx), cx);
        } else {
            self.open_comment(target, None, window, cx);
        }
    }

    fn open_comment(
        &mut self,
        target: Target,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let review = &mut self.coding.current_mut().review;
        review.save(cx);
        let text = index.map_or_else(String::new, |i| review.comments[i].text.clone());
        review.editor = Some(Editor { target, index });
        review.reveal.set(true);
        review.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
        });
        window.focus(&review.input.focus_handle(cx), cx);
        cx.notify();
    }

    /// Reopens a saved comment, along with the file it belongs to.
    fn edit_comment(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.coding.current_mut();
        let Some(comment) = t.review.comments.get(index) else {
            return;
        };
        let target = comment.target.clone();
        t.panel = Panel::Changes;
        if t.repo.preview_path() != Some(target.path.as_str()) {
            let changed = t.repo.changed(&target.path);
            self.preview_code(target.path.clone(), changed, None, cx);
        }
        self.open_comment(target, Some(index), window, cx);
    }

    fn save_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.coding.current_mut().review.save(cx);
        self.leave_comment(window, cx);
    }

    fn delete_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let review = &mut self.coding.current_mut().review;
        if let Some(index) = review.editor.take().and_then(|e| e.index) {
            review.comments.remove(index);
        }
        self.leave_comment(window, cx);
    }

    pub(super) fn cancel_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.coding.current_mut().review.editor = None;
        self.leave_comment(window, cx);
    }

    /// Abandons a comment only when Escape was pressed in it.
    pub(super) fn escape_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let threads = &self.coding.threads;
        let typing = threads.get(self.coding.selected).is_some_and(|t| {
            t.review.editor.is_some() && t.review.input.focus_handle(cx).is_focused(window)
        });
        if typing {
            self.cancel_comment(window, cx);
        }
        typing
    }

    // Focus the page rather than the composer, so that a second Return cannot
    // send the review before it is finished.
    fn leave_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.coding.current().page_focus, cx);
        self.coding.dirty = true;
        cx.notify();
    }

    pub(super) fn code_comment_chips(&self, t: &Thread, cx: &mut Context<Self>) -> Vec<Button> {
        let chip = |(i, comment): (usize, &Comment)| {
            let label = comment.target.short_label();
            toolbar_button(("code-comment-chip", i))
                .debug_selector(move || format!("code-comment-chip-{i}"))
                .max_w(px(210.))
                .bg(rgb(ACTIVE))
                .accessibility_label(format!("Edit comment on {label}"))
                .tooltip(comment.text.clone())
                .child(icon("chat", 14, MUTED))
                .child(div().min_w_0().truncate().text_xs().child(label))
                .on_click(cx.listener(move |app, _, window, cx| app.edit_comment(i, window, cx)))
        };
        t.review.comments.iter().enumerate().map(chip).collect()
    }

    /// Comments on `target`, and the editor when it is open there.
    pub(super) fn code_comments(
        &self,
        t: &Thread,
        target: &Target,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let mut views = self.comment_boxes(t, false, |other| other == target, cx);
        if t.review.editing(target) {
            views.extend(self.comment_editor(t, cx));
        }
        views
    }

    /// Comments the open view has no place for, such as those on lines that
    /// have changed since. `shown` holds the targets with a place of their own.
    pub(super) fn loose_comments(
        &self,
        t: &Thread,
        shown: &[Target],
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let path = t.repo.preview_path();
        let mut views = self.comment_boxes(
            t,
            true,
            |target| Some(target.path.as_str()) == path && !shown.contains(target),
            cx,
        );
        if !shown.iter().any(|target| t.review.editing(target)) {
            views.extend(self.comment_editor(t, cx));
        }
        views
    }

    fn comment_boxes(
        &self,
        t: &Thread,
        lines: bool,
        keep: impl Fn(&Target) -> bool,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let editing = t.review.editor.as_ref().and_then(|e| e.index);
        let mut views = vec![];
        for (i, comment) in t.review.comments.iter().enumerate() {
            if editing == Some(i) || !keep(&comment.target) {
                continue;
            }
            views.push(
                row()
                    .items_start()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(ACTIVE))
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .when(lines, |c| {
                                c.child(caption(comment.target.lines().unwrap_or("File".into())))
                            })
                            .child(div().text_sm().child(comment.text.clone())),
                    )
                    .child(
                        toolbar_button(("code-comment-edit", i))
                            .label("Edit")
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.edit_comment(i, window, cx)
                            })),
                    ),
            );
        }
        views
    }

    fn comment_editor(&self, t: &Thread, cx: &mut Context<Self>) -> Option<Div> {
        let editor = t.review.editor.as_ref()?;
        let label = editor.target.label();
        // A diff that is still loading would move the editor again.
        let reveal = t.repo.preview_path().is_some().then(|| {
            let (pending, scroll) = (t.review.reveal.clone(), t.review.scroll.clone());
            move |children: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
                if !pending.take() {
                    return;
                }
                let scroll = scroll.clone();
                window.defer(cx, move |window, _| {
                    show(&scroll, &children);
                    window.refresh();
                });
            }
        });
        Some(
            column()
                .when_some(reveal, |c, reveal| c.on_children_prepainted(reveal))
                .debug_selector(|| "code-comment-editor".into())
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(ACCENT))
                .bg(rgb(PANEL))
                .key_context("CastleTextInput")
                .on_action(cx.listener(|app, _: &Enter, window, cx| {
                    cx.stop_propagation();
                    app.save_comment(window, cx);
                }))
                .child(caption(label.clone()).truncate())
                .child(
                    Textarea::new(&t.review.input)
                        .aria_label(format!("Comment on {label}"))
                        .accessibility_id("code-comment-input")
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .text_sm(),
                )
                .child(
                    row()
                        .gap_1()
                        .when(editor.index.is_some(), |r| {
                            r.child(button("code-comment-delete", "Delete").on_click(
                                cx.listener(|app, _, window, cx| app.delete_comment(window, cx)),
                            ))
                        })
                        .child(div().flex_1())
                        .child(
                            button("code-comment-cancel", "Cancel").on_click(cx.listener(
                                |app, _, window, cx| {
                                    app.cancel_comment(window, cx);
                                },
                            )),
                        )
                        .child(
                            button("code-comment-save", "Add comment")
                                .bg(rgb(ACTIVE))
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.save_comment(window, cx)),
                                ),
                        ),
                ),
        )
    }

    /// A diff split into hunks, each with its comments beneath the header.
    pub(super) fn code_diff(
        &self,
        t: &Thread,
        path: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut hunks = text.split("\n@@ ");
        let preamble = hunks.next().unwrap_or_default();
        let hunks: Vec<_> = hunks
            .map(|hunk| {
                let target = Target {
                    path: path.to_owned(),
                    hunk: Some(hunk.lines().next().unwrap_or_default().to_owned()),
                };
                (target, hunk)
            })
            .collect();
        let shown: Vec<_> = hunks.iter().map(|(target, _)| target.clone()).collect();
        let mut view = column()
            .children(self.loose_comments(t, &shown, cx))
            .child(code(preamble, true));
        for (i, (target, hunk)) in hunks.into_iter().enumerate() {
            let i = i + 1;
            let lines = target.lines().unwrap_or_default();
            let comments = self.code_comments(t, &target, cx);
            view = view
                .child(
                    row().mt_2().child(caption(lines.clone()).flex_1()).child(
                        toolbar_button(("code-hunk", i))
                            .debug_selector(move || format!("code-hunk-{i}"))
                            .label("Comment")
                            .accessibility_label(format!("Comment on {lines}"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.comment_on(target.clone(), window, cx)
                            })),
                    ),
                )
                .children(comments)
                .child(code(&format!("@@ {hunk}"), true));
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_name_the_lines_as_they_are_now() {
        for (header, expected) in [
            ("-12,7 +12,9 @@ fn main() {", "src/a.rs, lines 12–20"),
            ("-3 +3 @@", "src/a.rs, line 3"),
            ("-4,2 +3,0 @@ a + b", "src/a.rs, after line 3"),
            ("unreadable", "src/a.rs"),
        ] {
            let target = Target {
                path: "src/a.rs".into(),
                hunk: Some(header.into()),
            };
            assert_eq!(target.label(), expected);
        }
    }
}
