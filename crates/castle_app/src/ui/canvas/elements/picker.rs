use super::super::{TextInput, TextInputKind};
use super::*;
use crate::ui::actions::{OpenSearchResult, SearchNext, SearchPrevious};
use gpui::{Entity, Focusable, ScrollHandle};

type WireDrop = (Source, (f64, f64));

pub(in crate::ui::canvas) struct Picker {
    input: Entity<TextInput>,
    from: Option<WireDrop>,
    index: usize,
    items: Vec<InsertSpec>,
    scroll: ScrollHandle,
}

impl Picker {
    fn filter(&mut self, managed: bool, cx: &App) {
        let query = self.input.read(cx).text().trim().to_lowercase();
        self.items = tools(managed)
            .filter(|s| self.from.is_none() || s.wire.is_some())
            .filter(|s| s.label.to_lowercase().contains(&query))
            .collect();
        self.index = 0;
        self.scroll.scroll_to_item(0);
    }
}

impl CastleApp {
    pub(in crate::ui::canvas) fn select_element_tool(
        &mut self,
        tool: PlacementTool,
        cx: &mut Context<Self>,
    ) {
        if tool == PlacementTool::Media {
            self.toggle_canvas_media_placement(cx)
        } else {
            self.choose_canvas_tool(Some(tool), cx);
        }
    }

    pub(in crate::ui::canvas) fn open_element_picker(
        &mut self,
        from: Option<WireDrop>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.canvas.opening
            || self.canvas.importing
            || self.canvas.confirm_reload
            || !self.apply_canvas_value(cx)
        {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.cancel_gesture();
        let input =
            cx.new(|cx| TextInput::new(cx, TextInputKind::Palette, "Search elements").fill_width());
        cx.observe(&input, |this, input, cx| {
            if let Some(active) = &mut this.canvas.active
                && let Some(p) = &mut active.picker
                && p.input == input
            {
                p.filter(active.local_path.is_none(), cx);
                cx.notify();
            }
        })
        .detach();
        input.focus_handle(cx).focus(window, cx);
        let mut picker = Picker {
            input,
            from,
            index: 0,
            items: vec![],
            scroll: ScrollHandle::new(),
        };
        picker.filter(active.local_path.is_none(), cx);
        active.picker = Some(picker);
        cx.notify();
    }

    fn picker_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(p) = self.canvas.active.as_mut().and_then(|a| a.picker.as_mut())
            && !p.items.is_empty()
        {
            p.index = (p.index as isize + delta).rem_euclid(p.items.len() as isize) as usize;
            p.scroll.scroll_to_item(p.index);
            cx.notify();
        }
    }

    fn choose_element(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(p) = &active.picker else { return };
        let Some(item) = p.items.get(index.unwrap_or(p.index)).copied() else {
            return;
        };
        let from = active.picker.take().unwrap().from;
        active.focus.focus(window, cx);
        if let Some((source, point)) = from {
            self.place_element(
                item.tool,
                item.tool.bounds(point, point),
                Some(source),
                window,
                cx,
            );
        } else {
            // The picker is also the keyboard-only creation path.
            let center = active.canvas_world_point(None);
            self.place_canvas_tool(item.tool, item.tool.bounds(center, center), window, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::canvas) fn render_element_picker(
        &self,
        p: &Picker,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .p_3()
            .bg(rgb(NAV))
            .flex()
            .flex_col()
            .gap_2()
            .on_action(cx.listener(|this, _: &SearchNext, _, cx| this.picker_step(1, cx)))
            .on_action(cx.listener(|this, _: &SearchPrevious, _, cx| this.picker_step(-1, cx)))
            .on_action(
                cx.listener(|this, _: &OpenSearchResult, w, cx| this.choose_element(None, w, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child("Add element")
                    .child(action("close-elements", "Cancel").on_click(cx.listener(
                        |this, _, w, cx| {
                            this.cancel_widget_action(w, cx);
                        },
                    ))),
            )
            .child(p.input.clone())
            .child(
                div()
                    .id("element-choices")
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .track_scroll(&p.scroll)
                    .when(p.items.is_empty(), |list| {
                        list.child(
                            div()
                                .p_2()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child("No matching elements"),
                        )
                    })
                    .children(p.items.iter().enumerate().map(|(index, s)| {
                        div()
                            .id(("insert", index))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .h(self.metrics().canvas_action)
                            .role(gpui::Role::Button)
                            .aria_label(s.label)
                            .when(index == p.index, |item| item.bg(rgb(ACTIVE)))
                            .hover(|item| item.bg(rgb(HOVER)))
                            .child(icon(s.icon, 16, TEXT_SECONDARY))
                            .child(div().flex_1().text_sm().child(s.label))
                            .when_some(s.shortcut, |item, (key, _)| {
                                item.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(key.to_uppercase()),
                                )
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.choose_element(Some(index), w, cx)
                            }))
                    })),
            )
    }
}
