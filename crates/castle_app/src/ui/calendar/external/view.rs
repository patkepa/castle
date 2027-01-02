use gpui_kit::{base::Dialog, component::Disableable};

use super::*;
use crate::ui::{
    actions::Cancel,
    brick,
    controls::{completion_checkbox, panel_button, stone_button},
    icons::icon,
    panel::{PANEL_INSET, afloat},
};

const TITLE: &str = "External calendars";

impl CastleApp {
    pub(in crate::ui::calendar) fn calendars_button(&self, cx: &mut Context<Self>) -> Button {
        let state = &self.connections;
        let count = state.choices.connected.len();
        let label = match count {
            0 => "Calendars".into(),
            _ => format!("Calendars · {}/{count}", state.visible_count()),
        };
        let description = state.label();
        stone_button("calendar-connections", cx)
            .debug_selector(|| "calendar-connections".into())
            .accessibility_label(description.clone())
            .tooltip(description)
            .child(icon("link", 16, QUIET))
            .child(words(label).text_color(rgb(QUIET)).figures())
            .on_click(cx.listener(|app, _, _, cx| app.show_calendars(cx)))
    }

    fn close_calendars(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connections.focus = None;
        self.focus_shell(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn calendars_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Dialog> {
        let state = &self.connections;
        let focus = state.focus.as_ref()?;
        // Keep Tab and Escape inside the modal when a permission action goes away.
        if !focus.contains_focused(window, cx) {
            window.focus(focus, cx);
        }
        let setup = state.setup;
        let title = if setup { "Add an account" } else { TITLE };
        let access = state.catalog.access;
        let loading = state.pending.is_some();
        let side = self.metrics().task_relation_row;
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(GAP))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .font_family(HEAD_FONT)
                    .text_size(px(21.))
                    .line_height(px(27.))
                    .child(brick::heading(title)),
            )
            .when(!setup && loading, |bar| {
                bar.child(
                    div()
                        .id("calendar-reading")
                        .role(gpui::Role::Status)
                        .flex()
                        .w(side)
                        .justify_center()
                        .aria_label("Reading calendars")
                        .child(brick::mark(true, PROGRESS)),
                )
            })
            .when(!setup && !loading && access == Access::Granted, |bar| {
                bar.child(
                    panel_button("calendar-refresh", "refresh", "Refresh calendars", cx)
                        .size(side)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.connections.invalidate();
                            cx.notify();
                        })),
                )
            })
            .child(
                panel_button("calendar-close", "cross", "Close calendars", cx)
                    .size(side)
                    .on_click(cx.listener(|app, _, window, cx| app.close_calendars(window, cx))),
            );
        let body = if setup {
            self.account_instructions()
        } else {
            self.calendar_choices(cx)
        };
        let actions = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                self.calendar_button(
                    "calendar-setup",
                    if setup { "Back" } else { "Add account" },
                    false,
                )
                .debug_selector(|| "calendar-setup".into())
                .on_click(cx.listener(|app, _, _, cx| {
                    app.connections.setup = !app.connections.setup;
                    cx.notify();
                })),
            )
            .when(
                !setup
                    && (!state.catalog.calendars.is_empty() || !state.choices.connected.is_empty()),
                |row| {
                    row.child(
                        self.calendar_button("calendar-disconnect", "Disconnect all", false)
                            .debug_selector(|| "calendar-disconnect".into())
                            .disabled(state.choices.connected.is_empty())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.select_calendars(BTreeSet::new(), cx)
                            })),
                    )
                },
            )
            .child(div().flex_1())
            .map(|row| match (setup, access) {
                (true, _) if self.policy().opens_internet_accounts => row.child(
                    self.calendar_button("calendar-accounts", "Internet Accounts ↗", true)
                        .on_click(|_, _, cx| native::open_accounts(cx)),
                ),
                (true, _) => row,
                (_, Access::Ask) => row.child(
                    self.calendar_button("calendar-allow", "Choose calendars", true)
                        .debug_selector(|| "calendar-allow".into())
                        .disabled(loading)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.read_calendars(true, cx);
                            cx.notify();
                        })),
                ),
                (_, Access::Denied) => row.child(
                    self.calendar_button("calendar-permissions", "Open Settings ↗", true)
                        .debug_selector(|| "calendar-permissions".into())
                        .on_click(|_, _, cx| native::open_permissions(cx)),
                ),
                (_, Access::Error) => row.child(
                    self.calendar_button("calendar-retry", "Try again", true)
                        .disabled(loading)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.connections.invalidate();
                            cx.notify();
                        })),
                ),
                _ => row.child(
                    self.calendar_button("calendar-done", "Done", true)
                        .debug_selector(|| "calendar-done".into())
                        .on_click(
                            cx.listener(|app, _, window, cx| app.close_calendars(window, cx)),
                        ),
                ),
            });

        let viewport = window.viewport_size();
        let panel = afloat(div())
            .id("calendar-dialog")
            .debug_selector(|| "calendar-dialog".into())
            .occlude()
            .tab_group()
            .w(px(450.).min(viewport.width - px(24.)))
            .max_h(px(590.).min(viewport.height - px(40.)))
            .flex()
            .flex_col()
            .px(px(PANEL_INSET))
            .py(px(17.))
            .gap(px(16.))
            .font_family(UI_FONT)
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .text_color(rgb(TEXT))
            .on_action(cx.listener(|app, _: &Cancel, window, cx| app.close_calendars(window, cx)))
            .child(header)
            .child(
                div()
                    .id(if setup {
                        "account-help"
                    } else {
                        "device-calendars"
                    })
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .when_some(state.error, |panel, error| {
                panel.child(status(error, StatusTone::Danger))
            })
            .child(actions);
        let app = cx.weak_entity();
        Some(
            self.modal(title, panel, cx)
                .focus_handle(focus.clone())
                .close_on_backdrop_press(true)
                .on_open_change(move |open, _, window, cx| {
                    if !open {
                        let _ = app.update(cx, |app, cx| app.close_calendars(window, cx));
                    }
                }),
        )
    }

    fn calendar_choices(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.connections;
        let calendars = &state.catalog.calendars;
        let mut body = div().flex().flex_col().gap(px(12.));
        if let Some(problem @ health::Problem::Missing(_)) = state.problem() {
            let missing = state
                .missing_ids()
                .filter_map(|id| state.names.get(id).map(String::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            body = body
                .child(status(problem.message(), StatusTone::Waiting))
                .when(!missing.is_empty(), |body| {
                    body.child(
                        div()
                            .id("calendar-missing-names")
                            .role(gpui::Role::Paragraph)
                            .aria_label(missing.clone())
                            .child(missing),
                    )
                })
                .child(note(
                    "Turn on Calendars for the account in Settings, then refresh this list.",
                ))
                .child(
                    div().flex().child(
                        self.calendar_button(
                            "calendar-forget",
                            "Forget unavailable calendars",
                            false,
                        )
                        .debug_selector(|| "calendar-forget".into())
                        .disabled(state.pending.is_some())
                        .on_click(cx.listener(|app, _, _, cx| {
                            let state = &app.connections;
                            let ids = state
                                .catalog
                                .calendars
                                .iter()
                                .filter(|calendar| state.choices.connected.contains(&calendar.id))
                                .map(|calendar| calendar.id.clone())
                                .collect();
                            app.select_calendars(ids, cx);
                        })),
                    ),
                );
        }
        match state.catalog.access {
            Access::Ask => body
                .child(note("See Teams meetings, Google Calendar, iCloud and other calendars alongside Castle events."))
                .child(note("Choose Full Access when prompted. Castle reads events only from calendars you select and keeps them out of the project.")),
            Access::Denied => body
                .child(status("Calendar access is off", StatusTone::Waiting))
                .child(note("In Privacy & Security, open Calendars and allow Castle Full Access. Return here to choose your calendars.")),
            Access::Restricted => body
                .child(status("Calendar access is restricted", StatusTone::Waiting))
                .child(note("Your device settings or organization prevent Castle from reading calendars.")),
            Access::Error => body.child(status("Couldn’t read calendars. Try again.", StatusTone::Danger)),
            Access::Granted if calendars.is_empty() && !state.choices.connected.is_empty() => body,
            Access::Granted if calendars.is_empty() => body
                .child(note("No calendars found. Add an account and turn on Calendars, then refresh this list.")),
            Access::Granted => body
                .child(note("Check a calendar to connect it. Use the eye to hide or show its events. Events are read-only and stay on this device."))
                .child(self.calendar_rows(cx)),
        }
    }

    fn calendar_rows(&self, cx: &mut Context<Self>) -> Div {
        let mut choices = div().flex().flex_col().gap(px(GAP)).p(px(GAP));
        let mut group = None;
        for (index, calendar) in self.connections.catalog.calendars.iter().enumerate() {
            let account = if calendar.account.is_empty() {
                "On this device"
            } else {
                &calendar.account
            };
            if group != Some(account) {
                choices = choices.child(
                    div()
                        .mt(px(if index == 0 { 0. } else { 10. }))
                        .mb(px(3.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(QUIET))
                        .truncate()
                        .child(account.to_owned()),
                );
                group = Some(account);
            }
            let selected = self.connections.choices.connected.contains(&calendar.id);
            let id = calendar.id.clone();
            let row = completion_checkbox(
                format!("calendar-toggle-{id}"),
                format!(
                    "{account}, {}, {}",
                    calendar.title,
                    color::name(calendar.color)
                ),
                selected,
                false,
                cx.listener(move |app, checked, _, cx| {
                    let mut ids = app.connections.choices.connected.clone();
                    if *checked {
                        ids.insert(id.clone());
                    } else {
                        ids.remove(&id);
                    }
                    app.select_calendars(ids, cx);
                }),
            )
            .w_full()
            .min_h(self.metrics().course)
            .gap(px(11.))
            .px(px(12.))
            .cursor_pointer()
            .hover(|row| row.bg(gpui::rgba(brick::POINTED)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(if selected { TEXT } else { QUIET }))
                    .child(calendar.title.clone()),
            )
            .child(color::mark(calendar.color));
            let connection = self
                .brick
                .slab()
                .min_w_0()
                .flex_1()
                .debug_selector(move || format!("calendar-option-{index}"))
                .child(row);
            choices = choices.child(div().flex().gap(px(GAP)).child(connection).when(
                selected,
                |line| {
                    line.child(self.on_stone(self.visibility_button(
                        calendar,
                        visibility::Surface::Picker,
                        index,
                        cx,
                    )))
                },
            ));
        }
        choices
    }

    fn account_instructions(&self) -> Div {
        let instructions = if self.policy().opens_internet_accounts {
            "Open Internet Accounts in System Settings and choose Add Account."
        } else {
            "In Settings, open Apps → Calendar → Calendar Accounts → Add Account."
        };
        let provider = |title: &'static str, detail: &'static str| {
            div()
                .id(title)
                .role(gpui::Role::Paragraph)
                .aria_label(format!("{title}. {detail}"))
                .child(words(title).text_color(rgb(TEXT)))
                .child(detail)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_color(rgb(QUIET))
            .child(note(instructions))
            .child(provider(
                "Microsoft Teams and Outlook",
                "Choose Microsoft Exchange and sign in with the account you use for Teams.",
            ))
            .child(provider(
                "Other calendars",
                "Choose Google, iCloud or another provider. You can also add a CalDAV account or subscribe to a calendar in Apple Calendar.",
            ))
            .child(note("Turn on Calendars for the account, then return to Castle and choose which calendars to show."))
    }
}

fn note(text: &'static str) -> Stateful<Div> {
    div()
        .id(text)
        .role(gpui::Role::Paragraph)
        .aria_label(text)
        .text_color(rgb(QUIET))
        .child(text)
}

fn status(text: impl Into<SharedString>, tone: StatusTone) -> Stateful<Div> {
    let text = text.into();
    let ink = tone.ink(false);
    div()
        .id(text.clone())
        .role(gpui::Role::Status)
        .aria_label(text.clone())
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(rgb(ink))
        .child(brick::mark(tone == StatusTone::Progress, ink))
        .child(div().min_w_0().flex_1().child(text))
}
