use super::sidebar::access_label;
use super::*;
use crate::ui::{
    brick,
    coding::view::{caption, row},
    controls::{icon_button, stone_button, toolbar_button},
    phone,
};
use gpui::{Anchor, WeakEntity};
use gpui_kit::component::{
    Disableable,
    input::{Enter, Textarea},
    menu::{DropdownMenu, PopupMenuItem},
};

impl CastleApp {
    pub(super) fn remote_header(
        &self,
        view: &Snapshot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let remote = &self.remote_agents;
        if let Some(input) = &remote.rename {
            return self.remote_rename_bar(input, cx);
        }
        let info = view
            .threads
            .iter()
            .find(|t| matches!(&remote.page, Page::Thread(key) if *key == t.id));
        let title = match &remote.page {
            Page::New(_) => "New thread",
            _ => info.map_or("Thread", |t| t.title.as_str()),
        };
        let current = remote.selected();
        let change = current
            .filter(|t| t.has_changes || remote.review().is_some_and(|r| !r.is_empty(cx)))
            .map(|_| {
                stone_button("remote-changes", cx)
                    .debug_selector(|| "remote-changes".into())
                    .label(
                        if remote.changes && self.code_review_width(window).is_none() {
                            "Chat"
                        } else {
                            "Changes"
                        },
                    )
                    .h(self.metrics().message_action)
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_remote_changes(cx)))
            });
        let pinned = info.is_some_and(|t| t.pinned);
        let more = current.map(|t| self.remote_menu(view, t, pinned, cx));
        if self.on_phone() {
            let bar = self
                .phone_bar(title.to_owned(), cx)
                .back("Threads", cx.listener(|app, _, _, cx| app.remote_back(cx)))
                .when_some(change, |bar, button| bar.action(button))
                .when_some(more, |bar, menu| bar.action(menu));
            return div().flex_none().child(bar);
        }
        let size = self.metrics().message_action;
        let wide = self.page_width(window) > 540.;
        let mut header = row().gap(px(brick::GAP)).h(size).flex_none();
        if !self.sidebar_visible() {
            header = header.child(
                self.on_stone(
                    icon_button("remote-back", "chevron-left", "Threads", false)
                        .size(size)
                        .on_click(cx.listener(|app, _, _, cx| app.remote_back(cx))),
                ),
            );
        }
        let label = row()
            .px_3()
            .w_full()
            .h_full()
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .when_some(info.and_then(|t| t.branch.as_ref()), |r, branch| {
                r.child(caption(format!("on {branch}")).truncate())
            })
            .when(!self.sidebar_visible() && wide, |r| {
                r.child(
                    caption(format!("{} · Mac", view.folder))
                        .ml_auto()
                        .truncate(),
                )
            });
        header = header.child(self.on_stone(label).flex_1().min_w_0());
        if let Some(button) = change {
            header = header.child(self.on_choice(button, remote.changes));
        }
        if wide
            && current
                .and_then(|t| t.chat.as_ref())
                .is_some_and(|chat| chat.can_manage)
        {
            let pin = icon_button(
                "remote-pin",
                "pin",
                if pinned { "Unpin thread" } else { "Pin thread" },
                pinned,
            )
            .size(size)
            .disabled(remote.busy())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.remote_chat(ChatAction::Pin { pinned: !pinned }, cx)
            }));
            header = header.child(self.on_choice(pin, pinned));
        }
        header.children(more.map(|menu| self.on_stone(menu)))
    }

    fn remote_menu(
        &self,
        view: &Snapshot,
        t: &Conversation,
        pinned: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let dropdown = self.dropdown();
        let scope = (view.grant.clone(), t.id.clone(), t.turn.clone());
        let manage = t.chat.as_ref().is_some_and(|chat| chat.can_manage);
        let description = format!("{} · Mac · {}", view.folder, access_label(view.access));
        let usage = self.remote_agents.usage();
        let can_archive = self
            .remote_agents
            .drafts
            .get(&t.id)
            .is_none_or(|d| d.read(cx).value().is_empty())
            && !self.remote_agents.has_extras(&t.id, cx)
            && t.chat.as_ref().is_none_or(|c| c.queue.is_empty());
        phone::icon_action("remote-more", "more", "Thread actions")
            .debug_selector(|| "remote-more".into())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                let mut menu = dropdown.menu(menu, window).label(description.clone());
                if let Some(value) = usage {
                    menu = menu.label(format!("Usage · {value}% left"));
                }
                menu = menu.item(item(
                    dropdown,
                    &app,
                    &scope,
                    "Search messages",
                    |app, window, cx| app.remote_search(window, cx),
                ));
                if manage {
                    menu = menu
                        .item(item(
                            dropdown,
                            &app,
                            &scope,
                            "Rename thread",
                            |app, window, cx| app.start_remote_rename(window, cx),
                        ))
                        .item(item(
                            dropdown,
                            &app,
                            &scope,
                            if pinned { "Unpin thread" } else { "Pin thread" },
                            move |app, _, cx| {
                                app.remote_chat(ChatAction::Pin { pinned: !pinned }, cx)
                            },
                        ))
                        .item(item(
                            dropdown,
                            &app,
                            &scope,
                            "Compact thread",
                            |app, _, cx| app.remote_chat(ChatAction::Compact, cx),
                        ));
                    if can_archive {
                        menu = menu.item(item(
                            dropdown,
                            &app,
                            &scope,
                            "Archive thread",
                            |app, _, cx| app.remote_chat(ChatAction::Archive, cx),
                        ));
                    }
                }
                menu
            })
    }

    fn start_remote_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let remote = &mut self.remote_agents;
        let Some(t) = remote.selected() else { return };
        let Some(summary) = remote
            .snapshot
            .as_ref()
            .and_then(|s| s.threads.iter().find(|x| x.id == t.id))
        else {
            return;
        };
        let name = summary.title.clone();
        let input = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(1, 1)
                .submit_on_enter(true);
            field.set_value(name.clone(), window, cx);
            field.set_selected_range(0..name.len(), cx);
            field
        });
        window.focus(&input.focus_handle(cx), cx);
        remote.rename = Some(input);
        remote.filter = None;
        cx.notify();
    }

    fn finish_remote_rename(&mut self, cx: &mut Context<Self>) {
        if let Some(field) = self.remote_agents.rename.take() {
            self.remote_chat(
                ChatAction::Rename {
                    name: field.read(cx).value().trim().into(),
                },
                cx,
            );
            cx.notify();
        }
    }

    fn remote_rename_bar(&self, field: &Entity<TextareaState>, cx: &Context<Self>) -> Div {
        let size = self.metrics().message_action;
        self.brick
            .slab()
            .flex()
            .flex_none()
            .items_center()
            .pl_2()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Textarea::new(field)
                            .aria_label("Thread name")
                            .appearance(false)
                            .bordered(false)
                            .w_full(),
                    )
                    .on_action(cx.listener(|app, _: &Enter, _, cx| app.finish_remote_rename(cx))),
            )
            .child(
                toolbar_button("remote-rename-save")
                    .label("Save")
                    .h(size)
                    .on_click(cx.listener(|app, _, _, cx| app.finish_remote_rename(cx))),
            )
            .child(
                icon_button(
                    "remote-rename-cancel",
                    "small-cross",
                    "Cancel rename",
                    false,
                )
                .size(size)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.remote_agents.rename = None;
                    cx.notify();
                })),
            )
    }
}

/// A menu may still be open when the host rotates a grant or changes turns.
fn item(
    dropdown: crate::ui::controls::Dropdown,
    app: &WeakEntity<CastleApp>,
    scope: &(String, String, String),
    label: &'static str,
    run: impl Fn(&mut CastleApp, &mut Window, &mut Context<CastleApp>) + 'static,
) -> PopupMenuItem {
    let (app, (grant, id, turn)) = (app.clone(), scope.clone());
    dropdown.item(label).on_click(move |_, window, cx| {
        let _ = app.update(cx, |app, cx| {
            let r = &app.remote_agents;
            if app.route == Route::Code
                && r.grant.as_ref() == Some(&grant)
                && r.selected().is_some_and(|t| t.id == id && t.turn == turn)
            {
                run(app, window, cx);
            }
        });
    })
}
