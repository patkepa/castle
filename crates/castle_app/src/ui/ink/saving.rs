//! Saves strokes one after another, in the order they were drawn.
use crate::ui::CastleApp;
use castle_runtime::{DrawingChange, DrawingPage, LibraryClient};
use gpui::{AppContext, Context};
use std::collections::VecDeque;

#[derive(Default)]
pub(in crate::ui) struct Saves {
    queue: VecDeque<(LibraryClient, DrawingPage, DrawingChange)>,
    sending: bool,
    version: u64,
}

impl Saves {
    /// Whether the files still lack something that was drawn.
    pub(in crate::ui) fn pending(&self) -> bool {
        self.sending
    }

    /// Differs when what was read earlier may no longer be right.
    pub(in crate::ui) fn version(&self) -> u64 {
        self.version
    }

    pub(in crate::ui) fn invalidate(&mut self) {
        self.version += 1;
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
        self.ink_saves.queue.push_back((client, page, change));
        if !self.ink_saves.sending {
            self.send_ink(cx);
        }
    }

    fn send_ink(&mut self, cx: &mut Context<Self>) {
        let Some((client, page, change)) = self.ink_saves.queue.pop_front() else {
            self.ink_saves.sending = false;
            cx.notify();
            return;
        };
        self.ink_saves.sending = true;
        let epoch = self.library_state.active_epoch();
        let target = page.clone();
        let save = cx.background_spawn(async move { client.edit_drawings(target, change) });
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result
                    && this.library_state.active_epoch() == epoch
                {
                    // Show what the file holds, not a stroke it does not have.
                    this.ink_not_saved(&page, &format!("{error:#}"), cx);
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
            DrawingPage::Note(_) => {}
        }
        cx.notify();
    }
}
