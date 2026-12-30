//! Model choices belong to either the active thread or future threads on this
//! CLI account. Never copy attachments when saving or applying a preference.
mod commands;
pub(in crate::ui) use commands::Setting;
pub(super) use commands::SettingChoice;

use super::view::{agent_icon, caption, column, row, thread_item};
use super::*;
use crate::{
    theme::*,
    ui::{
        controls::{button, switch, toolbar_button, words},
        icons::icon,
    },
};
use gpui::{Anchor, Div, FontWeight, div, rgb};
use gpui_kit::component::{
    Disableable, Side,
    menu::{DropdownMenu, PopupMenuItem},
};

#[derive(Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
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

    /// A model with the effort its CLI suggests, if it names one.
    fn of(model: &Model) -> Self {
        Self {
            model: Some(model.id.clone()),
            effort: Some(model.default_effort.clone()).filter(|e| model.efforts.contains(e)),
        }
    }

    fn from_thread(t: &Thread) -> Self {
        Self {
            model: t.options.model.clone(),
            effort: t.options.effort.clone(),
        }
    }

    fn current(t: &Thread) -> Self {
        let mut choice = Self::from_thread(t);
        if choice.model.is_none() && !t.model.is_empty() {
            choice.model = Some(t.model.clone());
        }
        choice
    }

    fn model<'a>(&self, backend: &'a Backend) -> Option<&'a Model> {
        let id = self.model.as_ref()?;
        backend.models.iter().find(|m| m.id == *id)
    }

    fn with_effort(id: &str, effort: &str) -> Self {
        Self {
            model: Some(id.into()),
            effort: Some(effort.into()),
        }
    }

    /// Keep a valid effort when reselecting a model. A different model
    /// starts with its own supported default.
    fn for_model(&self, model: &Model) -> Self {
        if self.model.as_ref() == Some(&model.id)
            && self
                .effort
                .as_ref()
                .is_none_or(|e| model.efforts.contains(e))
        {
            self.clone()
        } else {
            Self::of(model)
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

    pub(super) fn remember_settings(&mut self, index: usize) {
        let t = &self.threads[index];
        let Some(id) = t.id.clone() else { return };
        let choice = (!t.archived && (t.options.model.is_some() || t.options.effort.is_some()))
            .then(|| Selection::from_thread(t));
        let grant = t
            .folder
            .as_ref()
            .filter(|_| !t.archived && t.permissions == Permissions::FullAccess)
            .map(|folder| folder.path().to_owned());
        let prefs = &mut self.backend_mut(t.agent).preferences;
        if let Some(path) = grant {
            prefs.full_access.insert(id.clone(), path);
        } else {
            prefs.full_access.remove(&id);
        }
        if let Some(choice) = choice {
            prefs.selections.insert(id, choice);
        } else {
            prefs.selections.remove(&id);
        }
        self.dirty = true;
    }
}

impl Coding {
    /// Gives new threads an exact model as soon as there is one to name.
    pub(super) fn name_models(&mut self) {
        let choices = Agent::ALL.map(|agent| {
            let backend = self.backend(agent);
            backend.settled().then(|| backend.default_choice())
        });
        for thread in &mut self.threads {
            if thread.options.model.is_none()
                && thread.unsent()
                && let Some(choice) = &choices[thread.agent as usize]
            {
                thread.options.model = choice.model.clone();
                thread.options.effort = choice.effort.clone();
            }
        }
    }
}

impl Backend {
    /// What a new thread uses: the choice saved in settings, or the model the
    /// CLI is set up with. Empty until the CLI has listed its models.
    pub(super) fn default_choice(&self) -> Selection {
        let saved = &self.preferences.defaults;
        if saved.model.is_some() {
            return saved.clone();
        }
        let mut models = self.models.iter();
        let model = models.find(|m| m.is_default).or(self.models.first());
        model.map_or_else(Selection::default, Selection::of)
    }

    /// The agent can take a message, and which model it would use is known.
    pub(super) fn settled(&self) -> bool {
        self.ready()
            && self.cache.is_some()
            && (!self.models_loading || self.default_choice().model.is_some())
    }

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

fn choice_item(
    app: &gpui::WeakEntity<CastleApp>,
    key: Key,
    scope: Scope,
    agent: Agent,
    label: String,
    choice: Selection,
) -> PopupMenuItem {
    thread_item(app, key, label, move |app, window, cx| {
        app.choose_code_model(scope, agent, &choice, window, cx);
    })
}

impl CastleApp {
    /// Choosing another agent's model for a thread also hands it to that agent.
    fn choose_code_model(
        &mut self,
        scope: Scope,
        agent: Agent,
        choice: &Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if scope == Scope::Defaults {
            self.coding.backend_mut(agent).preferences.defaults = choice.clone();
        } else {
            if self.coding.current().busy() {
                return;
            }
            self.choose_agent(agent, window, cx);
            let coding = &mut self.coding;
            let t = coding.current_mut();
            if t.agent != agent {
                return;
            }
            t.options.model = choice.model.clone();
            t.options.effort = choice.effort.clone();
            if scope == Scope::Composer {
                window.focus(&t.draft.focus_handle(cx), cx);
            }
            coding.remember_settings(coding.selected);
        }
        self.coding.dirty = true;
        cx.notify();
    }
}

pub(in crate::ui) fn choice_label(value: &str) -> String {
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

pub(super) fn section(label: impl Into<gpui::SharedString>) -> Div {
    column().pt(px(20.)).child(
        div()
            .text_size(px(12.5))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(MUTED))
            .child(label.into()),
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
        let current = if defaults {
            backend.default_choice()
        } else {
            Selection::current(t)
        };
        let selection_id = current.model.clone();
        let model = current.model(backend);
        let invalid_effort = current
            .effort
            .as_ref()
            .is_some_and(|e| model.is_some_and(|m| !m.efforts.contains(e)));
        let anchor = if composer {
            Anchor::BottomLeft
        } else {
            Anchor::TopRight
        };
        // Only while the CLI is still connecting or couldn't list its models.
        let label = current.model.clone().unwrap_or_else(|| agent.into());
        let title = match &current.model {
            Some(model) => format!("{agent} model · {model}"),
            None => format!("{agent} model"),
        };
        let effort = current.effort.clone();
        let mut controls = row().flex_wrap().gap_1();
        let trigger = toolbar_button(model_id)
            .debug_selector(move || model_id.into())
            .accessibility_label(title.clone())
            .tooltip(title)
            .disabled(!enabled)
            .max_w(px(if composer { 195. } else { 230. }))
            .text_color(rgb(QUIET))
            .child(agent_icon(selected))
            .child(div().truncate().min_w_0().text_size(px(13.)).child(label))
            // In the message box there are enough other shapes.
            .when(!composer, |button| {
                button.child(icon("chevron-down", 12, MUTED))
            });
        let app = cx.weak_entity();
        let agents = if !defaults && t.unsent() {
            Agent::ALL.to_vec()
        } else {
            vec![selected]
        };
        let menu = trigger.dropdown_menu_with_anchor(anchor, move |menu, window, cx| {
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
            let model_app = app.clone();
            let item = move |agent, label, choice, checked| {
                choice_item(&model_app, key, scope, agent, label, choice)
                    .icon(agent_icon(agent))
                    .checked(checked)
            };
            let mut obsolete = Vec::new();
            let mut has_main_items = false;
            for &agent in &agents {
                let backend = coding.backend(agent);
                let next_step = backend.next_step(agent);
                let has_main = backend.models.is_empty()
                    || backend.models.iter().any(|m| !m.is_obsolete)
                    || next_step.is_some();
                if has_main && has_main_items {
                    menu = menu.separator();
                }
                has_main_items |= has_main;
                let name = agent.name();
                if let Some((step, enabled)) = next_step {
                    let step = thread_item(&app, key, step, move |app, window, cx| {
                        app.choose_agent(agent, window, cx);
                    });
                    menu = menu.item(step.icon(agent_icon(agent)).disabled(!enabled));
                    continue;
                }
                // Another agent starts from its own defaults.
                let current = if agent == selected {
                    current.clone()
                } else {
                    backend.default_choice()
                };
                for m in &backend.models {
                    let choice = current.for_model(m);
                    let checked = agent == selected && choice.model == current.model;
                    if m.is_obsolete {
                        obsolete.push((agent, m.id.clone(), choice, checked));
                    } else {
                        menu = menu.item(item(agent, m.id.clone(), choice, checked));
                    }
                }
                if backend.models.is_empty() {
                    menu = menu.label(if backend.models_loading {
                        format!("Loading {name} models…")
                    } else {
                        format!("No {name} models available")
                    });
                }
            }
            if !obsolete.is_empty() {
                if has_main_items {
                    menu = menu.separator();
                }
                menu = menu.submenu("Obsolete", window, cx, move |menu, _, _| {
                    let mut menu = menu
                        .max_h(px(420.))
                        .scrollable(true)
                        .check_side(Side::Right);
                    for (agent, label, choice, checked) in &obsolete {
                        menu = menu.item(item(*agent, label.clone(), choice.clone(), *checked));
                    }
                    menu
                });
            }
            menu
        });
        controls = controls.child(menu);
        if let Some(model) = model.filter(|m| !m.efforts.is_empty()) {
            let active = effort.unwrap_or_else(|| model.default_effort.clone());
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
                    .text_color(rgb(QUIET))
                    .child(div().text_size(px(13.)).child(label))
                    .when(!composer, |button| {
                        button.child(icon("chevron-down", 12, MUTED))
                    })
                    .dropdown_menu_with_anchor(anchor, move |menu, _, _| {
                        let mut menu = menu.min_w(px(175.)).label("Reasoning effort");
                        for effort in &efforts {
                            let choice = Selection::with_effort(&id, effort);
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

    fn code_default_folder(&self, cx: &mut Context<Self>) -> Div {
        let projects = &self.coding.projects;
        let folder = projects.saved.folder.as_ref();
        let label = if folder.is_some() {
            "Change…"
        } else {
            "Choose folder…"
        };
        let path = folder.map_or("Not set".into(), |path| path.display().to_string());
        section("Default folder")
            .child(
                row()
                    .flex_wrap()
                    .child(
                        words(path)
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(QUIET)),
                    )
                    .child(
                        button("code-choose-default-folder", label)
                            .disabled(self.chooser_open)
                            .on_click(
                                cx.listener(|app, _, _, cx| app.choose_default_folder(cx)),
                            ),
                    )
                    .when(folder.is_some(), |row| {
                        row.child(button("code-clear-default-folder", "Clear").on_click(
                            cx.listener(|app, _, _, cx| app.set_default_folder(None, cx)),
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
                "Your first chat starts here. New chats keep the current project. The project menu lists Git repositories in this folder. Agents working in the default folder can edit everything in it.",
            ))
    }

    pub(super) fn code_settings(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let backend = coding.active();
        let agent = coding.agent();
        let mut settings = column().child(
            row()
                .flex_wrap()
                .child(words(coding.plan_label()))
                .child(caption(coding.usage_summary()).figures())
                .child(div().flex_1())
                .child(
                    button("code-refresh-models", "Refresh")
                        .text_color(rgb(QUIET))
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
            models = models.child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(words(label).text_color(rgb(QUIET)))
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
            .child(self.code_permissions(t, cx))
            .child(behavior);
        if t.folder.is_some() {
            settings = settings.child(section("Project context").child(self.code_memory(t, cx)));
        }
        settings
            .child(self.code_default_folder(cx))
            .child(self.code_shortcuts())
    }
}
