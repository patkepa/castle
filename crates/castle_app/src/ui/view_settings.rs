use castle_runtime::UpdateViewPreference;
use gpui::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, Role, SharedString, Window, deferred,
    div, prelude::*, px, rgb, rgba,
};

use gpui_kit::component::{
    Disableable, Selectable, button::Button, input::InputState, popover::Popover,
};

use super::{
    CastleApp,
    actions::OpenSelected,
    controls::{form_input, primary_action, toolbar_button},
    icons::{ProjectIcon, icon, motion},
    sidebar::{SidebarMotion, sidebar_overlaps},
};
use crate::theme::*;

mod modal;
use modal::Section;

gpui::actions!(castle, [SaveProjectName]);

pub(super) struct ViewSettings {
    modal: Option<Section>,
    dialog_focus: FocusHandle,
    project: bool,
    name: Option<Entity<InputState>>,
    pub(super) open: bool,
    choosing_icon: bool,
    pub(super) sidebar_revealed: bool,
    pub(super) sidebar_motion: SidebarMotion,
    /// The window has no room for a sidebar beside the page.
    pub(super) narrow: bool,
    trigger: FocusHandle,
}

impl ViewSettings {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            open: false,
            modal: None,
            dialog_focus: cx.focus_handle(),
            project: false,
            name: None,
            choosing_icon: false,
            sidebar_revealed: false,
            sidebar_motion: SidebarMotion::default(),
            narrow: false,
            trigger: cx.focus_handle(),
        }
    }

    pub(super) fn trigger(&self) -> &FocusHandle {
        &self.trigger
    }
}

impl CastleApp {
    pub(super) fn sync_view_settings(&mut self, window: &Window) {
        if self.search_palette.is_some() || self.library_chooser_visible {
            self.view_settings.open = false;
        }
        if !self.view_settings.open {
            self.view_settings.choosing_icon = false;
            self.view_settings.modal = None;
            self.view_settings.project = false;
            self.view_settings.name = None;
        }
        let narrow = !self.on_phone() && sidebar_overlaps(window.viewport_size().width.into());
        let resized = std::mem::replace(&mut self.view_settings.narrow, narrow) != narrow;
        let auto_hidden =
            self.library_state.preferences().auto_hide_sidebar && window.is_window_active();
        if self.on_tablet() && (resized || !self.can_navigate_from_shell()) {
            self.tablet = Default::default();
        }
        if resized || self.library_chooser_visible || !(narrow || auto_hidden) {
            self.view_settings.sidebar_revealed = false;
        }
    }

    pub(super) fn settings_popover(
        &self,
        trigger: Button,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Popover {
        let popover_open = self.view_settings.open && self.view_settings.modal.is_none();
        Popover::new("view-settings")
            .trigger(trigger)
            .open(popover_open)
            .appearance(false)
            .offset(px(15.))
            .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                if this.view_settings.modal.is_some() {
                    return;
                }
                if *open {
                    this.view_settings.open = true;
                    cx.notify();
                } else {
                    this.close_view_settings(window, cx);
                }
            }))
            .when(popover_open, |popup| {
                popup.child(self.render_view_settings(window, cx))
            })
    }

    pub(super) fn close_view_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.view_settings.open {
            return;
        }
        self.view_settings.open = false;
        self.view_settings.trigger.focus(window, cx);
        cx.notify();
    }

    pub(super) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view_settings.open = true;
        self.view_settings.modal = Some(Section::Project);
        self.view_settings.choosing_icon = false;
        self.view_settings.dialog_focus.focus(window, cx);
        cx.notify();
    }

    fn render_view_settings(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.view_settings.project;
        let row_height = self.metrics().sidebar_row;
        div()
            .id("settings-panel")
            .on_action(cx.listener(|_, _: &OpenSelected, _, cx| cx.stop_propagation()))
            .w(px(if project { 316. } else { 228. }))
            .max_w(window.viewport_size().width * 0.94)
            .max_h(window.viewport_size().height * 0.84)
            .overflow_y_scroll()
            .rounded_lg()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(RAISED))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .when(!project, |menu| {
                menu.child(
                    menu_button("view-project", "Project", "folder-close")
                        .h(row_height)
                        .child(icon("chevron-right", 14, MUTED))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.view_settings.project = true;
                            cx.notify();
                        })),
                )
                .child(
                    menu_button("view-open-settings", "Settings", "cog")
                        .h(row_height)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_settings_modal(window, cx)),
                        ),
                )
            })
            .when(project, |menu| {
                menu.child(
                    menu_button("view-back", "Project", "chevron-left")
                        .h(row_height)
                        .accessibility_label("Back to menu")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.view_settings.project = false;
                            this.view_settings.choosing_icon = false;
                            this.view_settings.name = None;
                            cx.notify();
                        })),
                )
                .child(divider())
                .child(self.project_settings(cx))
            })
            .map(|menu| super::motion::popover("settings-in", menu))
    }

    fn edit_project_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.project_name().unwrap_or_default().to_owned();
        let fallback = self
            .default_project_name()
            .unwrap_or("Project name")
            .to_owned();
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(fallback));
        field.update(cx, |input, cx| input.set_value(name, window, cx));
        window.focus(&field.focus_handle(cx), cx);
        self.view_settings.name = Some(field);
        cx.notify();
    }

    fn save_project_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &self.view_settings.name else {
            return;
        };
        let name = field.read(cx).value().trim().to_owned();
        if self.project_name() == Some(&name)
            || self.update_preference(UpdateViewPreference::ProjectName(name), cx)
        {
            self.view_settings.name = None;
            if self.view_settings.modal.is_some() {
                self.view_settings.dialog_focus.focus(window, cx);
            } else {
                self.view_settings.trigger.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn project_settings(&self, cx: &mut Context<Self>) -> Div {
        let height = self.metrics().sidebar_row;
        let mut rows = div().flex().flex_col().gap_1().flex_none();
        if let Some(field) = &self.view_settings.name {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .p_1()
                    .gap_2()
                    .on_action(cx.listener(|this, _: &SaveProjectName, window, cx| {
                        this.save_project_name(window, cx)
                    }))
                    .child(
                        form_input(field, "project-name-input", "Project name", SaveProjectName)
                            .flex_1(),
                    )
                    .child(primary_action("save-project-name", "Save", cx).on_click(
                        cx.listener(|this, _, window, cx| this.save_project_name(window, cx)),
                    )),
            );
        } else {
            rows = rows.child(
                setting_row("view-project-name", "Project name")
                    .h(height)
                    .disabled(self.client.is_none() || self.switching_library)
                    .child(value(self.project_name().unwrap_or_default()))
                    .child(icon("edit", 14, MUTED))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.edit_project_name(window, cx)),
                    ),
            );
        }
        rows.child(self.project_icon_setting(cx))
            .child(divider())
            .child(
                menu_button("view-cloud", "Sync & devices", "globe-network")
                    .h(height)
                    .child(value(self.project_cloud.label().unwrap_or("Not connected")))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_view_settings(window, cx);
                        this.show_cloud(cx);
                    })),
            )
            .child(
                menu_button("view-switch-library", "Switch project", "exchange")
                    .h(height)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_view_settings(window, cx);
                        this.show_library_chooser(cx);
                    })),
            )
            .when(
                self.client.is_some() && self.library_state.snapshot().is_some(),
                |rows| {
                    rows.child(
                        menu_button("open-trash", "Trash", "trash")
                            .h(height)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_view_settings(window, cx);
                                this.show_trash(cx);
                            })),
                    )
                },
            )
    }

    fn project_icon_setting(&self, cx: &mut Context<Self>) -> Div {
        let current = self.project_icon();
        let expanded = self.view_settings.choosing_icon;
        let disabled = self.client.is_none() || self.switching_library;
        let trigger = setting_row("view-project-icon", "Project icon")
            .h(self.metrics().sidebar_row)
            .accessibility_label(format!("Project icon, {}", current.label))
            .aria_expanded(expanded)
            .disabled(disabled)
            .child(current.render(TEXT_SECONDARY))
            .child(motion::disclosure(expanded, 14, MUTED))
            .on_click(cx.listener(|this, _, _, cx| {
                this.view_settings.choosing_icon = !this.view_settings.choosing_icon;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(trigger)
            .when(expanded, |row| {
                let choices = ProjectIcon::ALL.into_iter().map(|item| {
                    let selected = item.key == current.key;
                    let id = SharedString::from(format!("project-icon-{}", item.key));
                    toolbar_button(id.clone())
                        .debug_selector(move || id.to_string())
                        .size(px(44.))
                        .p_0()
                        .rounded(px(6.))
                        .accessibility_label(item.label)
                        .tooltip(item.label)
                        .disabled(disabled)
                        .selected(selected)
                        .toggled(selected)
                        .when(selected, |button| {
                            button.border_1().border_color(rgb(ACCENT)).bg(rgb(ACTIVE))
                        })
                        .child(item.render(if selected {
                            ACCENT_HOVER
                        } else {
                            TEXT_SECONDARY
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_preference(
                                UpdateViewPreference::ProjectIcon(item.key.into()),
                                cx,
                            );
                        }))
                });
                row.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_1()
                        .children(choices),
                )
            })
    }
}

fn divider() -> Div {
    div().my_1().h(px(1.)).flex_none().bg(rgb(LINE))
}

fn value(text: &str) -> Div {
    div()
        .min_w_0()
        .max_w(gpui::relative(0.5))
        .truncate()
        .text_sm()
        .text_color(rgb(MUTED))
        .child(text.to_owned())
}

fn menu_button(id: &'static str, label: &'static str, glyph: &'static str) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .accessibility_label(label)
        .w_full()
        .child(icon(glyph, 16, TEXT_SECONDARY))
        .child(div().flex_1().child(label))
}

fn setting_row(id: &'static str, label: &'static str) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .accessibility_label(label)
        .w_full()
        .child(div().flex_1().child(label))
}
