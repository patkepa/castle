//! Mobile clients own only navigation, drafts and a bounded view of the Mac.
//! One foreground watch follows the selected thread. Mutations never enter
//! the project outbox and are never retried, even on a lost acknowledgement.
mod changes;
mod commands;
mod composer;
mod context;
mod header;
mod sidebar;
#[cfg(test)]
mod tests;
mod view;

use super::*;
use castle_runtime::{
    CloudClient, CloudRequest,
    agents::Record,
    agents::{
        Access, Action, ChatAction, Choice, Conversation, Pending, Queued, Reply, Request, Snapshot,
    },
    cloud_response_status,
    coding::Attachment,
};
use gpui::Div;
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
    watch: Option<Task<()>>,
    command: Option<Task<()>>,
    connection: Connection,
    page: Page,
    grant: Option<String>,
    snapshot: Option<Box<Snapshot>>,
    reviews: HashMap<String, coding::Review>,
    patch: Option<(String, String)>,
    contexts: HashMap<String, Vec<Attachment>>,
    preview: Option<coding::Preview>,
    picker: Option<context::Picker>,
    epoch: Option<castle_runtime::SessionEpoch>,
    drafts: HashMap<String, Entity<TextareaState>>,
    pub(super) history: coding::transcript::RemoteHistory,
    choices: HashMap<String, Choice>,
    filter: Option<Entity<TextareaState>>,
    rename: Option<Entity<TextareaState>>,
    refresh: bool,
    restored: HashMap<String, Queued>,
    scroll: ScrollHandle,
    changes: bool,
    pub(super) notice: Option<String>,
    uncertain: Option<Submission>,
}

struct Submission {
    ticket: String,
    draft: Option<(String, String)>,
    edit: Option<Queued>,
    extras: Option<(String, Vec<Attachment>)>,
    archive: bool,
}

impl RemoteAgents {
    pub(super) fn dismiss_panel(&mut self) -> bool {
        if self.picker.take().is_some()
            || self.preview.take().is_some()
            || self.rename.take().is_some()
            || self.filter.take().is_some()
        {
            return true;
        }
        if self.changes {
            self.changes = false;
            self.watch = None;
            return true;
        }
        false
    }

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

    fn busy(&self) -> bool {
        self.command.is_some() || self.refresh
    }

    pub(super) fn message_draft(&self) -> Option<&Entity<TextareaState>> {
        let t = self.selected()?;
        if t.pending.is_some() || self.snapshot.as_ref()?.access == Access::View {
            return None;
        }
        self.drafts.get(&t.id)
    }

    fn agent(&self) -> Option<&str> {
        match &self.page {
            Page::New(agent) => Some(agent),
            Page::Thread(id) => self
                .snapshot
                .as_ref()?
                .threads
                .iter()
                .find(|t| &t.id == id)
                .map(|t| t.agent.as_str()),
            Page::List => None,
        }
    }

    fn choice(&self) -> Option<&Choice> {
        if let Some(key) = self.draft_key()
            && let Some(choice) = self.choices.get(&key)
        {
            return Some(choice);
        }
        if let Some(choice) = self
            .selected()
            .and_then(|t| t.chat.as_ref()?.choice.as_ref())
        {
            return Some(choice);
        }
        let agent = self.agent()?;
        self.snapshot
            .as_ref()?
            .catalog
            .as_ref()?
            .iter()
            .find(|c| c.agent == agent)?
            .default
            .as_ref()
    }

    fn draft_key(&self) -> Option<String> {
        if self.snapshot.as_ref()?.access == Access::View {
            return None;
        }
        match &self.page {
            Page::List => None,
            Page::New(_) => Some("new".into()),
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
        self.preview = None;
        self.picker = None;
        self.changes = false;
        self.rename = None;
        self.filter = None;
        self.history = Default::default();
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
        self.drafts.clear();
        self.reviews.clear();
        self.patch = None;
        self.contexts.clear();
        self.choices.clear();
        self.restored.clear();
        self.refresh = false;
        self.uncertain = None;
        self.open(Page::List);
    }

    fn accepted(&mut self, submission: Submission, thread: String, cx: &mut Context<CastleApp>) {
        let selected = matches!(&self.page, Page::Thread(id) if *id == thread);
        if submission.archive && selected {
            self.open(Page::List);
            return;
        }
        if selected && submission.draft.is_some() {
            self.history.transcript.follow();
        }
        if let Some(msg) = submission.edit {
            self.restored.insert(thread.clone(), msg);
        }
        if let Some((key, sent)) = submission.draft {
            // The user may already be writing the next message when a lost
            // acknowledgement is reconciled. Only clear what was delivered.
            if let Some((comments, attachments)) = submission.extras {
                if let Some(review) = self.reviews.get_mut(&key)
                    && review.message_text("", cx) == comments
                {
                    review.clear();
                }
                if !attachments.is_empty()
                    && let Some(items) = self.contexts.get_mut(&key)
                {
                    items.retain(|a| !attachments.contains(a));
                    if items.is_empty() {
                        self.contexts.remove(&key);
                    }
                    if self.draft_key().as_ref() == Some(&key) {
                        self.preview = None;
                    }
                }
            }
            if self
                .drafts
                .get(&key)
                .is_some_and(|input| input.read(cx).value() == sent)
            {
                self.drafts.remove(&key);
                self.choices.remove(&key);
            }
            if key == "new" && matches!(self.page, Page::New(_)) {
                self.open(Page::Thread(thread));
            }
        }
        self.notice = None;
    }

    fn receive(&mut self, result: Result<Reply, Connection>, cx: &mut Context<CastleApp>) {
        self.connection = match result {
            Ok(Reply::Snapshot(view)) => {
                self.refresh = false;
                if self.grant.as_ref().is_some_and(|id| id != &view.grant) {
                    self.clear();
                }
                self.grant = Some(view.grant.clone());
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
                    !t.has_changes && self.reviews.get(&t.id).is_none_or(|r| r.is_empty(cx))
                }) {
                    self.changes = false;
                }
                if let Some(t) = &view.selected
                    && matches!(&self.page, Page::Thread(id) if t.id == *id)
                    && let Some(summary) = view.threads.iter().find(|info| info.id == t.id)
                {
                    self.history.receive(t, summary);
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
            self.history = Default::default();
        }
    }
}

fn exchange(endpoint: &str, request: Request) -> Result<Reply, Connection> {
    let client = CloudClient::saved(endpoint).map_err(|_| Connection::Unpaired)?;
    let request = CloudRequest::AgentsV1 { request };
    // Escaping control characters can make even a bounded note too large.
    if serde_json::to_vec(&request)
        .is_ok_and(|bytes| bytes.len() > castle_runtime::agents::MAX_REQUEST)
    {
        return Ok(Reply::Rejected(
            "Message too large. Shorten it or remove a Castle item.".into(),
        ));
    }
    client
        .call(&request)
        .map_err(|e| match cloud_response_status(&e) {
            Some(401 | 403) => Connection::Unpaired,
            Some(400) => Connection::Unavailable,
            _ => Connection::Offline,
        })
}

impl CastleApp {
    pub(super) fn ensure_remote_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route == Route::Code && self.remote_agents.activation.is_none() {
            self.remote_agents.activation =
                Some(cx.observe_window_activation(window, |app, window, cx| {
                    if !window.is_window_active() {
                        app.remote_agents.watch = None;
                    }
                    cx.notify();
                }));
        }
        if self.route != Route::Code || !window.is_window_active() {
            let remote = &mut self.remote_agents;
            remote.watch = None;
            remote.snapshot = None;
            remote.sync_review(window, cx);
            remote.picker = None;
            remote.preview = None;
            remote.history = Default::default();
            remote.connection = Connection::Connecting;
            return;
        }
        let endpoint = self.agent_endpoint();
        let remote = &mut self.remote_agents;
        let epoch = self.library_state.active_epoch();
        if remote.endpoint != endpoint || remote.epoch != epoch {
            remote.epoch = epoch;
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
                    .auto_grow(1, 6)
                    .soft_wrap(true)
                    .submit_on_enter(false)
                    .placeholder("Write a message…")
            });
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            remote.drafts.insert(key, input);
        }
        remote.sync_review(window, cx);
        remote.check_picker();
        if let Some(key) = remote.draft_key()
            && let Some(message) = remote.restored.remove(&key)
            && let Some(input) = remote.drafts.get(&key)
        {
            if !message.records.is_empty() {
                let items = remote.contexts.entry(key.clone()).or_default();
                items.extend(message.records.into_iter().map(|record| {
                    Attachment::from_record(uuid::Uuid::new_v4().simple().to_string(), record)
                }));
            }
            if let Some(choice) = message.choice {
                remote.choices.insert(key, choice);
            }
            input.update(cx, |input, cx| {
                let mut prompt = message.prompt;
                let draft = input.value();
                if !draft.is_empty() {
                    prompt.push('\n');
                    prompt.push_str(&draft);
                }
                input.set_value(prompt, window, cx);
            });
        }
        if remote.watch.is_some() || remote.command.is_some() {
            return;
        }
        let thread = match &remote.page {
            Page::Thread(id) => Some(id.clone()),
            _ => None,
        };
        let changes = remote.changes;
        let after = remote
            .snapshot
            .as_ref()
            .filter(|_| !remote.refresh)
            .filter(|_| {
                thread.is_none()
                    || remote
                        .selected()
                        .is_some_and(|t| !changes || !t.has_changes || !t.diff.is_empty())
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
        remote.watch = Some(cx.spawn(async move |this, cx| {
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
                let first_view = matches!(&result, Ok(Reply::Snapshot(view))
                    if app.remote_agents.grant.as_ref() != Some(&view.grant));
                app.remote_agents.watch = None;
                app.remote_agents.receive(result, cx);
                if first_view
                    && app.on_tablet()
                    && app.sidebar_visible()
                    && let Some(view) = &app.remote_agents.snapshot
                {
                    if let Some(thread) = view
                        .threads
                        .iter()
                        .find(|t| t.pinned)
                        .or(view.threads.first())
                    {
                        app.remote_agents.open(Page::Thread(thread.id.clone()));
                    } else {
                        app.new_remote_thread(cx);
                    }
                }
                cx.notify();
            });
        }));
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

    fn submit_remote(&mut self, steer: bool, cx: &mut Context<Self>) {
        let remote = &self.remote_agents;
        let Some(key) = remote.draft_key() else {
            return;
        };
        let Some(input) = remote.drafts.get(&key) else {
            return;
        };
        let raw = input.read(cx).value().to_string();
        if remote.busy() {
            return;
        }
        if remote.selected().is_none_or(|t| t.pending.is_none())
            && self.remote_slash(&key, &raw, cx)
        {
            return;
        }
        let remote = &self.remote_agents;
        let prompt = remote
            .reviews
            .get(&key)
            .filter(|r| !r.is_empty(cx))
            .map_or_else(|| raw.clone(), |r| r.message_text(&raw, cx));
        if prompt.trim().is_empty() {
            return;
        }
        let records = remote.records(&key);
        let error = if prompt.len() > castle_runtime::agents::MAX_PROMPT || prompt.contains('\0') {
            Some("Keep the message and review comments under 32 KiB.")
        } else if !records.is_empty() && !remote.accepts_context() {
            Some("Update Castle on the Mac or remove the attached items.")
        } else {
            Record::validate(&records).err()
        };
        if let Some(error) = error {
            self.remote_agents.notice = Some(error.into());
            cx.notify();
            return;
        }
        let choice = remote.choices.get(&key).cloned();
        let action = match &remote.page {
            Page::New(agent) => Action::Start {
                agent: agent.clone(),
                prompt,
                records,
                choice,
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
                        text: prompt,
                    },
                    None if steer && t.chat.as_ref().is_some_and(|c| c.can_steer) => Action::Chat {
                        thread,
                        turn,
                        command: ChatAction::Steer { prompt, records },
                    },
                    None if !steer && t.chat.as_ref().is_some_and(|c| c.can_queue) => {
                        Action::Chat {
                            thread,
                            turn,
                            command: ChatAction::Queue {
                                prompt,
                                records,
                                choice,
                            },
                        }
                    }
                    None if t.can_send => Action::Send {
                        thread,
                        turn,
                        prompt,
                        records,
                        choice,
                    },
                    _ => return,
                }
            }
            _ => return,
        };
        self.remote_action(action, Some((key, raw)), cx);
    }

    fn remote_action(
        &mut self,
        action: Action,
        draft: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.remote_submit(action, draft, None, cx);
    }

    fn remove_remote_message(&mut self, id: &str, edit: bool, cx: &mut Context<Self>) {
        let Some(t) = self.remote_agents.selected() else {
            return;
        };
        let Some(msg) = t
            .chat
            .as_ref()
            .and_then(|chat| chat.queue.iter().find(|msg| msg.id == id))
        else {
            return;
        };
        let action = Action::Chat {
            thread: t.id.clone(),
            turn: t.turn.clone(),
            command: ChatAction::Remove { id: id.to_owned() },
        };
        self.remote_submit(action, None, edit.then(|| msg.clone()), cx);
    }

    fn remote_submit(
        &mut self,
        action: Action,
        draft: Option<(String, String)>,
        edit: Option<Queued>,
        cx: &mut Context<Self>,
    ) {
        let remote = &mut self.remote_agents;
        let (Some(endpoint), Some(view)) = (remote.endpoint.clone(), remote.snapshot.as_ref())
        else {
            return;
        };
        if remote.busy() || view.access == Access::View {
            return;
        }
        remote.watch = None;
        remote.notice = None;
        let ticket = view.ticket.clone();
        let extras = draft.as_ref().and_then(|(key, _)| {
            matches!(
                action,
                Action::Start { .. }
                    | Action::Send { .. }
                    | Action::Chat {
                        command: ChatAction::Queue { .. } | ChatAction::Steer { .. },
                        ..
                    }
            )
            .then(|| {
                (
                    remote
                        .reviews
                        .get(key)
                        .map(|r| r.message_text("", cx))
                        .unwrap_or_default(),
                    remote.contexts.get(key).cloned().unwrap_or_default(),
                )
            })
        });
        let submission = Submission {
            extras,
            ticket: ticket.clone(),
            draft,
            edit,
            archive: matches!(
                action,
                Action::Chat {
                    command: ChatAction::Archive,
                    ..
                }
            ),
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
                remote.refresh = true;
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

    fn remote_chat(&mut self, command: ChatAction, cx: &mut Context<Self>) {
        let Some(t) = self.remote_agents.selected() else {
            return;
        };
        let action = Action::Chat {
            thread: t.id.clone(),
            turn: t.turn.clone(),
            command,
        };
        self.remote_action(action, None, cx);
    }
}
