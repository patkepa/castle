//! Model choices belong to either the active thread or future threads on this
//! CLI account. Never copy attachments when saving or applying a preference.
use super::view::{caption, column, row, thread_item};
use super::*;
use crate::{
    theme::*,
    ui::{
        controls::{button, switch, toolbar_button},
        icons::icon,
    },
};
use gpui::{Anchor, Div, FontWeight, div, rgb};
use gpui_kit::component::{
    Disableable,
    menu::{DropdownMenu, PopupMenuItem},
};

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub(super) struct Selection {
    model: Option<String>,
    effort: Option<String>,
}

impl Selection {
    pub(super) fn options(&self) -> Options {
        Options {
            model: self.model.clone(),
            effort: self.effort.clone(),
            ..Default::default()
        }
    }

    fn from_thread(t: &Thread) -> Self {
        Self {
            model: t.options.model.clone(),
            effort: t.options.effort.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Composer,
    Thread,
    Defaults,
}

impl Coding {
    pub(super) fn plan_label(&self) -> String {
        let Connection::Ready(plan) = &self.connection else {
            return "ChatGPT".into();
        };
        match plan.as_str() {
            "" | "unknown" => "ChatGPT".into(),
            "prolite" => "ChatGPT Pro Lite".into(),
            "promax" => "ChatGPT Pro Max".into(),
            _ => format!("ChatGPT {}", choice_label(&plan.replace('_', " "))),
        }
    }

    pub(super) fn refresh_models(&mut self) {
        if !self.models_loading {
            self.models_loading = self.send(Action::Models);
            self.model_error = (!self.models_loading).then(|| "Codex is disconnected.".into());
        }
    }

    pub(super) fn sync_send_key(&self, cx: &mut Context<CastleApp>) {
        for t in &self.threads {
            t.draft.update(cx, |draft, cx| {
                draft.set_submit_on_enter(!self.preferences.newline_on_enter, cx);
            });
        }
    }

    pub(super) fn remember_model(&mut self, index: usize) {
        let t = &self.threads[index];
        let Some(id) = &t.id else { return };
        if t.archived || (t.options.model.is_none() && t.options.effort.is_none()) {
            self.preferences.selections.remove(id);
        } else {
            self.preferences
                .selections
                .insert(id.clone(), Selection::from_thread(t));
        }
        self.dirty = true;
    }
}

fn choice_item(
    app: &gpui::WeakEntity<CastleApp>,
    key: Key,
    scope: Scope,
    label: String,
    choice: Selection,
) -> PopupMenuItem {
    thread_item(app, key, label, move |app, window, cx| {
        let coding = &mut app.coding;
        if scope == Scope::Defaults {
            coding.preferences.defaults = choice.clone();
        } else {
            let t = coding.current_mut();
            if t.busy() {
                return;
            }
            t.options.model = choice.model.clone();
            t.options.effort = choice.effort.clone();
            if scope == Scope::Composer {
                window.focus(&t.draft.focus_handle(cx), cx);
            }
            coding.remember_model(coding.selected);
        }
        coding.dirty = true;
        cx.notify();
    })
}

fn choice_label(value: &str) -> String {
    match value {
        "xhigh" => "Extra high".into(),
        "" => "Default".into(),
        _ => {
            let mut letters = value.chars();
            format!(
                "{}{}",
                letters.next().unwrap().to_uppercase(),
                letters.as_str()
            )
        }
    }
}

pub(super) fn section(label: &'static str) -> Div {
    column()
        .pt_3()
        .pb_2()
        .border_t_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
}

impl CastleApp {
    pub(super) fn code_model_picker(&self, scope: Scope, cx: &Context<Self>) -> Div {
        let coding = &self.coding;
        let t = coding.current();
        let key = t.key();
        let defaults = scope == Scope::Defaults;
        let composer = scope == Scope::Composer;
        let enabled = defaults || !t.busy();
        let (model_id, effort_id) = match scope {
            Scope::Composer => ("code-model", "code-effort"),
            Scope::Thread => ("code-thread-model", "code-thread-effort"),
            Scope::Defaults => ("code-default-model", "code-default-effort"),
        };
        let mut current = if defaults {
            coding.preferences.defaults.clone()
        } else {
            Selection::from_thread(t)
        };
        if !defaults && current.model.is_none() && !t.model.is_empty() {
            current.model = Some(t.model.clone());
        }
        let selection_id = current.model.clone();
        let model = coding
            .models
            .iter()
            .find(|m| Some(&m.id) == current.model.as_ref());
        let invalid_effort = current
            .effort
            .as_ref()
            .is_some_and(|e| model.is_some_and(|m| !m.efforts.contains(e)));
        let anchor = if composer {
            Anchor::BottomLeft
        } else {
            Anchor::TopRight
        };
        let label = current
            .model
            .clone()
            .unwrap_or_else(|| "Codex default".into());
        let title = format!("Model · {label}");
        let mut controls = row().flex_wrap().gap_1();
        let trigger = toolbar_button(model_id)
            .debug_selector(move || model_id.into())
            .accessibility_label(title.clone())
            .tooltip(title)
            .disabled(!enabled)
            .max_w(px(if composer { 170. } else { 205. }))
            .child(div().truncate().min_w_0().text_sm().child(label))
            .child(icon("chevron-down", 12, MUTED));
        let app = cx.weak_entity();
        let allow_default = defaults || t.id.is_none();
        let menu = trigger.dropdown_menu_with_anchor(anchor, move |menu, _, cx| {
            let Some(view) = app.upgrade() else {
                return menu;
            };
            let coding = &view.read(cx).coding;
            let mut menu = menu
                .min_w(px(195.))
                .max_h(px(320.))
                .scrollable(true)
                .label("Model");
            let item = |label: String, choice: Selection| {
                let checked = choice.model == current.model;
                choice_item(&app, key, scope, label, choice).checked(checked)
            };
            if allow_default {
                menu = menu.item(item("Codex default".into(), Selection::default()));
            }
            for m in &coding.models {
                let choice = if current.model.as_ref() == Some(&m.id) && !invalid_effort {
                    current.clone()
                } else {
                    Selection {
                        model: Some(m.id.clone()),
                        effort: m
                            .efforts
                            .contains(&m.default_effort)
                            .then(|| m.default_effort.clone()),
                    }
                };
                menu = menu.item(item(m.id.clone(), choice));
            }
            if coding.models.is_empty() {
                menu = menu.label(if coding.models_loading {
                    "Loading models…"
                } else {
                    "No models available"
                });
            }
            menu.separator().item(
                thread_item(&app, key, "Refresh models", |app, _, cx| {
                    app.coding.refresh_models();
                    cx.notify();
                })
                .disabled(coding.models_loading),
            )
        });
        controls = controls.child(menu);
        if let Some(model) = model.filter(|m| !m.efforts.is_empty()) {
            let active = if defaults {
                &coding.preferences.defaults.effort
            } else {
                &t.options.effort
            };
            let active = active.as_ref().unwrap_or(&model.default_effort).clone();
            let label = choice_label(&active);
            let title = format!("Reasoning effort · {label}");
            let app = cx.weak_entity();
            let id = model.id.clone();
            let efforts = model.efforts.clone();
            controls = controls.child(
                toolbar_button(effort_id)
                    .debug_selector(move || effort_id.into())
                    .accessibility_label(title.clone())
                    .tooltip(title)
                    .disabled(!enabled)
                    .label(label)
                    .child(icon("chevron-down", 12, MUTED))
                    .dropdown_menu_with_anchor(anchor, move |menu, _, _| {
                        let mut menu = menu.min_w(px(175.)).label("Reasoning effort");
                        for effort in &efforts {
                            let choice = Selection {
                                model: Some(id.clone()),
                                effort: Some(effort.clone()),
                            };
                            menu = menu.item(
                                choice_item(&app, key, scope, choice_label(effort), choice)
                                    .checked(effort == &active),
                            );
                        }
                        menu
                    }),
            );
        }
        if !composer
            && !coding.models.is_empty()
            && coding.model_error.is_none()
            && let Some(id) = selection_id
        {
            if model.is_none() {
                return column().child(controls).child(
                    caption(format!("Codex no longer lists {id}. Choose another model."))
                        .text_color(rgb(WAITING)),
                );
            }
            if invalid_effort {
                return column().child(controls).child(
                    caption("This effort is unavailable. Select the model again to reset it.")
                        .text_color(rgb(WAITING)),
                );
            }
        }
        controls
    }

    pub(super) fn code_settings(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let mut settings = column().child(
            row()
                .flex_wrap()
                .child(icon("person", 15, MUTED))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(coding.plan_label()),
                )
                .child(caption(coding.usage_summary()))
                .child(div().flex_1())
                .child(
                    button("code-refresh-models", "Refresh")
                        .child(icon("refresh", 14, MUTED))
                        .disabled(coding.models_loading)
                        .tooltip("Refresh models and usage")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.coding.refresh_models();
                            cx.notify();
                        })),
                ),
        );
        let mut models = section("Model and reasoning");
        for (scope, label) in [
            (Scope::Thread, "This thread"),
            (Scope::Defaults, "New threads"),
        ] {
            if scope == Scope::Thread && t.folder.is_none() {
                continue;
            }
            models = models.child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(div().text_sm().text_color(rgb(TEXT_SECONDARY)).child(label))
                    .child(self.code_model_picker(scope, cx)),
            );
        }
        let hint = if t.busy() {
            "You can change this thread’s model when the turn ends."
        } else {
            "Choose a model to see reasoning options. Defaults apply to this account."
        };
        models = models.child(caption(hint));
        if let Some(error) = &coding.model_error {
            models = models
                .child(caption(format!("Couldn’t load models. {error}")).text_color(rgb(WAITING)));
        } else if coding.models.is_empty() {
            models = models.child(caption(if coding.models_loading {
                "Loading models…"
            } else {
                "Codex returned no models. Refresh to try again."
            }));
        }
        let enter = !coding.preferences.newline_on_enter;
        let mut behavior = section("Composer")
            .child(div().debug_selector(|| "code-send-on-enter".into()).child(
                switch("code-send-on-enter", "Send with Return", enter)
                    .on_change(cx.listener(|app, value: &bool, _, cx| {
                        app.coding.preferences.newline_on_enter = !*value;
                        app.coding.sync_send_key(cx);
                        app.coding.dirty = true;
                        cx.notify();
                    })),
            ))
            .child(caption(if enter {
                "Return sends or queues a message. Shift-Return adds a line."
            } else {
                "Return adds a line. Use ⌘Return to send, or Queue during a turn. ⌘Return steers a running turn."
            }));
        if cfg!(target_os = "macos") {
            behavior = behavior
                .child(
                    div().debug_selector(|| "code-notify".into()).child(
                        switch(
                            "code-notify",
                            "Desktop notifications",
                            coding.preferences.notify,
                        )
                        .on_change(cx.listener(
                            |app, value: &bool, _, cx| {
                                app.coding.preferences.notify = *value;
                                if *value {
                                    recovery::notify(-1);
                                }
                                app.coding.dirty = true;
                                cx.notify();
                            },
                        )),
                    ),
                )
                .child(caption(
                    "Notify me when a background thread finishes or needs input.",
                ));
        }
        settings = settings.child(models).child(behavior);
        if t.folder.is_some() {
            settings = settings.child(section("Project context").child(self.code_memory(t, cx)));
        }
        settings.child(section("Workspace access")
            .child(caption("Codex can edit project files and run commands without asking first. Network access is restricted.")))
    }
}
