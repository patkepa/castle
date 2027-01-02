use super::*;
use crate::ui::media::clipboard;
use castle_runtime::coding::git;
use commands::LocalCommand;
use gpui::{ExternalPaths, KeyDownEvent};

impl Thread {
    pub(super) fn started_turn(&mut self, prompt: String, baseline: Option<git::Status>) {
        #[cfg(not(target_os = "ios"))]
        {
            self.remote_turn = remote::id();
        }
        self.resume = None;
        self.local_turn = None;
        self.repo.baseline = baseline;
        self.activity = Activity::Working;
        self.last_result = None;
        self.started = Some(std::time::Instant::now());
        self.turns.push(Turn {
            prompt,
            ..Default::default()
        });
        self.transcript.follow();
    }

    pub(super) fn set_draft(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        self.suggestions.close();
        self.preview = None;
        self.query = None;
        self.files.clear();
        self.draft.update(cx, |draft, cx| {
            let end = text.len();
            draft.set_value(text, window, cx);
            draft.set_selected_range(end..end, cx);
        });
    }

    pub(super) fn writing(&self) -> bool {
        matches!(
            self.activity,
            Activity::Preparing | Activity::Working | Activity::Stopping
        )
    }

    fn take_message(
        &mut self,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Option<Message> {
        let prompt = self.message_text(cx);
        if prompt.is_empty() {
            return None;
        }
        self.history = None;
        self.review.clear();
        self.set_draft(String::new(), window, cx);
        let options = self.options.clone();
        self.options.attachments.clear();
        Some(Message {
            prompt,
            options,
            command: None,
            remote: None,
        })
    }

    pub(super) fn restore_message(
        &mut self,
        msg: Message,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        if msg.remote.is_some() {
            self.queue_paused = true;
            self.queue.push_front(msg);
            return;
        }
        if self.turns.is_empty() {
            self.title_prompt = None;
        }
        if !self.draft.read(cx).value().is_empty()
            || !self.options.attachments.is_empty()
            || self.busy()
        {
            self.queue_paused = true;
            self.queue.push_front(msg);
        } else {
            self.options = msg.options;
            self.set_draft(msg.prompt, window, cx);
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn escape_code(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.route == Route::Code && self.policy().remote_agents {
            if self.escape_comment(window, cx) || self.remote_agents.dismiss_panel() {
                cx.notify();
                return true;
            }
            if self.remote_agents.in_thread() {
                self.remote_back(cx);
                return true;
            }
            return false;
        }
        if self.route == Route::Code
            && (self.finish_code_rename(false, window, cx)
                || self.dismiss_suggestions(window, cx)
                || self.escape_comment(window, cx)
                || self.close_chat_preview(window, cx))
        {
            return true;
        }
        if self.route == Route::Code
            && self
                .coding
                .threads
                .get(self.coding.selected)
                .is_some_and(|t| t.panel != Panel::None)
        {
            self.set_code_panel(Panel::None, window, cx);
            return true;
        }
        false
    }

    pub(super) fn set_code_panel(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let beside = self.code_review_width(window).is_some();
        let t = self.coding.current_mut();
        t.panel = if t.panel == panel { Panel::None } else { panel };
        window.focus(&t.page_focus, cx);
        match t.panel {
            Panel::Changes => {
                t.repo.refresh = true;
                // The message box stays in view beside the changes.
                if beside && !t.waiting() {
                    window.focus(&t.draft.focus_handle(cx), cx);
                }
            }
            Panel::Find => {
                t.field
                    .update(cx, |field, cx| field.set_value("", window, cx));
                window.focus(&t.field.focus_handle(cx), cx);
            }
            Panel::None if t.folder.is_some() => window.focus(&t.draft.focus_handle(cx), cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser_open || self.search_palette.is_some() || !self.coding.open() {
            return;
        }
        let thread = self.coding.current();
        if thread.picking(cx) || thread.folder.is_none() || thread.waiting() || thread.repo.action {
            return;
        }
        #[cfg(not(target_os = "ios"))]
        if let Some(command) = commands::shell_command(&thread.draft.read(cx).value()) {
            self.run_chat_command(command, window, cx);
            return;
        }
        let key = thread.key();
        if thread.busy() {
            self.code_followup(false, window, cx);
            return;
        }
        let draft = thread.draft.read(cx).value();
        if let Some(command) = LocalCommand::parse(draft.trim()) {
            match command {
                LocalCommand::Setting(setting, query) => {
                    return self.submit_setting(setting, query, window, cx);
                }
                _ if !self.coding.ready() => return,
                LocalCommand::Settings => self.set_code_panel(Panel::Settings, window, cx),
                LocalCommand::Changes => self.set_code_panel(Panel::Changes, window, cx),
                LocalCommand::Compact => self.compact_code(cx),
            }
            self.coding
                .current_mut()
                .set_draft(String::new(), window, cx);
            self.coding.dirty = true;
            return;
        }
        let t = self.coding.current_mut();
        let message = if t.git_command(draft.trim()) {
            t.take_git_command(draft.trim(), window, cx)
        } else {
            t.take_message(window, cx)
        };
        let Some(msg) = message else {
            return;
        };
        // The assembled message can include review comments below the draft.
        if t.blank() && msg.command.is_none() {
            t.title_prompt = titles::excerpt(&draft, 3_000);
        }
        window.focus(&self.coding.current().draft.focus_handle(cx), cx);
        self.begin_code(key, msg, window, cx);
    }

    pub(super) fn code_followup(
        &mut self,
        steer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current_mut();
        if t.picking(cx)
            || t.activity != Activity::Working
            || t.waiting()
            || (steer && t.steering.is_some())
        {
            return;
        }
        let key = t.key();
        let text = t.draft.read(cx).value();
        #[cfg(not(target_os = "ios"))]
        if let Some(command) = commands::shell_command(&text) {
            self.run_chat_command(command, window, cx);
            return;
        }
        if let Some(LocalCommand::Setting(settings::Setting::Permissions, query)) =
            LocalCommand::parse(text.trim())
        {
            self.submit_setting(settings::Setting::Permissions, query, window, cx);
            return;
        }
        if t.git_command(text.trim()) || LocalCommand::parse(text.trim()).is_some() {
            t.notice = Some("Wait for this turn to finish before running a slash command.".into());
            cx.notify();
            return;
        }
        let Some(msg) = t.take_message(window, cx) else {
            return;
        };
        if steer {
            let action = Action::Steer {
                key,
                prompt: msg.prompt.clone(),
                attachments: msg.options.attachments.clone(),
            };
            if self.coding.send(action) {
                self.coding.current_mut().steering = Some(msg);
            } else {
                self.coding.current_mut().queue_paused = true;
                self.coding.current_mut().queue.push_front(msg);
            }
        } else {
            t.queue.push_back(msg);
        }
        self.coding.dirty = true;
        cx.notify();
    }

    pub(super) fn begin_code(
        &mut self,
        key: Key,
        msg: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut threads = self.coding.threads.iter();
        let Some(index) = threads.position(|t| t.key() == key) else {
            return;
        };
        self.coding.left_worktree(index);
        let t = &self.coding.threads[index];
        let Some(folder) = t.place().cloned() else {
            return;
        };
        let beside = self.code_review_width(window).is_some();
        let t = &mut self.coding.threads[index];
        t.resume = None;
        t.dispatch = false;
        self.coding.dirty = true;
        t.notice = None;
        if !beside || t.panel != Panel::Changes {
            t.panel = Panel::None;
            t.repo.source = None;
        }
        t.repo.baseline = None;
        t.activity = Activity::Preparing;
        t.recovered = Some(msg);
        t.transcript.follow();
        t.held = false;
        if folder.git_root.is_none() {
            self.dispatch_code(key, None, window, cx);
        } else {
            let background = cx.background_executor().clone();
            cx.spawn_in(window, async move |this, cx| {
                let status = background
                    .spawn(async move { git::status(&folder).ok().flatten() })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    app.dispatch_code(key, status, window, cx)
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Sends a held message once its agent can run it, or gives it back.
    pub(super) fn release_held_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.coding.threads.iter().filter(|t| t.held);
        for (key, agent) in held.map(|t| (t.key(), t.agent)).collect::<Vec<_>>() {
            let backend = self.coding.backend(agent);
            if backend.settled() {
                let mut threads = self.coding.threads.iter_mut();
                let thread = threads.find(|t| t.key() == key).unwrap();
                let baseline = thread.repo.baseline.take();
                self.dispatch_code(key, baseline, window, cx);
            } else if !backend.open() {
                let mut threads = self.coding.threads.iter_mut();
                let thread = threads.find(|t| t.key() == key).unwrap();
                thread.held = false;
                thread.activity = Activity::Idle;
                if let Some(msg) = thread.recovered.take() {
                    thread.restore_message(msg, window, cx);
                }
                self.coding.dirty = true;
            }
        }
    }

    fn dispatch_code(
        &mut self,
        key: Key,
        baseline: Option<git::Status>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self
            .coding
            .threads
            .iter()
            .position(|t| t.key() == key && t.activity == Activity::Preparing)
        else {
            return;
        };
        let agent = self.coding.threads[i].agent;
        let backend = self.coding.backend(agent);
        let held = backend.open() && !backend.settled();
        let choice = backend.default_choice().options();
        let t = &mut self.coding.threads[i];
        t.held = held;
        if held {
            t.repo.baseline = baseline;
            cx.notify();
            return;
        }
        let Some(mut msg) = t.recovered.take() else {
            return;
        };
        #[cfg(not(target_os = "ios"))]
        if msg.remote.is_some() {
            self.coding.dispatch_remote_queue(i, msg, baseline);
            cx.notify();
            return;
        }
        if t.id.is_none() && msg.options.model.is_none() {
            // It was written before the models were known.
            for options in [&mut msg.options, &mut t.options] {
                options.model = choice.model.clone();
                options.effort = choice.effort.clone();
            }
        }
        let action = match msg.action(t, baseline.as_ref()) {
            Ok(action) => action,
            Err(reason) => {
                t.activity = Activity::Idle;
                t.notice = Some(reason.into());
                t.repo.refresh = true;
                t.restore_message(msg, window, cx);
                self.coding.dirty = true;
                cx.notify();
                return;
            }
        };
        let sent = self.coding.backend(agent).ready() && self.coding.send_to(agent, action);
        let thread = &mut self.coding.threads[i];
        if sent {
            thread.started_turn(msg.prompt, baseline);
            // Remote sends bypass this path and must never inherit local permissions.
            msg.options.attachments.clear();
            thread.local_turn = Some(msg.options);
        } else {
            thread.activity = Activity::Idle;
            thread.restore_message(msg, window, cx);
        }
        self.coding.dirty = true;
        cx.notify();
    }

    pub(super) fn stop_code(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.coding.current_mut();
        if t.key() != key {
            return;
        }
        t.resume = None;
        t.dispatch = false;
        t.queue_paused = !t.queue.is_empty();
        if t.activity == Activity::Preparing {
            t.activity = Activity::Idle;
            t.held = false;
            if let Some(msg) = t.recovered.take() {
                t.restore_message(msg, window, cx);
            }
        } else if matches!(t.activity, Activity::Working | Activity::Compacting)
            && self.coding.send(Action::Stop(key))
        {
            self.coding.current_mut().activity = Activity::Stopping;
        }
        self.coding.dirty = true;
        cx.notify();
    }

    pub(super) fn compact_code(&mut self, cx: &mut Context<Self>) {
        let t = self.coding.current();
        if !t.busy()
            && t.id.is_some()
            && let Some(folder) = t.folder.clone()
        {
            if self.coding.send(Action::Compact {
                key: t.key(),
                folder,
                permissions: t.permissions,
            }) {
                self.coding.current_mut().activity = Activity::Compacting;
            }
        } else {
            self.coding.current_mut().notice = Some("Start a thread before compacting it.".into());
        }
        cx.notify();
    }

    pub(super) fn answer_code(
        &mut self,
        target: (Key, u64, usize),
        choice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.answer_thread(self.coding.selected, target, choice, window, cx);
    }

    pub(super) fn answer_thread(
        &mut self,
        index: usize,
        target: (Key, u64, usize),
        choice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = &mut self.coding.threads[index];
        let key = t.key();
        let Some(q) = t.questions.front_mut() else {
            return false;
        };
        if (key, q.request, q.answers.len()) != target || t.activity != Activity::Working {
            return false;
        }
        let text = choice.unwrap_or_else(|| t.answer.read(cx).value().trim().into());
        if text.is_empty() {
            return false;
        }
        let Some(question) = q.questions.get(q.answers.len()) else {
            return false;
        };
        q.answers.push((question.id.clone(), text));
        if q.answers.len() == q.questions.len() {
            let action = Action::Answer {
                key,
                request: q.request,
                answers: q.answers.clone(),
            };
            if !self.coding.send(action) {
                if let Some(q) = self.coding.threads[index].questions.front_mut() {
                    q.answers.pop();
                }
                return false;
            }
        }
        self.coding.threads[index]
            .answer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.coding.dirty = true;
        cx.notify();
        true
    }

    pub(super) fn fork_code(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current();
        if t.busy() {
            return;
        }
        let (Some(folder), Some(id)) = (t.folder.clone(), t.id.clone()) else {
            return;
        };
        let prompt = index.map(|i| t.turns[i].prompt.clone());
        let running = Some(t.model.clone()).filter(|model| !model.is_empty());
        let model = t.options.model.clone().or(running);
        let effort = t.options.effort.clone();
        // A turn that never started has no ID, so the fork begins before it.
        let earlier = &t.turns[..index.unwrap_or_default()];
        let last_turn = earlier.iter().rev().find_map(|turn| turn.id.clone());
        let skipped = earlier.last().is_some_and(|turn| turn.id.is_none());
        if index.is_some() && last_turn.is_none() && t.partial {
            self.coding.current_mut().notice =
                Some("Load earlier messages first, so the fork can include them.".into());
            cx.notify();
            return;
        }
        // The conversation so far is about the files its agent works on. An
        // earlier message can be from before the agent moved there.
        let worktree = t.worktree.clone().filter(|_| index.is_none());
        self.new_thread_here(window, cx);
        let t = self.coding.current_mut();
        t.work_in(worktree);
        t.options.model = model;
        t.options.effort = effort;
        if let Some(prompt) = prompt {
            t.set_draft(prompt, window, cx);
        }
        if skipped {
            t.notice = Some("This fork leaves out a message the agent never finished.".into());
        }
        if index.is_some() && last_turn.is_none() {
            return;
        }
        let key = t.key();
        if self.coding.send(Action::Fork {
            key,
            folder,
            id,
            last_turn,
        }) {
            self.coding.current_mut().activity = Activity::Resuming;
        }
    }

    pub(super) fn pick_code_paths(
        &mut self,
        dirs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.coding.current().key();
        let project = self
            .coding
            .current()
            .folder
            .as_ref()
            .map(|f| f.path().to_owned());
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: !dirs,
            directories: dirs,
            multiple: true,
            prompt: Some("Attach to message".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(files))) = request.await {
                let _ = this.update_in(cx, |app, _, cx| {
                    if app.coding.threads.iter().any(|t| {
                        t.key() == key
                            && t.folder.as_ref().map(Workspace::path) == project.as_deref()
                    }) {
                        app.attach_code_paths(key, files, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn drop_code_paths(
        &mut self,
        paths: &ExternalPaths,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.attach_code_paths(self.coding.current().key(), paths.paths().to_vec(), cx);
    }

    pub(super) fn attach_code_paths(
        &mut self,
        key: Key,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.coding.threads.iter_mut().find(|t| t.key() == key) else {
            return;
        };
        let Some(root) = t.folder.as_ref().map(Workspace::path) else {
            return;
        };
        for path in paths {
            let attachment = if clipboard::is_image(&path) {
                Attachment::Image(path)
            } else if path.starts_with(root) {
                Attachment::Path(path)
            } else {
                t.notice = Some("Choose project paths or an image.".into());
                continue;
            };
            if !t.options.attachments.contains(&attachment) {
                t.options.attachments.push(attachment);
            }
        }
        self.coding.dirty = true;
        cx.notify();
    }

    pub(super) fn paste_code_image(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(clipboard::Paste::Images(images)) = clipboard::read(cx, true) else {
            return false;
        };
        let key = self.coding.current().key();
        let project = self
            .coding
            .current()
            .folder
            .as_ref()
            .map(|f| f.path().to_owned());
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    let mut files = vec![];
                    for image in images {
                        image.import(|path| {
                            let suffix = path.extension().and_then(|s| s.to_str()).unwrap_or("png");
                            let file = tempfile::Builder::new()
                                .suffix(&format!(".{suffix}"))
                                .tempfile()?;
                            std::fs::copy(path, file.path())?;
                            files.push(file.into_temp_path());
                            Ok(String::new())
                        })?;
                    }
                    Ok::<_, anyhow::Error>(files)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(t) = app.coding.threads.iter_mut().find(|t| {
                    t.key() == key && t.folder.as_ref().map(Workspace::path) == project.as_deref()
                }) {
                    match result {
                        Ok(files) => {
                            for file in files {
                                t.options
                                    .attachments
                                    .push(Attachment::Image(file.to_path_buf()));
                                t.images.push(file);
                            }
                        }
                        Err(e) => t.notice = Some(e.to_string()),
                    }
                    app.coding.dirty = true;
                    cx.notify();
                }
            });
        })
        .detach();
        true
    }

    pub(super) fn recall_code(
        &mut self,
        previous: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current_mut();
        let text = t.draft.read(cx).value();
        if t.turns.is_empty() || (!text.is_empty() && t.history.is_none()) {
            return;
        }
        if let Some(i) = t.history
            && t.turns
                .get(i)
                .is_none_or(|turn| turn.prompt != text.as_ref())
        {
            t.history = None;
            return;
        }
        let i = t.history.unwrap_or(t.turns.len());
        let next = if previous {
            i.saturating_sub(1)
        } else {
            (i + 1).min(t.turns.len())
        };
        t.history = (next < t.turns.len()).then_some(next);
        t.set_draft(
            t.turns
                .get(next)
                .map(|turn| turn.prompt.clone())
                .unwrap_or_default(),
            window,
            cx,
        );

        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn decide_code(&mut self, key: Key, request: u64, allow: bool) {
        if self.coding.current().key() == key {
            self.decide_thread(self.coding.selected, request, allow);
        }
    }

    pub(super) fn decide_thread(&mut self, index: usize, request: u64, allow: bool) -> bool {
        let thread = &self.coding.threads[index];
        if !thread.asking()
            || thread
                .approvals
                .front()
                .is_none_or(|a| a.request != request)
        {
            return false;
        }
        let key = thread.key();
        if !self.coding.send(Action::Decide {
            key,
            request,
            allow,
        }) {
            return false;
        }
        self.coding.threads[index].approvals.pop_front();
        self.coding.dirty = true;
        true
    }

    pub(super) fn code_key(
        &mut self,
        e: &KeyDownEvent,
        visible_approval: Option<(Key, u64)>,
        visible_question: Option<(Key, u64, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &e.keystroke;
        let command = k.modifiers.platform || k.modifiers.control;
        let t = self.coding.current();
        let focused = t.draft.focus_handle(cx).is_focused(window);
        let key = t.key();
        let n = self.coding.threads.len();
        match k.key.as_str() {
            "enter" if command && !e.is_held && t.answer.focus_handle(cx).is_focused(window) => {
                let Some(target) = visible_question else {
                    return;
                };
                self.answer_code(target, None, window, cx);
            }
            digit
                if digit.len() == 1
                    && digit.as_bytes()[0].is_ascii_digit()
                    && !k.modifiers.modified()
                    && !e.is_held
                    && t.page_focus.is_focused(window) =>
            {
                let Some(target) = visible_question else {
                    return;
                };
                let Some(pending) = t.questions.front().filter(|q| {
                    (key, q.request, q.answers.len()) == target && t.approvals.is_empty()
                }) else {
                    return;
                };
                let Some(question) = pending.questions.get(target.2) else {
                    return;
                };
                let number = usize::from(digit.as_bytes()[0] - b'0');
                if number == 0 {
                    window.focus(&t.answer.focus_handle(cx), cx);
                } else if let Some((label, _)) = question.options.get(number - 1) {
                    self.answer_code(target, Some(label.clone()), window, cx);
                }
            }
            "n" if command && k.modifiers.shift => self.new_thread(window, cx),
            "[" if command && k.modifiers.shift => {
                self.select_thread((self.coding.selected + n - 1) % n, window, cx)
            }
            "]" if command && k.modifiers.shift => {
                self.select_thread((self.coding.selected + 1) % n, window, cx)
            }
            "f" if command => self.search_code(window, cx),
            "." if command => self.stop_code(key, window, cx),
            "enter" if !k.modifiers.modified() && !e.is_held && t.page_focus.is_focused(window) => {
                let Some((key, request)) = visible_approval else {
                    return;
                };
                // Return may have been intended for the draft the request replaced.
                if !t.interrupted_draft(cx) {
                    self.decide_code(key, request, true);
                }
            }
            "enter" if command && focused && self.coding.current().busy() => {
                self.code_followup(true, window, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }
}

pub(super) fn attachment_label(attachment: &Attachment) -> String {
    match attachment {
        Attachment::Castle(item) => item.title.clone(),
        Attachment::Skill { name, .. } => format!("${name}"),
        Attachment::Image(path) | Attachment::Path(path) => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    }
}
