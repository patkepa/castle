//! Saves strokes one after another, in the order they were drawn.
use crate::ui::CastleApp;
use castle_runtime::{DrawingChange, DrawingPage, LibraryClient};
use gpui::{AppContext, Context};
use std::{
    collections::VecDeque,
    sync::{Arc, OnceLock},
};

/// Quitting can come before the background thread. Whichever is first saves
/// the change, and only once.
struct Save {
    client: LibraryClient,
    page: DrawingPage,
    change: DrawingChange,
    result: OnceLock<Result<(), String>>,
}

impl Save {
    fn finish(&self) -> Result<(), String> {
        let save = || {
            let (page, change) = (self.page.clone(), self.change.clone());
            let saved = self.client.edit_drawings(page, change);
            saved.map(drop).map_err(|error| format!("{error:#}"))
        };
        self.result.get_or_init(save).clone()
    }
}

#[derive(Default)]
pub(in crate::ui) struct Saves {
    queue: VecDeque<Arc<Save>>,
    sending: Option<Arc<Save>>,
    version: u64,
}

impl Saves {
    /// Whether the files still lack something that was drawn.
    pub(in crate::ui) fn pending(&self) -> bool {
        self.sending.is_some()
    }

    /// Differs when what was read earlier may no longer be right.
    pub(in crate::ui) fn version(&self) -> u64 {
        self.version
    }

    pub(in crate::ui) fn invalidate(&mut self) {
        self.version += 1;
    }

    /// Saves everything now, without waiting for other threads.
    pub(in crate::ui) fn finish(&self) {
        for save in self.sending.iter().chain(&self.queue) {
            let _ = save.finish();
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn save_ink(
        &mut self,
        page: DrawingPage,
        change: DrawingChange,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.ink_saves.invalidate();
        self.ink_saves.queue.push_back(Arc::new(Save {
            client,
            page,
            change,
            result: OnceLock::new(),
        }));
        if !self.ink_saves.pending() {
            self.send_ink(cx);
        }
    }

    fn send_ink(&mut self, cx: &mut Context<Self>) {
        self.ink_saves.sending = self.ink_saves.queue.pop_front();
        let Some(save) = self.ink_saves.sending.clone() else {
            self.after_ink_saves(cx);
            cx.notify();
            return;
        };
        let epoch = self.library_state.active_epoch();
        let page = save.page.clone();
        let result = cx.background_spawn(async move { save.finish() });
        cx.spawn(async move |this, cx| {
            let result = result.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(reason) = result
                    && this.library_state.active_epoch() == epoch
                {
                    // Show what the file holds, not a stroke it does not have.
                    this.ink_not_saved(&page, &reason, cx);
                }
                this.send_ink(cx);
            });
        })
        .detach();
    }

    fn ink_not_saved(&mut self, page: &DrawingPage, reason: &str, cx: &mut Context<Self>) {
        let message = format!("Castle could not save the drawing. {reason}");
        match page {
            DrawingPage::Calendar(month) => self.reload_calendar_ink(month, message),
            DrawingPage::Note(note_id) => self.reload_note_ink(note_id, message, cx),
        }
        cx.notify();
    }
}
