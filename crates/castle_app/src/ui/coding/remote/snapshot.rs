use super::*;
use agents::{Conversation, Line, Snapshot, Summary};

impl Grant {
    pub(super) fn snapshot(
        &self,
        coding: &Coding,
        thread: Option<String>,
        revision: u64,
        changes: bool,
    ) -> Reply {
        let agents = Agent::ALL
            .into_iter()
            .filter(|a| {
                let backend = coding.backend(*a);
                backend.settled()
                    && backend.owner.is_some()
                    && self.owners.get(a) == backend.owner.as_ref()
            })
            .map(|a| a.name().into())
            .collect();
        let mut selected = None;
        let threads = coding
            .threads
            .iter()
            .rev()
            .filter(|t| !t.turns.is_empty() && self.contains(coding, t))
            .take(100)
            .map(|t| {
                if thread.as_deref() == Some(&t.remote_id) {
                    selected = Some(self.conversation(coding, t, changes));
                }
                let status = match t.activity {
                    Activity::Idle => t.last_result.unwrap_or("Ready"),
                    Activity::Stopping => "Stopping",
                    Activity::Working if t.asking() => "Needs input",
                    Activity::Working => "Working",
                    _ => "Busy",
                };
                Summary {
                    id: t.remote_id.clone(),
                    title: clipped(&t.title(), 180),
                    agent: t.agent.name().into(),
                    status: status.into(),
                }
            })
            .collect();
        Reply::Snapshot(Box::new(Snapshot {
            revision,
            grant: self.id.clone(),
            ticket: self.ticket.clone(),
            accepted: self.accepted.clone(),
            access: self.access,
            agents,
            threads,
            selected,
            folder: self
                .folder
                .path()
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        }))
    }

    fn conversation(&self, coding: &Coding, thread: &Thread, changes: bool) -> Conversation {
        // Walk from the tail so a long session never crowds out the live reply.
        let mut messages = Vec::new();
        let mut remaining = 96 * 1024;
        let mut truncated = thread.partial;
        let mut add = |line: fn(String) -> Line, value: &str| {
            if remaining == 0 || messages.len() == 160 {
                truncated = true;
                return false;
            }
            let limit = remaining.min(32 * 1024);
            truncated |= value.len() > limit;
            let text = clipped(value, limit);
            remaining = remaining.saturating_sub(text.len());
            messages.push(line(text));
            true
        };
        if let Some(notice) = &thread.notice {
            add(Line::Error, notice);
        }
        'turns: for turn in thread.turns.iter().rev() {
            if let Some(error) = &turn.error {
                add(
                    if turn.stopped() {
                        Line::Step
                    } else {
                        Line::Error
                    },
                    error,
                );
            }
            for item in turn.items.iter().rev() {
                let added = match &item.content {
                    Content::User(text) => add(Line::User, text),
                    Content::Message(text) | Content::Progress(text) => add(Line::Agent, text),
                    Content::Inspection { label, .. } | Content::Activity { label, .. } => {
                        add(Line::Step, label)
                    }
                };
                if !added {
                    break 'turns;
                }
            }
            if !add(Line::User, &turn.prompt) {
                break;
            }
        }
        messages.reverse();
        Conversation {
            id: thread.remote_id.clone(),
            turn: thread.remote_turn.clone(),
            can_send: self.can_send(coding, thread),
            can_stop: thread.activity == Activity::Working,
            messages,
            truncated,
            pending: pending(thread),
            has_changes: thread.turns.last().is_some_and(|t| !t.diff.is_empty()),
            diff: thread
                .turns
                .last()
                .filter(|_| changes)
                .map(|t| clipped(&t.diff, 96 * 1024))
                .unwrap_or_default(),
        }
    }
}

fn clipped(text: &str, bytes: usize) -> String {
    if text.len() <= bytes {
        return text.into();
    }
    format!(
        "{}… [continued on Mac]",
        &text[..text.floor_char_boundary(bytes)]
    )
}
