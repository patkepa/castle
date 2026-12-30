//! Control a specific shared thread without selecting it or touching the
//! Mac's composer. Queued work is authorized again at dispatch.
use super::*;
use agents::{ChatAction, Choice};

const BUSY: &str = "This chat changed. Check its current state and try again.";
const MAX_QUEUED: usize = 8;

pub(super) fn models(backend: &Backend) -> impl Iterator<Item = &Model> {
    backend
        .models
        .iter()
        .filter(|m| !m.is_obsolete && m.id.len() <= 128)
        .take(64)
}

pub(super) fn efforts(model: &Model) -> impl Iterator<Item = &String> {
    model.efforts.iter().filter(|e| e.len() <= 48).take(12)
}

pub(super) fn options(
    coding: &Coding,
    t: &Thread,
    choice: Option<&Choice>,
) -> Result<Options, &'static str> {
    let Some(choice) = choice else {
        return Ok(Options {
            model: t.options.model.clone(),
            effort: t.options.effort.clone(),
            ..Default::default()
        });
    };
    if !models(coding.backend(t.agent)).any(|m| {
        m.id == choice.model
            && choice
                .effort
                .as_ref()
                .is_none_or(|e| efforts(m).any(|s| s == e))
    }) {
        return Err("That model or effort is no longer available.");
    }
    Ok(Options {
        model: Some(choice.model.clone()),
        effort: choice.effort.clone(),
        ..Default::default()
    })
}

pub(super) fn attachments(records: Vec<agents::Record>) -> Result<Vec<Attachment>, &'static str> {
    agents::Record::validate(&records)?;
    Ok(records
        .into_iter()
        .map(|record| Attachment::from_record(id(), record))
        .collect())
}

impl Grant {
    pub(super) fn owns(&self, message: &Message) -> bool {
        message
            .remote
            .as_ref()
            .is_some_and(|(grant, _)| grant == &self.id)
    }

    pub(super) fn can_queue(&self, t: &Thread) -> bool {
        self.access != Access::View
            && t.activity == Activity::Working
            && !t.waiting()
            && t.queue.len() < MAX_QUEUED
            && t.queue.iter().all(|m| self.owns(m))
    }

    pub(super) fn can_steer(&self, t: &Thread) -> bool {
        self.access != Access::View
            && t.activity == Activity::Working
            && !t.waiting()
            && t.permissions == Permissions::Workspace
            && t.steering.is_none()
    }

    pub(super) fn can_resume(&self, coding: &Coding, t: &Thread) -> bool {
        self.access != Access::View
            && t.queue_paused
            && !t.busy()
            && !t.waiting()
            && !t.repo.action
            && !coding.occupied(t)
            && coding.backend(t.agent).settled()
            && !t.queue.is_empty()
            && t.queue.iter().all(|m| self.owns(m))
    }

    pub(super) fn chat(
        &self,
        coding: &mut Coding,
        index: usize,
        command: ChatAction,
        cx: &Context<CastleApp>,
    ) -> Result<(), &'static str> {
        let t = &coding.threads[index];
        let key = t.key();
        let own = |m: &Message, id: &str| {
            self.owns(m) && m.remote.as_ref().is_some_and(|(_, item)| item == id)
        };
        let message = |prompt, options| Message {
            prompt,
            options,
            remote: Some((self.id.clone(), id())),
            command: None,
        };
        match command {
            ChatAction::Queue {
                prompt,
                choice,
                records,
            } if self.can_queue(t) => {
                check_text(&prompt)?;
                let mut opts = options(coding, t, choice.as_ref())?;
                opts.attachments = attachments(records)?;
                coding.threads[index].queue.push_back(message(prompt, opts));
            }
            ChatAction::Steer { prompt, records } if self.can_steer(t) => {
                check_text(&prompt)?;
                let mut opts = options(coding, t, None)?;
                opts.attachments = attachments(records)?;
                if !coding.send(Action::Steer {
                    key,
                    prompt: prompt.clone(),
                    attachments: opts.attachments.clone(),
                }) {
                    return Err(BUSY);
                }
                coding.threads[index].steering = Some(message(prompt, opts));
            }
            ChatAction::Remove { id } => {
                let position = t.queue.iter().position(|m| own(m, &id)).ok_or(BUSY)?;
                coding.threads[index].queue.remove(position);
            }
            ChatAction::Resume { first }
                if self.can_resume(coding, t)
                    && t.queue.front().is_some_and(|m| own(m, &first)) =>
            {
                let t = &mut coding.threads[index];
                t.queue_paused = false;
                t.dispatch = true;
            }
            ChatAction::Pin { pinned } => {
                let id = t.id.clone().ok_or(BUSY)?;
                let pins = &mut coding.backend_mut(t.agent).preferences.pins;
                if pinned {
                    pins.insert(id);
                } else {
                    pins.remove(&id);
                }
            }
            ChatAction::Rename { name } if t.can_change() && t.renaming.is_none() => {
                let name = name.trim().to_owned();
                if name.is_empty() || name.len() > 180 || name.contains(char::is_control) {
                    return Err("Use a single line of up to 180 bytes.");
                }
                if !coding.send(Action::Rename { key, name }) {
                    return Err(BUSY);
                }
                coding.threads[index].title_task = None;
            }
            ChatAction::Archive if t.can_archive(cx) && t.renaming.is_none() => {
                if !coding.send(Action::Archive(key)) {
                    return Err(BUSY);
                }
                coding.threads[index].activity = Activity::Archiving;
            }
            ChatAction::Compact if t.can_change() && self.can_send(coding, t) => {
                if !coding.send(Action::Compact {
                    key,
                    folder: self.folder.clone(),
                    permissions: Permissions::Workspace,
                }) {
                    return Err(BUSY);
                }
                coding.threads[index].activity = Activity::Compacting;
            }
            _ => return Err(BUSY),
        }
        Ok(())
    }
}

impl Coding {
    pub(in crate::ui::coding) fn retire_remote_queue(&mut self) {
        let shares = &self.shares;
        for t in &mut self.threads {
            t.queue.retain(|m| {
                m.remote.as_ref().is_none_or(|(id, _)| {
                    shares
                        .values()
                        .any(|share| share.grant == *id && share.lease.active())
                })
            });
        }
    }

    pub(in crate::ui::coding) fn dispatch_remote_queue(
        &mut self,
        index: usize,
        msg: Message,
        baseline: Option<git::Status>,
    ) {
        let t = &self.threads[index];
        let key = t.key();
        let grant = msg.remote.as_ref().map(|(grant, _)| grant);
        let folder = self
            .shares
            .values()
            .find(|share| {
                Some(&share.grant) == grant
                    && share.access != Access::View
                    && t.worktree.is_none()
                    && !t.archived
                    && self
                        .backend(t.agent)
                        .owner
                        .as_ref()
                        .is_some_and(|o| share.owners.get(&t.agent) == Some(o))
                    && t.folder
                        .as_ref()
                        .is_some_and(|f| f.path() == share.folder.path() && f.verify().is_ok())
                    && share.folder.verify().is_ok()
                    && share.lease.active()
            })
            .map(|s| s.folder.clone());
        let Some(folder) = folder else {
            let t = &mut self.threads[index];
            t.activity = Activity::Idle;
            t.queue_paused = true;
            t.notice =
                Some("The device or shared folder changed. Queued message cancelled.".into());
            self.dirty = true;
            return;
        };
        let ready =
            !self.occupied(t) && !t.repo.action && !t.waiting() && self.backend(t.agent).settled();
        let id = t.id.clone();
        let sent = ready
            && self.send(Action::Send {
                key,
                folder,
                id,
                prompt: msg.prompt.clone(),
                options: msg.options.clone(),
                permissions: Permissions::Workspace,
            });
        let t = &mut self.threads[index];
        if sent {
            t.started_turn(msg.prompt, baseline);
        } else {
            t.activity = Activity::Idle;
            t.queue.push_front(msg);
            t.queue_paused = true;
        }
        self.dirty = true;
    }
}
