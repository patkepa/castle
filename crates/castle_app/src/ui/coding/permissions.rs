//! Both controls change the same thread grant. Messages never carry a grant
//! through the queue, a recovered draft, or a fork.
use super::{
    composer::tool,
    settings::section,
    view::{caption, row, thread_item},
    *,
};
use crate::{
    theme::*,
    ui::{controls::words, icons::icon},
};
use gpui::{Anchor, Div, PromptLevel, rgb};
use gpui_kit::component::{Disableable, Side, menu::DropdownMenu};

pub(super) const DEFAULT: &str = "Default permissions";
pub(super) const FULL: &str = "Full access";

impl Thread {
    // The CLI binds permissions at the start of a turn. A running turn,
    // including its steers and approvals, keeps the original grant.
    fn can_set_permissions(&self) -> bool {
        matches!(self.activity, Activity::Idle | Activity::Working) && !self.archived
    }
}

impl Coding {
    fn set_permissions(&mut self, permissions: Permissions, cx: &mut Context<CastleApp>) {
        self.current_mut().permissions = permissions;
        self.remember_settings(self.selected);
        cx.notify();
    }
}

impl CastleApp {
    pub(super) fn choose_permissions(
        &mut self,
        permissions: Permissions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current();
        if !t.can_set_permissions() || t.permissions == permissions {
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
            Some("The agent can run commands, use the network and change or delete files outside the project without asking. This applies to future turns, including queued messages. The current turn keeps its permissions. Castle remembers your choice for this thread on this device."),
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
                    if t.can_set_permissions()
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
        let label = if full {
            FULL
        } else if composer_width.is_some_and(|width| width < 460.) {
            // Leave room for Queue and Steer when a turn starts.
            "Default access"
        } else {
            DEFAULT
        };
        let title = if t.busy() {
            format!("Next turn · {label}")
        } else {
            format!("Thread permissions · {label}")
        };
        let heading = if t.busy() {
            "Permissions from the next turn"
        } else {
            "Permissions for this thread"
        };
        let app = cx.weak_entity();
        let key = t.key();
        tool(id)
            .debug_selector(move || id.into())
            .label(if t.busy() {
                if full {
                    "Next · Full access"
                } else {
                    "Next · Default"
                }
            } else {
                label
            })
            .accessibility_label(title.clone())
            .tooltip(title)
            .disabled(!t.can_set_permissions() || !self.coding.ready() || t.folder.is_none())
            .when(composer_width.is_none(), |button| {
                button.child(icon("chevron-down", 12, MUTED))
            })
            .dropdown_menu_with_anchor(anchor, move |menu, _, _| {
                let item = |label, permissions| {
                    thread_item(&app, key, label, move |app, window, cx| {
                        app.choose_permissions(permissions, window, cx);
                    })
                };
                menu.min_w(px(210.))
                    .check_side(Side::Right)
                    .label(heading)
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
                    .child(words("This thread").text_color(rgb(QUIET)))
                    .child(self.code_permissions_picker(t, None, cx)),
            )
            .child(caption(hint))
            .when(t.folder.is_none(), |s| {
                s.child(caption("Choose a project to change permissions."))
            })
            .when(t.busy(), |s| {
                s.child(caption(
                    "Changes apply to the next turn. Stop this turn to end its current access.",
                ))
            })
    }
}
