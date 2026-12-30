//! Mobile clients own only navigation, drafts and a bounded view of the Mac.
//! One foreground watch follows the selected thread. Mutations never enter
//! the project outbox and are never retried, even on a lost acknowledgement.
#[cfg(test)]
mod tests;
mod view;

use super::*;
use castle_runtime::{
    CloudClient, CloudRequest,
    agents::{Access, Action, Conversation, Pending, Reply, Request, Snapshot},
    cloud_response_status,
};
use gpui_kit::component::input::{InputEvent, TextareaState};
use std::{collections::HashMap, time::Duration};

#[derive(Default, PartialEq)]
enum Page {
    #[default]
    List,
    New(String),
    Thread(String),
}

#[derive(Default, PartialEq)]
enum Connection {
    #[default]
    Connecting,
    Unpaired,
    Unavailable,
    NoAccess,
    Offline,
    Live,
}

struct Transport(fn(&str, Request) -> Result<Reply, Connection>);

impl Default for Transport {
    fn default() -> Self {
        Self(exchange)
    }
}

#[derive(Default)]
pub(super) struct RemoteAgents {
    transport: Transport,
    activation: Option<gpui::Subscription>,
    endpoint: Option<String>,
    // Outside Agents, follow summaries only unless the user opens a request.
    watch: Option<(Option<String>, Task<()>)>,
    command: Option<Task<()>>,
    connection: Connection,
    page: Page,
    // Reviewing a request never changes the open thread or its draft.
    inbox_thread: Option<String>,
    grant: Option<String>,
    snapshot: Option<Box<Snapshot>>,
    drafts: HashMap<String, Entity<TextareaState>>,
    scroll: ScrollHandle,
    changes: bool,
    pub(super) notice: Option<String>,
    uncertain: Option<Submission>,
}

struct Submission {
    started: bool,
    ticket: String,
    draft: Option<(String, String)>,
}

impl RemoteAgents {
    pub(super) fn in_thread(&self) -> bool {
        self.page != Page::List
    }

    fn selected(&self) -> Option<&Conversation> {
        let Page::Thread(id) = &self.page else {
            return None;
        };
        self.snapshot
            .as_ref()?
            .selected
            .as_ref()
            .filter(|t| &t.id == id)
    }

    fn draft_key(&self) -> Option<String> {
        if self.snapshot.as_ref()?.access == Access::View {
            return None;
        }
        match &self.page {
            Page::List => None,
            Page::New(agent) => Some(format!("new-{agent}")),
            Page::Thread(id) => {
                let t = self.selected()?;
                if let Some(Pending::Question { request, index, .. }) = &t.pending {
                    Some(format!("{id}-{}-{request}-{index}", t.turn))
                } else {
                    Some(id.clone())
                }
            }
        }
    }

    fn open(&mut self, page: Page) {
        self.page = page;
        self.changes = false;
        self.scroll = ScrollHandle::new();
        self.watch = None;
        self.notice = None;
        if let Some(view) = self.snapshot.as_mut() {
            view.selected = None;
        }
    }

    fn clear(&mut self) {
        self.snapshot = None;
        self.grant = None;
        self.inbox_thread = None;
        self.drafts.clear();
        self.uncertain = None;
        self.open(Page::List);
    }

    fn accepted(&mut self, submission: Submission, thread: String, cx: &mut Context<CastleApp>) {
        if let Some((key, sent)) = submission.draft
            && self
                .drafts
                .get(&key)
                .is_some_and(|input| input.read(cx).value() == sent)
        {
            self.drafts.remove(&key);
        }
        if submission.started && matches!(self.page, Page::New(_)) {
            self.open(Page::Thread(thread));
        }
        self.notice = None;
        self.scroll.scroll_to_bottom();
    }

    fn receive(&mut self, result: Result<Reply, Connection>, cx: &mut Context<CastleApp>) {
        self.connection = match result {
            Ok(Reply::Snapshot(view)) => {
                if self.grant.as_ref().is_some_and(|id| id != &view.grant) {
                    self.clear();
                }
                self.grant = Some(view.grant.clone());
                if self.inbox_thread.as_ref().is_some_and(|id| {
                    view.access != Access::Approve
                        || !view
                            .threads
                            .iter()
                            .any(|t| t.id == *id && t.status == "Needs input")
                }) {
                    self.inbox_thread = None;
                }
                if let Some(submission) = self.uncertain.take() {
                    if let Some((ticket, thread)) = &view.accepted
                        && ticket == &submission.ticket
                    {
                        self.accepted(submission, thread.clone(), cx);
                    } else {
                        self.notice = Some(
                            "Delivery unconfirmed. Check the thread before sending again.".into(),
                        );
                    }
                }
                if let Page::Thread(id) = &self.page
                    && !view.threads.iter().any(|t| &t.id == id)
                {
                    self.open(Page::List);
                    self.notice = Some("That thread is no longer shared.".into());
                }
                if view.selected.as_ref().is_some_and(|t| {
                    !t.has_changes && matches!(&self.page, Page::Thread(id) if *id == t.id)
                }) {
                    self.changes = false;
                }
                let near_bottom = self.scroll.max_offset().y + self.scroll.offset().y < px(60.);
                if !self.changes && (self.selected().is_none() || near_bottom) {
                    self.scroll.scroll_to_bottom();
                }
                self.snapshot = Some(view);
                Connection::Live
            }
            Ok(Reply::Unchanged) => Connection::Live,
            Ok(Reply::NoAccess) => {
                self.clear();
                Connection::NoAccess
            }
            Err(Connection::Unpaired) => {
                self.clear();
                Connection::Unpaired
            }
            Err(Connection::Offline) => Connection::Offline,
            _ => Connection::Unavailable,
        };
        if self.connection != Connection::Live {
            self.snapshot = None;
        }
    }
}

impl RemoteAgents {
    pub(super) fn inbox_ids(&self) -> impl Iterator<Item = super::inbox::ChatId> + '_ {
        self.snapshot.iter().flat_map(|view| {
            view.threads
                .iter()
                .filter(|t| t.status == "Needs input")
                .map(|t| super::inbox::ChatId::Remote {
                    grant: view.grant.clone(),
                    thread: t.id.clone(),
                })
        })
    }

    pub(super) fn inbox_chats(&self) -> Vec<super::inbox::Chat<'_>> {
        let Some(view) = self.snapshot.as_ref() else {
            return vec![];
        };
        view.threads
            .iter()
            .filter(|t| t.status == "Needs input")
            .map(|t| super::inbox::Chat {
                id: super::inbox::ChatId::Remote {
                    grant: view.grant.clone(),
                    thread: t.id.clone(),
                },
                title: t.title.clone(),
                context: format!("{} · {}", t.agent, view.folder),
                status: "Needs input",
                detail: None,
                can_decide: false,
            })
            .collect()
    }
}

impl CastleApp {
    pub(super) fn open_inbox_remote(&mut self, grant: &str, thread: &str, cx: &mut Context<Self>) {
        if self
            .remote_agents
            .snapshot
            .as_ref()
            .is_some_and(|view| view.grant == grant && view.threads.iter().any(|t| t.id == thread))
        {
            self.open_remote(Page::Thread(thread.to_owned()), cx);
        }
    }
}

fn exchange(endpoint: &str, request: Request) -> Result<Reply, Connection> {
    let client = CloudClient::saved(endpoint).map_err(|_| Connection::Unpaired)?;
    client
        .call(&CloudRequest::AgentsV1 { request })
        .map_err(|e| match cloud_response_status(&e) {
            Some(401 | 403) => Connection::Unpaired,
            Some(400) => Connection::Unavailable,
            _ => Connection::Offline,
        })
}

impl CastleApp {
    pub(super) fn ensure_remote_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agents = self.route == Route::Code;
        let watching = agents
            || self.inbox.open
            || (self.remote_agents.grant.is_some()
                && self.library_state.snapshot().is_some()
                && !self.library_chooser_visible);
        if !self.inbox.open {
            self.remote_agents.inbox_thread = None;
        }
        if watching && self.remote_agents.activation.is_none() {
            self.remote_agents.activation =
                Some(cx.observe_window_activation(window, |_, _, cx| cx.notify()));
        }
        if !watching || !window.is_window_active() {
            let remote = &mut self.remote_agents;
            remote.watch = None;
            remote.snapshot = None;
            remote.connection = Connection::Connecting;
            return;
        }
        let endpoint = self.agent_endpoint();
        let remote = &mut self.remote_agents;
        if remote.endpoint != endpoint {
            remote.command = None;
            remote.clear();
            remote.endpoint = endpoint.clone();
            remote.connection = Connection::Connecting;
        }
        let Some(endpoint) = endpoint else {
            remote.connection = Connection::Unpaired;
            return;
        };
        if let Some(key) = remote.draft_key()
            && !remote.drafts.contains_key(&key)
        {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 4)
                    .soft_wrap(true)
                    .submit_on_enter(false)
                    .placeholder("Write a message…")
            });
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            remote.drafts.insert(key, input);
        }
        let thread = if self.inbox.open {
            remote.inbox_thread.as_ref()
        } else if agents && let Page::Thread(id) = &remote.page {
            Some(id)
        } else {
            None
        };
        if !agents
            && thread.is_none()
            && let Some(view) = &mut remote.snapshot
        {
            view.selected = None;
        }
        if remote.command.is_some()
            || remote
                .watch
                .as_ref()
                .is_some_and(|(id, _)| id.as_ref() == thread)
        {
            return;
        }
        let thread = thread.cloned();
        let changes = agents && !self.inbox.open && remote.changes;
        let after = remote
            .snapshot
            .as_ref()
            .filter(|view| {
                thread.as_ref().is_none_or(|id| {
                    view.selected
                        .as_ref()
                        .is_some_and(|t| t.id == *id && (!changes || !t.diff.is_empty()))
                })
            })
            .map(|v| v.revision);
        let delay = match remote.connection {
            Connection::Connecting => 0,
            Connection::Live if after.is_none() => 0,
            Connection::Live => 220,
            Connection::NoAccess => 2500,
            _ => 5000,
        };
        let bg = cx.background_executor().clone();
        let exchange = remote.transport.0;
        let watching_thread = thread.clone();
        let watch = cx.spawn(async move |this, cx| {
            if delay > 0 {
                bg.timer(Duration::from_millis(delay)).await;
            }
            let result = bg
                .spawn(async move {
                    exchange(
                        &endpoint,
                        Request::Watch {
                            thread,
                            after,
                            changes,
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.remote_agents.watch = None;
                app.remote_agents.receive(result, cx);
                cx.notify();
            });
        });
        remote.watch = Some((watching_thread, watch));
    }

    fn open_remote(&mut self, page: Page, cx: &mut Context<Self>) {
        self.remote_agents.open(page);
        self.close_sidebar_overlay(cx);
        cx.notify();
    }

    pub(super) fn remote_back(&mut self, cx: &mut Context<Self>) {
        self.open_remote(Page::List, cx);
    }

    pub(super) fn new_remote_thread(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.remote_agents.snapshot
            && view.access != Access::View
            && let Some(agent) = view.agents.first()
        {
            self.open_remote(Page::New(agent.clone()), cx);
        }
    }

    fn submit_remote(&mut self, cx: &mut Context<Self>) {
        let remote = &self.remote_agents;
        let Some(key) = remote.draft_key() else {
            return;
        };
        let Some(input) = remote.drafts.get(&key) else {
            return;
        };
        let prompt = input.read(cx).value().to_string();
        if prompt.trim().is_empty() {
            return;
        }
        let action = match &remote.page {
            Page::New(agent) => Action::Start {
                agent: agent.clone(),
                prompt: prompt.clone(),
            },
            Page::Thread(thread) => {
                let Some(t) = remote.selected() else { return };
                let (thread, turn) = (thread.clone(), t.turn.clone());
                match &t.pending {
                    Some(Pending::Question { request, index, .. }) => Action::Answer {
                        thread,
                        turn,
                        request: *request,
                        index: *index,
                        text: prompt.clone(),
                    },
                    None if t.can_send => Action::Send {
                        thread,
                        turn,
                        prompt: prompt.clone(),
                    },
                    _ => return,
                }
            }
            _ => return,
        };
        self.remote_action(action, Some((key, prompt)), cx);
    }

    fn remote_action(
        &mut self,
        action: Action,
        draft: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let remote = &mut self.remote_agents;
        let (Some(endpoint), Some(view)) = (remote.endpoint.clone(), remote.snapshot.as_ref())
        else {
            return;
        };
        if remote.command.is_some() || view.access == Access::View {
            return;
        }
        remote.watch = None;
        remote.notice = None;
        let ticket = view.ticket.clone();
        let submission = Submission {
            started: matches!(&action, Action::Start { .. }),
            ticket: ticket.clone(),
            draft,
        };
        let bg = cx.background_executor().clone();
        let exchange = remote.transport.0;
        remote.command = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move { exchange(&endpoint, Request::Act { ticket, action }) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let remote = &mut app.remote_agents;
                remote.command = None;
                remote.connection = Connection::Connecting;
                remote.snapshot = None;
                match result {
                    Ok(Reply::Accepted { thread }) => remote.accepted(submission, thread, cx),
                    Ok(Reply::Rejected(message)) => remote.notice = Some(message),
                    Ok(Reply::NoAccess) | Err(Connection::Unpaired) => remote.clear(),
                    _ => {
                        remote.uncertain = Some(submission);
                        remote.notice =
                            Some("Checking whether the Mac received your request…".into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
