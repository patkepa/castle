//! Adapt bounded wire snapshots to the same turn views and list state as the Mac.
//! No workspace, local agent session or provider identifier is needed here.
use super::*;
use castle_runtime::{
    agents::{Conversation, Line, LineInfo, Summary},
    coding::Item,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::ui) struct RemoteHistory {
    pub(in crate::ui) transcript: Transcript,
    pub(in crate::ui) turns: Vec<Turn>,
    id: String,
    agent: String,
    started: Option<Instant>,
    stopping: bool,
    waiting: bool,
    busy: bool,
    truncated: bool,
}

impl RemoteHistory {
    pub(in crate::ui) fn receive(&mut self, t: &Conversation, summary: &Summary) {
        let turns = turns(t);
        let reset = self.id != t.id
            || self.turns.first().map(|t| &t.prompt) != turns.first().map(|t| &t.prompt);
        if reset {
            self.transcript.replace(turns.len());
        } else {
            let follow = self.transcript.distance_to_end() < px(60.);
            self.transcript.sync(turns.len(), false);
            if follow {
                self.transcript.follow();
            }
        }
        self.id.clone_from(&t.id);
        self.agent.clone_from(&summary.agent);
        self.waiting = t.pending.is_some();
        self.stopping = summary.status == "Stopping";
        self.busy = t.can_stop || self.stopping || summary.status == "Busy";
        self.truncated = t.truncated;
        self.started = (t.can_stop || self.stopping).then(|| {
            if let Some(ms) = t.chat.as_ref().and_then(|chat| chat.elapsed_ms) {
                let now = Instant::now();
                now.checked_sub(Duration::from_millis(ms)).unwrap_or(now)
            } else if !reset {
                self.started.unwrap_or_else(Instant::now)
            } else {
                Instant::now()
            }
        });
        self.turns = turns;
    }

    fn view(&self) -> Chat<'_> {
        Chat {
            local: None,
            turns: &self.turns,
            agent: &self.agent,
            transcript: &self.transcript,
            started: self.started,
            waiting: self.waiting,
            stopping: self.stopping,
            busy: self.busy,
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn remote_transcript(&self, cx: &mut Context<Self>) -> Div {
        let history = &self.remote_agents.history;
        let render = cx.processor(|app, index: usize, _, cx| {
            let history = &app.remote_agents.history;
            let Some(turn) = history.turns.get(index) else {
                return div().into_any_element();
            };
            div()
                .w_full()
                .when(index == 0 && history.truncated, |row| {
                    row.child(caption("Earlier messages are available on the Mac.").pt(px(12.)))
                })
                .child(app.code_turn(&history.view(), index, turn, cx))
                .into_any_element()
        });
        let transcript = &history.transcript;
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .debug_selector(|| "remote-messages".into())
            .child(crate::ui::elastic::elastic(
                "remote-transcript",
                gpui::list(transcript.list.clone(), render).size_full(),
                &transcript.list,
            ))
            .when(transcript.distance_to_end() > px(100.), |body| {
                body.child(self.code_latest(cx))
            })
    }
}

fn turns(t: &Conversation) -> Vec<Turn> {
    let info = t
        .chat
        .as_ref()
        .filter(|chat| chat.lines.len() == t.messages.len());
    let mut turns = Vec::new();
    for (index, line) in t.messages.iter().enumerate() {
        let meta = info.map(|chat| &chat.lines[index]);
        if let Line::User(prompt) = line
            && (meta.is_none() || matches!(meta, Some(LineInfo::Prompt { .. })))
        {
            let mut turn = Turn {
                prompt: prompt.clone(),
                ..Default::default()
            };
            if let Some(LineInfo::Prompt { plan, duration_ms }) = meta {
                turn.plan.clone_from(plan);
                turn.duration_ms = *duration_ms;
            }
            turns.push(turn);
            continue;
        }
        if turns.is_empty() {
            turns.push(Turn::default());
        }
        let turn = turns.last_mut().unwrap();
        let content = match (line, meta) {
            (Line::User(text), _) => Content::User(text.clone()),
            (Line::Agent(text), Some(LineInfo::Progress)) => Content::Progress(text.clone()),
            (Line::Agent(text), _) => Content::Message(text.clone()),
            (Line::Step(_), Some(LineInfo::Stopped)) => {
                turn.error = Some("Stopped".into());
                continue;
            }
            (Line::Step(label), Some(LineInfo::Step { kind, detail, diff })) => Content::Activity {
                kind: *kind,
                label: label.clone(),
                detail: detail.clone(),
                diff: *diff,
            },
            (Line::Step(label), _) => Content::Progress(label.clone()),
            (Line::Error(error), _) => {
                if let Some(previous) = &mut turn.error {
                    previous.push('\n');
                    previous.push_str(error);
                } else {
                    turn.error = Some(error.clone());
                }
                continue;
            }
        };
        turn.items.push(Item {
            id: index.to_string(),
            content,
        });
    }
    turns
}
