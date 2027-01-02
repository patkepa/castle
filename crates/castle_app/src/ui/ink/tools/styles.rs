//! One set of drawing settings per project. Open pages share it immediately,
//! even while the runtime is still saving the last change.
use super::{Brush, Color, Kind, Shape, Tool, Tools};
use crate::{theme::TEXT, ui::CastleApp};
use castle_runtime::{DrawingStyle, UpdateViewPreference};
use gpui::Context;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub(super) const PEN_WIDTHS: [u8; 5] = [1, 2, 4, 8, 16];
pub(super) const HIGHLIGHTER_WIDTHS: [u8; 5] = [6, 10, 18, 32, 40];
pub(super) const ERASER_WIDTHS: [u8; 5] = [4, 8, 16, 32, 64];
const LASER_WIDTHS: [u8; 5] = [1, 2, 3, 5, 8];

// Only choices that make sense on a fresh board. Move and the eyedropper
// are temporary, and a custom stamp needs the actual stencil.
const CANVAS_TOOLS: &[Tool] = &[
    Tool::Draw(Kind::Pen),
    Tool::Draw(Kind::Highlighter),
    Tool::Draw(Kind::Arrow),
    Tool::Brush(Brush::Pencil),
    Tool::Brush(Brush::Fountain),
    Tool::Brush(Brush::Marker),
    Tool::Shape(Shape::Line),
    Tool::Shape(Shape::Rectangle),
    Tool::Shape(Shape::Ellipse),
    Tool::Shape(Shape::Triangle),
    Tool::Shape(Shape::Diamond),
    Tool::Shape(Shape::Check),
    Tool::Shape(Shape::Star),
    Tool::Shape(Shape::Cross),
    Tool::Shape(Shape::Question),
    Tool::Laser,
    Tool::Fill,
    Tool::Lasso,
    Tool::Erase,
];

impl Tool {
    fn from_canvas_key(key: &str) -> Option<Self> {
        CANVAS_TOOLS.iter().copied().find(|t| t.style_key() == key)
    }

    // Keep preference names independent of icons, menu order and shortcuts.
    fn style_key(self) -> &'static str {
        match self {
            Self::Draw(Kind::Pen) | Self::Pick | Self::Event => "pen",
            Self::Draw(Kind::Arrow) => "arrow",
            Self::Draw(Kind::Highlighter) => "highlighter",
            Self::Brush(Brush::Pencil) => "pencil",
            Self::Brush(Brush::Fountain) => "fountain",
            Self::Brush(Brush::Marker) => "marker",
            Self::Shape(shape) => match shape {
                Shape::Line => "line",
                Shape::Rectangle => "rectangle",
                Shape::Ellipse => "ellipse",
                Shape::Triangle => "triangle",
                Shape::Diamond => "diamond",
                Shape::Check => "check",
                Shape::Star => "star",
                Shape::Cross => "cross",
                Shape::Question => "question",
            },
            Self::Stamp => "stamp",
            Self::Lasso | Self::Move => "lasso",
            Self::Laser => "laser",
            Self::Fill => "fill",
            Self::Smart => "text_highlight",
            Self::Erase => "eraser",
        }
    }

    fn default_color(self) -> u32 {
        match self {
            Self::Draw(Kind::Highlighter) | Self::Smart => 0xffda58,
            Self::Laser => 0xff5148,
            _ => TEXT,
        }
    }

    fn widths(self) -> [u8; 5] {
        match self {
            Self::Draw(Kind::Highlighter) | Self::Smart | Self::Brush(Brush::Marker) => {
                HIGHLIGHTER_WIDTHS
            }
            Self::Erase => ERASER_WIDTHS,
            Self::Laser => LASER_WIDTHS,
            _ => PEN_WIDTHS,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Style {
    pub(super) color: Color,
    pub(super) weight: usize,
    pub(super) widths: [u8; 5],
}

impl Style {
    pub(super) fn width(self) -> u8 {
        self.widths[self.weight]
    }
}

#[derive(Default)]
struct Settings {
    // Keep the wheel's exact hue and saturation, including at zero brightness.
    tools: BTreeMap<String, (Color, usize)>,
    canvas_tool: Option<Tool>,
    pending: Vec<UpdateViewPreference>,
}

#[derive(Clone, Default)]
pub(in crate::ui) struct Styles(Rc<RefCell<Settings>>);

impl Styles {
    pub(super) fn get(&self, tool: Tool) -> Style {
        let (color, weight) = self
            .0
            .borrow()
            .tools
            .get(tool.style_key())
            .copied()
            .unwrap_or_else(|| (tool.default_color().into(), 2));
        Style {
            color,
            weight,
            widths: tool.widths(),
        }
    }
}

impl Tools {
    pub(in crate::ui) fn canvas_tool(&self) -> Tool {
        if self.previous == Tool::Stamp && self.stamp.is_some() {
            return Tool::Stamp;
        }
        self.styles
            .0
            .borrow()
            .canvas_tool
            .unwrap_or(Tool::Draw(Kind::Pen))
    }

    pub(in crate::ui) fn remember_canvas_tool(&self) {
        let Some(tool) = self.tool.filter(|tool| CANVAS_TOOLS.contains(tool)) else {
            return;
        };
        let mut settings = self.styles.0.borrow_mut();
        if settings.canvas_tool != Some(tool) {
            settings.canvas_tool = Some(tool);
            settings
                .pending
                .push(UpdateViewPreference::CanvasDrawingTool(
                    tool.style_key().into(),
                ));
        }
    }

    pub(super) fn style(&self) -> Style {
        let tool = self.tool.unwrap_or(Tool::Draw(Kind::Pen));
        let mut style = self.styles.get(tool);
        if tool == Tool::Erase {
            // Opening the color control with the eraser active selects Pen.
            style.color = self.styles.get(Tool::Draw(Kind::Pen)).color;
        }
        if let Some(color) = self.preview_color {
            style.color = color;
        }
        style
    }

    pub(super) fn change_style(&mut self, change: impl FnOnce(&mut Style)) {
        let tool = self.tool.unwrap_or(Tool::Draw(Kind::Pen));
        let mut style = self.styles.get(tool);
        let saved = |s: Style| DrawingStyle {
            color: s.color.rgb(),
            weight: s.weight,
        };
        let before = saved(style);
        change(&mut style);
        let after = saved(style);
        let key = tool.style_key();
        let mut settings = self.styles.0.borrow_mut();
        settings
            .tools
            .insert(key.into(), (style.color, style.weight));
        if after != before {
            settings.pending.push(UpdateViewPreference::DrawingStyle {
                tool: key.into(),
                style: after,
            });
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn ink_styles(&mut self) -> Styles {
        self.ink_styles
            .get_or_insert_with(|| {
                let preferences = self.library_state.preferences();
                let tools = preferences
                    .drawing_styles
                    .iter()
                    .map(|(key, style)| (key.clone(), (style.color.into(), style.weight)))
                    .collect();
                Styles(Rc::new(RefCell::new(Settings {
                    tools,
                    canvas_tool: Tool::from_canvas_key(&preferences.canvas_drawing_tool),
                    pending: Vec::new(),
                })))
            })
            .clone()
    }

    pub(in crate::ui) fn save_ink_styles(&mut self, cx: &mut Context<Self>) {
        let Some(styles) = &self.ink_styles else {
            return;
        };
        let pending = std::mem::take(&mut styles.0.borrow_mut().pending);
        for update in pending {
            self.update_preference(update, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ink::Action;

    #[test]
    fn canvas_tool_keys_round_trip_and_temporary_tools_do_not_replace_the_choice() {
        let mut tools = Tools::default();
        assert!(tools.canvas_tool() == Tool::Draw(Kind::Pen));
        assert!(Tool::from_canvas_key("unknown").is_none());
        for &tool in CANVAS_TOOLS {
            assert!(Tool::from_canvas_key(tool.style_key()) == Some(tool));
            tools.apply(Action::Tool(tool));
            tools.remember_canvas_tool();
            tools.close();
            tools.apply(Action::Tool(Tool::Pick));
            tools.remember_canvas_tool();
            tools.close();
            assert!(tools.canvas_tool() == tool);
        }
    }

    #[test]
    fn switching_tools_keeps_each_color_and_size_even_after_closing_the_palette() {
        let choices = || {
            CANVAS_TOOLS
                .iter()
                .copied()
                .filter(|&t| t != Tool::Erase)
                .chain([Tool::Smart, Tool::Stamp])
        };
        let mut tools = Tools::default();
        for (i, tool) in choices().enumerate() {
            tools.apply(Action::Tool(tool));
            tools.apply(Action::Color((0x112200 + i as u32).into()));
            tools.apply(Action::Weight(i % 5));
        }
        tools.close();
        for (i, tool) in choices().enumerate() {
            tools.apply(Action::Tool(tool));
            assert_eq!(tools.rgb(), 0x112200 + i as u32, "{}", tool.style_key());
            assert_eq!(tools.style().weight, i % 5, "{}", tool.style_key());
        }
    }

    #[test]
    fn previews_are_local_and_only_the_final_color_and_sample_are_saved() {
        let mut tools = Tools::default();
        let shape = Tool::Shape(Shape::Diamond);
        tools.apply(Action::Tool(shape));
        let other = tools.clone();
        for rgb in [0x123456, 0x234567] {
            tools.apply(Action::PreviewColor(rgb.into()));
            assert_eq!(tools.rgb(), rgb);
            assert_eq!(other.rgb(), TEXT);
        }
        tools.apply(Action::Color(0x234567.into()));
        assert_eq!(other.rgb(), 0x234567);
        tools.apply(Action::Tool(Tool::Pick));
        tools.picked(0x456789);
        assert!(tools.tool == Some(shape));
        assert_eq!(other.rgb(), 0x456789);
        tools.apply(Action::Tool(Tool::Draw(Kind::Pen)));
        assert_eq!(tools.rgb(), TEXT);
        assert_eq!(tools.styles.0.borrow().pending.len(), 2);
    }
}
