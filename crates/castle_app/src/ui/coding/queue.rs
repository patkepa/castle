//! A running queue only previews the next message. Once paused, every
//! message can be reviewed or taken back before the queue resumes.
use super::{
    CastleApp, Thread,
    composer::tool,
    view::{caption, column, row},
};
use gpui::{Context, Div, Window, prelude::*, px};
use gpui_kit::component::Disableable;

impl CastleApp {
    pub(super) fn code_queue(
        &self,
        t: &Thread,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let next = t.queue.front()?;
        let len = t.queue.len();
        if !t.queue_paused {
            let label = match len {
                1 => format!("Next: {}", next.prompt),
                _ => format!("{len} queued · Next: {}", next.prompt),
            };
            return Some(self.queued_message(t, 0, label, cx));
        }

        let key = t.key();
        // Keep room for the conversation and Changes in a short window.
        let rows = if window.viewport_size().height < px(600.) || self.coding.terminal_open() {
            2.
        } else {
            4.
        };
        let list = column()
            .id(("code-queued", key))
            .debug_selector(|| "code-queued".into())
            .gap_0()
            .max_h(px(28. * rows))
            .overflow_y_scroll()
            .children(t.queue.iter().enumerate().map(|(index, msg)| {
                self.queued_message(t, index, format!("{}. {}", index + 1, msg.prompt), cx)
            }));
        let queue = column().gap_0().when(!t.busy(), |queue| {
            let label = if len == 1 {
                "Queue paused. Send next".into()
            } else {
                format!("Resume queue ({len})")
            };
            queue.child(
                row().child(
                    tool("code-restart-queue")
                        .debug_selector(|| "code-restart-queue".into())
                        .ml(px(-8.))
                        .label(label)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let t = app.coding.current_mut();
                            if t.key() == key && t.queue_paused && !t.busy() {
                                t.queue_paused = false;
                                t.dispatch = true;
                                cx.notify();
                            }
                        })),
                ),
            )
        });
        Some(queue.child(list))
    }

    fn queued_message(
        &self,
        t: &Thread,
        index: usize,
        label: String,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = t.key();
        let len = t.queue.len();
        let selector = move |name: &'static str| {
            if index == 0 {
                name.into()
            } else {
                format!("{name}-{index}")
            }
        };
        let change = |edit| {
            cx.listener(move |app, _, window, cx| {
                let t = app.coding.current_mut();
                if t.key() != key || t.queue.len() != len || (edit && t.has_composer_draft(cx)) {
                    return;
                }
                let Some(msg) = t.queue.remove(index) else {
                    return;
                };
                if edit {
                    t.set_draft(msg.prompt, window, cx);
                    if t.busy() {
                        t.options.attachments = msg.options.attachments;
                    } else {
                        t.options = msg.options;
                    }
                    app.focus_thread_draft(window, cx);
                }
                app.coding.dirty = true;
                cx.notify();
            })
        };
        row()
            .flex_none()
            .child(
                caption(label)
                    .min_w_0()
                    .flex_1()
                    .when(!t.queue_paused, |text| text.truncate()),
            )
            .child(
                tool(("code-restore-queued", index))
                    .debug_selector(move || selector("code-restore-queued"))
                    .label("Edit")
                    .accessibility_label(format!("Edit queued message {}", index + 1))
                    .disabled(t.has_composer_draft(cx))
                    .on_click(change(true)),
            )
            .child(
                tool(("code-clear-queued", index))
                    .debug_selector(move || selector("code-clear-queued"))
                    .mr(px(-8.))
                    .label("Remove")
                    .accessibility_label(format!("Remove queued message {}", index + 1))
                    .on_click(change(false)),
            )
    }
}
