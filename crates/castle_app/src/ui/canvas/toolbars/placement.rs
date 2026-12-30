//! A press can select a tool or carry a default-sized element onto the board.
use super::super::{geometry::Rect, gestures::SurfaceGesture};
use super::{CastleApp, Dock, Edge, PlacementTool};
use gpui::{
    Bounds, Context, Entity, HitboxBehavior, Pixels, Point, TouchDragEvent, TouchPhase, Window,
    canvas, prelude::*,
};

pub(in crate::ui::canvas) struct Placement {
    pub(in crate::ui::canvas) tool: PlacementTool,
    /// Once the pointer leaves the button, returning to it cancels the drag.
    button: Option<Bounds<Pixels>>,
    pub(in crate::ui::canvas) preview: Option<Rect>,
}

impl Placement {
    pub(super) fn source(tool: PlacementTool, cx: &Context<CastleApp>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        Dock::tool_press(move |bounds, cx| {
            let _ = app.update(cx, |this, _| {
                if let Some(active) = &mut this.canvas.active {
                    active.gesture = Some(SurfaceGesture::Placement(Self {
                        tool,
                        button: Some(bounds),
                        preview: None,
                    }));
                }
            });
        })
    }

    /// Test the finger's current position above the drawing surface but
    /// underneath both palettes. GPUI keeps touch hover at the initial press.
    pub(super) fn touch_target(
        dock: Entity<Dock>,
        edge: Edge,
        cx: &Context<CastleApp>,
    ) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, board, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if !phase.capture() || event.phase == TouchPhase::Started {
                        return;
                    }
                    let _ = app.update(cx, |this, cx| {
                        // A hold moves the entire rail until the finger lifts.
                        let phase = if dock.read(cx).dragging(edge) {
                            TouchPhase::Cancelled
                        } else {
                            event.phase
                        };
                        this.update_placement(
                            phase,
                            event.position,
                            |window| board.is_hovered_at(event.position, window),
                            window,
                            cx,
                        );
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

impl CastleApp {
    pub(in crate::ui::canvas) fn update_placement(
        &mut self,
        phase: TouchPhase,
        at: Point<Pixels>,
        on_board: impl FnOnce(&Window) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let center = active.canvas_world_point(Some(at));
        let Some(SurfaceGesture::Placement(drag)) = &mut active.gesture else {
            return;
        };
        if phase == TouchPhase::Cancelled {
            active.gesture = None;
            cx.notify();
            return;
        }
        if drag.button.is_some_and(|button| !button.contains(&at)) {
            drag.button = None;
            active.motion.stop_camera();
            active.focus.focus(window, cx);
        }
        let click = drag.button.is_some();
        let tool = drag.tool;
        let bounds = (!click && on_board(window)).then(|| tool.bounds(center, center));
        if phase == TouchPhase::Moved {
            if drag.preview != bounds {
                drag.preview = bounds;
                cx.notify();
            }
            return;
        }
        active.gesture = None;
        cx.notify();
        if click {
            self.select_element_tool(tool, cx);
            if let Some(active) = &self.canvas.active {
                active.focus.focus(window, cx);
            }
        } else if let Some(bounds) = bounds {
            // Use the same draft checks and mode switch as click-to-place.
            // Selecting Media twice would toggle it back off.
            if active.tool != Some(tool) {
                self.select_element_tool(tool, cx);
            }
            if let Some(active) = &mut self.canvas.active
                && active.tool == Some(tool)
            {
                active.tool = None;
                self.place_canvas_tool(tool, bounds, window, cx);
            }
        }
    }
}
