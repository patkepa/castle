//! Comments on a diff. They wait in the composer, like attachments, and go out
//! as text with the next message.
use super::*;
use super::{
    composer::tool,
    repository::Patch,
    transcript::highlight_code,
    view::{caption, column, row},
};
use crate::{
    theme::*,
    ui::{
        controls::{TINT, button, toolbar_button},
        icons::icon,
    },
};
use gpui::{App, Bounds, Div, FocusHandle, Pixels, SharedString, div, rgb, rgba};
use gpui_kit::base::{ElementExt, SelectableText};
use gpui_kit::component::{
    button::Button,
    diff::{DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState},
    input::{Enter, Textarea},
};
use std::{cell::Cell, rc::Rc, sync::Arc};

/// A file with more changed lines than this starts collapsed.
const LARGE: usize = 500;

#[derive(Clone, PartialEq)]
pub(super) struct Target {
    pub path: String,
    /// None is the whole file.
    pub lines: Option<Lines>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Lines {
    range: DiffLineRange,
    /// The last of them, to notice when the file has moved on.
    text: SharedString,
    /// Checked when Git replaces the patch, so drawing a comment doesn't
    /// scan the file on every keystroke.
    attached: bool,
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

pub(in crate::ui) struct Review {
    pub(super) comments: Vec<Comment>,
    pub(in crate::ui) diff: Entity<DiffState>,
    /// Files that have been shown, and so keep the state they were left in.
    seen: HashSet<SharedString>,
    editor: Option<Editor>,
    /// Set until the opened editor is drawn, which leaves its bottom here.
    reveal: Rc<Cell<bool>>,
    bottom: Rc<Cell<Pixels>>,
    input: Entity<TextareaState>,
}

/// Where a comment belongs in the diff as it is now.
#[derive(Clone, PartialEq)]
pub(super) enum Place {
    Line(DiffLinePosition),
    /// The whole file, or lines that have changed since.
    File(SharedString),
    /// Its file isn't among the changes.
    Outside,
}

fn text_at(files: &[DiffFile], position: &DiffLinePosition) -> Option<SharedString> {
    let file = files.iter().find(|file| file.path() == position.path())?;
    let line = |(at, text): (DiffLinePosition, &SharedString)| {
        // An unchanged line is listed once, on its new side.
        (at == *position).then(|| text.clone())
    };
    file.source_lines().find_map(line)
}

impl Lines {
    pub(super) fn new(range: &DiffLineRange, files: &[DiffFile]) -> Option<Self> {
        let range = if range.side() == range.end_side() && range.start() > range.end() {
            DiffLineRange::new(
                range.path().clone(),
                range.side(),
                range.end(),
                range.start(),
            )
        } else {
            range.clone()
        };
        let mut lines = Self {
            range,
            text: SharedString::default(),
            attached: true,
        };
        lines.text = text_at(files, &lines.end())?;
        Some(lines)
    }

    fn end(&self) -> DiffLinePosition {
        let range = &self.range;
        DiffLinePosition::new(range.path().clone(), range.end_side(), range.end())
    }

    fn label(&self) -> String {
        const OLD: &str = " before the change";
        let (start, end) = (self.range.start(), self.range.end());
        let (from, to) = (self.range.side(), self.range.end_side());
        let old = |side| if side == DiffSide::Original { OLD } else { "" };
        if from != to {
            format!("line {start}{} to line {end}{}", old(from), old(to))
        } else if start == end {
            format!("line {end}{}", old(to))
        } else {
            format!("lines {start}–{end}{}", old(to))
        }
    }
}

impl Target {
    pub(super) fn file(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            lines: None,
        }
    }

    fn label(&self) -> String {
        match &self.lines {
            Some(lines) => format!("{}, {}", self.path, lines.label()),
            None => self.path.clone(),
        }
    }

    fn short_label(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        match &self.lines {
            Some(lines) => format!("{name}, {}", lines.label()),
            None => name.to_owned(),
        }
    }

    fn refresh(&mut self, files: &[DiffFile]) {
        if let Some(lines) = &mut self.lines {
            lines.attached = text_at(files, &lines.end()).as_ref() == Some(&lines.text);
        }
    }

    fn place(&self, paths: &HashSet<SharedString>) -> Place {
        let Some(path) = paths.get(self.path.as_str()) else {
            return Place::Outside;
        };
        match &self.lines {
            Some(lines) if lines.attached => Place::Line(lines.end()),
            _ => Place::File(path.clone()),
        }
    }
}

impl Thread {
    /// Brings the diff up to date and keeps its place.
    pub(super) fn show_patches(&mut self, patches: Vec<Arc<Patch>>, cx: &mut Context<CastleApp>) {
        if patches == self.repo.patches {
            // A thumbnail can change without changing any source lines.
            self.repo.patches = patches;
            return;
        }
        let files = patches.iter().map(|patch| patch.file.clone()).collect();
        self.repo.undo = None;
        self.repo.patches = patches;
        self.review.show(files, cx);
    }
}

impl Review {
    pub(in crate::ui) fn new(window: &mut Window, cx: &mut Context<CastleApp>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("What should change here?")
        });
        cx.subscribe(&input, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && !app.policy().remote_agents {
                app.coding.dirty = true;
            }
            cx.notify();
        })
        .detach();
        let diff = cx.new(|cx| {
            DiffState::new([], cx)
                .with_context_lines(None)
                .with_syntax_highlighter(|language, source| highlight_code(source, language))
        });
        Self {
            comments: vec![],
            diff,
            seen: HashSet::new(),
            editor: None,
            reveal: Default::default(),
            bottom: Default::default(),
            input,
        }
    }

    pub(in crate::ui) fn show(&mut self, files: Vec<DiffFile>, cx: &mut App) {
        let paths: HashSet<_> = files.iter().map(|file| file.path().clone()).collect();
        let large: Vec<_> = files
            .iter()
            .filter(|file| file.additions() + file.deletions() > LARGE)
            .map(|file| file.path().clone())
            .filter(|path| !self.seen.contains(path))
            .collect();
        self.seen = paths;
        for comment in &mut self.comments {
            comment.target.refresh(&files);
        }
        if let Some(editor) = &mut self.editor {
            editor.target.refresh(&files);
        }
        self.diff.update(cx, |diff, cx| {
            let first = diff.files().first().and_then(|file| {
                let mut lines = file.source_lines().map(|(line, _)| line);
                lines.find(|line| line.side() == DiffSide::Modified)
            });
            // The file's name covers about two lines at the top.
            let top = diff
                .top_visible_line(DiffSide::Modified)
                .filter(|top| Some(top) != first.as_ref())
                .map(|top| {
                    let below = DiffLinePosition::new(
                        top.path().clone(),
                        DiffSide::Modified,
                        top.line() + 2,
                    );
                    if diff.has_line(&below) { below } else { top }
                });
            diff.set_files(files, cx);
            diff.set_files_collapsed(large, true, cx);
            if let Some(top) = top
                && !diff.is_file_collapsed(top.path())
            {
                diff.scroll_to_line(top, cx);
            }
        });
    }

    /// Runs once the diff is drawn, and scrolls to an editor that was opened out
    /// of view or at the bottom edge. An editor clears `reveal` when it's drawn.
    pub(super) fn reveal(&self) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let editor = self.editor.as_ref();
        let place = editor.map(|editor| editor.target.place(&self.seen));
        let (pending, bottom) = (self.reveal.clone(), self.bottom.clone());
        let diff = self.diff.clone();
        move |view, window, cx| {
            let hidden = pending.take() || bottom.take() > view.bottom();
            let Some(place) = place.clone().filter(|_| hidden) else {
                return;
            };
            let diff = diff.clone();
            window.defer(cx, move |_, cx| {
                diff.update(cx, |diff, cx| match place {
                    Place::Line(line) => diff.scroll_to_line(line, cx),
                    Place::File(path) => diff.scroll_to_file(&path, cx),
                    Place::Outside => {}
                });
            });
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

    pub(in crate::ui) fn is_empty(&self, cx: &App) -> bool {
        self.comments.is_empty() && self.typed(cx).is_none()
    }

    /// Keeps what was typed. An emptied comment goes back to its saved text.
    pub(in crate::ui) fn save(&mut self, cx: &App) {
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

    pub(in crate::ui) fn clear(&mut self) {
        self.comments.clear();
        self.editor = None;
        self.reveal.set(false);
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(in crate::ui) fn type_comment(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.save(cx);
    }

    fn editing(&self, target: &Target) -> bool {
        self.editor.as_ref().is_some_and(|e| e.target == *target)
    }
}

impl Thread {
    /// The next message as Codex will read it, with any comments below the note.
    pub(super) fn message_text(&self, cx: &App) -> String {
        self.review.message_text(&self.draft.read(cx).value(), cx)
    }
}

impl Review {
    pub(in crate::ui) fn message_text(&self, draft: &str, cx: &App) -> String {
        let mut text = draft.trim().to_owned();
        let comments = self.pending(cx);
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
    pub(super) fn editable_review(&self) -> Option<&Review> {
        if self.policy().remote_agents {
            self.remote_agents.editable_review()
        } else {
            self.coding
                .threads
                .get(self.coding.selected)
                .map(|t| &t.review)
        }
    }

    fn editable_review_mut(&mut self) -> Option<&mut Review> {
        if self.policy().remote_agents {
            self.remote_agents.editable_review_mut()
        } else {
            self.coding
                .threads
                .get_mut(self.coding.selected)
                .map(|t| &mut t.review)
        }
    }

    pub(super) fn comment_on(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.editable_review() else {
            return;
        };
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
        let Some(review) = self.editable_review_mut() else {
            return;
        };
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

    /// Starts a comment on the lines chosen in the diff.
    pub(in crate::ui) fn comment_on_lines(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.editable_review() else {
            return;
        };
        let diff = review.diff.clone();
        let Some(lines) = Lines::new(range, diff.read(cx).files()) else {
            return;
        };
        diff.update(cx, |diff, cx| diff.set_selected_lines(None, cx));
        let target = Target {
            path: range.path().to_string(),
            lines: Some(lines),
        };
        self.comment_on(target, window, cx);
    }

    /// Reopens a saved comment, along with the file it belongs to.
    fn edit_comment(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(comment) = self.editable_review().and_then(|r| r.comments.get(index)) else {
            return;
        };
        let target = comment.target.clone();
        if self.policy().remote_agents {
            self.show_remote_review(cx);
            self.open_comment(target, Some(index), window, cx);
            return;
        }
        let t = self.coding.current_mut();
        if t.panel != Panel::Changes {
            t.panel = Panel::Changes;
            t.repo.refresh = true;
        }
        let changes = t.repo.status.as_ref().map(|status| &status.changes);
        if changes.is_some_and(|c| c.iter().any(|c| c.path == target.path)) {
            t.repo.source = None;
        } else if t.repo.source.as_ref().map(|source| source.path.as_ref())
            != Some(target.path.as_str())
        {
            self.open_code_source(target.path.clone(), None, window, cx);
        }
        self.open_comment(target, Some(index), window, cx);
    }

    fn save_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.editable_review_mut() else {
            return;
        };
        review.save(cx);
        self.leave_comment(window, cx);
    }

    fn delete_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.editable_review_mut() else {
            return;
        };
        if let Some(index) = review.editor.take().and_then(|e| e.index) {
            review.comments.remove(index);
        }
        self.leave_comment(window, cx);
    }

    pub(super) fn cancel_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.editable_review_mut() else {
            return;
        };
        review.editor = None;
        self.leave_comment(window, cx);
    }

    /// Abandons a comment only when Escape was pressed in it.
    pub(super) fn escape_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let typing = self
            .editable_review()
            .is_some_and(|r| r.editor.is_some() && r.input.focus_handle(cx).is_focused(window));
        if typing {
            self.cancel_comment(window, cx);
        }
        typing
    }

    // Focus the page rather than the composer, so that a second Return cannot
    // send the review before it is finished.
    fn leave_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.policy().remote_agents {
            self.focus_shell(window, cx);
        } else {
            window.focus(&self.coding.current().page_focus, cx);
            self.coding.dirty = true;
        }
        cx.notify();
    }

    pub(super) fn code_comment_chips(
        &self,
        review: &Review,
        cx: &mut Context<Self>,
    ) -> Vec<Button> {
        let chip = |(i, comment): (usize, &Comment)| {
            let label = comment.target.short_label();
            toolbar_button(("code-comment-chip", i))
                .debug_selector(move || format!("code-comment-chip-{i}"))
                .max_w(px(210.))
                .h(self.metrics().review_action)
                .rounded(px(5.))
                .bg(rgba(TINT))
                .accessibility_label(format!("Edit comment on {label}"))
                .tooltip(comment.text.clone())
                .child(icon("chat", 14, MUTED))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(rgb(QUIET))
                        .child(label),
                )
                .on_click(cx.listener(move |app, _, window, cx| app.edit_comment(i, window, cx)))
        };
        review.comments.iter().enumerate().map(chip).collect()
    }

    /// Every comment with its place in the diff. The last may be the editor,
    /// which has no index.
    pub(super) fn placed_comments(&self, review: &Review) -> Vec<(Option<usize>, Place)> {
        let editing = review.editor.as_ref().and_then(|e| e.index);
        let saved = review.comments.iter().enumerate();
        saved
            .filter(|(i, _)| editing != Some(*i))
            .map(|(i, comment)| (Some(i), comment.target.place(&review.seen)))
            .chain(
                review
                    .editor
                    .as_ref()
                    .map(|editor| (None, editor.target.place(&review.seen))),
            )
            .collect()
    }

    /// One comment, or the editor. `lines` names the lines it was written on.
    pub(super) fn code_comment(
        &self,
        review: &Review,
        index: Option<usize>,
        lines: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        match index {
            Some(index) => self.comment_box(review, index, lines, cx),
            None => self.comment_editor(review, cx),
        }
    }

    /// Comments on an open source file.
    pub(super) fn source_comments(
        &self,
        t: &Thread,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let comments = t.review.comments.iter().enumerate();
        let editor = t.review.editor.as_ref();
        let editing = editor.and_then(|e| e.index);
        let mut shown: Vec<_> = comments
            .filter(|(i, comment)| comment.target.path == path && editing != Some(*i))
            .map(|(i, _)| Some(i))
            .collect();
        shown.extend(editor.filter(|e| e.target.path == path).map(|_| None));
        let views = shown.into_iter();
        views
            .filter_map(|index| self.code_comment(&t.review, index, true, cx))
            .collect()
    }

    fn comment_box(
        &self,
        review: &Review,
        i: usize,
        lines: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let comment = review.comments.get(i)?;
        let label = lines.then(|| match &comment.target.lines {
            Some(lines) => format!("On {} when written", lines.label()),
            None => "On this file".into(),
        });
        Some(
            row()
                .items_start()
                .debug_selector(move || format!("code-comment-{i}"))
                .mx(px(8.))
                .my(px(6.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(5.))
                .bg(rgb(BUTTON))
                .font_family(UI_FONT)
                .child(
                    column()
                        .flex_1()
                        .gap_1()
                        .children(label.map(caption))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(21.))
                                .cursor_text()
                                .child(SelectableText::new("comment", comment.text.clone()))
                                .contain_text_selection(("review-comment", i)),
                        ),
                )
                .child(
                    tool(("code-comment-edit", i))
                        .h(self.metrics().review_action)
                        .mr(px(-8.))
                        .label("Edit")
                        .on_click(
                            cx.listener(move |app, _, window, cx| app.edit_comment(i, window, cx)),
                        ),
                ),
        )
    }

    fn comment_editor(&self, review: &Review, cx: &mut Context<Self>) -> Option<Div> {
        let editor = review.editor.as_ref()?;
        let label = editor.target.label();
        let (pending, bottom) = (review.reveal.clone(), review.bottom.clone());
        let reveal = move |children: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
            if pending.take()
                && let Some(last) = children.last()
            {
                bottom.set(last.bottom() + px(24.));
            }
        };
        Some(
            column()
                // Keep the editor compact even when the diff widens its gutter.
                .gap(px(6.))
                .on_children_prepainted(reveal)
                .debug_selector(|| "code-comment-editor".into())
                .mx(px(8.))
                .my(px(6.))
                .px(px(14.))
                .pt(px(10.))
                .pb(px(8.))
                .rounded(px(5.))
                .bg(rgb(BUTTON))
                .font_family(UI_FONT)
                .key_context("CastleTextInput")
                .on_action(cx.listener(|app, _: &Enter, window, cx| {
                    cx.stop_propagation();
                    app.save_comment(window, cx);
                }))
                .child(caption(label.clone()).truncate())
                .child(
                    Textarea::new(&review.input)
                        .aria_label(format!("Comment on {label}"))
                        .accessibility_id("code-comment-input")
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .p_0()
                        .text_size(px(14.))
                        .line_height(px(21.)),
                )
                .child(
                    row()
                        .gap_1()
                        .mx(px(-8.))
                        .when(editor.index.is_some(), |r| {
                            r.child(
                                button("code-comment-delete", "Delete")
                                    .h(self.metrics().review_action)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.delete_comment(window, cx)
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            button("code-comment-cancel", "Cancel")
                                .h(self.metrics().review_action)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.cancel_comment(window, cx);
                                })),
                        )
                        .child(
                            button(
                                "code-comment-save",
                                if editor.index.is_some() {
                                    "Save"
                                } else {
                                    "Add comment"
                                },
                            )
                            .h(self.metrics().review_action)
                            .text_color(rgb(TEXT))
                            .bg(rgba(TINT))
                            .on_click(
                                cx.listener(|app, _, window, cx| app.save_comment(window, cx)),
                            ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                         @@ -4,3 +4,3 @@\n four\n-five\n+FIVE\n six\n";

    fn target(side: DiffSide, start: usize, end: usize) -> Target {
        let range = DiffLineRange::new("src/a.rs", side, start, end);
        let lines = Lines::new(&range, &DiffFile::parse(PATCH).unwrap());
        Target {
            path: "src/a.rs".into(),
            lines: Some(lines.unwrap()),
        }
    }

    #[test]
    fn labels_name_the_lines_and_their_side() {
        for (target, expected) in [
            (target(DiffSide::Modified, 5, 5), "src/a.rs, line 5"),
            (target(DiffSide::Modified, 6, 4), "src/a.rs, lines 4–6"),
            (
                target(DiffSide::Original, 5, 5),
                "src/a.rs, line 5 before the change",
            ),
            (Target::file("src/a.rs"), "src/a.rs"),
        ] {
            assert_eq!(target.label(), expected);
        }
    }

    #[test]
    fn a_comment_leaves_lines_that_have_changed_since() {
        let mut comment = target(DiffSide::Modified, 5, 5);
        let mut place = |patch: &str| {
            let files = DiffFile::parse(patch).unwrap();
            comment.refresh(&files);
            comment.place(&files.iter().map(|file| file.path().clone()).collect())
        };
        let line = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 5);
        assert!(place(PATCH) == Place::Line(line.clone()));
        assert!(place(&PATCH.replace("FIVE", "5")) == Place::File("src/a.rs".into()));
        assert!(place(&PATCH.replace("a.rs", "b.rs")) == Place::Outside);
        assert!(place(PATCH) == Place::Line(line));
    }
}
