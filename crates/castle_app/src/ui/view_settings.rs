use castle_runtime::UpdateViewPreference;
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, Pixels, Role, SharedString, Window,
    deferred, div, prelude::*, px, rgb, rgba,
};

use gpui_kit::component::{
    Disableable, Selectable, button::Button, input::InputState, popover::Popover,
};

use super::{
    CastleApp,
    actions::OpenSelected,
    controls::{form_input, primary_action, stone_button, words},
    icons::{ProjectIcon, icon, motion},
    panel::{afloat, joint, menu_rows},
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
    pub(super) sidebar_return_focus: Option<FocusHandle>,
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
            sidebar_return_focus: None,
            sidebar_motion: SidebarMotion::default(),
            narrow: false,
            trigger: cx.focus_handle(),
        }
    }

    pub(super) fn trigger(&self) -> &FocusHandle {
        &self.trigger
    }

    /// Whether the settings lie over the page, instead of only their menu.
    pub(super) fn covers_page(&self) -> bool {
        self.open && self.modal.is_some()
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
        if self.on_tablet() && (resized || !self.can_navigate_from_shell()) {
            self.tablet = Default::default();
        }
        if resized || self.library_chooser_visible || !narrow {
            self.view_settings.sidebar_revealed = false;
            self.view_settings.sidebar_return_focus = None;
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
            .offset(px(10.))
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
        let height = self.metrics().menu_row;
        let rows = if project {
            menu_rows()
                .child(
                    setting_row("view-back", "Back to menu", height, cx)
                        .child(icon("chevron-left", 14, MUTED))
                        .child(name("Project"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.view_settings.project = false;
                            this.view_settings.choosing_icon = false;
                            this.view_settings.name = None;
                            cx.notify();
                        })),
                )
                .child(joint())
                .child(self.project_settings(height, cx))
        } else {
            menu_rows()
                .child(
                    setting_row("view-project", "Project", height, cx)
                        .child(name("Project"))
                        .child(icon("chevron-right", 14, MUTED))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.view_settings.project = true;
                            cx.notify();
                        })),
                )
                .child(self.sync_setting(height, cx))
                .children(self.zoom_controls(cx))
                .child(
                    setting_row("view-open-settings", "Settings", height, cx)
                        .child(name("Settings"))
                        .when(!self.on_tablet(), |row| row.child(value("⌘,")))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_settings_modal(window, cx)),
                        ),
                )
        };
        afloat(div())
            .id("settings-panel")
            .on_action(cx.listener(|_, _: &OpenSelected, _, cx| cx.stop_propagation()))
            .w(px(316.))
            .max_w(window.viewport_size().width * 0.94)
            .max_h(window.viewport_size().height * 0.84)
            .overflow_y_scroll()
            .child(rows)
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

    fn sync_setting(&self, height: Pixels, cx: &mut Context<Self>) -> Button {
        let label = "Sync & devices";
        setting_row("view-cloud", label, height, cx)
            .tooltip(self.project_cloud.sync_description())
            .child(name(label).flex_none())
            .child(self.project_cloud.presence_badge())
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_view_settings(window, cx);
                this.show_cloud(cx);
            }))
    }

    fn project_settings(&self, height: Pixels, cx: &mut Context<Self>) -> Div {
        let name_row = if let Some(field) = &self.view_settings.name {
            div()
                .min_h(height)
                .px(px(5.))
                .py(px(3.))
                .flex()
                .items_center()
                .gap(px(6.))
                .on_action(cx.listener(|this, _: &SaveProjectName, window, cx| {
                    this.save_project_name(window, cx)
                }))
                .child(
                    form_input(field, "project-name-input", "Project name", SaveProjectName)
                        .flex_1(),
                )
                .child(primary_action("save-project-name", "Save", cx).on_click(
                    cx.listener(|this, _, window, cx| this.save_project_name(window, cx)),
                ))
                .into_any_element()
        } else {
            setting_row("view-project-name", "Project name", height, cx)
                .disabled(self.client.is_none() || self.switching_library)
                .child(name("Project name"))
                .child(value(self.project_name().unwrap_or_default()))
                .on_click(cx.listener(|this, _, window, cx| this.edit_project_name(window, cx)))
                .into_any_element()
        };
        let trash = self.client.is_some() && self.library_state.snapshot().is_some();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(name_row)
            .child(self.project_icon_setting(height, cx))
            .child(joint())
            .child(self.sync_setting(height, cx))
            .child(
                setting_row("view-switch-library", "Switch project", height, cx)
                    .child(name("Switch project"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_view_settings(window, cx);
                        this.show_library_chooser(cx);
                    })),
            )
            .when(trash, |rows| {
                rows.child(
                    setting_row("open-trash", "Trash", height, cx)
                        .child(name("Trash"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_view_settings(window, cx);
                            this.show_trash(cx);
                        })),
                )
            })
    }

    fn project_icon_setting(&self, height: Pixels, cx: &mut Context<Self>) -> Div {
        let current = self.project_icon();
        let expanded = self.view_settings.choosing_icon;
        let disabled = self.client.is_none() || self.switching_library;
        let trigger = setting_row("view-project-icon", "Project icon", height, cx)
            .accessibility_label(format!("Project icon, {}", current.label))
            .aria_expanded(expanded)
            .disabled(disabled)
            .child(name("Project icon"))
            .child(current.render(QUIET))
            .child(motion::disclosure(expanded, 14, MUTED))
            .on_click(cx.listener(|this, _, _, cx| {
                this.view_settings.choosing_icon = !this.view_settings.choosing_icon;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .child(trigger)
            .when(expanded, |row| {
                let choices = ProjectIcon::ALL.into_iter().map(|item| {
                    let selected = item.key == current.key;
                    let id = SharedString::from(format!("project-icon-{}", item.key));
                    stone_button(id.clone(), cx)
                        .debug_selector(move || id.to_string())
                        .size(px(if self.on_tablet() { 44. } else { 40. }))
                        .p_0()
                        .rounded(px(5.))
                        .accessibility_label(item.label)
                        .tooltip(item.label)
                        .disabled(disabled)
                        .selected(selected)
                        .toggled(selected)
                        .when(selected, |button| button.bg(rgb(BUTTON)))
                        .child(item.render(if selected { TEXT } else { MUTED }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_preference(
                                UpdateViewPreference::ProjectIcon(item.key.into()),
                                cx,
                            );
                        }))
                });
                row.child(
                    div()
                        .px(px(5.))
                        .pb(px(5.))
                        .flex()
                        .flex_wrap()
                        .gap(px(2.))
                        .children(choices),
                )
            })
    }
}

/// A row of the menu or the window. Its name and what it is set to go on it.
fn setting_row(id: &'static str, label: &'static str, height: Pixels, cx: &App) -> Button {
    stone_button(id, cx)
        .debug_selector(move || id.into())
        .accessibility_label(label)
        .w_full()
        .h(height)
        .px(px(10.))
        .rounded(px(5.))
}

fn name(text: &'static str) -> Div {
    words(text).flex_1().text_color(rgb(TEXT))
}

fn value(text: &str) -> Div {
    div()
        .min_w_0()
        .max_w(gpui::relative(0.5))
        .truncate()
        .text_size(px(UI_SIZE))
        .text_color(rgb(MUTED))
        .child(text.to_owned())
}
