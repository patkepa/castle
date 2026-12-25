//! A gesture with both ends on one card belongs to its content. All other
//! strokes sit above the board. Only a completed gesture edits the document.
mod storage;
mod widget;
use storage::{Removed, Stored};
pub(super) use widget::NoteLayout;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(super) use widget::Page;
#[cfg(target_os = "macos")]
pub(super) use widget::PageInk;
use widget::{Clip, Widget};

pub(super) use super::super::ink::Tool;
use super::{
    super::ink::{self, Action, ERASER_RADIUS, Kind, Mark, ToolbarLayout, Tools},
    CastleApp, JsonCanvas, OpenCanvas,
    geometry::Rect,
    gestures::SurfaceGesture,
};
use castle_runtime::CanvasNode;
use gpui::{
    Context, MouseButton, MouseDownEvent, Pixels, Point, TouchDragEvent, TouchPhase, Window,
    canvas, div, prelude::*,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    ops::{Deref, DerefMut},
    rc::Rc,
};

/// The board's ink, and the tools it is drawn with.
pub(super) struct Drawing {
    tools: Tools,
    // Preserve the original index, even for files with unsupported items.
    marks: Vec<Rc<Stored>>,
    widgets: HashMap<String, Vec<Rc<Stored>>>,
    notes: RefCell<HashMap<String, NoteLayout>>,
}

impl Deref for Drawing {
    type Target = Tools;

    fn deref(&self) -> &Tools {
        &self.tools
    }
}

impl DerefMut for Drawing {
    fn deref_mut(&mut self) -> &mut Tools {
        &mut self.tools
    }
}

impl Drawing {
    pub(super) fn new(data: &JsonCanvas) -> Self {
        let mut drawing = Self {
            tools: Tools::default(),
            marks: Vec::new(),
            widgets: HashMap::new(),
            notes: RefCell::default(),
        };
        drawing.restore(data);
        drawing
    }

    pub(super) fn is_empty(&self) -> bool {
        self.marks.is_empty() && self.widgets.is_empty()
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        self.marks.iter().map(|s| s.bounds).reduce(Rect::union)
    }

    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub(super) fn covers(&self, rect: Rect) -> bool {
        self.marks
            .iter()
            .any(|s| s.bounds.intersects(rect) && s.mark.overlaps(rect))
    }
}

pub(super) enum Draft {
    Draw {
        mark: Mark,
        start: Option<String>,
    },
    Erase {
        previous: (f64, f64),
        removed: Removed,
    },
}

impl Draft {
    pub(super) fn update(&mut self, board: &OpenCanvas, to: (f64, f64), last: bool) {
        let zoom = board.viewport.zoom;
        match self {
            Self::Draw { mark, .. } => mark.extend(to, zoom, last),
            Self::Erase { previous, removed } => {
                let radius = ERASER_RADIUS / zoom;
                let sweep = Rect::around(*previous, radius).union(Rect::around(to, radius));
                for s in &board.drawing.marks {
                    if s.bounds.intersects(sweep)
                        && !removed.board.contains(&s.index)
                        && s.mark.hit(*previous, to, radius)
                    {
                        removed.board.insert(s.index);
                    }
                }
                removed.erase_widgets(board, *previous, to, radius);
                *previous = to;
            }
        }
    }
}

impl Removed {
    // Split a sweep at card edges. At each interval only the topmost card
    // can be erased, including when a pointer jumps across several cards.
    fn erase_widgets(&mut self, board: &OpenCanvas, from: (f64, f64), to: (f64, f64), radius: f64) {
        if board.drawing.widgets.is_empty() {
            return;
        }
        let mut cuts = vec![0., 1.];
        for node in &board.document.data.nodes {
            if let Some((a, b)) = Clip::from(board.rect_for(node)).interval(from, to) {
                cuts.extend([a, b]);
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        cuts.dedup();
        let at = |t: f64| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        for pair in cuts.windows(2) {
            let Some(node) = board.widget_at(at((pair[0] + pair[1]) / 2.)) else {
                continue;
            };
            let Some(stored) = board.drawing.widgets.get(&node.id) else {
                continue;
            };
            let widget = Widget::new(board, node);
            for s in stored {
                if self
                    .widgets
                    .get(&node.id)
                    .is_some_and(|indices| indices.contains(&s.index))
                {
                    continue;
                }
                let Some((clip, mark)) = widget.project(s) else {
                    continue;
                };
                let Some((lo, hi)) = clip.interval(from, to) else {
                    continue;
                };
                let (lo, hi) = (lo.max(pair[0]), hi.min(pair[1]));
                if lo <= hi && mark.hit(at(lo), at(hi), radius) {
                    self.widgets
                        .entry(node.id.clone())
                        .or_default()
                        .insert(s.index);
                }
            }
        }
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
            Tool::Draw(kind) => Draft::Draw {
                start: self.widget_at(start).map(|node| node.id.clone()),
                mark: self.drawing.mark(kind, self.viewport.zoom, start),
            },
            Tool::Erase => Draft::Erase {
                previous: start,
                removed: Removed::default(),
            },
        };
        draft.update(self, start, false);
        self.gesture = Some(SurfaceGesture::Drawing(draft));
    }

    pub(super) fn widget_drawings(&self, node: &CanvasNode) -> Option<gpui::AnyElement> {
        let items = self.drawing.widgets.get(&node.id)?;
        let removed = match &self.gesture {
            Some(SurfaceGesture::Drawing(Draft::Erase { removed, .. })) => {
                removed.widgets.get(&node.id)
            }
            _ => None,
        };
        let items: Vec<_> = items
            .iter()
            .filter(|s| !removed.is_some_and(|r| r.contains(&s.index)))
            .cloned()
            .collect();
        let widget = Widget::new(self, node);
        let view = self.viewport;
        let scroll = self.scroll.clone();
        Some(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let origin = scroll.bounds().origin + scroll.offset();
                    for s in items {
                        if let Some((clip, mark)) = widget.project(&s) {
                            let mask = gpui::ContentMask {
                                bounds: clip.screen(view, origin),
                            };
                            window.with_content_mask(Some(mask), |window| {
                                mark.paint(view, origin, window)
                            });
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element(),
        )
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
            .filter(|s| {
                let erased =
                    matches!(draft, Some(Draft::Erase { removed, .. }) if removed.board.contains(&s.index));
                !erased && self.visible_rect(s.bounds)
            })
            .cloned()
            .collect::<Vec<_>>();
        let preview = match draft {
            Some(Draft::Draw { mark, .. }) => Some(mark.clone()),
            _ => None,
        };
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for stored in visible {
                    stored.mark.paint(view, bounds.origin, window);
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
    pub(super) fn render_drawing_tools(
        &self,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let layout = ToolbarLayout::new(active.scroll.bounds().size, self.metrics().canvas_action);
        let app = cx.weak_entity();
        ink::toolbar(
            &active.drawing,
            "canvas",
            layout,
            move |action, window, cx| {
                let _ = app.update(cx, |this, cx| this.use_drawing_tools(action, window, cx));
            },
        )
    }

    fn use_drawing_tools(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if let Action::Tool(tool) = action {
            return self.choose_drawing_tool(tool, window, cx);
        }
        let has_pen = |this: &Self| {
            let active = this.canvas.active.as_ref();
            active.is_some_and(|a| matches!(a.drawing.tool, Some(Tool::Draw(_))))
        };
        if matches!(action, Action::Palette) && !has_pen(self) {
            self.choose_drawing_tool(Tool::Draw(Kind::Pen), window, cx);
            if !has_pen(self) {
                return;
            }
        }
        if let Some(active) = &mut self.canvas.active {
            active.drawing.apply(action);
            active.focus.focus(window, cx);
            cx.notify();
        }
    }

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
        board.clear_selection();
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
