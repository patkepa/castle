use super::geometry::Handle;
use super::{
    CastleApp, OpenCanvas,
    geometry::snap,
    geometry::{Rect, canvas_coordinate},
    map_card::MapPan,
};
#[cfg(all(target_os = "ios", not(test)))]
use crate::ui::surface_touch::PanKind;
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};

type WorldPoint = (f64, f64);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PlacementTool {
    Card(CanvasNodeKind),
    Map,
    Media,
    Task,
}

impl PlacementTool {
    pub(super) fn bounds(self, start: WorldPoint, end: WorldPoint) -> Rect {
        let w = (end.0 - start.0).abs();
        let h = (end.1 - start.1).abs();
        if w < 4. && h < 4. {
            let (width, height) = match self {
                Self::Map => (480, 320),
                Self::Media => (360, 260),
                Self::Task => super::task_cards::TASK_CARD_SIZE,
                Self::Card(CanvasNodeKind::Group) => (520, 340),
                #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
                Self::Card(CanvasNodeKind::Link) => (840, 560),
                #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
                Self::Card(CanvasNodeKind::Link) => (280, 150),
                Self::Card(_) => (280, 180),
            };
            Rect {
                x: snap(start.0 - width as f64 / 2.),
                y: snap(start.1 - height as f64 / 2.),
                width,
                height,
            }
        } else {
            Rect {
                x: snap(start.0.min(end.0)),
                y: snap(start.1.min(end.1)),
                width: snap(w).max(140),
                height: snap(h).max(80),
            }
        }
    }
}

/// What a press on the board does if it is let go before the board moves.
pub(super) enum Click {
    Deselect,
    Select(String),
}

pub(super) enum SurfaceGesture {
    Drawing(super::drawing::Draft),
    Pan {
        previous: Point<Pixels>,
        button: MouseButton,
        click: Option<Click>,
    },
    Box {
        start: WorldPoint,
        end: WorldPoint,
        kind: Option<PlacementTool>,
    },
}

impl SurfaceGesture {
    pub fn bounds(&self) -> Option<Rect> {
        let &Self::Box { start, end, kind } = self else {
            return None;
        };
        let w = (end.0 - start.0).abs();
        let h = (end.1 - start.1).abs();
        if let Some(tool) = kind {
            return Some(tool.bounds(start, end));
        }
        Some(Rect {
            x: canvas_coordinate(start.0.min(end.0)),
            y: canvas_coordinate(start.1.min(end.1)),
            width: canvas_coordinate(w),
            height: canvas_coordinate(h),
        })
    }
}

impl OpenCanvas {
    /// Sets what the press that began a pan does as a click. A drag moves the
    /// board and leaves the selection as it was.
    pub(super) fn set_pan_click(&mut self, on_click: Click) -> bool {
        let Some(SurfaceGesture::Pan {
            button: MouseButton::Left,
            click,
            ..
        }) = &mut self.gesture
        else {
            return false;
        };
        *click = Some(on_click);
        true
    }

    pub(super) fn zoom_canvas(&mut self, pointer: Option<Point<Pixels>>, zoom: f64) -> bool {
        self.motion.stop_camera();
        let zoom = zoom.clamp(self.min_zoom, 2.);
        if zoom == self.viewport.zoom {
            return false;
        }
        let anchor = self.canvas_world_point(pointer);
        self.viewport.zoom = zoom;
        self.port = None;
        let after = self.canvas_world_point(pointer);
        self.viewport.x += anchor.0 - after.0;
        self.viewport.y += anchor.1 - after.1;
        true
    }
}

#[cfg(all(target_os = "ios", not(test)))]
impl CastleApp {
    pub(super) fn begin_canvas_pan(
        &mut self,
        position: Point<Pixels>,
        multiple_fingers: bool,
        cx: &mut Context<Self>,
    ) -> Option<PanKind> {
        let active = self.canvas.active.as_ref()?;
        let start = active.touch.drag_start()?;
        let bounds = active.scroll.bounds();
        if active.card_dialog.is_some()
            || !bounds.contains(&if multiple_fingers { position } else { start })
        {
            return None;
        }
        if multiple_fingers {
            return Some(PanKind::Surface);
        }
        // GPUI delivers unfiltered finger and stylus samples to the drawing
        // layer. Leave two-finger pan and pinch to UIKit.
        if active.drawing.tool.is_some() {
            return None;
        }

        if let Some((id, corner)) = active.touched_corner(start) {
            let id = id.to_owned();
            self.begin_canvas_drag(&id, start, Some(corner), cx);
            self.canvas.active.as_ref()?.drag.as_ref()?;
            return Some(PanKind::Object);
        }

        let (x, y) = active.canvas_world_point(Some(start));
        let card = active
            .document
            .data
            .nodes
            .iter()
            .filter(|node| {
                let rect = active.rect_for(node);
                x >= rect.x as f64
                    && x <= (rect.x + rect.width) as f64
                    && y >= rect.y as f64
                    && y <= (rect.y + rect.height) as f64
            })
            // Groups are painted behind all other cards. Within each layer
            // the last matching card is on top.
            .max_by_key(|node| node.kind != CanvasNodeKind::Group);
        let Some(card) = card else {
            return Some(PanKind::Surface);
        };
        if active.tool.is_some()
            || active.connection.picking()
            || (active.inline_text && active.selected.contains(&card.id))
        {
            return None;
        }
        let id = card.id.clone();
        self.begin_canvas_drag(&id, start, None, cx);
        self.canvas.active.as_ref()?.drag.as_ref()?;
        Some(PanKind::Object)
    }

    pub(super) fn cancel_canvas_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active
            && active.drag.take().is_some()
        {
            cx.notify();
        }
    }
}

impl OpenCanvas {
    /// Moves the board with a finger, by `delta` on screen.
    pub(super) fn pan_canvas(&mut self, delta: Point<Pixels>) {
        self.motion.stop_camera();
        self.viewport.x -= f64::from(f32::from(delta.x)) / self.viewport.zoom;
        self.viewport.y -= f64::from(f32::from(delta.y)) / self.viewport.zoom;
    }
}

impl CastleApp {
    pub(super) fn choose_canvas_tool(
        &mut self,
        kind: Option<PlacementTool>,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        if let Some(active) = &mut self.canvas.active {
            active.cancel_gesture();
            active.tool = kind;
            cx.notify();
        }
    }
    pub(super) fn pan_canvas_image(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.shift
            || !self
                .canvas
                .active
                .as_ref()
                .is_some_and(|a| a.tool.is_none() && !a.connection.picking() && !a.inline_text)
        {
            return;
        }
        self.begin_canvas_surface(event, window, cx);
    }
    pub(super) fn begin_canvas_surface(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.motion.stop_camera();
        let start = active.canvas_world_point(Some(event.position));
        if active.card_dialog.is_some() || active.connection.dragging() {
            return;
        }
        active.connection = Default::default();
        active.gesture = Some(
            if !active.space_pan
                && event.button == MouseButton::Left
                && (active.tool.is_some() || event.modifiers.shift)
            {
                SurfaceGesture::Box {
                    start,
                    end: start,
                    kind: active.tool,
                }
            } else {
                SurfaceGesture::Pan {
                    previous: event.position,
                    button: event.button,
                    click: None,
                }
            },
        );
        cx.notify();
    }
    pub(super) fn move_canvas_surface(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(gesture) = active.gesture.take() else {
            return;
        };
        let end = active.canvas_world_point(Some(event.position));
        active.gesture = match gesture {
            SurfaceGesture::Drawing(mut draft)
                if event.pressed_button == Some(MouseButton::Left) =>
            {
                draft.update(active, end, false);
                Some(SurfaceGesture::Drawing(draft))
            }
            SurfaceGesture::Pan {
                previous,
                button,
                click,
            } if event.pressed_button == Some(button) => {
                let delta = event.position - previous;
                if click.is_some() && f32::from(delta.x).hypot(f32::from(delta.y)) < 3. {
                    active.gesture = Some(SurfaceGesture::Pan {
                        previous,
                        button,
                        click,
                    });
                    return;
                }
                active.pan_canvas(delta);
                Some(SurfaceGesture::Pan {
                    previous: event.position,
                    button,
                    click: None,
                })
            }
            SurfaceGesture::Box { start, kind, .. }
                if event.pressed_button == Some(MouseButton::Left) =>
            {
                Some(SurfaceGesture::Box { start, end, kind })
            }
            _ => None,
        };
        cx.notify();
    }
    pub(super) fn finish_canvas_surface(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(gesture) = active.gesture.take() else {
            return;
        };
        if let SurfaceGesture::Drawing(draft) = gesture {
            if event.button == MouseButton::Left {
                self.finish_drawing(draft, event.position, cx);
            }
        } else if let SurfaceGesture::Pan {
            button,
            click: Some(click),
            ..
        } = &gesture
            && event.button == *button
        {
            match click {
                Click::Deselect => self.set_canvas_selection(Default::default(), cx),
                Click::Select(id) => self.select_canvas_node(id, cx),
            }
        } else if let SurfaceGesture::Box { start, kind, .. } = gesture {
            let end = active.canvas_world_point(Some(event.position));
            let bounds = SurfaceGesture::Box { start, end, kind }.bounds().unwrap();
            if let Some(tool) = kind {
                active.tool = None;
                self.place_canvas_tool(tool, bounds, window, cx);
            } else if bounds.width > 3 || bounds.height > 3 {
                let ids = active
                    .document
                    .data
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.x <= bounds.x + bounds.width
                            && n.x + n.width >= bounds.x
                            && n.y <= bounds.y + bounds.height
                            && n.y + n.height >= bounds.y
                    })
                    .map(|n| n.id.clone())
                    .collect();
                self.set_canvas_selection(ids, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn place_canvas_tool(
        &mut self,
        tool: PlacementTool,
        bounds: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match tool {
            PlacementTool::Card(kind) => self.request_card(kind, bounds, None, window, cx),
            PlacementTool::Map => self.request_map(bounds, None, window, cx),
            PlacementTool::Media => self.pick_canvas_media(Some(bounds), cx),
            PlacementTool::Task => self.request_task_card(bounds, None, None, window, cx),
        }
    }
}

enum ContentDrag {
    Orbit(castle_3d::Orbit, castle_3d::Orbit),
    Map(MapPan),
}

pub(super) struct Drag {
    content: Option<ContentDrag>,
    id: String,
    start: Point<Pixels>,
    original: Rect,
    rect: Rect,
    resize: Option<Handle>,
    moving: std::collections::HashSet<String>,
}

impl Drag {
    pub(super) fn orbit_for(&self, id: &str) -> Option<castle_3d::Orbit> {
        match &self.content {
            Some(ContentDrag::Orbit(_, current)) if self.id == id => Some(*current),
            _ => None,
        }
    }

    pub(super) fn map_pan_for(&self, id: &str) -> Option<&MapPan> {
        match &self.content {
            Some(ContentDrag::Map(pan)) if self.id == id => Some(pan),
            _ => None,
        }
    }

    pub(super) fn resizing(&self) -> Option<Handle> {
        self.resize
    }

    pub(super) fn moving_ids(&self) -> Option<&std::collections::HashSet<String>> {
        (self.resize.is_none() && self.rect != self.original).then_some(&self.moving)
    }
}

impl OpenCanvas {
    pub(super) fn rect_for(&self, node: &CanvasNode) -> Rect {
        let rect = Rect::from(node);
        match &self.drag {
            Some(drag) if drag.id == node.id => drag.rect,
            Some(drag) if drag.moving.contains(&node.id) => {
                rect.translated(drag.rect.x - drag.original.x, drag.rect.y - drag.original.y)
            }
            _ => rect,
        }
    }
}
impl CastleApp {
    pub(super) fn begin_canvas_drag(
        &mut self,
        id: &str,
        start: Point<Pixels>,
        resize: Option<Handle>,
        cx: &mut Context<Self>,
    ) {
        if let Some(active) = &mut self.canvas.active {
            active.motion.stop_camera();
        }
        let selected = self
            .canvas
            .active
            .as_ref()
            .is_some_and(|a| a.selected.contains(id));
        if resize.is_some() || !selected {
            self.select_canvas_node(id, cx);
        }
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|active| !active.connection.picking())
        else {
            return;
        };
        let Some(node) = active
            .document
            .data
            .nodes
            .iter()
            .find(|node| node.id == id && active.selected.contains(id))
        else {
            return;
        };
        let rect = Rect::from(node);
        let content = if resize.is_some() {
            None
        } else if let Some(view) = super::model::orbit_start(active, node, start) {
            Some(ContentDrag::Orbit(view, view))
        } else if selected && active.selected.len() == 1 {
            MapPan::for_card(active, node, start).map(ContentDrag::Map)
        } else {
            None
        };
        active.drag = Some(Drag {
            content,
            id: id.to_owned(),
            start,
            original: rect,
            rect,
            resize,
            moving: if resize.is_some() {
                Default::default()
            } else {
                active.movement_ids()
            },
        });
    }

    pub(super) fn drag_canvas_node(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            if let Some(active) = &mut self.canvas.active
                && active.drag.take().is_some()
            {
                cx.notify();
            }
            return;
        }
        self.move_canvas_drag(event.position, event.modifiers.shift, cx);
    }

    pub(super) fn move_canvas_drag(
        &mut self,
        position: Point<Pixels>,
        constrain: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(drag) = &mut active.drag else { return };
        let offset = position - drag.start;
        if let Some(content) = &mut drag.content {
            match content {
                ContentDrag::Orbit(initial, current) => {
                    let (dx, dy) = (f32::from(offset.x), f32::from(offset.y));
                    *current = if dx.hypot(dy) < 3. {
                        *initial
                    } else {
                        initial.adjusted(dx * 0.012, dy * 0.012, 1.)
                    };
                }
                ContentDrag::Map(pan) => pan.update(offset),
            }
            cx.notify();
            return;
        }
        if drag.rect == drag.original && f32::from(offset.x).hypot(f32::from(offset.y)) < 3. {
            return;
        }
        let dx = (f64::from(f32::from(offset.x)) / active.viewport.zoom).round() as i64;
        let dy = (f64::from(f32::from(offset.y)) / active.viewport.zoom).round() as i64;
        let rect = match drag.resize {
            Some(handle) => drag.original.resized(handle, dx, dy, constrain),
            None if constrain && dx.abs() >= dy.abs() => drag.original.moved(dx, 0),
            None if constrain => drag.original.moved(0, dy),
            None => drag.original.moved(dx, dy),
        };
        if drag.rect != rect {
            drag.rect = rect;
            cx.notify();
        }
    }

    pub(super) fn finish_canvas_drag(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(drag) = active.drag.take() else {
            return;
        };
        if let Some(content) = drag.content {
            match content {
                ContentDrag::Orbit(initial, current) if current != initial => {
                    self.save_model_view(&drag.id, current, cx);
                }
                ContentDrag::Map(pan) => self.finish_map_pan(&drag.id, pan, cx),
                _ => {}
            }
            return;
        }
        if drag.rect == drag.original {
            return;
        };
        active.remember();
        for node in &mut active.document.data.nodes {
            let rect = if node.id == drag.id {
                drag.rect
            } else if drag.moving.contains(&node.id) {
                Rect::from(&*node)
                    .translated(drag.rect.x - drag.original.x, drag.rect.y - drag.original.y)
            } else {
                continue;
            };
            node.x = rect.x;
            node.y = rect.y;
            node.width = rect.width;
            node.height = rect.height;
        }
        self.change_canvas(cx);
    }
}

/// A card or inspector can cover the original hitbox during a drag. Once pressed,
/// keep delivering motion and release to the gesture that owns the pointer.
pub(super) fn capture_pointer(
    app: gpui::WeakEntity<CastleApp>,
    board: gpui::Hitbox,
    window: &mut Window,
) {
    let moves = app.clone();
    let presses = app.clone();
    let exits = app.clone();
    let pressed_board = board.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != gpui::DispatchPhase::Capture {
            return;
        }
        let _ = moves.update(cx, |this, cx| {
            let Some(active) = &this.canvas.active else {
                return;
            };
            if active.drag.is_some() {
                this.drag_canvas_node(event, window, cx);
            } else if active.connection.dragging() {
                this.move_wire(event, window, cx);
            } else if active.gesture.is_some() {
                this.move_canvas_surface(event, window, cx);
            } else {
                let free = event.pressed_button.is_none() && board.is_hovered(window);
                this.approach_port(free.then_some(event.position), cx);
            }
        });
    });
    // A finger lands without coming close first, so a tap by a side shows its
    // point and the next one takes it.
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == gpui::DispatchPhase::Capture {
            let on_board = pressed_board.is_hovered(window);
            let _ = presses.update(cx, |this, cx| {
                this.approach_port(on_board.then_some(event.position), cx);
            });
        }
    });
    window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
        if phase == gpui::DispatchPhase::Capture {
            let _ = exits.update(cx, |this, cx| this.approach_port(None, cx));
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != gpui::DispatchPhase::Capture {
            return;
        }
        let _ = app.update(cx, |this, cx| {
            let Some(active) = &mut this.canvas.active else {
                return;
            };
            if let Some(drag) = &mut active.drag
                && event.button == MouseButton::Left
            {
                if let Some(ContentDrag::Map(pan)) = &mut drag.content {
                    pan.update(event.position - drag.start);
                }
                this.finish_canvas_drag(cx);
            } else if active.connection.dragging() && event.button == MouseButton::Left {
                this.finish_wire(event, window, cx);
            } else if active.gesture.is_some() {
                this.finish_canvas_surface(event, window, cx);
            }
        });
    });
}
