use super::{CastleApp, Drawing, Kind, OpenCanvas, Tool};
use crate::{theme::*, ui::controls::toolbar_button};
use gpui::{Context, Div, Pixels, Size, div, prelude::*, px, rgb, svg};
use gpui_kit::{
    assets::IconName,
    component::{Selectable, button::Button},
};

const TOOLS: &[(Tool, &str, &str, IconName, &str)] = &[
    (
        Tool::Draw(Kind::Pen),
        "canvas-pen",
        "Pen (P)",
        IconName::Pencil,
        "p",
    ),
    (
        Tool::Draw(Kind::Highlighter),
        "canvas-highlighter",
        "Highlighter (H)",
        IconName::Highlighter,
        "h",
    ),
    (
        Tool::Draw(Kind::Arrow),
        "canvas-arrow",
        "Draw arrow (A)",
        IconName::MoveUpRight,
        "a",
    ),
    (
        Tool::Erase,
        "canvas-eraser",
        "Erase strokes (E)",
        IconName::Eraser,
        "e",
    ),
];

const COLORS: [(&str, u32); 8] = [
    ("Red", 0xff746b),
    ("Orange", 0xffa456),
    ("Yellow", 0xffda58),
    ("Green", 0x62d997),
    ("Blue", 0x65b3ff),
    ("Purple", 0xbb93ff),
    ("White", TEXT),
    ("Black", 0x121212),
];

impl Tool {
    pub(in crate::ui::canvas) fn shortcut(key: &str) -> Option<Self> {
        TOOLS
            .iter()
            .find(|(.., shortcut)| *shortcut == key)
            .map(|(tool, ..)| *tool)
    }
}

fn button(id: &'static str, label: &'static str, side: Pixels, selected: bool) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .accessibility_label(label)
        .tooltip(label)
        .size(side)
        .p_0()
        .selected(selected)
        .toggled(selected)
        .when(selected, |b| b.bg(rgb(0x182b40)))
}

fn panel() -> Div {
    div()
        .occlude()
        .flex()
        .flex_col()
        .p(px(3.))
        .bg(rgb(RAISED))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(6.))
        .shadow_md()
}

fn swatch(color: u32) -> Div {
    div()
        .size(px(18.))
        .rounded_full()
        .bg(rgb(color))
        .border_1()
        .border_color(rgb(if color == 0x121212 { MUTED } else { color }))
}

pub(in crate::ui::canvas) struct ToolbarLayout {
    size: Pixels,
    columns: usize,
    top: Pixels,
    pub(in crate::ui::canvas) width: Pixels,
}

impl Drawing {
    pub(in crate::ui::canvas) fn toolbar_layout(
        room: Size<Pixels>,
        action: Pixels,
    ) -> ToolbarLayout {
        let size = action + px(8.);
        let foot = if room.width < px(440.) {
            px(104.)
        } else {
            px(60.)
        };
        let available = (room.height - foot - px(8.)).max(px(0.));
        // Keep the rail clear of the zoom controls, even in a short window.
        let rows = ((f32::from(available - px(16.)) / f32::from(size)) as usize)
            .saturating_sub(1)
            .max(1);
        let columns = if room.height == px(0.) {
            1
        } else {
            TOOLS.len().div_ceil(rows)
        };
        let height = size * (TOOLS.len().div_ceil(columns) + 1) as f32 + px(16.);
        let top = ((room.height - height) / 2.)
            .min(available - height)
            .max(px(6.));
        ToolbarLayout {
            size,
            columns,
            top,
            width: size * columns as f32 + px(8.),
        }
    }
}

impl CastleApp {
    pub(in crate::ui::canvas) fn render_drawing_tools(
        &self,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Div {
        let drawing = &active.drawing;
        let ToolbarLayout {
            size,
            columns,
            top,
            width,
        } = Drawing::toolbar_layout(active.scroll.bounds().size, self.metrics().canvas_action);
        let palette = button(
            "canvas-ink",
            "Ink color and thickness",
            size,
            drawing.styles_open,
        )
        .aria_expanded(drawing.styles_open)
        .child(swatch(drawing.style().color))
        .on_click(cx.listener(|this, _, window, cx| {
            if !this
                .canvas
                .active
                .as_ref()
                .is_some_and(|a| matches!(a.drawing.tool, Some(Tool::Draw(_))))
            {
                this.choose_drawing_tool(Tool::Draw(Kind::Pen), window, cx);
            }
            if let Some(active) = &mut this.canvas.active
                && active.drawing.tool.is_some()
            {
                active.drawing.styles_open = !active.drawing.styles_open;
                active.focus.focus(window, cx);
                cx.notify();
            }
        }));
        let tools = panel()
            .w(width)
            .flex_none()
            .children(TOOLS.chunks(columns).map(|row| {
                div()
                    .flex()
                    .children(row.iter().map(|&(item, id, label, icon, _)| {
                        let selected = drawing.tool == Some(item);
                        let label = if item == Tool::Draw(Kind::Arrow) && drawing.tool.is_none() {
                            "Draw arrow"
                        } else {
                            label
                        };
                        button(id, label, size, selected)
                            .child(svg().path(icon.path()).size(px(19.)).text_color(rgb(
                                if selected {
                                    ACCENT_HOVER
                                } else {
                                    TEXT_SECONDARY
                                },
                            )))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_drawing_tool(item, window, cx)
                            }))
                    }))
            }))
            .child(div().mx(px(5.)).my(px(3.)).h(px(1.)).bg(rgb(LINE)))
            .child(div().flex().justify_center().child(palette));
        div()
            .absolute()
            .right(px(14.))
            .top(top)
            .flex()
            .items_center()
            .gap(px(8.))
            .when(drawing.styles_open, |bar| {
                bar.child(self.drawing_styles(drawing, cx))
            })
            .child(tools)
    }

    fn drawing_styles(&self, drawing: &Drawing, cx: &mut Context<Self>) -> Div {
        let size = self.metrics().canvas_action;
        let style = drawing.style();
        panel()
            .children(COLORS.chunks(4).map(|row| {
                div().flex().children(row.iter().map(|&(label, color)| {
                    button(label, label, size, style.color == color)
                        .child(swatch(color))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(active) = &mut this.canvas.active {
                                active.drawing.style_mut().color = color;
                                active.focus.focus(window, cx);
                                cx.notify();
                            }
                        }))
                }))
            }))
            .child(div().mx(px(5.)).my(px(3.)).h(px(1.)).bg(rgb(LINE)))
            .child(
                div().flex().justify_between().children(
                    ["Thin", "Medium", "Thick"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, label)| {
                            button(label, label, size, style.weight == i)
                                .w(size * (4. / 3.))
                                .child(
                                    div()
                                        .w(px(23.))
                                        .h(px([2., 4., 8.][i]))
                                        .rounded_full()
                                        .bg(rgb(TEXT_SECONDARY)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(active) = &mut this.canvas.active {
                                        active.drawing.style_mut().weight = i;
                                        active.focus.focus(window, cx);
                                        cx.notify();
                                    }
                                }))
                        }),
                ),
            )
    }
}
