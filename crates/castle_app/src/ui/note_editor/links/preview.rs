use castle_runtime::{Position, ResolvedNoteLink, Selection};
use gpui::{
    AnyElement, Bounds, Context, MouseButton, Pixels, Point, Task, div, prelude::*, px, rgb, size,
};

use super::super::{
    NoteEditor,
    menus::{Placement, floating, panel, tool},
    movement::Link,
};
use crate::{
    theme::*,
    ui::notes::{PREVIEW_CLOSE_DELAY, PREVIEW_OPEN_DELAY, editor_link_card},
};

#[derive(Default)]
pub(in crate::ui::note_editor) struct Hover {
    target: Option<(Position, Link, Bounds<Pixels>)>,
    open: bool,
    card: bool,
    leaving: bool,
    timer: Option<Task<()>>,
}

impl Hover {
    pub(super) fn visible(&self) -> bool {
        self.open
    }
}

impl NoteEditor {
    /// A hold already waited for the long-press gesture. Keep the same
    /// preview and Edit action available after the finger is lifted.
    pub(in crate::ui::note_editor) fn hold_link(
        &mut self,
        at: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.hover = Hover::default();
        self.hover_link(at, bounds, cx);
        if self.hover.target.is_none() {
            return false;
        }
        self.hover.timer = None;
        self.hover.open = true;
        cx.notify();
        true
    }

    pub(in crate::ui::note_editor) fn hover_link(
        &mut self,
        point: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.hover.card
            || self.menu.is_some()
            || self.form.is_some()
            || self.find.open()
            || self.composing.is_some()
        {
            return;
        }
        let target = bounds
            .contains(&point)
            .then(|| self.character_at(point))
            .flatten()
            .and_then(|mut at| {
                let link = self.link_at_position(at)?;
                if matches!(link, Link::Footnote(_)) {
                    return None;
                }
                let geometry = self.geometry_of(at)?;
                let pos = geometry.position_for_index(at.offset);
                let area = Bounds::new(pos, size(px(1.), geometry.line_height()));
                if let Link::Address(_) = link {
                    let text = self.document().blocks()[self.document().index_of(at.block)?]
                        .text_at(at.cell)?;
                    let mark = text.marks.iter().find(|mark| {
                        matches!(mark.kind, castle_runtime::MarkKind::Link { .. })
                            && mark.range.contains(&at.offset)
                    })?;
                    at.offset = mark.range.start;
                }
                Some((at, link, area))
            });
        let Some((at, link, area)) = target else {
            return self.leave_link(cx);
        };
        if self
            .hover
            .target
            .as_ref()
            .is_some_and(|(current, ..)| *current == at)
        {
            if self.hover.leaving {
                self.hover.timer = None;
                self.hover.leaving = false;
            }
            return;
        }
        if self.hover.open {
            cx.notify();
        }
        let wait = cx.background_executor().timer(PREVIEW_OPEN_DELAY);
        self.hover = Hover {
            target: Some((at, link, area)),
            timer: Some(cx.spawn(async move |view, cx| {
                wait.await;
                let _ = view.update(cx, |view, cx| {
                    view.hover.open = true;
                    cx.notify();
                });
            })),
            ..Default::default()
        };
    }

    fn leave_link(&mut self, cx: &mut Context<Self>) {
        if self.hover.target.is_none() || self.hover.leaving {
            return;
        }
        if !self.hover.open {
            self.hover = Hover::default();
            return;
        }
        self.hover.leaving = true;
        let wait = cx.background_executor().timer(PREVIEW_CLOSE_DELAY);
        self.hover.timer = Some(cx.spawn(async move |view, cx| {
            wait.await;
            let _ = view.update(cx, |view, cx| {
                view.hover = Hover::default();
                cx.notify();
            });
        }));
    }

    pub(in crate::ui::note_editor) fn link_preview(
        &self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.hover.open {
            return None;
        }
        let (at, link, area) = self.hover.target.as_ref()?;
        let address = match link {
            Link::Address(address) => address.clone(),
            Link::Note { target, embed } => match self.host.resolve(target, *embed) {
                Some(ResolvedNoteLink::Note { route, .. }) => route,
                Some(ResolvedNoteLink::Asset { .. }) => return None,
                _ => target.clone(),
            },
            Link::Footnote(_) => return None,
        };
        let note = self
            .host
            .snapshot
            .as_ref()
            .and_then(|library| editor_link_card(library, &self.host.note_id, &address));
        let link = link.clone();
        let at = *at;
        let card = note.unwrap_or_else(|| {
            panel().w(px(288.)).p_3().child(
                div()
                    .line_clamp(3)
                    .text_color(rgb(ACCENT_HOVER))
                    .child(address),
            )
        });
        let card = card
            .id("note-preview")
            .debug_selector(|| "note-link-preview".into())
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_hover(cx.listener(|view, entered: &bool, _, cx| {
                view.hover.card = *entered;
                if *entered {
                    view.hover.timer = None;
                    view.hover.leaving = false;
                } else {
                    view.leave_link(cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |view, _, window, cx| {
                view.hover = Hover::default();
                view.follow(link.clone(), window, cx);
                cx.notify();
            }))
            .child(div().mt_1().flex().justify_end().child(
                div().debug_selector(|| "note-edit-link".into()).child(
                    tool("Edit link").label("Edit").on_click(cx.listener(
                        move |view, _, window, cx| {
                            cx.stop_propagation();
                            view.state.select(Selection::caret(at));
                            view.edit_current_link(window, cx);
                        },
                    )),
                ),
            ));
        Some(floating(window, *area, Placement::Preview, card))
    }
}
