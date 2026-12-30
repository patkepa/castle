use super::*;
use crate::ui::{
    brick,
    coding::{
        patch,
        view::{caption, chat_body, chat_stage, column},
    },
    controls::{icon_button, toolbar_button},
};
use gpui_kit::base::ElementExt;
use gpui_kit::component::{Disableable, input::Search};

impl CastleApp {
    pub(in crate::ui) fn render_remote_agents(
        &self,
        beneath: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let remote = &self.remote_agents;
        let mut page = column()
            .size_full()
            .min_h_0()
            .gap(px(brick::GAP))
            .bg(rgb(CANVAS))
            .debug_selector(|| "remote-agents".into());
        let Some(view) = &remote.snapshot else {
            if self.on_phone() {
                page = page.child(self.phone_bar("Agents", cx));
            }
            let (title, help) = match remote.connection {
                Connection::Unpaired => (
                    "Connect to your Mac",
                    "Pair this device in Sync & devices to use Agents.",
                ),
                Connection::Connecting if remote.command.is_some() => ("Sending…", ""),
                Connection::Connecting => ("Connecting to your Mac…", ""),
                Connection::NoAccess => (
                    "Waiting for Agents on your Mac",
                    "Paired devices connect automatically. Choose a folder in Agents on your Mac. If access is off, check this device in Sync & devices.",
                ),
                Connection::Unavailable => (
                    "Agents unavailable",
                    "Open the latest version of Castle on the hosting Mac. The standalone sync server doesn’t run Agents.",
                ),
                Connection::Offline => (
                    "Mac offline",
                    "Keep Castle open and the Mac awake. Trying to reconnect…",
                ),
                Connection::Live => ("Opening thread…", ""),
            };
            let mut content = column()
                .relative()
                .child(self.brick.stone(None))
                .p_4()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(caption(help));
            if remote.connection != Connection::Connecting {
                content = content.child(
                    Button::new("remote-sync")
                        .label("Sync & devices")
                        .h(px(44.))
                        .on_click(cx.listener(|app, _, _, cx| app.show_cloud(cx))),
                );
            }
            return page.child(content).child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.brick.keep(false)),
            );
        };
        if beneath || !remote.in_thread() {
            if self.on_phone() {
                page = page.child(self.phone_bar("Agents", cx));
            }
            if let Some(notice) = &remote.notice {
                page = page.child(caption(notice.clone()).p_3().text_color(rgb(WAITING)));
            }
            if !self.on_phone() && self.sidebar_visible() {
                let (body, _) = chat_body(self.page_width(window), false);
                let title = if view.agents.is_empty() {
                    "Sign in to an agent on your Mac."
                } else if view.access == Access::View && view.threads.is_empty() {
                    "No open threads in this folder."
                } else {
                    "Choose a thread in the sidebar."
                };
                return page.child(div().flex().flex_1().justify_center().min_h_0().child(
                    body.child(self.code_sky(
                        self.page_width(window),
                        true,
                        self.code_title(title),
                    )),
                ));
            }
            return page.child(self.remote_sidebar_actions(cx)).child(
                div()
                    .id("remote-list")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .overflow_y_scroll()
                    .child(self.remote_threads(cx)),
            );
        }

        if let Some(picker) = &remote.picker {
            return page.child(self.context_picker(picker, cx));
        }
        page = page.child(self.remote_header(view, window, cx));
        let current = remote.selected();
        let changes = remote.changes && current.is_some();
        let review = self.code_review_width(window).filter(|_| changes);
        let width = self.page_width(window) - review.unwrap_or_default();
        let (mut body, inset) = chat_body(width, false);
        let mut panel = current
            .filter(|_| changes)
            .map(|t| self.remote_changes_panel(t, cx));
        let mut foot = None;
        let place = (inset, review.is_none());
        if let Page::New(agent) = &remote.page {
            let welcome = column()
                .child(self.code_title("What should we build?"))
                .child(caption(format!(
                    "{} on Mac · Default permissions",
                    view.folder
                )));
            body = body.child(self.code_sky(width, true, welcome));
            foot = self.remote_composer(view.agents.contains(agent), false, place, window, cx);
        } else if let Some(thread) = current {
            if review.is_none()
                && let Some(changes) = panel.take()
            {
                body = body.child(changes);
            } else {
                body = body.child(self.remote_transcript(cx));
            }
            if let Some(request) = &thread.pending {
                if !changes || review.is_some() {
                    foot =
                        Some(self.remote_request(thread, request, view.access, place, window, cx));
                }
            } else {
                foot = self.remote_composer(thread.can_send, thread.can_stop, place, window, cx);
            }
        } else {
            body = body
                .justify_end()
                .child(caption("Opening thread…").pb(px(34.)));
        }
        let notice = remote
            .notice
            .as_ref()
            .map(|message| self.code_notice(message.clone(), inset, cx));
        let stage = chat_stage(body, notice, foot, review.zip(panel));
        page.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .capture_action(cx.listener(|app, _: &Search, window, cx| {
                    cx.stop_propagation();
                    app.remote_search(window, cx);
                }))
                .children(
                    remote
                        .filter
                        .as_ref()
                        .map(|input| self.remote_search_field(input, cx)),
                )
                .child(stage),
        )
    }

    fn remote_changes_panel(&self, t: &Conversation, cx: &mut Context<Self>) -> Div {
        let review = self.remote_agents.review();
        let parsed = review.filter(|r| !r.diff.read(cx).files().is_empty());
        let editable = parsed.is_some() && self.remote_agents.editable_review().is_some();
        let selection = self
            .remote_agents
            .editable_review()
            .and_then(|r| r.diff.read(cx).selected_lines());
        let action = if let Some(range) = selection {
            Some(
                toolbar_button("remote-comment-selection")
                    .debug_selector(|| "remote-comment-selection".into())
                    .label("Comment")
                    .accessibility_label("Comment on selected lines")
                    .min_h(self.metrics().message_action)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if app.remote_agents.editable_review().is_some_and(|r| {
                            r.diff.read(cx).selected_lines().as_ref() == Some(&range)
                        }) {
                            app.comment_on_lines(&range, window, cx);
                        }
                    })),
            )
        } else {
            parsed.and_then(|r| self.review_fold(r, cx))
        };
        let label = if editable {
            "Latest turn"
        } else if !t.has_changes {
            "Draft comments"
        } else {
            "Latest turn · Read only"
        };
        let close = icon_button(
            "remote-close-changes",
            "small-cross",
            "Close Changes",
            false,
        )
        .size(self.metrics().message_action)
        .on_click(cx.listener(|app, _, _, cx| app.toggle_remote_changes(cx)));
        let panel = column()
            .min_h_0()
            .flex_1()
            .gap(px(brick::GAP))
            .debug_selector(|| "remote-changes-panel".into())
            .child(
                self.brick
                    .slab()
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl_3()
                    .child(self.code_title("Changes").flex_1())
                    .when(action.is_none(), |row| row.child(caption(label)))
                    .children(action.map(|button| {
                        div()
                            .relative()
                            .keep_text_selection("review-selection")
                            .child(button)
                    }))
                    .child(close),
            );
        let outside = review
            .map(|r| self.outside_comments(r, cx))
            .unwrap_or_default();
        if let Some(review) = parsed {
            return panel.children(outside).child(self.remote_diff(review, cx));
        }
        panel.child(
            div()
                .id("remote-diff-scroll")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .track_scroll(&self.remote_agents.scroll)
                .children(outside)
                .when_else(
                    t.diff.is_empty(),
                    |d| {
                        d.child(
                            caption(if t.has_changes {
                                "Loading changes…"
                            } else {
                                "No changes in the latest turn."
                            })
                            .p_3(),
                        )
                    },
                    |d| d.child(patch::view("remote-diff", &t.diff, false)),
                ),
        )
    }

    pub(super) fn toggle_remote_changes(&mut self, cx: &mut Context<Self>) {
        let remote = &mut self.remote_agents;
        remote.changes = !remote.changes;
        remote.picker = None;
        remote.preview = None;
        remote.watch = None;
        remote.scroll = ScrollHandle::new();
        remote.filter = None;
        cx.notify();
    }

    pub(super) fn remote_stop(&self, t: &Conversation, cx: &Context<Self>) -> Button {
        let action = Action::Stop {
            thread: t.id.clone(),
            turn: t.turn.clone(),
        };
        toolbar_button("remote-stop")
            .debug_selector(|| "remote-stop".into())
            .h(self.metrics().message_action)
            .min_w(self.metrics().message_action)
            .label("Stop")
            .accessibility_label("Stop the agent")
            .text_color(rgb(DANGER))
            .disabled(self.remote_agents.busy())
            .on_click(cx.listener(move |app, _, _, cx| app.remote_action(action.clone(), None, cx)))
    }
}
