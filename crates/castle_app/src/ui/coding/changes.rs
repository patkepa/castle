//! Changes: every edited file in one scroll, with comments on its lines.
use super::view::{caption, column, row, thread_item};
use super::{
    review::{Place, Target},
    transcript::change_counts,
    *,
};
use crate::{
    theme::*,
    ui::{
        controls::{button, icon_button, toolbar_button},
        icons::icon,
    },
};
use gpui::{
    AnyElement, Div, ElementId, FontWeight, ListHorizontalSizingBehavior, SharedString, div, rgb,
    uniform_list,
};
use gpui_kit::component::{
    Disableable,
    diff::{Diff, DiffAnnotation, DiffFile, DiffHunkSeparator},
    menu::DropdownMenu,
    tooltip::Tooltip,
};

const COMMENT: &str = "code-comment";

/// Draws one part of the diff, unless there is nothing to show there.
type Draw<'a> =
    &'a mut dyn FnMut(&CastleApp, &Thread, &mut Context<CastleApp>) -> Option<AnyElement>;

/// A letter for what happened to a file, from Git's two-column status.
fn mark(status: &str) -> (&'static str, &'static str, u32) {
    match status.trim() {
        "??" | "A" | "AM" => ("A", "Added", patch::ADDED),
        "D" | "AD" | "MD" => ("D", "Deleted", patch::REMOVED),
        "UU" | "AA" | "DD" | "AU" | "UA" | "DU" | "UD" => ("!", "Conflicted", WAITING),
        _ => ("M", "Modified", ACCENT_HOVER),
    }
}

impl CastleApp {
    /// Beside the panel's title.
    pub(super) fn code_changes_summary(
        &self,
        t: &Thread,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(status) = &t.repo.status else {
            return vec![];
        };
        let sum = |count: fn(&castle_runtime::coding::git::Change) -> usize| {
            status.changes.iter().map(count).sum::<usize>()
        };
        let count = status.changes.len();
        let diff = t.review.diff.read(cx);
        let paths = t.repo.patches.iter().map(|patch| &patch.path);
        let all_collapsed = paths.clone().all(|path| diff.is_file_collapsed(path));
        let label = if all_collapsed {
            "Expand all"
        } else {
            "Collapse all"
        };
        let mut views = vec![];
        if count > 0 {
            let files = if count == 1 { "file" } else { "files" };
            let counts = change_counts(sum(|c| c.added), sum(|c| c.removed));
            views.push(
                caption(format!("{count} {files}"))
                    .flex_none()
                    .into_any_element(),
            );
            views.extend(counts.map(IntoElement::into_any_element));
        }
        views.push(div().flex_1().into_any_element());
        if t.repo.source.is_none() && paths.len() > 1 {
            views.push(
                button("code-collapse", label)
                    .text_color(rgb(MUTED))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let diff = app.coding.current().review.diff.clone();
                        diff.update(cx, |diff, cx| {
                            diff.set_all_files_collapsed(!all_collapsed, cx);
                        });
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        views.push(
            icon_button("code-refresh", "refresh", "Refresh changes", false)
                .disabled(t.repo.loading)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.coding.current_mut().repo.refresh = true;
                    cx.notify();
                }))
                .into_any_element(),
        );
        views
    }

    pub(super) fn code_changes(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        if let Some(source) = &t.repo.source {
            return self.code_source(t, source, cx);
        }
        let view = column().flex_1().min_h_0();
        let Some(status) = &t.repo.status else {
            let view = view.children(self.outside_comments(t, cx));
            return view.child(caption(if t.repo.loading {
                "Reading Git status…"
            } else {
                "No Git status available. Turn patches are shown in the conversation."
            }));
        };
        if status.changes.is_empty() {
            return view.children(self.outside_comments(t, cx)).child(
                column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(icon("tick-circle", 20, MUTED))
                    .child(div().text_sm().child("No changes"))
                    .child(caption(format!(
                        "Edits on {} will show here.",
                        status.branch
                    ))),
            );
        }
        let mut drafts = row().flex_wrap().gap_1();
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
                button(id, label)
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
        let committed = status.base != status.head;
        let view = view
            .child(drafts)
            .when(committed, |view| {
                view.child(
                    caption("Includes commits since this worktree branched off.")
                        .debug_selector(|| "code-changes-since".into()),
                )
            })
            .children(self.outside_comments(t, cx));
        if t.repo.patches.is_empty() {
            return view.child(caption("Reading changes…"));
        }
        view.child(self.code_diff(t, cx))
    }

    /// Comments whose file is no longer among the changes.
    fn outside_comments(&self, t: &Thread, cx: &mut Context<Self>) -> Vec<Div> {
        let placed = self.placed_comments(t, cx).into_iter();
        placed
            .filter(|(_, place)| *place == Place::Outside)
            .filter_map(|(index, _)| self.code_comment(t, index, true, cx))
            .collect()
    }

    fn code_diff(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let mut annotations = vec![];
        // Comments off their own line say which one they were written on.
        let mut moved = HashSet::new();
        for (index, place) in self.placed_comments(t, cx) {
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
        let key = t.key();
        let app = cx.weak_entity();
        // The diff draws its parts after this view, which it asks for them.
        let part = move |cx: &mut gpui::App, draw: Draw| {
            let app = app.upgrade()?;
            app.update(cx, |app, cx| {
                let threads = &app.coding.threads;
                draw(app, threads.iter().find(|t| t.key() == key)?, cx)
            })
        };
        let (header, notice, comment) = (part.clone(), part.clone(), part);
        let app = cx.weak_entity();
        let reveal = t.review.reveal(cx);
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
                Diff::new(&t.review.diff)
                    .rounded_md()
                    .overflow_hidden()
                    .bg(rgb(CANVAS))
                    .font_family(CODE_FONT)
                    .text_size(px(12.))
                    .soft_wrap(true)
                    // The line numbers say how much was left out.
                    .hunk_separator(DiffHunkSeparator::Simple)
                    .render_header(move |file, _, cx| {
                        header(cx, &mut |app, t, cx| Some(app.code_file(t, file, cx)))
                            .unwrap_or_else(|| div().into_any_element())
                    })
                    .notice(move |file, _, cx| {
                        notice(cx, &mut |_, t, _| {
                            let mut patches = t.repo.patches.iter();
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
                        comment(cx, &mut |app, t, cx| {
                            let moved = index.is_some_and(|index| moved.contains(&index));
                            let view = app.code_comment(t, index, moved, cx)?;
                            Some(view.into_any_element())
                        })
                        .unwrap_or_else(|| div().into_any_element())
                    })
                    .on_add_annotation(move |range, window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            if app.coding.current().key() == key {
                                app.comment_on_lines(range, window, cx);
                            }
                        });
                    }),
            )
    }

    /// The line that names a file. It must not read the diff's state, which is
    /// busy while the topmost name is drawn.
    fn code_file(&self, t: &Thread, file: &DiffFile, cx: &mut Context<Self>) -> AnyElement {
        let path = file.path().to_string();
        let changes = t.repo.status.iter().flat_map(|status| &status.changes);
        let index = changes.clone().position(|change| change.path == path);
        let index = index.unwrap_or_default();
        let (letter, what, color) = changes
            .clone()
            .nth(index)
            .map_or(("", "", MUTED), |change| mark(&change.status));
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let header = row()
            .debug_selector(move || format!("code-file-{index}"))
            .h(px(28.))
            .font_family(UI_FONT)
            .child(
                div()
                    .id(("code-file-status", index))
                    .flex_none()
                    .w(px(12.))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(color))
                    .aria_label(what)
                    .child(letter),
            )
            .child(
                row()
                    .flex_1()
                    .child(
                        div()
                            .flex_none()
                            .max_w_full()
                            .truncate()
                            .text_size(px(13.))
                            .child(SharedString::from(name.to_owned())),
                    )
                    .child(caption(folder.to_owned()).min_w_0().truncate()),
            );
        if t.repo.undo.as_ref() == Some(&path) {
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
        let app = cx.weak_entity();
        let key = t.key();
        let target = Target::file(path.clone());
        header
            .when(t.repo.changed_before(&path), |header| {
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
            .child(
                toolbar_button(("code-comment-file", index))
                    .debug_selector(move || format!("code-comment-file-{index}"))
                    .size(px(28.))
                    .p_0()
                    .accessibility_label(format!("Comment on {name}"))
                    .tooltip("Comment on file")
                    .child(icon("chat", 14, MUTED))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.comment_on(target.clone(), window, cx);
                    })),
            )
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

    fn code_source(&self, t: &Thread, source: &repository::Source, cx: &mut Context<Self>) -> Div {
        let target = Target::file(source.path.to_string());
        let (path, lines, line) = (source.path.clone(), source.lines.clone(), source.line);
        let widest = (0..lines.len()).max_by_key(|&i| lines[i].len());
        column()
            .flex_1()
            .min_h_0()
            .child(
                row()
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
                            .text_sm()
                            .child(source.path.clone()),
                    )
                    .child(
                        icon_button("code-comment-source", "chat", "Comment on file", false)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.comment_on(target.clone(), window, cx);
                            })),
                    ),
            )
            .children(self.source_comments(t, &source.path, cx))
            .child(
                div()
                    .debug_selector(|| "code-source".into())
                    .flex_1()
                    .min_h_0()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
                    .overflow_hidden()
                    .text_size(px(12.))
                    .line_height(px(19.))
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
                        .with_width_from_item(widest)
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
