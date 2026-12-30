//! Changes: every edited file in one scroll, with comments on its lines.
use super::view::{caption, column, row, thread_item};
use super::{
    composer::tool,
    review::{Place, Target},
    transcript::change_counts,
    *,
};
use crate::{
    theme::*,
    ui::{
        brick,
        controls::{button, compact_button, icon_button, toolbar_button},
        icons::icon,
        panel::PANEL_INSET,
        sentence::{self, Sentence, count},
    },
};
use castle_runtime::coding::git;
use gpui::{
    AnyElement, Corners, Div, ElementId, ListHorizontalSizingBehavior, SharedString, div, rgb,
    uniform_list,
};
use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    Disableable,
    button::Button,
    diff::{Diff, DiffAnnotation, DiffFile, DiffHunkSeparator},
    menu::DropdownMenu,
    tooltip::Tooltip,
};

const COMMENT: &str = "code-comment";

/// Use the same Git comparison for the chat header and the open diff.
pub(super) fn line_counts(status: &git::Status) -> (usize, usize) {
    status
        .changes
        .iter()
        .fold((0, 0), |(added, removed), change| {
            (added + change.added, removed + change.removed)
        })
}

/// "42 lines added and 11 removed in 3 files on main."
fn summary(status: &git::Status, baseline: Option<&git::Status>) -> Sentence {
    let (added, removed) = line_counts(status);
    let lines = |number: usize| count(number as i64, "One line", "lines");
    let sentence = Sentence::default();
    let sentence = match (added, removed) {
        (0, 0) => sentence.words("Changes"),
        (_, 0) => sentence.strong(lines(added)).words("added"),
        (0, _) => sentence.strong(lines(removed)).words("removed"),
        _ => sentence
            .strong(lines(added))
            .words("added and")
            .strong(removed.to_string())
            .words("removed"),
    };
    let sentence = sentence
        .words("in")
        .strong(count(status.changes.len() as i64, "one file", "files"))
        .words("on")
        .strong(status.branch.clone())
        .words(".");

    let Some(before) = baseline.filter(|s| !s.changes.is_empty()) else {
        return sentence;
    };
    let paths: HashSet<_> = before.changes.iter().map(|c| c.path.as_str()).collect();
    let mut earlier = status
        .changes
        .iter()
        .filter(|c| paths.contains(c.path.as_str()));
    let Some(first) = earlier.next() else {
        return sentence;
    };
    let subject = match earlier.count() {
        0 if first.path.len() <= 36 && !first.path.contains(char::is_control) => first.path.clone(),
        more => count((more + 1) as i64, "One file", "files"),
    };
    sentence
        .strong(subject)
        .words("had edits before this turn.")
}

/// Draws one part of the diff, unless there is nothing to show there.
type Draw<'a> = &'a mut dyn FnMut(
    &CastleApp,
    Option<&Thread>,
    &Review,
    &mut Context<CastleApp>,
) -> Option<AnyElement>;

/// A letter for what happened to a file, from Git's two-column status.
fn mark(status: &str) -> (&'static str, &'static str, u32) {
    match status.trim() {
        "??" | "A" | "AM" => ("A", "Added", patch::ADDED),
        "D" | "AD" | "MD" => ("D", "Deleted", patch::REMOVED),
        "UU" | "AA" | "DD" | "AU" | "UA" | "DU" | "UD" => ("!", "Conflicted", DANGER),
        _ => ("M", "Modified", PROGRESS),
    }
}

impl CastleApp {
    /// Folds or opens every file at once. Stands beside the panel's title.
    pub(super) fn code_changes_fold(&self, t: &Thread, cx: &mut Context<Self>) -> Option<Button> {
        if t.repo.source.is_some() {
            return None;
        }
        self.review_fold(&t.review, cx)
    }

    pub(in crate::ui) fn review_fold(
        &self,
        review: &Review,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let state = review.diff.clone();
        let diff = state.read(cx);
        let mut paths = diff.files().iter().map(|file| file.path());
        if paths.len() < 2 {
            return None;
        }
        let folded = paths.all(|path| diff.is_file_collapsed(path));
        let label = if folded { "Expand all" } else { "Collapse all" };
        Some(
            tool("code-collapse")
                .debug_selector(|| "code-collapse".into())
                .label(label)
                .h(self.metrics().review_action)
                .on_click(cx.listener(move |_, _, _, cx| {
                    state.update(cx, |diff, cx| {
                        diff.set_all_files_collapsed(!folded, cx);
                    });
                    cx.notify();
                })),
        )
    }

    /// Below the title, what changed and what to do with it.
    pub(super) fn code_changes_about(&self, t: &Thread, cx: &mut Context<Self>) -> Option<Div> {
        let status = t.repo.status.as_ref()?;
        if t.repo.source.is_some() || status.changes.is_empty() {
            return None;
        }
        let mut drafts = row().flex_wrap().gap(px(6.));
        for (id, label, text) in [
            (
                "code-commit-draft",
                "Draft commit",
                "Inspect the working tree and suggest a commit message. Do not commit.",
            ),
            (
                "code-pr-draft",
                "Draft PR",
                "Review this branch and draft a pull request title, summary and test plan. Do not publish it.",
            ),
        ] {
            drafts = drafts.child(
                compact_button(id, label, false)
                    .debug_selector(move || id.into())
                    .disabled(t.busy() || t.has_draft(cx))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let beside = app.code_review_width(window).is_some();
                        let t = app.coding.current_mut();
                        if !beside {
                            t.panel = Panel::None;
                        }
                        t.notice = None;
                        t.set_draft(text.into(), window, cx);
                        window.focus(&t.draft.focus_handle(cx), cx);
                        cx.notify();
                    })),
            );
        }
        let changes = summary(status, t.repo.baseline.as_ref());
        let sentence = self.sentence("code-changes", &changes, sentence::ASIDE, cx);
        Some(
            column()
                .gap(px(14.))
                .child(sentence)
                .when(status.base != status.head, |view| {
                    view.child(
                        caption("Includes commits since this worktree branched off.")
                            .debug_selector(|| "code-changes-since".into()),
                    )
                })
                .child(drafts),
        )
    }

    /// The files with their changed lines. Beside the conversation they lie on
    /// a stone of their own.
    pub(super) fn code_changes(&self, t: &Thread, beside: bool, cx: &mut Context<Self>) -> Div {
        let (ground, inset) = if beside {
            (PANEL, PANEL_INSET)
        } else {
            (CANVAS, 0.)
        };
        let view = column()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(ground))
            .when(beside, |view| {
                view.corner_radii(Corners {
                    bottom_right: brick::OUTER_CORNER,
                    ..Corners::all(brick::CORNER)
                })
            });
        if let Some(source) = &t.repo.source {
            return view.child(self.code_source(t, source, inset, cx));
        }
        let view = view.when(t.repo.patches.is_empty() && beside, |view| view.pt(px(16.)));
        let Some(status) = &t.repo.status else {
            let view = view.children(self.outside_comments(&t.review, cx));
            let text = if t.repo.loading {
                "Reading Git status…"
            } else {
                "This folder has no Git repository. What an agent changes shows in the conversation."
            };
            return view.child(caption(text).px(px(inset)));
        };
        if status.changes.is_empty() {
            return view.children(self.outside_comments(&t.review, cx)).child(
                caption(format!(
                    "Nothing has changed yet. Edits on {} will show here.",
                    status.branch
                ))
                .px(px(inset)),
            );
        }
        let view = view.children(self.outside_comments(&t.review, cx));
        if t.repo.patches.is_empty() {
            return view.child(caption("Reading changes…").px(px(inset)));
        }
        view.child(self.code_diff(&t.review, Some(t), ground, cx))
    }

    /// Comments whose file is no longer among the changes.
    pub(in crate::ui) fn outside_comments(
        &self,
        review: &Review,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let placed = self.placed_comments(review).into_iter();
        placed
            .filter(|(_, place)| *place == Place::Outside)
            .filter_map(|(index, _)| self.code_comment(review, index, true, cx))
            .collect()
    }

    pub(in crate::ui) fn remote_diff(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        self.code_diff(review, None, PANEL, cx)
    }

    fn code_diff(
        &self,
        review: &Review,
        local: Option<&Thread>,
        ground: u32,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut annotations = vec![];
        // Comments off their own line say which one they were written on.
        let mut moved = HashSet::new();
        for (index, place) in self.placed_comments(review) {
            let id = ElementId::from((COMMENT, index.map_or(0, |i| i + 1)));
            annotations.push(match place {
                Place::Line(line) => DiffAnnotation::line(id, line),
                Place::File(path) => {
                    moved.extend(index);
                    DiffAnnotation::file(id, path)
                }
                Place::Outside => continue,
            });
        }
        let key = local.map(Thread::key);
        let identity = review.diff.entity_id();
        let editable = local.is_some() || self.remote_agents.editable_review().is_some();
        let paths: HashMap<_, _> = review
            .diff
            .read(cx)
            .files()
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path().clone(), i))
            .collect();
        let app = cx.weak_entity();
        // The diff draws its parts after this view, which it asks for them.
        let part = move |cx: &mut gpui::App, draw: Draw| {
            let app = app.upgrade()?;
            app.update(cx, |app, cx| {
                let thread = key.and_then(|key| app.coding.threads.iter().find(|t| t.key() == key));
                let review = match thread {
                    Some(t) => &t.review,
                    None => app.remote_agents.review()?,
                };
                if review.diff.entity_id() != identity {
                    return None;
                }
                draw(app, thread, review, cx)
            })
        };
        let (header, notice, comment) = (part.clone(), part.clone(), part);
        let app = cx.weak_entity();
        let reveal = review.reveal();
        div()
            .debug_selector(|| "code-diff".into())
            .flex_1()
            .min_h_0()
            .on_children_prepainted(move |bounds, window, cx| {
                if let Some(bounds) = bounds.first() {
                    reveal(*bounds, window, cx);
                }
            })
            .child(
                Diff::new(&review.diff)
                    .border_0()
                    .overflow_hidden()
                    .bg(rgb(ground))
                    .font_family(CODE_FONT)
                    .text_size(px(11.5))
                    .line_height(px(20.))
                    .soft_wrap(true)
                    // The line numbers say how much was left out.
                    .hunk_separator(DiffHunkSeparator::Simple)
                    .render_header(move |file, _, cx| {
                        header(cx, &mut |app, t, _, cx| {
                            Some(app.code_file(t, file, paths[file.path()], editable, cx))
                        })
                        .unwrap_or_else(|| div().into_any_element())
                    })
                    .notice(move |file, _, cx| {
                        notice(cx, &mut |_, t, _, _| {
                            let mut patches = t?.repo.patches.iter();
                            let patch = patches.find(|patch| patch.path == file.path().as_str())?;
                            let error = patch.text.as_ref().err()?;
                            let error = caption(error.clone()).px_3().py_2();
                            Some(error.font_family(UI_FONT).into_any_element())
                        })
                    })
                    .annotations(annotations)
                    .render_annotation(move |annotation, _, cx| {
                        let ElementId::NamedInteger(_, id) = annotation.id() else {
                            return div().into_any_element();
                        };
                        let index = (*id as usize).checked_sub(1);
                        comment(cx, &mut |app, _, review, cx| {
                            let moved = index.is_some_and(|index| moved.contains(&index));
                            let view = app.code_comment(review, index, moved, cx)?;
                            Some(view.into_any_element())
                        })
                        .unwrap_or_else(|| div().into_any_element())
                    })
                    .when(editable, |diff| {
                        diff.on_add_annotation(move |range, window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                if app
                                    .editable_review()
                                    .is_some_and(|r| r.diff.entity_id() == identity)
                                {
                                    app.comment_on_lines(range, window, cx);
                                }
                            });
                        })
                    }),
            )
    }

    /// The line that names a file. It must not read the diff's state, which is
    /// busy while the topmost name is drawn.
    fn code_file(
        &self,
        t: Option<&Thread>,
        file: &DiffFile,
        index: usize,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = file.path().to_string();
        let status = t
            .and_then(|t| t.repo.status.as_ref())
            .and_then(|status| status.changes.iter().find(|change| change.path == path));
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let header = row()
            .debug_selector(move || format!("code-file-{index}"))
            .h(self.metrics().review_action)
            .font_family(UI_FONT)
            .when_some(status, |r, change| {
                let (letter, what, color) = mark(&change.status);
                r.child(
                    div()
                        .id(("code-file-status", index))
                        .flex_none()
                        .w(px(14.))
                        .text_size(px(12.))
                        .text_color(rgb(color))
                        .aria_label(what)
                        .child(letter),
                )
            })
            .child(
                row()
                    .flex_1()
                    .child(
                        div()
                            .flex_none()
                            .max_w_full()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(rgb(TEXT))
                            .child(SharedString::from(name.to_owned())),
                    )
                    .child(caption(folder.to_owned()).min_w_0().truncate()),
            );
        if let Some(t) = t.filter(|t| t.repo.undo.as_ref() == Some(&path)) {
            return header
                .child(caption("Undo this turn’s edits?").flex_none())
                .child(
                    button("code-undo-confirm", "Undo")
                        .text_color(rgb(DANGER))
                        .disabled(!t.can_undo(&path))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.undo_code(path.clone(), cx);
                        })),
                )
                .child(
                    button("code-undo-cancel", "Keep").on_click(cx.listener(|app, _, _, cx| {
                        app.coding.current_mut().repo.undo = None;
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        let target = Target::file(path.clone());
        let header = header
            .when(t.is_some_and(|t| t.repo.changed_before(&path)), |header| {
                header.child(
                    div()
                        .id(("code-file-earlier", index))
                        .flex_none()
                        .aria_label("Edited before this turn")
                        .tooltip(|window, cx| {
                            Tooltip::new("Edited before this turn").build(window, cx)
                        })
                        .child(icon("time", 12, MUTED)),
                )
            })
            .children(change_counts(file.additions(), file.deletions()))
            .when(editable, |header| {
                header.child(
                    toolbar_button(("code-comment-file", index))
                        .debug_selector(move || format!("code-comment-file-{index}"))
                        .size(self.metrics().review_action)
                        .p_0()
                        .accessibility_label(format!("Comment on {name}"))
                        .tooltip("Comment on file")
                        .child(icon("chat", 14, MUTED))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.comment_on(target.clone(), window, cx);
                        })),
                )
            });
        let Some(t) = t else {
            return header.into_any_element();
        };
        let app = cx.weak_entity();
        let key = t.key();
        header
            .child(
                toolbar_button(("code-file-menu", index))
                    .debug_selector(move || format!("code-file-menu-{index}"))
                    .size(px(28.))
                    .p_0()
                    .accessibility_label(format!("Actions for {name}"))
                    .child(icon("more", 14, MUTED))
                    .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, _, cx| {
                        let Some(view) = app.upgrade() else {
                            return menu;
                        };
                        let undo = view.read(cx).coding.current().can_undo(&path);
                        let (source, target) = (path.clone(), path.clone());
                        menu.min_w(px(180.))
                            .item(thread_item(&app, key, "Open file", move |app, _, cx| {
                                app.open_code_source(source.clone(), None, cx);
                            }))
                            .item(
                                thread_item(
                                    &app,
                                    key,
                                    "Undo this turn’s edits…",
                                    move |app, _, cx| {
                                        app.coding.current_mut().repo.undo = Some(target.clone());
                                        cx.notify();
                                    },
                                )
                                .disabled(!undo),
                            )
                    }),
            )
            .into_any_element()
    }

    fn code_source(
        &self,
        t: &Thread,
        source: &repository::Source,
        inset: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = Target::file(source.path.to_string());
        let (path, lines, line) = (source.path.clone(), source.lines.clone(), source.line);
        column()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(
                row()
                    .flex_none()
                    .px(px((inset - 7.).max(0.)))
                    .pt(px(8.))
                    .child(
                        icon_button("code-back-files", "arrow-left", "Back to changes", false)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.coding.current_mut().repo.source = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .child(source.path.clone()),
                    )
                    .child(
                        icon_button("code-comment-source", "chat", "Comment on file", false)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.comment_on(target.clone(), window, cx);
                            })),
                    ),
            )
            .children(
                self.source_comments(t, &source.path, cx)
                    .into_iter()
                    .map(|comment| div().px(px(inset)).child(comment)),
            )
            .child(
                div()
                    .debug_selector(|| "code-source".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .text_size(px(11.5))
                    .line_height(patch::LINE_HEIGHT)
                    .font_family(CODE_FONT)
                    .child(
                        uniform_list("code-source", lines.len(), move |visible, _, _| {
                            visible
                                .map(|i| {
                                    let marked = line == Some(i + 1);
                                    patch::source_line(&path, &lines[i], i + 1, lines.len(), marked)
                                })
                                .collect::<Vec<_>>()
                        })
                        .size_full()
                        .with_width_from_item(source.widest)
                        .with_horizontal_sizing_behavior(
                            ListHorizontalSizingBehavior::Unconstrained,
                        )
                        .track_scroll(&source.scroll),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_leaves_out_what_did_not_happen() {
        use castle_runtime::coding::git::{Change, Status};
        let change = |added, removed| Change {
            path: "src/a.rs".into(),
            status: "M".into(),
            added,
            removed,
        };
        for (changes, expected) in [
            (
                vec![change(40, 11), change(2, 0)],
                "42 lines added and 11 removed in 2 files on main.",
            ),
            (vec![change(1, 0)], "One line added in one file on main."),
            (vec![change(0, 3)], "3 lines removed in one file on main."),
            (vec![change(0, 0)], "Changes in one file on main."),
        ] {
            let status = Status {
                branch: "main".into(),
                changes,
                ..Default::default()
            };
            assert_eq!(summary(&status, None).text(), expected);
        }
    }

    #[test]
    fn summary_counts_only_earlier_edits_still_in_changes() {
        let status = |files: &[&str]| git::Status {
            branch: "main".into(),
            changes: files
                .iter()
                .map(|path| git::Change {
                    path: (*path).into(),
                    status: "M".into(),
                    added: 1,
                    removed: 0,
                })
                .collect(),
            ..Default::default()
        };
        let now = status(&["README.md", "src/main.rs"]);
        let summary_with = |files: &[&str]| summary(&now, Some(&status(files))).text();
        assert_eq!(summary_with(&["gone"]), "2 lines added in 2 files on main.");
        assert_eq!(
            summary_with(&["README.md", "gone"]),
            "2 lines added in 2 files on main. README.md had edits before this turn."
        );
        assert_eq!(
            summary_with(&["README.md", "src/main.rs", "gone"]),
            "2 lines added in 2 files on main. 2 files had edits before this turn."
        );
    }

    #[test]
    fn marks_name_what_happened_to_a_file() {
        for (status, letter) in [
            ("??", "A"),
            ("A ", "A"),
            (" M", "M"),
            ("MM", "M"),
            (" D", "D"),
            ("UU", "!"),
        ] {
            assert_eq!(mark(status).0, letter, "{status}");
        }
    }
}
