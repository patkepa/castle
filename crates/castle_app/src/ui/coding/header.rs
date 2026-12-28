//! The conversation title and branch, followed by its Git totals and actions.
use super::view::{caption, row, worktree_mark};
use super::*;
use crate::{
    theme::*,
    ui::{controls::toolbar_button, icons::motion},
};
use gpui::{Div, FontWeight, div, rgb, svg};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable, Selectable,
        button::Button,
        input::{Enter, Input, InputState},
        menu::ContextMenuExt,
        tooltip::Tooltip,
    },
};

/// Keep the sidebar actions and thread controls on the same baseline.
pub(super) fn header_row() -> Div {
    row()
        .h(px(46.))
        .gap_1()
        .flex_none()
        .border_b_1()
        .border_color(rgb(LINE_SOFT))
}

impl CastleApp {
    pub(in crate::ui) fn toggle_agent_changes(
        &mut self,
        _: &crate::ui::actions::ToggleAgentChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let thread = self.coding.current();
        if self.coding.ready() && thread.folder.is_some() && !thread.blocked() {
            self.set_code_panel(Panel::Changes, window, cx);
            // Keep the next bracket out of the draft so it can toggle Changes again.
            window.focus(&self.coding.current().page_focus, cx);
        }
    }

    pub(super) fn code_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let coding = &self.coding;
        let thread = coding.current();
        let open = coding.open();
        let mut title = row()
            .flex_1()
            .gap_1()
            .child(self.code_thread_name(thread, cx));
        if open && let Some(branch) = coding.branch(thread) {
            let worktree = thread.place().is_some_and(Workspace::in_worktree);
            title = title.child(
                row()
                    .id("code-branch")
                    .debug_selector(|| "code-branch".into())
                    .gap_1()
                    .flex_none()
                    .max_w(gpui::relative(0.45))
                    .child(
                        svg()
                            .path(IconName::GitBranch.path())
                            .size(px(14.))
                            .flex_none()
                            .text_color(rgb(MUTED)),
                    )
                    .child(caption(branch.clone()).min_w_0().truncate())
                    .when(worktree, |row| {
                        row.child(caption("·"))
                            .child(worktree_mark("code-worktree".into()))
                    })
                    .tooltip(move |window, cx| Tooltip::new(branch.clone()).build(window, cx)),
            );
        }
        let key = thread.key();
        header_row()
            .id("code-header")
            .debug_selector(|| "code-header".into())
            .w_full()
            .px_3()
            .when(thread.renaming.is_none(), |bar| {
                self.document_drag_source(bar, cx)
            })
            .child(title)
            .when(open && thread.folder.is_some(), |bar| {
                #[cfg(target_os = "macos")]
                let bar = bar.child(self.code_open_in(thread, cx));
                bar.child(self.code_changes_button(thread, cx))
            })
            .when(open && thread.id.is_some(), |bar| {
                let pinned = coding.pinned(thread);
                let label = if pinned { "Unpin thread" } else { "Pin thread" };
                bar.child(
                    toolbar_button("code-pin")
                        .debug_selector(|| "code-pin".into())
                        .size(px(28.))
                        .p_0()
                        .accessibility_label(label)
                        .tooltip(label)
                        .selected(pinned)
                        .toggled(pinned)
                        .when(pinned, |button| button.bg(rgb(ACTIVE)))
                        .child(motion::pin(format!("code-pin-{key}"), pinned))
                        .on_click(cx.listener(|app, _, _, cx| app.pin_code_thread(cx))),
                )
                .child(
                    self.code_archive_button("code-archive", key, cx)
                        .debug_selector(|| "code-archive".into())
                        .disabled(!thread.can_archive(cx)),
                )
            })
            .context_menu(thread_menu::build(cx.weak_entity(), key))
    }

    fn code_changes_button(&self, thread: &Thread, cx: &Context<Self>) -> Button {
        let shown = thread.panel == Panel::Changes;
        let button = toolbar_button("code-changes")
            .debug_selector(|| "code-changes".into())
            .disabled(!self.coding.ready() || thread.blocked())
            .selected(shown)
            .toggled(shown)
            .when(shown, |button| button.bg(rgb(ACTIVE)))
            .on_click(
                cx.listener(|app, _, window, cx| app.set_code_panel(Panel::Changes, window, cx)),
            );
        let Some(status) = &thread.repo.status else {
            return button
                .accessibility_label("Changes")
                .tooltip("Changes")
                .child(
                    svg()
                        .path(IconName::Diff.path())
                        .size(px(16.))
                        .text_color(rgb(MUTED)),
                );
        };
        let (added, removed) = changes::line_counts(status);
        let files = match status.changes.len() {
            0 => "No changes".into(),
            1 => "Changes in 1 file".into(),
            n => format!("Changes in {n} files"),
        };
        button
            .accessibility_label(format!(
                "{files}, lines added {added}, lines removed {removed}"
            ))
            .tooltip(files)
            .children(transcript::change_counts(added, removed))
    }

    pub(super) fn code_archive_button(
        &self,
        id: impl Into<gpui::ElementId>,
        key: Key,
        cx: &Context<Self>,
    ) -> Button {
        toolbar_button(id)
            .size(px(28.))
            .p_0()
            .accessibility_label("Archive thread")
            .tooltip("Archive thread")
            .child(
                svg()
                    .path(IconName::Archive.path())
                    .size(px(16.))
                    .text_color(rgb(MUTED)),
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.archive_thread(key, cx);
            }))
    }

    /// The thread's title. Clicking it is the way to change it.
    fn code_thread_name(&self, thread: &Thread, cx: &mut Context<Self>) -> Div {
        let place = div().min_w_0().flex().items_center();
        if let Some(input) = &thread.renaming {
            return place.flex_1().max_w(px(420.)).child(
                div()
                    .debug_selector(|| "code-title-field".into())
                    .key_context("CastleTextInput")
                    .w_full()
                    .on_action(cx.listener(|app, _: &Enter, window, cx| {
                        cx.stop_propagation();
                        app.finish_code_rename(true, window, cx);
                    }))
                    .on_mouse_down_out(cx.listener(|app, _, window, cx| {
                        app.finish_code_rename(true, window, cx);
                    }))
                    .child(
                        Input::new(input)
                            .id("code-title-input")
                            .aria_label("Thread title")
                            .h(px(28.))
                            .text_sm(),
                    ),
            );
        }
        let title = thread.title();
        let name = div()
            .min_w_0()
            .truncate()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(TEXT))
            .child(title.clone());
        if !thread.can_change() {
            return place.child(name.px_2());
        }
        place.child(
            toolbar_button("code-title")
                .debug_selector(|| "code-title".into())
                .min_w_0()
                .flex_shrink(1.)
                .accessibility_label(format!("Rename {title}"))
                .tooltip("Rename thread")
                .child(name)
                .on_click(cx.listener(|app, _, window, cx| app.begin_code_rename(window, cx))),
        )
    }

    pub(super) fn begin_code_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if !thread.can_change() || thread.renaming.is_some() {
            return;
        }
        let title = thread.title();
        self.close_sidebar_overlay(cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Thread title")
                .default_value(title)
        });
        input.update(cx, |input, cx| input.select_all(window, cx));
        window.focus(&input.focus_handle(cx), cx);
        self.coding.current_mut().renaming = Some(input);
        cx.notify();
    }

    /// Whether a title was being changed.
    pub(super) fn finish_code_rename(
        &mut self,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(thread) = self.coding.threads.get_mut(self.coding.selected) else {
            return false;
        };
        let Some(input) = thread.renaming.take() else {
            return false;
        };
        // A press elsewhere is about to move the focus itself.
        if input.focus_handle(cx).is_focused(window) {
            window.focus(&thread.draft.focus_handle(cx), cx);
        }
        let name = input.read(cx).value().trim().to_owned();
        if save && thread.can_change() && !name.is_empty() && name != thread.title() {
            thread.title_task = None;
            let key = thread.key();
            self.coding.send(Action::Rename { key, name });
        }
        cx.notify();
        true
    }

    fn pin_code_thread(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.coding.current().id.clone() {
            let pins = &mut self.coding.active_mut().preferences.pins;
            if !pins.remove(&id) {
                pins.insert(id);
            }
            self.coding.dirty = true;
            cx.notify();
        }
    }
}
