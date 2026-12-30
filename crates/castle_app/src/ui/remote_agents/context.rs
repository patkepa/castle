//! Capture items from the device library only after a deliberate choice.
//! A picker (including an in-flight Canvas read) belongs to one draft.
use super::*;
use crate::ui::{
    brick,
    coding::{
        Category,
        composer::tool,
        view::{caption, column, row},
    },
    controls::{icon_button, words},
    icons::icon,
};
use castle_runtime::coding::{CastleContext, ContextKind};
use gpui::EntityId;
use gpui_kit::component::{Disableable, input::Textarea};

pub(super) struct Picker {
    key: String,
    input: Entity<TextareaState>,
    pub(super) kind: ContextKind,
    loading: bool,
    error: Option<String>,
}

impl RemoteAgents {
    pub(super) fn accepts_context(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|v| v.accepts_context && v.access != Access::View)
            && self.selected().is_none_or(|t| t.pending.is_none())
    }

    pub(super) fn records(&self, key: &str) -> Vec<Record> {
        self.contexts
            .get(key)
            .into_iter()
            .flatten()
            .filter_map(Attachment::record)
            .collect()
    }

    pub(super) fn has_extras(&self, key: &str, cx: &gpui::App) -> bool {
        self.contexts
            .get(key)
            .is_some_and(|items| !items.is_empty())
            || self.reviews.get(key).is_some_and(|r| !r.is_empty(cx))
    }

    pub(super) fn check_picker(&mut self) {
        if self
            .picker
            .as_ref()
            .is_some_and(|p| !self.accepts_context() || self.draft_key().as_ref() != Some(&p.key))
        {
            self.picker = None;
        }
    }

    pub(in crate::ui) fn loading_canvas(&mut self) -> Option<EntityId> {
        let picker = self.picker.as_mut()?;
        picker.loading = true;
        Some(picker.input.entity_id())
    }

    pub(in crate::ui) fn finish_canvas(
        &mut self,
        picker: EntityId,
        result: anyhow::Result<CastleContext>,
        cx: &mut Context<CastleApp>,
    ) {
        if self
            .picker
            .as_ref()
            .is_some_and(|p| p.input.entity_id() == picker)
        {
            self.add_item(result, cx);
        }
    }

    pub(in crate::ui) fn add_item(
        &mut self,
        result: anyhow::Result<CastleContext>,
        cx: &mut Context<CastleApp>,
    ) {
        self.check_picker();
        let Some(p) = &mut self.picker else { return };
        let key = p.key.clone();
        let mut items = self.contexts.get(&key).cloned().unwrap_or_default();
        let result = result.and_then(|context| {
            coding::add_item(&mut items, context);
            let records = items
                .iter()
                .filter_map(Attachment::record)
                .collect::<Vec<_>>();
            Record::validate(&records).map_err(anyhow::Error::msg)
        });
        if let Err(error) = result {
            p.loading = false;
            p.error = Some(error.to_string());
        } else {
            self.contexts.insert(key, items);
            self.picker = None;
            self.notice = None;
        }
        cx.notify();
    }

    pub(in crate::ui) fn toggle_preview(&mut self, index: usize, cx: &mut Context<CastleApp>) {
        let Some(key) = self.draft_key() else { return };
        self.preview = match &self.preview {
            Some(p) if p.index == index => None,
            _ => self
                .contexts
                .get(&key)
                .and_then(|a| a.get(index))
                .map(|a| coding::Preview::new(index, a)),
        };
        cx.notify();
    }

    pub(in crate::ui) fn close_preview(&mut self) {
        self.preview = None;
    }

    pub(in crate::ui) fn remove_attachment(&mut self, index: usize, cx: &mut Context<CastleApp>) {
        let Some(key) = self.draft_key() else { return };
        if let Some(items) = self.contexts.get_mut(&key)
            && index < items.len()
        {
            items.remove(index);
            self.preview = None;
            cx.notify();
        }
    }
}

impl CastleApp {
    pub(super) fn remote_attach_tool(&self, cx: &Context<Self>) -> Button {
        tool("code-attach")
            .debug_selector(|| "code-attach".into())
            .size(self.metrics().message_action)
            .p_0()
            .accessibility_label("Attach from Castle")
            .child(icon("plus", 16, QUIET))
            .disabled(self.library_state.snapshot().is_none())
            .on_click(cx.listener(|app, _, window, cx| app.open_context_picker(window, cx)))
    }

    pub(super) fn open_context_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = &mut self.remote_agents;
        let Some(key) = r.draft_key().filter(|_| r.accepts_context()) else {
            return;
        };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 1)
                .placeholder("Search this library…")
        });
        cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        window.focus(&input.focus_handle(cx), cx);
        r.preview = None;
        r.filter = None;
        r.picker = Some(Picker {
            key,
            input,
            kind: ContextKind::Task,
            loading: false,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn context_picker(&self, picker: &Picker, cx: &Context<Self>) -> Div {
        let size = self.metrics().message_action;
        let mut tabs = row().gap_0().flex_wrap().flex_none();
        for (i, category) in Category::ALL.into_iter().enumerate() {
            let Category::Library(kind) = category else {
                continue;
            };
            let button = tool(("remote-category", i))
                .debug_selector(move || format!("remote-{}", category.label().to_lowercase()))
                .h(size)
                .label(category.label())
                .disabled(picker.loading)
                .on_click(cx.listener(move |app, _, _, cx| {
                    let Some(p) = app.remote_agents.picker.as_mut() else {
                        return;
                    };
                    p.kind = kind;
                    p.error = None;
                    if kind == ContextKind::Canvas {
                        app.refresh_canvas_catalog(cx);
                    }
                    cx.notify();
                }));
            tabs = tabs.child(self.on_choice(button, picker.kind == kind));
        }
        let search = Textarea::new(&picker.input)
            .aria_label("Search this library")
            .accessibility_id("remote-item-query")
            .appearance(false)
            .bordered(false)
            .w_full();
        let choices = self.remote_library_choices(picker.kind, &picker.input.read(cx).value(), cx);
        let mut results = column()
            .id("remote-items")
            .gap_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if choices.is_empty() {
            let message = if picker.kind == ContextKind::Canvas {
                self.code_canvas_catalog().err()
            } else {
                None
            };
            results = results.child(caption(message.unwrap_or("No matching items.")).p_3());
        }
        let id = picker.input.entity_id();
        for (i, (title, detail, source)) in choices.into_iter().enumerate() {
            results = results.child(
                tool(("remote-item", i))
                    .debug_selector(move || format!("remote-item-{i}"))
                    .accessibility_label(format!("Attach {title}"))
                    .h(size)
                    .flex_none()
                    .w_full()
                    .disabled(picker.loading)
                    .child(icon(Category::Library(picker.kind).icon(), 16, MUTED))
                    .child(words(title).flex_1().min_w_0().truncate())
                    .child(caption(detail).min_w_0().truncate())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app
                            .remote_agents
                            .picker
                            .as_ref()
                            .is_some_and(|p| p.input.entity_id() == id && !p.loading)
                        {
                            app.attach_source(source.clone(), cx);
                        }
                    })),
            );
        }
        let close = icon_button(
            "remote-cancel-picker",
            "small-cross",
            "Cancel attachment",
            false,
        )
        .size(size)
        .on_click(cx.listener(|app, _, window, cx| {
            app.remote_agents.picker = None;
            app.focus_shell(window, cx);
            cx.notify();
        }));
        column()
            .flex_1()
            .min_h_0()
            .gap(px(brick::GAP))
            .child(
                self.brick
                    .slab()
                    .flex()
                    .items_center()
                    .pl_3()
                    .flex_none()
                    .child(self.code_title("Attach from Castle").flex_1())
                    .child(close),
            )
            .child(
                self.brick
                    .slab()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p_2()
                    .child(row().min_h(size).px_2().child(search))
                    .child(tabs)
                    .child(caption("Only the selected text snapshot goes with your message.").p_2())
                    .children(
                        picker
                            .error
                            .as_ref()
                            .map(|message| caption(message.clone()).text_color(rgb(WAITING)).p_2()),
                    )
                    .when(picker.loading, |v| {
                        v.child(caption("Preparing canvas…").p_2())
                    })
                    .child(results),
            )
    }
}
