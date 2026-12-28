//! Thread settings offered in the slash picker and accepted on direct send.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::ui::coding) enum Setting {
    Model,
    Effort,
    Permissions,
}

#[derive(Clone, PartialEq)]
enum Change {
    Model(Agent, Selection),
    Permissions(Permissions),
}

#[derive(Clone, PartialEq)]
pub(in crate::ui::coding) struct SettingChoice {
    pub setting: Setting,
    pub value: String,
    pub detail: String,
    change: Change,
}

impl Setting {
    pub(in crate::ui::coding) const fn name(self) -> &'static str {
        match self {
            Self::Model => "/model",
            Self::Effort => "/effort",
            Self::Permissions => "/permissions",
        }
    }

    pub(in crate::ui::coding) fn parse(text: &str) -> Option<(Self, &str)> {
        if !text.starts_with('/') || text.contains(['\n', '\r']) {
            return None;
        }
        let (name, query) = text.split_once([' ', '\t']).unwrap_or((text, ""));
        let setting = [Self::Model, Self::Effort, Self::Permissions]
            .into_iter()
            .find(|s| s.name() == name)?;
        Some((setting, query.trim()))
    }

    pub(in crate::ui::coding) fn choices(self, coding: &Coding, query: &str) -> Vec<SettingChoice> {
        let t = coding.current();
        let current = Selection::current(t);
        let query = query.to_ascii_lowercase();
        let mut choices = Vec::new();
        let mut offer = |value: String, mut detail: String, active: bool, change| {
            let key = value.to_ascii_lowercase();
            // Model families may occur in the middle of an ID. For efforts,
            // "high" should never select "xhigh" on its own.
            let prefix = key.starts_with(&query);
            if !(prefix || self == Self::Model && key.contains(&query)) {
                return;
            }
            if active {
                if !detail.is_empty() {
                    detail.push_str(" · ");
                }
                detail.push_str("Current");
            }
            let choice = SettingChoice {
                setting: self,
                value,
                detail,
                change,
            };
            choices.push(((key != query, !prefix), choice));
        };
        match self {
            Self::Model => {
                for agent in Agent::ALL {
                    let backend = coding.backend(agent);
                    if !backend.ready() || (agent != t.agent && !t.unsent()) {
                        continue;
                    }
                    let selection = if agent == t.agent {
                        current.clone()
                    } else {
                        backend.default_choice()
                    };
                    for model in &backend.models {
                        // Tab leaves only text in the draft. Keep a bare ID on the
                        // current agent and qualify a conflicting ID on the other.
                        let value = if agent != t.agent
                            && coding
                                .active()
                                .models
                                .iter()
                                .any(|m| m.id.eq_ignore_ascii_case(&model.id))
                        {
                            format!("{}/{}", agent.name().to_ascii_lowercase(), model.id)
                        } else {
                            model.id.clone()
                        };
                        let mut detail = agent.name().to_owned();
                        if model.is_obsolete {
                            detail.push_str(" · Obsolete");
                        }
                        offer(
                            value,
                            detail,
                            agent == t.agent && current.model.as_ref() == Some(&model.id),
                            Change::Model(agent, selection.for_model(model)),
                        );
                    }
                }
            }
            Self::Effort => {
                if let Some(model) = current.model(coding.active()) {
                    let active = current.effort.as_ref().unwrap_or(&model.default_effort);
                    for effort in &model.efforts {
                        let choice = Selection::with_effort(&model.id, effort);
                        let mut label = choice_label(effort);
                        if label.eq_ignore_ascii_case(effort) {
                            label.clear();
                        }
                        offer(
                            effort.clone(),
                            label,
                            effort == active,
                            Change::Model(t.agent, choice),
                        );
                    }
                }
            }
            Self::Permissions if coding.ready() => {
                for (value, label, mode) in [
                    ("default", permissions::DEFAULT, Permissions::Workspace),
                    ("full", permissions::FULL, Permissions::FullAccess),
                ] {
                    offer(
                        value.into(),
                        label.into(),
                        mode == t.permissions,
                        Change::Permissions(mode),
                    );
                }
            }
            Self::Permissions => {}
        }
        // Prefer an exact ID, then prefixes, retaining CLI order within a group.
        choices.sort_by_key(|(rank, _)| *rank);
        choices.into_iter().map(|(_, choice)| choice).collect()
    }

    pub(in crate::ui::coding) fn empty_message(self, coding: &Coding) -> &'static str {
        let backend = coding.active();
        if !backend.ready() {
            return "Waiting for the agent to connect…";
        }
        if self != Self::Permissions && backend.models_loading {
            return "Loading models…";
        }
        match self {
            Self::Model if backend.models.is_empty() => {
                "No models available. Refresh in /settings."
            }
            Self::Model => "No matching model.",
            Self::Effort
                if Selection::current(coding.current())
                    .model(backend)
                    .is_none_or(|m| m.efforts.is_empty()) =>
            {
                "No reasoning options for this model. Choose another with /model."
            }
            Self::Effort => "No matching reasoning effort.",
            Self::Permissions => "Choose default or full.",
        }
    }
}

impl CastleApp {
    pub(in crate::ui::coding) fn submit_setting(
        &mut self,
        setting: Setting,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Tab may have closed the picker, or the CLI catalog may have changed.
        let choice = setting
            .choices(&self.coding, query)
            .into_iter()
            .find(|choice| choice.value.eq_ignore_ascii_case(query));
        let t = self.coding.current_mut();
        if let Some(choice) = choice {
            t.history = None;
            t.set_draft(String::new(), window, cx);
            match choice.change {
                Change::Model(agent, choice) => {
                    self.choose_code_model(Scope::Composer, agent, &choice, window, cx);
                }
                Change::Permissions(mode) => self.choose_permissions(mode, window, cx),
            }
        } else {
            // An empty or invalid value stays editable and never becomes a prompt.
            t.set_draft(format!("{} {query}", setting.name()), window, cx);
            t.suggestions.reset();
        }
        self.focus_thread_draft(window, cx);
        self.coding.dirty = true;
        cx.notify();
    }
}
