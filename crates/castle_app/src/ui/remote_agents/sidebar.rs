use super::*;
use crate::ui::{
    brick::{self, Place},
    coding::{
        agent_tone,
        view::{caption, column, row},
    },
    controls::{icon_button, toolbar_button},
    icons::glyph,
    sidebar::{sidebar_label, sidebar_message},
};
use castle_runtime::coding::Content;
use gpui_kit::component::input::Textarea;

impl CastleApp {
    pub(in crate::ui) fn remote_sidebar_actions(&self, cx: &Context<Self>) -> Div {
        let remote = &self.remote_agents;
        let Some(view) = &remote.snapshot else {
            return div();
        };
        let mut actions = div().px_2().pt_2().pb_1();
        if view.access != Access::View && !view.agents.is_empty() {
            let new = self
                .sidebar_row(
                    "remote-new",
                    Some(glyph("plus", 14., MUTED).into_any_element()),
                    "New thread",
                    false,
                )
                .debug_selector(|| "remote-new".into())
                .on_click(cx.listener(|app, _, _, cx| app.new_remote_thread(cx)));
            actions = actions.child(self.first_sidebar_row(new, true, false));
        }
        let search = self
            .sidebar_row(
                "remote-search",
                Some(glyph("search", 14., MUTED).into_any_element()),
                "Search",
                remote.filter.is_some(),
            )
            .aria_label("Search threads and messages")
            .debug_selector(|| "remote-search".into())
            .on_click(cx.listener(|app, _, window, cx| app.remote_search(window, cx)));
        actions.child(search).when(!remote.in_thread(), |d| {
            d.children(
                remote
                    .filter
                    .as_ref()
                    .map(|input| self.remote_search_field(input, cx)),
            )
        })
    }

    pub(in crate::ui) fn remote_threads(&self, cx: &Context<Self>) -> Div {
        let remote = &self.remote_agents;
        let Some(view) = &remote.snapshot else {
            return div();
        };
        let query = remote
            .filter
            .as_ref()
            .map(|f| f.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let mut list = column().gap(px(brick::GAP));
        let mut any = false;
        for pinned in [true, false] {
            let mut first = true;
            for (index, thread) in view.threads.iter().enumerate().filter(|(_, t)| {
                t.pinned == pinned && (query.is_empty() || t.title.to_lowercase().contains(&query))
            }) {
                if first {
                    list = list.child(sidebar_label(if pinned {
                        format!("Pinned · {}", view.folder)
                    } else {
                        view.folder.clone()
                    }));
                    first = false;
                    any = true;
                }
                let id = thread.id.clone();
                let selected = matches!(&remote.page, Page::Thread(key) if key == &id);
                let place = Place::Row(SharedString::from(format!("remote-{id}")).into());
                let on_white = selected && self.brick.is_on(&place);
                let running = thread.status == "Working";
                let detail = thread.activity.as_deref().unwrap_or(&thread.status);
                let color = agent_tone(&thread.status).ink(on_white);
                let ink = if on_white {
                    brick::INK
                } else if selected {
                    TEXT
                } else {
                    QUIET
                };
                let secondary = if on_white { brick::SOFT_INK } else { MUTED };
                let tile = column()
                    .id(("remote-thread", index))
                    .debug_selector(move || format!("remote-thread-{index}"))
                    .relative()
                    .gap_0()
                    .rounded(px(7.))
                    .px(px(10.))
                    .py(px(8.))
                    .min_h(self.metrics().sidebar_row)
                    .role(gpui::Role::Button)
                    .aria_label(format!("{}, {}, {detail}", thread.title, thread.agent))
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|r| r.shadow(crate::ui::controls::focus_ring()))
                    .when(selected, |r| {
                        r.child(self.brick.row(place))
                            .track_focus(&self.focus_regions.sidebar_selected)
                            .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
                    })
                    .child(
                        div()
                            .text_size(px(UI_SIZE))
                            .line_height(px(UI_LINE))
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_color(rgb(ink))
                            .child(thread.title.clone()),
                    )
                    .child(
                        row()
                            .gap(px(5.))
                            .child(caption(detail.to_owned()).text_color(rgb(color)).truncate())
                            .child(
                                caption(thread.agent.clone())
                                    .text_color(rgb(secondary))
                                    .truncate(),
                            )
                            .child(div().flex_1())
                            .when(
                                running || thread.unread || thread.status == "Needs input",
                                |d| d.child(brick::mark(running, color)),
                            ),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.open_remote(Page::Thread(id.clone()), cx)
                    }));
                list = list.child(self.lift_row(tile));
            }
        }
        if !any {
            list = list.child(sidebar_message(if view.agents.is_empty() {
                "Waiting for a signed-in agent on your Mac."
            } else if view.threads.is_empty() {
                "No open threads in this folder."
            } else {
                "No matching threads."
            }));
        }
        list
    }

    pub(in crate::ui) fn remote_usage_footer(&self) -> Option<Div> {
        let snapshot = self.remote_agents.snapshot.as_ref()?;
        let usage = self
            .remote_agents
            .usage()
            .map(|value| format!("{value}% left"));
        Some(
            row()
                .px_3()
                .py_2()
                .children(usage.map(caption))
                .child(div().flex_1())
                .child(caption(access_label(snapshot.access))),
        )
    }

    pub(in crate::ui) fn remote_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote_agents.snapshot.is_none() {
            return;
        }
        if let Some(input) = &self.remote_agents.filter {
            window.focus(&input.focus_handle(cx), cx);
            return;
        }
        self.remote_agents.rename = None;
        self.remote_agents.changes = false;
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 1)
                .submit_on_enter(true)
                .placeholder("Search threads and messages…")
        });
        cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        window.focus(&input.focus_handle(cx), cx);
        self.remote_agents.filter = Some(input);
        cx.notify();
    }

    pub(super) fn remote_search_field(
        &self,
        field: &Entity<TextareaState>,
        cx: &Context<Self>,
    ) -> Div {
        let close = icon_button("remote-find-close", "small-cross", "Close search", false)
            .size(self.metrics().message_action)
            .on_click(cx.listener(|app, _, _, cx| {
                app.remote_agents.filter = None;
                cx.notify();
            }));
        let input = Textarea::new(field)
            .aria_label("Search threads and messages")
            .appearance(false)
            .bordered(false)
            .w_full();
        let mut panel = self.brick.slab().flex().flex_col().flex_none().child(
            row()
                .pl_2()
                .child(div().flex_1().min_w_0().child(input))
                .child(close),
        );
        let query = field.read(cx).value().trim().to_lowercase();
        if !query.is_empty() && self.remote_agents.in_thread() {
            let mut hits = column()
                .id("remote-results")
                .gap_0()
                .max_h(px(144.))
                .overflow_y_scroll();
            let mut count = 0;
            for (i, turn) in self.remote_agents.history.turns.iter().enumerate() {
                let items = turn.items.iter().enumerate().map(|(index, item)| {
                    (
                        Some(index),
                        match &item.content {
                            Content::User(text)
                            | Content::Message(text)
                            | Content::Progress(text) => text,
                            Content::Activity { label, .. } | Content::Inspection { label, .. } => {
                                label
                            }
                        },
                    )
                });
                if let Some((item, line)) = std::iter::once((None, &turn.prompt))
                    .chain(items)
                    .flat_map(|(item, text)| text.lines().map(move |line| (item, line)))
                    .find(|(_, line)| line.to_lowercase().contains(&query))
                {
                    count += 1;
                    hits = hits.child(
                        toolbar_button(("remote-hit", i))
                            .w_full()
                            .h(self.metrics().message_action)
                            .child(div().truncate().child(line.to_owned()))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let remote = &mut app.remote_agents;
                                remote.filter = None;
                                if let Some(item) = item {
                                    remote.history.transcript.unfold(i, item);
                                }
                                remote.history.transcript.reveal_turn(i);
                                cx.notify();
                            })),
                    );
                }
            }
            if count == 0 {
                hits = hits.child(caption("No matches in loaded messages.").p_2());
            }
            panel = panel.child(hits);
        }
        panel
    }
}

pub(super) fn access_label(access: Access) -> &'static str {
    match access {
        Access::View => "View only",
        Access::Control => "Control",
        Access::Approve => "Control + approve",
    }
}

impl RemoteAgents {
    pub(super) fn usage(&self) -> Option<u32> {
        let agent = self.agent()?;
        self.snapshot
            .as_ref()?
            .catalog
            .as_ref()?
            .iter()
            .find(|c| c.agent == agent)?
            .remaining
    }
}
