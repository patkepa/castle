//! A device can annotate only the patch it received. There is no checkout
//! or source-file lookup on this side of the connection.
use super::*;
use gpui_kit::component::diff::DiffFile;

impl RemoteAgents {
    pub(in crate::ui) fn review(&self) -> Option<&coding::Review> {
        self.reviews.get(&self.selected()?.id)
    }

    pub(in crate::ui) fn editable_review(&self) -> Option<&coding::Review> {
        self.message_draft()?;
        self.review()
    }

    pub(in crate::ui) fn editable_review_mut(&mut self) -> Option<&mut coding::Review> {
        self.message_draft()?;
        let Page::Thread(id) = &self.page else {
            return None;
        };
        self.reviews.get_mut(id)
    }

    /// Keep unsent comments across navigation, but only cache a patch for
    /// the visible panel. Refreshing a turn repositions the same comments.
    pub(super) fn sync_review(&mut self, window: &mut Window, cx: &mut Context<CastleApp>) {
        let visible = self.selected().filter(|_| self.changes);
        if let Some((id, _)) = &self.patch
            && visible.is_none_or(|t| t.id != *id)
        {
            if let Some(r) = self.reviews.get_mut(id) {
                r.save(cx);
                if r.is_empty(cx) {
                    self.reviews.remove(id);
                } else {
                    r.show(vec![], cx);
                }
            }
            self.patch = None;
        }
        let Some(t) = self.selected().filter(|_| self.changes) else {
            return;
        };
        if self
            .patch
            .as_ref()
            .is_some_and(|(id, patch)| id == &t.id && patch == &t.diff)
        {
            return;
        }
        let (id, patch) = (t.id.clone(), t.diff.clone());
        let files = parse_patch(&patch);
        self.reviews
            .entry(id.clone())
            .or_insert_with(|| {
                let review = coding::Review::new(window, cx);
                // The inline plus in the desktop gutter appears on hover.
                // Expose an additional touch target for the current selection.
                let mut selected = None;
                cx.observe(&review.diff, move |diff_owner, diff, cx| {
                    let range = diff.read(cx).selected_lines();
                    if range != selected {
                        selected = range;
                        if diff_owner.remote_agents.changes {
                            cx.notify();
                        }
                    }
                })
                .detach();
                review
            })
            .show(files, cx);
        self.patch = Some((id, patch));
    }
}

fn parse_patch(patch: &str) -> Vec<DiffFile> {
    if patch.is_empty() || patch.ends_with("… [continued on Mac]") {
        return vec![];
    }
    DiffFile::parse(patch).unwrap_or_default()
}

impl CastleApp {
    pub(in crate::ui) fn show_remote_review(&mut self, cx: &mut Context<Self>) {
        if !self.remote_agents.changes {
            self.toggle_remote_changes(cx);
        }
    }
}
