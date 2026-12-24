//! Drawings sit above cards and edges in board space. Only a completed gesture
//! edits the document. While drawing, the layer takes input over every card.
mod mark;
mod toolbar;

use super::{CastleApp, JsonCanvas, OpenCanvas, geometry::Rect, gestures::SurfaceGesture};
use gpui::{
    Context, MouseButton, MouseDownEvent, Pixels, Point, TouchDragEvent, TouchPhase, Window,
    canvas, div, prelude::*,
};
use mark::{Kind, Mark};
use serde_json::Value;
use std::{collections::HashSet, rc::Rc};

// Array order is paint order. Each item carries its own kind and version,
// so newer markers and stencils can round-trip through older editors.
const KEY: &str = "castleDrawings";
const ERASER_RADIUS: f64 = 8.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Draw(Kind),
    Erase,
}

struct Style {
    color: u32,
    weight: usize,
}

pub(super) struct Drawing {
    pub(super) tool: Option<Tool>,
    pen: Style,
    highlighter: Style,
    styles_open: bool,
    // Preserve the original index, even for files with unsupported items.
    marks: Vec<(usize, Rect, Rc<Mark>)>,
}

impl Drawing {
    pub(super) fn new(data: &JsonCanvas) -> Self {
        let mut drawing = Self {
            tool: None,
            pen: Style {
                color: 0xff746b,
                weight: 1,
            },
            highlighter: Style {
                color: 0xffda58,
                weight: 1,
            },
            styles_open: false,
            marks: Vec::new(),
        };
        drawing.restore(data);
        drawing
    }

    pub(super) fn restore(&mut self, data: &JsonCanvas) {
        self.marks.clear();
        if let Some(items) = data.extensions.get(KEY).and_then(Value::as_array) {
            for (index, item) in items.iter().enumerate() {
                if let Some(mark) = Mark::read(item) {
                    self.add(index, mark);
                }
            }
        }
    }

    fn add(&mut self, index: usize, mark: Mark) {
        self.marks.push((index, mark.bounds(), Rc::new(mark)));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        self.marks
            .iter()
            .map(|(_, rect, _)| *rect)
            .reduce(Rect::union)
    }

    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub(super) fn covers(&self, rect: Rect) -> bool {
        self.marks
            .iter()
            .any(|(_, bounds, mark)| bounds.intersects(rect) && mark.overlaps(rect))
    }

    pub(super) fn close(&mut self) {
        self.tool = None;
        self.styles_open = false;
    }

    fn style(&self) -> &Style {
        if self.tool == Some(Tool::Draw(Kind::Highlighter)) {
            &self.highlighter
        } else {
            &self.pen
        }
    }

    fn style_mut(&mut self) -> &mut Style {
        if self.tool == Some(Tool::Draw(Kind::Highlighter)) {
            &mut self.highlighter
        } else {
            &mut self.pen
        }
    }
}

pub(super) enum Draft {
    Draw(Mark),
    Erase {
        previous: (f64, f64),
        removed: HashSet<usize>,
    },
}

impl Draft {
    pub(super) fn update(&mut self, board: &OpenCanvas, to: (f64, f64), last: bool) {
        let zoom = board.viewport.zoom;
        match self {
            Self::Draw(mark) => mark.extend(to, zoom, last),
            Self::Erase { previous, removed } => {
                let radius = ERASER_RADIUS / zoom;
                let sweep = Rect::around(*previous, radius).union(Rect::around(to, radius));
                for (i, bounds, mark) in &board.drawing.marks {
                    if bounds.intersects(sweep)
                        && !removed.contains(i)
                        && mark.hit(*previous, to, radius)
                    {
                        removed.insert(*i);
                    }
                }
                *previous = to;
            }
        }
    }

    fn commit(self, board: &mut OpenCanvas) -> anyhow::Result<bool> {
        match &self {
            Self::Draw(mark) if !mark.complete() => return Ok(false),
            Self::Erase { removed, .. } if removed.is_empty() => return Ok(false),
            _ => {}
        }
        let mut next = board.document.data.clone();
        let items = next
            .extensions
            .entry(KEY.into())
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("This canvas uses an unsupported drawing format."))?;
        let added = match self {
            Self::Draw(mark) => {
                let ids = items
                    .iter()
                    .filter_map(|item| item["id"].as_str())
                    .collect::<HashSet<_>>();
                let mut id = board.unique_id("drawing");
                while ids.contains(id.as_str()) {
                    id = board.unique_id("drawing");
                }
                items.push(mark.write(&id));
                Some((items.len() - 1, mark))
            }
            Self::Erase { removed, .. } => {
                *items = std::mem::take(items)
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, item)| (!removed.contains(&index)).then_some(item))
                    .collect();
                if items.is_empty() {
                    next.extensions.remove(KEY);
                }
                None
            }
        };
        // Reject an oversized stroke before it can strand a dirty board.
        next.serialize()?;
        let previous = std::mem::replace(&mut board.document.data, next);
        board.remember_version(previous);
        if let Some((index, mark)) = added {
            board.drawing.add(index, mark);
        } else {
            board.drawing.restore(&board.document.data);
        }
        Ok(true)
    }
}

impl OpenCanvas {
    fn begin_drawing(&mut self, position: Point<Pixels>) {
        let Some(tool) = self.drawing.tool else {
            return;
        };
        self.motion.stop_camera();
        self.touch.stop_fling();
        self.drawing.styles_open = false;
        let start = self.canvas_world_point(Some(position));
        let mut draft = match tool {
            Tool::Draw(kind) => {
                let style = self.drawing.style();
                let widths = if kind == Kind::Highlighter {
                    [10., 18., 32.]
                } else {
                    [2., 4., 8.]
                };
                Draft::Draw(Mark::new(
                    kind,
                    style.color,
                    widths[style.weight] / self.viewport.zoom,
                    start,
                ))
            }
            Tool::Erase => Draft::Erase {
                previous: start,
                removed: HashSet::new(),
            },
        };
        draft.update(self, start, false);
        self.gesture = Some(SurfaceGesture::Drawing(draft));
    }

    pub(super) fn render_drawings(&self) -> impl IntoElement + use<> {
        let view = self.viewport;
        let draft = match &self.gesture {
            Some(SurfaceGesture::Drawing(draft)) => Some(draft),
            _ => None,
        };
        let visible = self
            .drawing
            .marks
            .iter()
            .filter(|(index, bounds, _)| {
                let erased =
                    matches!(draft, Some(Draft::Erase { removed, .. }) if removed.contains(index));
                !erased && self.visible_rect(*bounds)
            })
            .map(|(_, _, mark)| mark.clone())
            .collect::<Vec<_>>();
        let preview = match draft {
            Some(Draft::Draw(mark)) => Some(mark.clone()),
            _ => None,
        };
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for mark in visible {
                    mark.paint(view, bounds.origin, window);
                }
                if let Some(mark) = preview {
                    mark.paint(view, bounds.origin, window);
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

impl CastleApp {
    pub(super) fn choose_drawing_tool(
        &mut self,
        tool: Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(board) = &mut self.canvas.active else {
            return;
        };
        let toggle_off = board.drawing.tool == Some(tool);
        board.cancel_gesture();
        board.selected.clear();
        board.selected_edge = None;
        board.value = None;
        board.drawing.tool = (!toggle_off).then_some(tool);
        board.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn finish_drawing(
        &mut self,
        mut draft: Draft,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(board) = &mut self.canvas.active else {
            return;
        };
        draft.update(board, board.canvas_world_point(Some(position)), true);
        match draft.commit(board) {
            Ok(true) => self.change_canvas(cx),
            Ok(false) => {}
            Err(error) => self.canvas.error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(super) fn drawing_input(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .absolute()
            .inset_0()
            .block_mouse_except_scroll()
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let Some(board) = &mut this.canvas.active else {
                        return;
                    };
                    board.focus.focus(window, cx);
                    if board.space_pan {
                        this.begin_canvas_surface(event, window, cx);
                    } else {
                        board.begin_drawing(event.position);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::begin_canvas_surface))
    }

    pub(super) fn touch_canvas(
        &mut self,
        event: &TouchDragEvent,
        on_board: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(board) = &mut self.canvas.active else {
            return;
        };
        match event.phase {
            TouchPhase::Started => {
                board
                    .touch
                    .touch_started(on_board.then_some(event.start_position));
                if !on_board || board.drawing.tool.is_none() {
                    return;
                }
                window.prevent_default();
                board.focus.focus(window, cx);
                board.begin_drawing(event.start_position);
            }
            phase => {
                let gesture = board.gesture.take();
                let Some(SurfaceGesture::Drawing(mut draft)) = gesture else {
                    board.gesture = gesture;
                    return;
                };
                if phase == TouchPhase::Moved {
                    draft.update(board, board.canvas_world_point(Some(event.position)), false);
                    board.gesture = Some(SurfaceGesture::Drawing(draft));
                } else if phase == TouchPhase::Ended {
                    self.finish_drawing(draft, event.position, cx);
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}
