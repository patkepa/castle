//! Both controls change the same thread grant. Messages never carry a grant
//! through the queue, a recovered draft, or a fork.
use super::{
    settings::section,
    view::{caption, row, thread_item},
    *,
};
use crate::{
    theme::*,
    ui::{controls::toolbar_button, icons::icon},
};
use gpui::{Anchor, Div, PromptLevel, div, rgb, svg};
use gpui_kit::{
    assets::IconName,
    component::{Disableable, Side, menu::DropdownMenu},
};

const DEFAULT: &str = "Default permissions";
const FULL: &str = "Full access";

impl Coding {
    fn set_permissions(&mut self, permissions: Permissions, cx: &mut Context<CastleApp>) {
        self.current_mut().permissions = permissions;
        self.remember_settings(self.selected);
        cx.notify();
    }
}

impl CastleApp {
    fn choose_permissions(
        &mut self,
        permissions: Permissions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current();
        if t.busy() || t.permissions == permissions {
            return;
        }
        if permissions == Permissions::Workspace {
            self.coding.set_permissions(permissions, cx);
            return;
        }
        let Some(folder) = t.folder.clone() else {
            return;
        };
        let (key, agent, id) = (t.key(), t.agent, t.id.clone());
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Give {} full access in this thread?", agent.name()),
            Some("The agent can run commands, use the network and change or delete files outside the project without asking. This includes queued messages. Castle remembers your choice for this thread on this device."),
            &["Cancel", "Allow full access"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() != Some(1) {
                return;
            }
            let _ = this.update_in(cx, |app, _, cx| {
                let coding = &mut app.coding;
                // An unsent chat can change projects, agents or resume a different
                // conversation while retaining the same composer.
                if coding.selected_thread_key() == Some(key) && coding.ready() {
                    let t = coding.current();
                    if !t.busy()
                        && t.agent == agent
                        && t.id == id
                        && t.folder.as_ref().map(Workspace::path) == Some(folder.path())
                        && folder.verify().is_ok()
                    {
                        coding.set_permissions(permissions, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn code_permissions_picker(
        &self,
        t: &Thread,
        composer_width: Option<f32>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, anchor) = if composer_width.is_some() {
            ("code-permissions", Anchor::BottomLeft)
        } else {
            ("code-thread-permissions", Anchor::TopRight)
        };
        let full = t.permissions == Permissions::FullAccess;
        let (label, shield, color) = if full {
            (FULL, IconName::ShieldOff, WAITING)
        } else {
            (DEFAULT, IconName::Shield, MUTED)
        };
        let title = format!("Thread permissions · {label}");
        let app = cx.weak_entity();
        let key = t.key();
        toolbar_button(id)
            .debug_selector(move || id.into())
            .accessibility_label(title.clone())
            .tooltip(title)
            .disabled(t.busy() || !self.coding.ready() || t.folder.is_none())
            .child(
                svg()
                    .path(shield.path())
                    .size(px(15.))
                    .flex_none()
                    .text_color(rgb(color)),
            )
            .when(
                full || composer_width.is_none_or(|width| width >= 720.),
                |button| {
                    button
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(if full { WAITING } else { TEXT_SECONDARY }))
                                .child(label),
                        )
                        .child(icon("chevron-down", 12, MUTED))
                },
            )
            .dropdown_menu_with_anchor(anchor, move |menu, _, _| {
                let item = |label, permissions| {
                    thread_item(&app, key, label, move |app, window, cx| {
                        app.choose_permissions(permissions, window, cx);
                    })
                };
                menu.min_w(px(210.))
                    .check_side(Side::Right)
                    .label("Permissions for this thread")
                    .item(item(DEFAULT, Permissions::Workspace).checked(!full))
                    .item(item(FULL, Permissions::FullAccess).checked(full))
            })
    }

    pub(super) fn code_permissions(&self, t: &Thread, cx: &Context<Self>) -> Div {
        let hint = match t.permissions {
            Permissions::Workspace => {
                "The agent can edit project files and run sandboxed commands. It can ask for network access and other permissions."
            }
            Permissions::FullAccess => {
                "The agent can run commands, use the network and edit files outside the project without routine approvals."
            }
        };
        section("Permissions")
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child("This thread"),
                    )
                    .child(self.code_permissions_picker(t, None, cx)),
            )
            .child(caption(hint))
            .when(t.folder.is_none(), |s| {
                s.child(caption("Choose a project to change permissions."))
            })
            .when(t.busy(), |s| {
                s.child(caption("You can change permissions when the turn ends."))
            })
    }
}
