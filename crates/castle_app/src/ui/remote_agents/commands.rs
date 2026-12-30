//! Keep Castle commands out of prompts. Only the Mac can change permissions
//! or run Git commands. The device can select models advertised by this grant.
use super::*;
use crate::ui::{
    actions::{CycleAgentThread, ToggleAgentChanges},
    coding::{
        commands::{COMMIT, LocalCommand, REVIEW, branch_query},
        settings::Setting,
    },
};

impl RemoteAgents {
    fn setting(&self, setting: Setting, query: &str) -> Result<Choice, &'static str> {
        if setting == Setting::Permissions {
            return Err("Remote messages always use default permissions.");
        }
        let catalog = self
            .snapshot
            .as_ref()
            .and_then(|view| view.catalog.as_deref())
            .and_then(|choices| {
                choices
                    .iter()
                    .find(|c| Some(c.agent.as_str()) == self.agent())
            })
            .ok_or("Update Castle on the Mac to choose a model here.")?;
        if setting == Setting::Model {
            let model = catalog
                .models
                .iter()
                .find(|m| m.id == query)
                .ok_or("Choose a model below or type /model followed by its name.")?;
            return Ok(Choice {
                model: model.id.clone(),
                effort: model.default_effort.clone(),
            });
        }
        let mut choice = self.choice().cloned().ok_or("Choose a model first.")?;
        let effort = catalog
            .models
            .iter()
            .find(|m| m.id == choice.model)
            .and_then(|m| m.efforts.iter().find(|e| e.as_str() == query))
            .ok_or("Choose an effort below or type /effort followed by a supported level.")?;
        choice.effort = Some(effort.clone());
        Ok(choice)
    }
}

impl CastleApp {
    pub(super) fn remote_slash(&mut self, key: &str, prompt: &str, cx: &mut Context<Self>) -> bool {
        let text = prompt.trim();
        let r = &mut self.remote_agents;
        let command = LocalCommand::parse(text);
        if command.is_none() && !matches!(text, REVIEW | COMMIT) && branch_query(text).is_none() {
            return false;
        }
        let notice = match command {
            Some(LocalCommand::Changes) if r.selected().is_some_and(|t| t.has_changes) => {
                if !r.changes {
                    r.changes = true;
                    r.watch = None;
                    r.scroll = ScrollHandle::new();
                    r.filter = None;
                }
                None
            }
            Some(LocalCommand::Changes) => Some("No changes in the latest turn."),
            Some(LocalCommand::Setting(setting, query)) => match r.setting(setting, query) {
                Ok(choice) => {
                    r.choices.insert(key.to_owned(), choice);
                    None
                }
                Err(message) => Some(message),
            },
            Some(LocalCommand::Compact) => {
                if let Some(t) = r.selected()
                    && t.can_send
                    && t.chat.as_ref().is_some_and(|c| c.can_manage)
                {
                    let action = Action::Chat {
                        thread: t.id.clone(),
                        turn: t.turn.clone(),
                        command: ChatAction::Compact,
                    };
                    self.remote_action(action, Some((key.to_owned(), prompt.to_owned())), cx);
                    return true;
                }
                Some("Compact is available in an idle thread on an updated Mac.")
            }
            _ => Some("Run this command in Agents on the Mac."),
        };
        if notice.is_none() {
            r.drafts.remove(key);
        }
        r.notice = notice.map(str::to_owned);
        cx.notify();
        true
    }

    pub(in crate::ui) fn remote_changes_key(
        &mut self,
        _: &ToggleAgentChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.remote_agents.selected().is_some_and(|t| t.has_changes) {
            self.toggle_remote_changes(cx);
            self.focus_shell(window, cx);
        }
    }

    pub(in crate::ui) fn cycle_remote_thread(
        &mut self,
        action: &CycleAgentThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = &self.remote_agents;
        if let Some(input) = r.draft_key().and_then(|key| r.drafts.get(&key))
            && input.focus_handle(cx).is_focused(window)
        {
            let input = input.read(cx);
            let end = input.text().len();
            if input.selected_range() != (end..end) {
                cx.propagate();
                return;
            }
        }
        let Some(view) = &r.snapshot else { return };
        let mut order: Vec<_> = view.threads.iter().collect();
        order.sort_by_key(|t| !t.pinned);
        let count = order.len();
        if count == 0 {
            return;
        }
        let current = order
            .iter()
            .position(|t| matches!(&r.page,Page::Thread(id) if *id==t.id));
        let next = if action.forward {
            current.map_or(0, |i| (i + 1) % count)
        } else {
            current.unwrap_or(0).checked_sub(1).unwrap_or(count - 1)
        };
        if current == Some(next) {
            cx.propagate();
            return;
        }
        self.open_remote(Page::Thread(order[next].id.clone()), cx);
        self.focus_shell(window, cx);
    }

    pub(in crate::ui) fn remote_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        if !(k.modifiers.platform || k.modifiers.control) || event.is_held {
            return;
        }
        match k.key.as_str() {
            "n" if k.modifiers.shift => self.new_remote_thread(cx),
            "[" | "]" if k.modifiers.shift => self.cycle_remote_thread(
                &CycleAgentThread {
                    forward: k.key == "]",
                },
                window,
                cx,
            ),
            "." if let Some(t) = self.remote_agents.selected().filter(|t| t.can_stop) => {
                let action = Action::Stop {
                    thread: t.id.clone(),
                    turn: t.turn.clone(),
                };
                self.remote_action(action, None, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}
