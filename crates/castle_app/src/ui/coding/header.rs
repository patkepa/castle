//! The conversation title and branch, followed by its Git totals and actions.
use super::view::{row, worktree_mark};
use super::*;
use crate::{
    theme::*,
    ui::{
        brick::{GAP, aside},
        controls::{glyph_button, stone_button, toolbar_button, words},
        icons::glyph,
    },
};
use gpui::{Div, div, rgb};
use gpui_kit::component::{
    Disableable, Selectable,
    button::Button,
    input::{Enter, Input, InputState},
    menu::ContextMenuExt,
    tooltip::Tooltip,
};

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
            .size_full()
            .gap(px(4.))
            .pl(px(6.))
            .pr(px(15.))
            .child(self.code_thread_name(thread, cx));
        if open && let Some(branch) = coding.branch(thread) {
            let worktree = thread.place().is_some_and(Workspace::in_worktree);
            title = title.child(
                row()
                    .id("code-branch")
                    .debug_selector(|| "code-branch".into())
                    .gap(px(5.))
                    .flex_none()
                    .max_w(gpui::relative(0.45))
                    .child(aside(format!("on {branch}")).min_w_0().truncate())
                    .when(worktree, |row| {
                        row.child(worktree_mark("code-worktree".into()))
                    })
                    .tooltip(move |window, cx| Tooltip::new(branch.clone()).build(window, cx)),
            );
        }
        let key = thread.key();
        div()
            .id("code-header")
            .debug_selector(|| "code-header".into())
            .w_full()
            .flex_none()
            .flex()
            .gap(px(GAP))
            .pb(px(GAP))
            .when(thread.renaming.is_none(), |bar| {
                self.document_drag_source(bar, cx)
            })
            .child(self.on_stone(title).flex_1().min_w_0())
            .when(open && thread.folder.is_some(), |bar| {
                #[cfg(target_os = "macos")]
                let bar = bar.child(self.on_stone(self.code_open_in(thread, cx)));
                bar.child(self.on_choice(
                    self.code_changes_button(thread, cx),
                    thread.panel == Panel::Changes,
                ))
            })
            .when(open && thread.id.is_some(), |bar| {
                let pinned = coding.pinned(thread);
                let label = if pinned { "Unpin thread" } else { "Pin thread" };
                bar.child(
                    self.on_choice(
                        glyph_button("code-pin", "pin", label, pinned, cx)
                            .toggled(pinned)
                            .bg(gpui::transparent_black())
                            .on_click(cx.listener(|app, _, _, cx| app.pin_code_thread(cx))),
                        pinned,
                    ),
                )
                .child(
                    self.on_stone(
                        self.code_archive_button("code-archive", key, QUIET, cx)
                            .debug_selector(|| "code-archive".into())
                            .h_full()
                            .w(px(42.))
                            .rounded(px(4.))
                            .disabled(!thread.can_archive(cx)),
                    ),
                )
            })
            .context_menu(thread_menu::build(cx.weak_entity(), key))
    }

    fn code_changes_button(&self, thread: &Thread, cx: &Context<Self>) -> Button {
        let shown = thread.panel == Panel::Changes;
        let button = stone_button("code-changes", cx)
            .debug_selector(|| "code-changes".into())
            .disabled(!self.coding.ready() || thread.blocked())
            .selected(shown)
            .toggled(shown)
            .when(shown, |button| button.bg(gpui::transparent_black()))
            .on_click(
                cx.listener(|app, _, window, cx| app.set_code_panel(Panel::Changes, window, cx)),
            );
        let ink = rgb(if shown { TEXT } else { QUIET });
        let Some(status) = &thread.repo.status else {
            return button
                .accessibility_label("Changes")
                .child(words("Changes").text_color(ink));
        };
        let (added, removed) = changes::line_counts(status);
        let files = match status.changes.len() {
            0 => "No changes".into(),
            1 => "Changes in 1 file".into(),
            n => format!("Changes in {n} files"),
        };
        let counts = match status.changes.len() {
            0 => files.clone(),
            _ => transcript::in_words(added, removed),
        };
        button
            .accessibility_label(format!(
                "{files}, lines added {added}, lines removed {removed}"
            ))
            .tooltip(files)
            .child(words(counts).figures().text_color(ink))
    }

    pub(super) fn code_archive_button(
        &self,
        id: impl Into<gpui::ElementId>,
        key: Key,
        color: u32,
        cx: &Context<Self>,
    ) -> Button {
        stone_button(id, cx)
            .px_0()
            .accessibility_label("Archive thread")
            .tooltip("Archive thread")
            .child(glyph("archive", 14., color))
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
                            .h(px(30.))
                            .text_size(px(UI_SIZE))
                            .rounded(px(5.)),
                    ),
            );
        }
        let title = thread.title();
        let name = words(title.clone())
            .min_w_0()
            .truncate()
            .text_color(rgb(TEXT));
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
