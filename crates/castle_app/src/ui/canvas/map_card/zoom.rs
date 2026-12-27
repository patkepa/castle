use super::{CardPurpose, CastleApp, Location, MapEdit, OpenCanvas};
use gpui::{Context, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
use std::time::{Duration, Instant};

#[derive(Clone)]
enum Target {
    Board,
    Widget,
    Card(String),
    Preview,
}

#[derive(Default)]
pub(in crate::ui::canvas) struct ZoomState {
    pinch: Option<Target>,
    last_edit: Option<(String, u64, Instant)>,
}

impl ZoomState {
    pub(in crate::ui::canvas) fn pinching_map(&self) -> bool {
        matches!(
            self.pinch,
            Some(Target::Card(_) | Target::Preview | Target::Widget)
        )
    }

    // Wheel notches don't always have gesture phases. Group a burst on the
    // same card, but never merge across a different edit or an undo.
    pub(super) fn continue_edit(&mut self, id: &str, change: u64) -> bool {
        let continuing = self
            .last_edit
            .as_ref()
            .is_some_and(|(card, revision, time)| {
                card == id
                    && *revision == change
                    && (self.pinching_map() || time.elapsed() < Duration::from_millis(350))
            });
        self.last_edit = Some((id.to_owned(), change.wrapping_add(1), Instant::now()));
        continuing
    }
}

impl OpenCanvas {
    pub(super) fn map_interactive(&self) -> bool {
        self.tool.is_none()
            && self.card_dialog.is_none()
            && self.drawing.tool.is_none()
            && self.connection.idle()
            && !self.space_pan
    }

    fn zoom_target(&self, position: Point<Pixels>) -> Option<Target> {
        if let Some(dialog) = &self.card_dialog {
            if let CardPurpose::Map(picker) = &dialog.purpose
                && picker.selected.is_some()
                && picker.preview.bounds().contains(&position)
            {
                return Some(Target::Preview);
            }
            return None;
        }
        if self.menu_open() || !self.scroll.bounds().contains(&position) {
            return None;
        }
        if self.selected.len() == 1
            && self.map_interactive()
            && self.gesture.is_none()
            && let Some(node) = self.widget_at(self.canvas_world_point(Some(position)))
            && self.selected.contains(&node.id)
            && Location::read(node).is_some()
        {
            return Some(Target::Card(node.id.clone()));
        }
        Some(Target::Board)
    }
}

impl CastleApp {
    pub(in crate::ui::canvas) fn scroll_canvas_map(
        &mut self,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = &mut self.canvas.active else {
            return false;
        };
        if event.source != ScrollSource::Pointer {
            return false;
        }
        let Some(target @ (Target::Card(_) | Target::Preview)) = active.zoom_target(event.position)
        else {
            return false;
        };
        if event.touch_phase == TouchPhase::Started {
            active.map_zoom.last_edit = None;
        }
        let step = match event.delta {
            ScrollDelta::Lines(delta) => f64::from(delta.y),
            ScrollDelta::Pixels(delta) => f64::from(f32::from(delta.y)) / 120.,
        };
        self.zoom_map(&target, step.clamp(-1., 1.), cx);
        // Even at the map's zoom limits, keep the board stationary.
        true
    }

    pub(in crate::ui::canvas) fn pinch_canvas(
        &mut self,
        position: Point<Pixels>,
        delta: f64,
        began: bool,
        ended: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = &mut self.canvas.active else {
            return false;
        };
        // Keep the initial target as the midpoint moves across card edges.
        if began || active.map_zoom.pinch.is_none() {
            active.map_zoom.pinch = match active.zoom_target(position) {
                Some(Target::Board) if active.live_widget_at(position, cx) => Some(Target::Widget),
                target => target,
            };
            // A second finger can start a pinch before UIKit cancels
            // the first finger's pan. Discard only that map's draft.
            match &active.map_zoom.pinch {
                Some(Target::Card(id))
                    if active
                        .drag
                        .as_ref()
                        .and_then(|drag| drag.map_pan_for(id))
                        .is_some() =>
                {
                    active.drag = None;
                    cx.notify();
                }
                Some(Target::Preview) => {
                    if let Some(dialog) = &mut active.card_dialog
                        && let CardPurpose::Map(picker) = &mut dialog.purpose
                        && picker.drag.take().is_some()
                    {
                        cx.notify();
                    }
                }
                _ => {}
            }
            active.map_zoom.last_edit = None;
        }
        let Some(target) = active.map_zoom.pinch.clone() else {
            return false;
        };
        match target {
            Target::Widget => active.widget_zoom(position, delta, cx),
            Target::Board => {
                if active.zoom_canvas(Some(position), active.viewport.zoom * (1. + delta)) {
                    cx.notify();
                }
            }
            _ => self.zoom_map(&target, (1. + delta).log2(), cx),
        }
        if ended && let Some(active) = &mut self.canvas.active {
            active.map_zoom = ZoomState::default();
        }
        true
    }

    fn zoom_map(&mut self, target: &Target, step: f64, cx: &mut Context<Self>) {
        if !step.is_finite() || step == 0. {
            return;
        }
        match target {
            Target::Card(id) => {
                if let Some(active) = &self.canvas.active
                    && active.drag.is_none()
                    && active.map_interactive()
                    && active.selected.len() == 1
                    && active.selected.contains(id)
                {
                    self.adjust_map(id, MapEdit::ZoomGesture(step), cx);
                }
            }
            Target::Preview => {
                if let Some(picker) = self.picker()
                    && picker.drag.is_none()
                    && let Some(place) = &mut picker.selected
                {
                    place.zoom_by(step);
                    cx.notify();
                }
            }
            Target::Board | Target::Widget => {}
        }
    }
}
