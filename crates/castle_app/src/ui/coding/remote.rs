//! The Mac window owns both local and remote turns. All actions run on its
//! foreground executor, including validation against the current CLI request.
mod chat;
mod snapshot;
use chat::options;

use super::view::caption;
use super::*;
use crate::ui::controls::compact_button;
use castle_runtime::agents::{self, Access, Action as Command, Pending, Reply, Request};
use castle_runtime::coding::git;
use castle_server::{AgentSession, DesktopHost, HostStatus};
use gpui::{Div, div};

pub(super) fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub(super) struct Share {
    device: String,
    host: DesktopHost,
    grant: String,
    lease: castle_server::AgentLease,
    folder: Workspace,
    owners: HashMap<Agent, String>,
    access: Access,
    _task: gpui::Task<()>,
}

impl Drop for Share {
    fn drop(&mut self) {
        if self.lease.active() {
            self.host.unshare_agents(&self.device);
        }
    }
}

struct Grant {
    id: String,
    folder: Workspace,
    owners: HashMap<Agent, String>,
    access: Access,
    ticket: String,
    accepted: Option<(String, String)>,
}

impl Coding {
    fn shared_folder(&self) -> Option<&Workspace> {
        // A thread in another worktree still has its original project folder.
        // Only threads running directly in that folder pass Grant::contains.
        self.threads
            .get(self.selected)
            .and_then(|t| t.folder.as_ref())
            .filter(|folder| folder.verify().is_ok())
    }
}

impl CastleApp {
    pub(in crate::ui) fn agent_access(
        &self,
        device: &str,
        endpoint: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let access = self.launcher.host.agent_access(device);
        let mut view = div().flex().flex_col().gap_2().child("Remote Agents")
            .child(caption("Paired devices can start work and approve requests on this Mac by default. Change access here to limit this device."));
        let mut row = div().flex().flex_wrap().gap_2();
        for (i, (level, name)) in [
            (None, "Off"),
            (Some(Access::View), "View"),
            (Some(Access::Control), "Control"),
            (Some(Access::Approve), "Control + approve"),
        ]
        .into_iter()
        .enumerate()
        {
            let device = device.to_owned();
            let endpoint = endpoint.to_owned();
            row = row.child(compact_button(("agents-access", i), name, access == level)
                .debug_selector(move || format!("agents-access-{i}"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let host = &app.launcher.host;
                    if !matches!(host.status(), HostStatus::Running(ref active) if active == &endpoint)
                        || host.agent_access(&device) == level { return; }
                    match host.set_agent_access(&device, level) {
                        Ok(()) => {
                            app.coding.shares.remove(&device);
                            app.coding.retire_remote_queue();
                        }
                        Err(error) => {
                            if let Some(panel) = &mut app.cloud {
                                panel.message = format!("Couldn’t change Agents access. {error}");
                            }
                        }
                    }
                    cx.notify();
                })));
        }
        view = view.child(row);
        if access.is_none() {
            return view.child(caption(
                "Agents is off for this device. Library sync stays on.",
            ));
        }
        if let Some(share) = self.coding.shares.get(device).filter(|s| s.lease.active()) {
            view = view.child(caption(format!(
                "Connected to {}",
                share.folder.path().display()
            )));
            if let Some(folder) = self.coding.shared_folder()
                && folder.path() != share.folder.path()
            {
                let device = device.to_owned();
                let grant = share.grant.clone();
                view = view.child(
                    compact_button("agents-use-folder", "Use current Agents folder", false)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app
                                .coding
                                .shares
                                .get(&device)
                                .is_some_and(|s| s.grant == grant)
                            {
                                app.coding.shares.remove(&device);
                                app.coding.retire_remote_queue();
                                cx.notify();
                            }
                        })),
                );
            }
        } else {
            view = view.child(caption(
                "Opens in the Mac’s current Agents folder when this device connects.",
            ));
        }
        view
    }

    pub(super) fn listen_for_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.coding.agent_listener.is_some() {
            return;
        }
        let mut incoming = self.launcher.host.listen_for_agents();
        self.coding.agent_listener = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(session) = incoming.recv().await {
                if this
                    .update_in(cx, |app, window, cx| {
                        app.open_paired_agents(session, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// The first authenticated watch opens the same clients as the Agents tab.
    /// Bind the session to this folder so changing tabs or threads on the Mac
    /// cannot redirect a mobile draft or a queued follow-up.
    fn open_paired_agents(
        &mut self,
        session: AgentSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let AgentSession {
            device,
            access,
            mut calls,
            lease,
        } = session;
        if !lease.active() {
            return;
        }
        let host = self.launcher.host.clone();
        if self.coding.threads.is_empty() {
            self.load_code_projects();
            if self.coding.projects.saved.folder.is_some() {
                self.open_initial_chat(window, cx);
            }
        }
        let Some(folder) = self.coding.shared_folder().cloned() else {
            host.unshare_agents(&device);
            return;
        };
        let mut grant = Grant {
            id: id(),
            ticket: id(),
            accepted: None,
            access,
            folder,
            owners: HashMap::new(),
        };
        grant.include_ready_agents(&self.coding);
        let folder = grant.folder.clone();
        let grant_id = grant.id.clone();
        let owners = grant.owners.clone();
        let key = device.clone();
        let session_id = grant_id.clone();
        let bg = cx.background_executor().clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(call) = calls.recv().await {
                // Capture the same clean-file baseline as a local send. Validate
                // the live grant, request and thread again after the Git read.
                let baseline = if grant.access != Access::View
                    && grant.folder.git_root.is_some()
                    && matches!(call.request(), Request::Act {
                        ticket, action: Command::Start { .. } | Command::Send { .. }
                    } if ticket == &grant.ticket)
                {
                    let folder = grant.folder.clone();
                    bg.spawn(async move {
                        folder.verify().ok()?;
                        git::status(&folder).ok().flatten()
                    })
                    .await
                } else {
                    None
                };
                let mut ended = false;
                if this
                    .update_in(cx, |app, window, cx| {
                        call.respond(|req, revision| {
                            if matches!(&req, Request::Watch { .. })
                                && grant.include_ready_agents(&app.coding)
                                && let Some(share) = app.coding.shares.get_mut(&key)
                            {
                                share.owners.clone_from(&grant.owners);
                            }
                            let reply = grant.handle(app, req, revision, baseline, window, cx);
                            ended = matches!(reply, Reply::NoAccess);
                            reply
                        });
                    })
                    .is_err()
                {
                    return;
                }
                // A moved or removed folder invalidates this binding. The next
                // watch can open a fresh session in a verified project.
                if ended {
                    break;
                }
            }
            let _ = this.update_in(cx, |app, _, cx| {
                if app
                    .coding
                    .shares
                    .get(&key)
                    .is_some_and(|s| s.grant == session_id)
                {
                    app.coding.shares.remove(&key);
                    app.coding.retire_remote_queue();
                    cx.notify();
                }
            });
        });
        self.coding.shares.insert(
            device.clone(),
            Share {
                device,
                grant: grant_id,
                lease,
                folder,
                owners,
                host,
                access,
                _task: task,
            },
        );
        cx.notify();
    }
}

impl Grant {
    // The CLIs may finish connecting after the first watch. Account changes
    // tear down the whole session in Coding::leave_account.
    fn include_ready_agents(&mut self, coding: &Coding) -> bool {
        let before = self.owners.len();
        for agent in Agent::ALL {
            let backend = coding.backend(agent);
            if backend.ready()
                && let Some(owner) = &backend.owner
            {
                self.owners.entry(agent).or_insert_with(|| owner.clone());
            }
        }
        self.owners.len() != before
    }

    fn contains(&self, coding: &Coding, t: &Thread) -> bool {
        !t.archived
            && t.worktree.is_none()
            && self.owners.contains_key(&t.agent)
            && self.owners.get(&t.agent) == coding.backend(t.agent).owner.as_ref()
            && t.folder.as_ref().is_some_and(|folder| {
                folder.path() == self.folder.path() && folder.verify().is_ok()
            })
    }

    fn can_send(&self, coding: &Coding, t: &Thread) -> bool {
        !t.busy()
            && !t.waiting()
            && t.queue.is_empty()
            && !t.dispatch
            && !t.repo.action
            && !coding.occupied(t)
            && coding.backend(t.agent).settled()
    }

    fn handle(
        &mut self,
        app: &mut CastleApp,
        request: Request,
        revision: u64,
        baseline: Option<git::Status>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Reply {
        if self.folder.verify().is_err() {
            return Reply::NoAccess;
        }
        match request {
            Request::Watch {
                thread, changes, ..
            } => self.snapshot(&app.coding, thread, revision, changes),
            Request::Act { ticket, action } => {
                if self.access == Access::View || ticket != self.ticket {
                    return Reply::Rejected(
                        "Access or session changed. Check the latest thread.".into(),
                    );
                }
                match self.apply(app, action, baseline, window, cx) {
                    Err(reason) => Reply::Rejected(reason.into()),
                    Ok(thread) => {
                        self.accepted = Some((ticket, thread.clone()));
                        self.ticket = id();
                        app.coding.dirty = true;
                        app.launcher.host.agents_changed();
                        cx.notify();
                        Reply::Accepted { thread }
                    }
                }
            }
        }
    }

    fn apply(
        &self,
        app: &mut CastleApp,
        action: Command,
        baseline: Option<git::Status>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Result<String, &'static str> {
        const STALE: &str = "This thread changed. Review the latest update.";
        const BUSY: &str = "The agent or checkout is busy. Try again when it is ready.";
        let coding = &mut app.coding;
        let mut created = false;
        let index = match &action {
            Command::Start {
                agent,
                prompt,
                choice,
                records,
            } => {
                check_text(prompt)?;
                let agent = Agent::ALL
                    .into_iter()
                    .find(|a| a.name() == agent)
                    .ok_or(STALE)?;
                let thread = coding.new_thread_for(agent, Some(self.folder.clone()), window, cx);
                agents::Record::validate(records)?;
                options(coding, &thread, choice.as_ref())?;
                if !self.contains(coding, &thread) || !self.can_send(coding, &thread) {
                    return Err(BUSY);
                }
                coding.threads.push(thread);
                created = true;
                coding.threads.len() - 1
            }
            Command::Send { thread, turn, .. }
            | Command::Chat { thread, turn, .. }
            | Command::Stop { thread, turn }
            | Command::Decide { thread, turn, .. }
            | Command::Answer { thread, turn, .. } => coding
                .threads
                .iter()
                .position(|t| {
                    &t.remote_id == thread
                        && &t.remote_turn == turn
                        && !t.turns.is_empty()
                        && self.contains(coding, t)
                })
                .ok_or(STALE)?,
        };
        let t = &coding.threads[index];
        let key = t.key();
        let id = t.remote_id.clone();
        match action {
            Command::Chat { command, .. } => self.chat(coding, index, command, cx)?,
            Command::Start {
                prompt,
                choice,
                records,
                ..
            }
            | Command::Send {
                prompt,
                choice,
                records,
                ..
            } => {
                check_text(&prompt)?;
                if !self.can_send(coding, t) {
                    return Err(BUSY);
                }
                // Never include the Mac's unsent draft, attachments, slash
                // commands or review comments. Dispatch while the grant is live.
                let mut options = options(coding, t, choice.as_ref())?;
                options.attachments = chat::attachments(records)?;
                let action = Action::Send {
                    key,
                    folder: self.folder.clone(),
                    id: t.id.clone(),
                    prompt: prompt.clone(),
                    options,
                    // A device grant never includes the Mac user's full access.
                    permissions: Permissions::Workspace,
                };
                if !coding.send(action) {
                    if created {
                        coding.threads.pop();
                    }
                    return Err(BUSY);
                }
                let t = &mut coding.threads[index];
                if let Some(choice) = choice
                    && !t.has_composer_draft(cx)
                {
                    t.options.model = Some(choice.model);
                    t.options.effort = choice.effort;
                }
                t.notice = None;
                t.started_turn(prompt, baseline);
            }
            Command::Stop { .. } => {
                if t.activity != Activity::Working || !coding.send(Action::Stop(key)) {
                    return Err(STALE);
                }
                let t = &mut coding.threads[index];
                t.dispatch = false;
                t.queue_paused = !t.queue.is_empty();
                t.activity = Activity::Stopping;
            }
            Command::Decide { request, allow, .. } => {
                if self.access != Access::Approve
                    || !matches!(pending(t), Some(Pending::Approval {request: r,..}) if r == request)
                    || !app.decide_thread(index, request, allow)
                {
                    return Err(STALE);
                }
            }
            Command::Answer {
                request,
                index: n,
                text,
                ..
            } => {
                check_text(&text)?;
                if !matches!(pending(t), Some(Pending::Question {request: r, index: i,..}) if r == request && i == n)
                {
                    return Err(STALE);
                }
                if !app.answer_thread(index, (key, request, n), Some(text), window, cx) {
                    return Err(STALE);
                }
            }
        }
        Ok(id)
    }
}

fn check_text(text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty() || text.len() > agents::MAX_PROMPT || text.contains('\0') {
        return Err("Enter a message up to 32 KB.");
    }
    Ok(())
}

fn pending(t: &Thread) -> Option<Pending> {
    if t.activity != Activity::Working {
        return None;
    }
    if let Some(a) = t.approvals.front() {
        // Never allow a decision against an abbreviated preview.
        if a.detail.is_empty() || a.detail.len() > 48 * 1024 {
            return Some(Pending::OnMac);
        }
        return Some(Pending::Approval {
            request: a.request,
            title: a.title.into(),
            detail: a.detail.clone(),
        });
    }
    let q = t.questions.front()?;
    let index = q.answers.len();
    let item = q.questions.get(index)?;
    if item.options.len() > 32
        || item.text.len()
            + item
                .options
                .iter()
                .map(|(a, b)| a.len() + b.len())
                .sum::<usize>()
            > 32 * 1024
    {
        return Some(Pending::OnMac);
    }
    Some(Pending::Question {
        request: q.request,
        index,
        text: item.text.clone(),
        options: item.options.clone(),
    })
}

#[cfg(test)]
mod tests;
