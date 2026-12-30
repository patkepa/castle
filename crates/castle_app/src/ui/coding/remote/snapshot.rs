use super::*;
use agents::{Chat, Choice, Conversation, Line, LineInfo, Snapshot, Summary};
use castle_runtime::coding::StepKind;

impl Grant {
    fn catalog(&self, coding: &Coding, agent: Agent) -> agents::Catalog {
        let backend = coding.backend(agent);
        let models = chat::models(backend)
            .map(|m| {
                let efforts: Vec<_> = chat::efforts(m).cloned().collect();
                let default_effort = efforts
                    .contains(&m.default_effort)
                    .then(|| m.default_effort.clone());
                agents::Model {
                    id: m.id.clone(),
                    efforts,
                    default_effort,
                }
            })
            .collect();
        agents::Catalog {
            agent: agent.name().into(),
            models,
            default: choice(&backend.default_choice().options()),
            remaining: backend
                .account_usage
                .as_ref()
                .and_then(|u| u.groups.first())
                .and_then(|g| g.windows().map(|w| u32::from(w.remaining_percent)).min()),
        }
    }
}

fn choice(options: &Options) -> Option<Choice> {
    let model = options.model.as_ref().filter(|id| id.len() <= 128)?.clone();
    Some(Choice {
        model,
        effort: options.effort.clone().filter(|e| e.len() <= 48),
    })
}

impl Grant {
    pub(super) fn snapshot(
        &self,
        coding: &Coding,
        thread: Option<String>,
        revision: u64,
        changes: bool,
    ) -> Reply {
        let catalog: Vec<_> = Agent::ALL
            .into_iter()
            .filter(|a| {
                let backend = coding.backend(*a);
                backend.settled()
                    && backend.owner.is_some()
                    && self.owners.get(a) == backend.owner.as_ref()
            })
            .map(|a| self.catalog(coding, a))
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
                    branch: coding.branch(t).map(|branch| clipped(&branch, 96)),
                    pinned: coding.pinned(t),
                    unread: t.unread,
                    activity: t
                        .turns
                        .last()
                        .filter(|_| status == "Working")
                        .and_then(|turn| steps::current(&turn.items, t.checkout()))
                        .map(|s| clipped(&s, 96)),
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
            agents: catalog.iter().map(|c| c.agent.clone()).collect(),
            catalog: Some(catalog),
            accepts_context: true,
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
        let mut lines = Vec::new();
        let mut detail_budget: usize = 48 * 1024;
        let mut plan_budget: usize = 12 * 1024;
        let mut add = |line: fn(String) -> Line, value: &str, info: LineInfo| {
            if remaining == 0 || messages.len() == 160 {
                truncated = true;
                return false;
            }
            let limit = remaining.min(32 * 1024);
            truncated |= value.len() > limit;
            let text = clipped(value, limit);
            remaining = remaining.saturating_sub(text.len());
            messages.push(line(text));
            lines.push(info);
            true
        };
        if let Some(notice) = &thread.notice {
            add(Line::Error, notice, LineInfo::Notice);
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
                    if turn.stopped() {
                        LineInfo::Stopped
                    } else {
                        LineInfo::Text
                    },
                );
            }
            for item in turn.items.iter().rev() {
                let added = match &item.content {
                    Content::User(text) => add(Line::User, text, LineInfo::Text),
                    Content::Message(text) => add(Line::Agent, text, LineInfo::Text),
                    Content::Progress(text) => add(Line::Agent, text, LineInfo::Progress),
                    Content::Inspection { label, detail }
                    | Content::Activity { label, detail, .. } => {
                        let kind = match item.content {
                            Content::Activity { kind, .. } => kind,
                            _ => StepKind::Explore,
                        };
                        let detail = clipped(detail, detail_budget.min(16 * 1024));
                        detail_budget = detail_budget.saturating_sub(detail.len());
                        let diff = matches!(item.content, Content::Activity { diff: true, .. });
                        add(Line::Step, label, LineInfo::Step { kind, detail, diff })
                    }
                };
                if !added {
                    break 'turns;
                }
            }
            let plan = turn
                .plan
                .iter()
                .take(64)
                .map_while(|(step, status)| {
                    if plan_budget == 0 {
                        return None;
                    }
                    let step = clipped(step, plan_budget.min(512));
                    let status = clipped(status, 24);
                    plan_budget = plan_budget.saturating_sub(step.len() + status.len() + 1);
                    Some((step, status))
                })
                .collect();
            if !add(
                Line::User,
                &turn.prompt,
                LineInfo::Prompt {
                    plan,
                    duration_ms: turn.duration_ms,
                },
            ) {
                break;
            }
        }
        messages.reverse();
        lines.reverse();
        let queue = thread
            .queue
            .iter()
            .filter_map(|m| {
                let (grant, id) = m.remote.as_ref()?;
                (grant == &self.id).then(|| agents::Queued {
                    id: id.clone(),
                    prompt: m.prompt.clone(),
                    choice: choice(&m.options),
                    records: m
                        .options
                        .attachments
                        .iter()
                        .filter_map(Attachment::record)
                        .collect(),
                })
            })
            .collect();
        Conversation {
            chat: Some(Chat {
                lines,
                queue,
                choice: choice(&thread.options),
                elapsed_ms: thread.started.map(|s| s.elapsed().as_millis() as u64),
                can_manage: thread.can_change() && self.access != Access::View,
                can_queue: self.can_queue(thread),
                can_steer: self.can_steer(thread),
                paused: thread.queue_paused,
                can_resume: self.can_resume(coding, thread),
                approval_diff: thread.approvals.front().is_some_and(|a| a.diff),
            }),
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
