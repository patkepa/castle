//! Model choices belong to either the active thread or future threads on this
//! CLI account. Never copy attachments when saving or applying a preference.
use super::view::{agent_icon, caption, column, row, thread_item};
use super::*;
use crate::{
    theme::*,
    ui::{
        controls::{button, switch, toolbar_button},
        icons::icon,
    },
};
use gpui::{Anchor, Div, FontWeight, div, rgb};
use gpui_kit::component::{
    Disableable, Side,
    menu::{DropdownMenu, PopupMenuItem},
};

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub(super) struct Selection {
    model: Option<String>,
    effort: Option<String>,
}

impl Selection {
    pub(super) fn options(&self) -> Options {
        Options {
            model: self.model.clone(),
            effort: self.effort.clone(),
            ..Default::default()
        }
    }

    fn from_thread(t: &Thread) -> Self {
        Self {
            model: t.options.model.clone(),
            effort: t.options.effort.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Composer,
    Thread,
    Defaults,
}

impl Coding {
    pub(super) fn plan_label(&self) -> String {
        let connection = &self.active().connection;
        if self.agent() == Agent::Claude {
            // The CLI already gives the plan its full name.
            return match connection {
                Connection::Ready(plan) => plan.clone(),
                _ => "Claude".into(),
            };
        }
        let Connection::Ready(plan) = connection else {
            return "ChatGPT".into();
        };
        match plan.as_str() {
            "" | "unknown" => "ChatGPT".into(),
            "prolite" => "ChatGPT Pro Lite".into(),
            "promax" => "ChatGPT Pro Max".into(),
            _ => format!("ChatGPT {}", choice_label(&plan.replace('_', " "))),
        }
    }

    pub(super) fn refresh_models(&mut self, agent: Agent) {
        if !self.backend(agent).models_loading {
            let loading = self.send_to(agent, Action::Models);
            let backend = self.backend_mut(agent);
            backend.models_loading = loading;
            backend.model_error = (!loading).then(|| format!("{} is disconnected.", agent.name()));
        }
    }

    pub(super) fn sync_send_key(&self, cx: &mut Context<CastleApp>) {
        let send = !self.newline_on_enter();
        for t in &self.threads {
            t.draft.update(cx, |draft, cx| {
                draft.set_submit_on_enter(send, cx);
            });
        }
    }

    pub(super) fn remember_model(&mut self, index: usize) {
        let t = &self.threads[index];
        let Some(id) = t.id.clone() else { return };
        let choice = (!t.archived && (t.options.model.is_some() || t.options.effort.is_some()))
            .then(|| Selection::from_thread(t));
        let selections = &mut self.backend_mut(t.agent).preferences.selections;
        if let Some(choice) = choice {
            selections.insert(id, choice);
        } else {
            selections.remove(&id);
        }
        self.dirty = true;
    }
}

impl Backend {
    /// What to do before this agent has models to offer, and whether that is
    /// up to the user.
    fn next_step(&self, agent: Agent) -> Option<(String, bool)> {
        let step = match self.connection {
            Connection::Ready(_) => return None,
            Connection::Checking => "Connecting to",
            Connection::Missing => "Install",
            Connection::SignedOut | Connection::SigningIn => "Sign in to",
            Connection::Failed => "Reconnect",
        };
        let waiting = matches!(self.connection, Connection::Checking);
        Some((format!("{step} {}…", agent.name()), !waiting))
    }
}

/// Choosing another agent's model for a thread also hands it to that agent.
fn choice_item(
    app: &gpui::WeakEntity<CastleApp>,
    key: Key,
    scope: Scope,
    agent: Agent,
    label: String,
    choice: Selection,
) -> PopupMenuItem {
    thread_item(app, key, label, move |app, window, cx| {
        if scope == Scope::Defaults {
            app.coding.backend_mut(agent).preferences.defaults = choice.clone();
        } else {
            if app.coding.current().busy() {
                return;
            }
            app.choose_agent(agent, window, cx);
            let coding = &mut app.coding;
            let t = coding.current_mut();
            if t.agent != agent {
                return;
            }
            t.options.model = choice.model.clone();
            t.options.effort = choice.effort.clone();
            if scope == Scope::Composer {
                window.focus(&t.draft.focus_handle(cx), cx);
            }
            coding.remember_model(coding.selected);
        }
        app.coding.dirty = true;
        cx.notify();
    })
}

fn choice_label(value: &str) -> String {
    match value {
        "xhigh" => "Extra high".into(),
        "" => "Default".into(),
        _ => {
            let mut letters = value.chars();
            format!(
                "{}{}",
                letters.next().unwrap().to_uppercase(),
                letters.as_str()
            )
        }
    }
}

pub(super) fn section(label: &'static str) -> Div {
    column()
        .pt_3()
        .pb_2()
        .border_t_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
}

impl CastleApp {
    /// One menu for the agent and its model. A thread keeps its agent after the
    /// first message, and defaults belong to the agent being shown.
    pub(super) fn code_model_picker(&self, scope: Scope, cx: &Context<Self>) -> Div {
        let coding = &self.coding;
        let backend = coding.active();
        let t = coding.current();
        let selected = t.agent;
        let agent = selected.name();
        let key = t.key();
        let defaults = scope == Scope::Defaults;
        let composer = scope == Scope::Composer;
        let enabled = defaults || !t.busy();
        let (model_id, effort_id) = match scope {
            Scope::Composer => ("code-model", "code-effort"),
            Scope::Thread => ("code-thread-model", "code-thread-effort"),
            Scope::Defaults => ("code-default-model", "code-default-effort"),
        };
        let mut current = if defaults {
            backend.preferences.defaults.clone()
        } else {
            Selection::from_thread(t)
        };
        if !defaults && current.model.is_none() && !t.model.is_empty() {
            current.model = Some(t.model.clone());
        }
        let selection_id = current.model.clone();
        let model = backend
            .models
            .iter()
            .find(|m| Some(&m.id) == current.model.as_ref());
        let invalid_effort = current
            .effort
            .as_ref()
            .is_some_and(|e| model.is_some_and(|m| !m.efforts.contains(e)));
        let anchor = if composer {
            Anchor::BottomLeft
        } else {
            Anchor::TopRight
        };
        let label = current
            .model
            .clone()
            .unwrap_or_else(|| format!("{agent} default"));
        let title = format!("{agent} model · {label}");
        let mut controls = row().flex_wrap().gap_1();
        let trigger = toolbar_button(model_id)
            .debug_selector(move || model_id.into())
            .accessibility_label(title.clone())
            .tooltip(title)
            .disabled(!enabled)
            .max_w(px(if composer { 195. } else { 230. }))
            .child(agent_icon(selected))
            .child(div().truncate().min_w_0().text_sm().child(label))
            .child(icon("chevron-down", 12, MUTED));
        let app = cx.weak_entity();
        let allow_default = defaults || t.id.is_none();
        let agents = if !defaults && t.unsent() {
            Agent::ALL.to_vec()
        } else {
            vec![selected]
        };
        let menu = trigger.dropdown_menu_with_anchor(anchor, move |menu, _, cx| {
            let Some(view) = app.upgrade() else {
                return menu;
            };
            let coding = &view.read(cx).coding;
            let mut menu = menu
                .min_w(px(195.))
                .max_h(px(420.))
                .scrollable(true)
                .check_side(Side::Right)
                .label("Model");
            for &agent in &agents {
                let backend = coding.backend(agent);
                let name = agent.name();
                if let Some((step, enabled)) = backend.next_step(agent) {
                    let step = thread_item(&app, key, step, move |app, window, cx| {
                        app.choose_agent(agent, window, cx);
                    });
                    menu = menu
                        .item(step.icon(agent_icon(agent)).disabled(!enabled))
                        .separator();
                    continue;
                }
                // Another agent starts from its own defaults.
                let current = if agent == selected {
                    &current
                } else {
                    &backend.preferences.defaults
                };
                let item = |label: String, choice: Selection| {
                    let checked = agent == selected && choice.model == current.model;
                    choice_item(&app, key, scope, agent, label, choice)
                        .icon(agent_icon(agent))
                        .checked(checked)
                };
                if allow_default {
                    menu = menu.item(item(format!("{name} default"), Selection::default()));
                }
                for m in &backend.models {
                    let listed = |effort: &String| m.efforts.contains(effort);
                    let choice = if current.model.as_ref() == Some(&m.id)
                        && current.effort.as_ref().is_none_or(listed)
                    {
                        current.clone()
                    } else {
                        Selection {
                            model: Some(m.id.clone()),
                            effort: Some(m.default_effort.clone()).filter(listed),
                        }
                    };
                    menu = menu.item(item(m.id.clone(), choice));
                }
                if backend.models.is_empty() {
                    menu = menu.label(if backend.models_loading {
                        format!("Loading {name} models…")
                    } else {
                        format!("No {name} models available")
                    });
                }
                menu = menu.separator();
            }
            let mut refresh = agents.clone();
            refresh.retain(|&agent| coding.backend(agent).ready());
            let loading = refresh.iter().all(|&a| coding.backend(a).models_loading);
            menu.item(
                thread_item(&app, key, "Refresh models", move |app, _, cx| {
                    for &agent in &refresh {
                        app.coding.refresh_models(agent);
                    }
                    cx.notify();
                })
                .disabled(loading),
            )
        });
        controls = controls.child(menu);
        if let Some(model) = model.filter(|m| !m.efforts.is_empty()) {
            let active = if defaults {
                &backend.preferences.defaults.effort
            } else {
                &t.options.effort
            };
            let active = active.as_ref().unwrap_or(&model.default_effort).clone();
            let label = choice_label(&active);
            let title = format!("Reasoning effort · {label}");
            let app = cx.weak_entity();
            let id = model.id.clone();
            let efforts = model.efforts.clone();
            controls = controls.child(
                toolbar_button(effort_id)
                    .debug_selector(move || effort_id.into())
                    .accessibility_label(title.clone())
                    .tooltip(title)
                    .disabled(!enabled)
                    .label(label)
                    .child(icon("chevron-down", 12, MUTED))
                    .dropdown_menu_with_anchor(anchor, move |menu, _, _| {
                        let mut menu = menu.min_w(px(175.)).label("Reasoning effort");
                        for effort in &efforts {
                            let choice = Selection {
                                model: Some(id.clone()),
                                effort: Some(effort.clone()),
                            };
                            menu = menu.item(
                                choice_item(
                                    &app,
                                    key,
                                    scope,
                                    selected,
                                    choice_label(effort),
                                    choice,
                                )
                                .checked(effort == &active),
                            );
                        }
                        menu
                    }),
            );
        }
        if !composer
            && !backend.models.is_empty()
            && backend.model_error.is_none()
            && let Some(id) = selection_id
        {
            if model.is_none() {
                return column().child(controls).child(
                    caption(format!(
                        "{agent} no longer lists {id}. Choose another model."
                    ))
                    .text_color(rgb(WAITING)),
                );
            }
            if invalid_effort {
                return column().child(controls).child(
                    caption("This effort is unavailable. Select the model again to reset it.")
                        .text_color(rgb(WAITING)),
                );
            }
        }
        controls
    }

    fn code_development_folder(&self, cx: &mut Context<Self>) -> Div {
        let projects = &self.coding.projects;
        let folder = projects.saved.folder.as_ref();
        let label = if folder.is_some() {
            "Change…"
        } else {
            "Choose folder…"
        };
        let path = folder.map_or("Not set".into(), |path| path.display().to_string());
        section("Development folder")
            .child(
                row()
                    .flex_wrap()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(path),
                    )
                    .child(
                        button("code-choose-development", label)
                            .disabled(self.chooser_open)
                            .on_click(
                                cx.listener(|app, _, _, cx| app.choose_development_folder(cx)),
                            ),
                    )
                    .when(folder.is_some(), |row| {
                        row.child(button("code-clear-development", "Clear").on_click(
                            cx.listener(|app, _, _, cx| app.set_development_folder(None, cx)),
                        ))
                    }),
            )
            .children(
                projects
                    .error
                    .as_ref()
                    .map(|error| caption(error.clone()).text_color(rgb(WAITING))),
            )
            .child(caption(
                "The folder that holds your projects. Castle finds their Git worktrees and shows them under one project in the sidebar.",
            ))
    }

    pub(super) fn code_settings(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let backend = coding.active();
        let agent = coding.agent();
        let mut settings = column().child(
            row()
                .flex_wrap()
                .child(icon("person", 15, MUTED))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(coding.plan_label()),
                )
                .child(caption(coding.usage_summary()))
                .child(div().flex_1())
                .child(
                    button("code-refresh-models", "Refresh")
                        .child(icon("refresh", 14, MUTED))
                        .disabled(backend.models_loading)
                        .tooltip("Refresh models and usage")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.coding.refresh_models(app.coding.agent());
                            cx.notify();
                        })),
                ),
        );
        let mut models = section("Model and reasoning");
        for (scope, label) in [
            (Scope::Thread, "This thread".to_owned()),
            (Scope::Defaults, format!("New {} threads", agent.name())),
        ] {
            if scope == Scope::Thread && t.folder.is_none() {
                continue;
            }
            models = models.child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(div().text_sm().text_color(rgb(TEXT_SECONDARY)).child(label))
                    .child(self.code_model_picker(scope, cx)),
            );
        }
        let hint = if t.busy() {
            "You can change this thread’s model when the turn ends."
        } else {
            "Choose a model to see reasoning options. Defaults apply to this account."
        };
        models = models.child(caption(hint));
        if let Some(error) = &backend.model_error {
            models = models
                .child(caption(format!("Couldn’t load models. {error}")).text_color(rgb(WAITING)));
        } else if backend.models.is_empty() {
            models = models.child(caption(if backend.models_loading {
                "Loading models…".into()
            } else {
                format!("{} returned no models. Refresh to try again.", agent.name())
            }));
        }
        let enter = !coding.newline_on_enter();
        let mut behavior = section("Composer")
            .child(div().debug_selector(|| "code-send-on-enter".into()).child(
                switch("code-send-on-enter", "Send with Return", enter)
                    .on_change(cx.listener(|app, value: &bool, _, cx| {
                        for agent in Agent::ALL {
                            let preferences = &mut app.coding.backend_mut(agent).preferences;
                            preferences.newline_on_enter = !*value;
                        }
                        app.coding.sync_send_key(cx);
                        app.coding.dirty = true;
                        cx.notify();
                    })),
            ))
            .child(caption(if enter {
                "Return sends or queues a message. Shift-Return adds a line."
            } else {
                "Return adds a line. Use ⌘Return to send, or Queue during a turn. ⌘Return steers a running turn."
            }));
        if cfg!(target_os = "macos") {
            behavior = behavior
                .child(div().debug_selector(|| "code-notify".into()).child(
                    switch("code-notify", "Desktop notifications", coding.notify()).on_change(
                        cx.listener(|app, value: &bool, _, cx| {
                            for agent in Agent::ALL {
                                app.coding.backend_mut(agent).preferences.notify = *value;
                            }
                            if *value {
                                recovery::notify(-1);
                            }
                            app.coding.dirty = true;
                            cx.notify();
                        }),
                    ),
                ))
                .child(caption(
                    "Notify me when a background thread finishes or needs input.",
                ));
        }
        settings = settings
            .child(models)
            .child(behavior)
            .child(self.code_development_folder(cx));
        if t.folder.is_some() {
            settings = settings.child(section("Project context").child(self.code_memory(t, cx)));
        }
        settings.child(section("Workspace access")
            .child(caption(match agent {
                Agent::Codex => "Codex can edit project files and run commands without asking first. Network access is restricted.",
                Agent::Claude => "Claude can edit project files and run sandboxed commands without asking first. Network access and anything outside the project need approval. Your Claude Code settings, hooks, plugins and MCP servers also apply.",
            })))
    }
}
