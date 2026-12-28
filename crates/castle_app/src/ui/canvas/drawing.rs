//! A gesture with both ends on one card belongs to its content. All other
//! strokes sit above the board. Only a completed gesture edits the document.
mod storage;
mod widget;
use storage::{Erasures, Stored};
pub(super) use widget::NoteLayout;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(super) use widget::Page;
#[cfg(target_os = "macos")]
pub(super) use widget::PageInk;
use widget::{Clip, Widget};

pub(super) use super::super::ink::Tool;
use super::{
    super::ink::{self, Action, Eraser, Erasure, Kind, Mark, Nib, Pointer, Tools},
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
    pub(super) ids: std::collections::HashSet<String>,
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
            ids: Default::default(),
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
        id: String,
        mark: Mark,
        start: Option<String>,
    },
    Erase {
        previous: (f64, f64),
        eraser: Eraser,
        edits: Erasures,
    },
}

impl Draft {
    pub(super) fn update(
        &mut self,
        board: &OpenCanvas,
        to: (f64, f64),
        last: bool,
        nib: Option<Nib>,
    ) {
        let zoom = board.viewport.zoom;
        match self {
            Self::Draw { mark, .. } => mark.extend_scaled(to, (zoom, zoom), last, nib),
            Self::Erase {
                previous,
                eraser,
                edits,
            } => {
                let radius = eraser.radius;
                let sweep = Rect::around(*previous, radius).union(Rect::around(to, radius));
                for s in &board.drawing.marks {
                    let Some(s) = s.current(Some(&edits.board)) else {
                        continue;
                    };
                    if !s.bounds.intersects(sweep) {
                        continue;
                    }
                    let edit = match s.mark.erase(*previous, to, *eraser) {
                        Erasure::Miss => continue,
                        Erasure::All => None,
                        Erasure::Cut(mark) => Some(Stored::new(s.index, mark, s.anchor.clone())),
                    };
                    edits.board.insert(s.index, edit);
                }
                edits.erase_widgets(board, *previous, to, *eraser);
                *previous = to;
            }
        }
    }
}

impl Erasures {
    // Split a sweep at card edges. At each interval only the topmost card
    // can be erased, including when a pointer jumps across several cards.
    fn erase_widgets(
        &mut self,
        board: &OpenCanvas,
        from: (f64, f64),
        to: (f64, f64),
        eraser: Eraser,
    ) {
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
                let Some(s) = s.current(self.widgets.get(&node.id)) else {
                    continue;
                };
                let Some((frame, mark)) = widget.project(s) else {
                    continue;
                };
                let Some((lo, hi)) = frame.clip.interval(from, to) else {
                    continue;
                };
                let (lo, hi) = (lo.max(pair[0]), hi.min(pair[1]));
                if lo > hi {
                    continue;
                }
                let edit = match mark.erase(at(lo), at(hi), eraser) {
                    Erasure::Miss => continue,
                    Erasure::All => None,
                    Erasure::Cut(mark) => {
                        Some(Stored::new(s.index, frame.store(&mark), s.anchor.clone()))
                    }
                };
                let index = s.index;
                self.widgets
                    .entry(node.id.clone())
                    .or_default()
                    .insert(index, edit);
            }
        }
    }
}

impl OpenCanvas {
    fn begin_drawing(&mut self, position: Point<Pixels>, nib: Option<Nib>) {
        let Some(tool) = self.drawing.tool else {
            return;
        };
        self.motion.stop_camera();
        self.touch.stop_fling();
        self.drawing.dismiss_panel();
        let start = self.canvas_world_point(Some(position));
        let mut draft = match tool {
            Tool::Draw(kind) => Draft::Draw {
                id: self.unique_id("drawing"),
                start: self.widget_at(start).map(|node| node.id.clone()),
                mark: self.drawing.mark(kind, self.viewport.zoom, start, nib),
            },
            Tool::Erase => Draft::Erase {
                previous: start,
                eraser: self.drawing.eraser(self.viewport.zoom),
                edits: Erasures::default(),
            },
        };
        draft.update(self, start, false, nib);
        self.gesture = Some(SurfaceGesture::Drawing(draft));
    }

    pub(super) fn widget_drawings(&self, node: &CanvasNode) -> Option<gpui::AnyElement> {
        let items = self.drawing.widgets.get(&node.id)?;
        let edits = match &self.gesture {
            Some(SurfaceGesture::Drawing(Draft::Erase { edits, .. })) => {
                edits.widgets.get(&node.id)
            }
            _ => None,
        };
        let items: Vec<_> = items
            .iter()
            .filter_map(|s| s.current(edits))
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
                        if let Some((frame, mark)) = widget.project(&s) {
                            let mask = gpui::ContentMask {
                                bounds: frame.clip.screen(view, origin),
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
        let edits = match draft {
            Some(Draft::Erase { edits, .. }) => Some(&edits.board),
            _ => None,
        };
        let visible = self
            .drawing
            .marks
            .iter()
            .filter_map(|s| s.current(edits))
            .filter(|s| self.visible_rect(s.bounds))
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
    pub(super) fn use_drawing_tools(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Action::Tool(tool) = action {
            return self.choose_drawing_tool(tool, window, cx);
        }
        let current = |this: &Self| this.canvas.active.as_ref().and_then(|a| a.drawing.tool);
        let select = match (action, current(self)) {
            (Action::Eraser, _) => Some(Tool::Erase),
            (Action::Palette, None | Some(Tool::Erase)) | (Action::Size, None) => {
                Some(Tool::Draw(Kind::Pen))
            }
            _ => None,
        };
        if let Some(tool) = select
            && current(self) != Some(tool)
        {
            self.choose_drawing_tool(tool, window, cx);
            if current(self) != Some(tool) {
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
        board.synced.pointer = Some(position);
        draft.update(board, board.canvas_world_point(Some(position)), true, None);
        let preview = match &draft {
            Draft::Draw { id, mark, .. } if self.project_cloud.linked() => Some(mark.preview(id)),
            _ => None,
        };
        match draft.commit(board) {
            Ok(true) => {
                if let Some(preview) = preview {
                    board
                        .synced
                        .completed(preview, cx.background_executor().now());
                }
                self.change_canvas(cx)
            }
            Ok(false) => {}
            Err(error) => self.canvas.error = Some(error.to_string()),
        }
        self.schedule_presence(cx);
        cx.notify();
    }

    pub(super) fn drawing_input(
        &self,
        board: &OpenCanvas,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let draw = cx.weak_entity();
        let choose = draw.clone();
        let pencil = ink::pencil::overlay(
            &board.drawing,
            &board.focus,
            window,
            cx,
            move |pointer, at, window, cx| {
                draw.update(cx, |app, cx| app.draw_on_canvas(pointer, at, window, cx))
                    .unwrap_or(false)
            },
            move |action, window, cx| {
                let _ = choose.update(cx, |app, cx| app.use_drawing_tools(action, window, cx));
            },
        );
        div()
            .absolute()
            .inset_0()
            .block_mouse_except_scroll()
            .cursor_crosshair()
            .children(pencil)
            .when(!board.space_pan, |layer| {
                layer.children(board.drawing.eraser_cursor())
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if ink::pencil::finger_tap(window) {
                        return;
                    }
                    let Some(board) = &mut this.canvas.active else {
                        return;
                    };
                    board.focus.focus(window, cx);
                    if board.space_pan {
                        this.begin_canvas_surface(event, window, cx);
                    } else {
                        board.begin_drawing(event.position, None);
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
        let pointer = match event.phase {
            TouchPhase::Started => {
                board
                    .touch
                    .touch_started(on_board.then_some(event.start_position));
                if !on_board || board.drawing.tool.is_none() {
                    return;
                }
                if ink::pencil::only() {
                    cx.stop_propagation();
                    return;
                }
                window.prevent_default();
                Pointer::Down(None)
            }
            TouchPhase::Moved => Pointer::Move(None),
            TouchPhase::Ended => Pointer::Up,
            TouchPhase::Cancelled => Pointer::Cancel,
        };
        if self.draw_on_canvas(pointer, event.position, window, cx) {
            cx.stop_propagation();
        }
    }

    pub(super) fn draw_on_canvas(
        &mut self,
        pointer: Pointer,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(board) = &mut self.canvas.active else {
            return false;
        };
        board.synced.pointer = Some(at);
        match pointer {
            Pointer::Down(nib) => {
                if board.drawing.tool.is_none() {
                    return false;
                }
                board.focus.focus(window, cx);
                board.begin_drawing(at, nib);
            }
            _ if !matches!(board.gesture, Some(SurfaceGesture::Drawing(_))) => return false,
            Pointer::Move(nib) => {
                if let Some(SurfaceGesture::Drawing(mut draft)) = board.gesture.take() {
                    draft.update(board, board.canvas_world_point(Some(at)), false, nib);
                    board.gesture = Some(SurfaceGesture::Drawing(draft));
                }
            }
            #[cfg(any(target_os = "ios", test))]
            Pointer::Correct(nib) => {
                if let Some(SurfaceGesture::Drawing(Draft::Draw { mark, .. })) = &mut board.gesture
                {
                    mark.correct(nib);
                }
            }
            Pointer::Up => {
                if let Some(SurfaceGesture::Drawing(draft)) = board.gesture.take() {
                    self.finish_drawing(draft, at, cx);
                }
            }
            Pointer::Cancel => board.gesture = None,
        }
        // Pencil events arrive directly from UIKit, outside GPUI's mouse capture.
        self.schedule_presence(cx);
        cx.notify();
        true
    }
}
