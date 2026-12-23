//! Optional content inside the common card frame. Keep definitions stateless.
//! Only the active card owns a live instance. Never load code from documents.
mod form;
mod map;
mod package;
mod picker;
mod registry;
mod resolve;

pub(super) use form::Form;
pub(super) use picker::Picker;
pub(super) use registry::tools;
pub(super) use resolve::{Resolved, resolve};

use super::{
    CanvasNode, CanvasNodeKind, CastleApp, OpenCanvas, PlacementTool, connections::Source,
    geometry::Rect,
};
use crate::{theme::*, ui::icons::icon};
use anyhow::{Context as _, Result};
use castle_runtime::{AppSnapshot, CanvasMediaKind};
use gpui::{
    App, Context, Div, MouseButton, Pixels, Point, SharedString, Window, div, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use registry::InsertSpec;
use serde_json::Value;

pub(super) fn action(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .ghost()
        .small()
        .accessibility_label(label.clone())
        .label(label)
}

pub(super) trait BodyDrag: std::any::Any {
    fn update(&mut self, dx: f32, dy: f32);
    fn finish(self: Box<Self>, app: &mut CastleApp, id: &str, cx: &mut Context<CastleApp>);
}

pub(super) fn start_drag(
    active: &OpenCanvas,
    node: &CanvasNode,
    point: Point<Pixels>,
) -> Option<Box<dyn BodyDrag>> {
    match resolve(node, None) {
        Resolved::Media(CanvasMediaKind::Model) => super::model::orbit_start(active, node, point),
        _ => None,
    }
}

pub(super) trait Widget: Sync {
    fn id(&'static self) -> &'static str;
    fn version(&self) -> u32 {
        1
    }
    fn spec(&'static self) -> InsertSpec;
    fn initial(&self) -> Value;
    fn validate(&self, data: &Value) -> Result<()>;
    fn matches(&self, _data: &Value, _query: &str) -> bool {
        false
    }
    fn preview(&self, data: &Value, zoom: f32) -> Div;
    fn mount(
        &'static self,
        node_id: &str,
        data: &Value,
        app: &CastleApp,
        cx: &mut Context<CastleApp>,
    ) -> Box<dyn Instance>;
}

pub(super) trait Instance {
    fn render(&self, node: &CanvasNode, cx: &mut Context<CastleApp>) -> Div;
    fn refresh(&self, _data: &Value, _cx: &mut Context<CastleApp>) {}
    fn contains(&self, _point: Point<Pixels>, _cx: &App) -> bool {
        false
    }
    #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
    fn magnify(&self, _point: Point<Pixels>, _delta: f64, _cx: &mut Context<CastleApp>) {}
    #[cfg(all(target_os = "ios", not(test)))]
    fn pan(&self, _delta: Point<Pixels>, _cx: &mut Context<CastleApp>) {}
    fn cancel(&self, _cx: &mut Context<CastleApp>) -> bool {
        false
    }
}

pub(super) struct Live {
    pub(super) id: String,
    view: Box<dyn Instance>,
    def: &'static dyn Widget,
    focus: gpui::FocusHandle,
}

impl OpenCanvas {
    pub(super) fn resolve_card<'a>(
        &self,
        node: &CanvasNode,
        library: &'a AppSnapshot,
    ) -> Resolved<'a> {
        if !node.has_element() {
            return resolve(node, Some(library));
        }
        let mut cache = self.widget_cache.borrow_mut();
        *cache
            .entry(node.id.clone())
            .or_insert_with(|| resolve(node, None))
    }

    /// Ordinary selection fit leaves a wide margin. For interaction, preserve
    /// space for controls even on a narrow board without resizing the node.
    fn frame_widget(&mut self, rect: Rect) {
        let room = self.scroll.bounds().size;
        let (w, h) = (
            f64::from(f32::from(room.width)),
            f64::from(f32::from(room.height)),
        );
        if w <= 0. || h <= 0. {
            return;
        }
        let (width, height) = (rect.width as f64, rect.height as f64);
        let zoom = self.viewport.zoom;
        let left = (rect.x as f64 - self.viewport.x) * zoom;
        let top = (rect.y as f64 - self.viewport.y) * zoom;
        if width * zoom >= 285.
            && height * zoom >= 175.
            && left >= 0.
            && top >= 0.
            && left + width * zoom <= w
            && top + height * zoom <= h
        {
            return;
        }
        let zoom = ((w - 24.).max(40.) / width)
            .min((h - 160.).max(40.) / height)
            .clamp(0.00001, 2.);
        self.viewport.zoom = zoom;
        self.viewport.x = rect.x as f64 + (width - w / zoom) / 2.;
        self.viewport.y = rect.y as f64 + (height - h / zoom) / 2.;
        self.min_zoom = self.min_zoom.min(zoom);
    }

    pub(super) fn cancel_widget_gesture(&self, cx: &mut Context<CastleApp>) {
        if let Some(live) = &self.live {
            live.view.cancel(cx);
        }
    }

    /// A suspended card retains its portable data and any inspector draft.
    /// Drop the live entity once it is fully outside the viewport.
    pub(super) fn suspend_offscreen_widget(&self, window: &Window, cx: &mut Context<CastleApp>) {
        let Some(live) = &self.live else { return };
        if self.form.is_some()
            || self.drag.is_some()
            || self
                .selected_node()
                .is_some_and(|node| self.visible_rect(self.rect_for(node)))
        {
            return;
        }
        let instance = live.focus.clone();
        cx.defer_in(window, move |app, window, cx| {
            if let Some(active) = &mut app.canvas.active
                && active.live.as_ref().is_some_and(|v| v.focus == instance)
                && active.form.is_none()
                && active.drag.is_none()
                && !active
                    .selected_node()
                    .is_some_and(|n| active.visible_rect(active.rect_for(n)))
            {
                if instance.contains_focused(window, cx) {
                    active.focus.focus(window, cx);
                }
                active.live = None;
                cx.notify();
            }
        });
    }

    pub(super) fn widget_at(&self, point: Point<Pixels>, cx: &App) -> bool {
        if self.space_pan
            || self.drag.is_some()
            || self.gesture.is_some()
            || !matches!(self.connection, super::connections::Connection::Idle)
            || self.tool.is_some()
            || self.menu_open()
            || self.card_dialog.is_some()
        {
            return false;
        }
        let Some(live) = &self.live else { return false };
        if !live.view.contains(point, cx) {
            return false;
        }
        let (x, y) = self.canvas_world_point(Some(point));
        self.document
            .data
            .nodes
            .iter()
            .rev()
            .find(|n| {
                let r = self.rect_for(n);
                n.kind != CanvasNodeKind::Group
                    && (r.x as f64..=(r.x + r.width) as f64).contains(&x)
                    && (r.y as f64..=(r.y + r.height) as f64).contains(&y)
            })
            .is_some_and(|n| n.id == live.id)
    }

    #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
    pub(super) fn widget_zoom(
        &self,
        point: Point<Pixels>,
        delta: f64,
        cx: &mut Context<CastleApp>,
    ) {
        if let Some(live) = &self.live {
            live.view.magnify(point, delta, cx);
        }
    }
    #[cfg(all(target_os = "ios", not(test)))]
    pub(super) fn widget_pan(&self, delta: Point<Pixels>, cx: &mut Context<CastleApp>) {
        if let Some(live) = &self.live {
            live.view.pan(delta, cx);
        }
    }
}

impl CastleApp {
    /// A node and its optional edge are a single user edit. Validate the
    /// candidate before publishing, so a failed insert never clears redo.
    pub(super) fn commit_insert(
        &mut self,
        node: CanvasNode,
        source: Option<Source>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = &mut self.canvas.active else {
            return false;
        };
        let id = node.id.clone();
        let data = &active.document.data;
        if source
            .as_ref()
            .is_some_and(|s| !data.nodes.iter().any(|n| n.id == s.id))
        {
            return false;
        }
        let previous = data.clone();
        active.document.data.nodes.push(node);
        if let Some(source) = source {
            active.append_connection(source, &id, None);
        }
        if let Err(e) = active.validate_edit(previous) {
            self.canvas.error = Some(e.to_string());
            cx.notify();
            return false;
        }
        self.canvas.error = None;
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
        true
    }

    pub(super) fn commit_card(&mut self, node: CanvasNode, cx: &mut Context<Self>) -> Result<()> {
        let active = self.canvas.active.as_mut().context("Board closed")?;
        let index = active
            .document
            .data
            .nodes
            .iter()
            .position(|n| n.id == node.id)
            .context("Card removed")?;
        if active.document.data.nodes[index] == node {
            return Ok(());
        }
        let previous = active.document.data.clone();
        active.document.data.nodes[index] = node;
        active.validate_edit(previous)?;
        self.canvas.error = None;
        self.change_canvas(cx);
        Ok(())
    }

    pub(super) fn insert_widget(
        &mut self,
        kind: &str,
        bounds: Rect,
        source: Option<Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(def) = registry::widget(kind) else {
            return;
        };
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let id = active.unique_id("node");
        let mut node = CanvasNode {
            id: id.clone(),
            kind: CanvasNodeKind::Text,
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            properties: Default::default(),
        };
        node.set_text("text", def.spec().label);
        let data = def.initial();
        if let Err(error) = def
            .validate(&data)
            .and_then(|_| node.attach_element(kind, def.version(), data))
        {
            self.canvas.error = Some(error.to_string());
            cx.notify();
            return;
        }
        if self.commit_insert(node, source, cx) {
            self.start_widget(&id, window, cx);
        }
    }

    pub(super) fn start_widget(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        self.select_canvas_node(id, cx);
        let Some(active) = &self.canvas.active else {
            return;
        };
        let Some(node) = active.selected_node().filter(|n| n.id == id) else {
            return;
        };
        let Resolved::Widget(def) = resolve(node, None) else {
            return;
        };
        let data = node.element().unwrap().unwrap().data;
        let view = def.mount(id, data, self, cx);
        let bounds = Rect::from(node);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let active = self.canvas.active.as_mut().unwrap();
        active.cancel_gesture();
        active.live = Some(Live {
            id: id.to_owned(),
            view,
            def,
            focus,
        });
        active.frame_widget(bounds);
        cx.notify();
    }

    fn edit_widget(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut Value) -> Result<()>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let active = self.canvas.active.as_ref().context("Board closed")?;
        let live = active
            .live
            .as_ref()
            .filter(|live| live.id == id)
            .context("Widget closed")?;
        let mut node = active
            .selected_node()
            .filter(|n| n.id == id)
            .context("Selection changed")?
            .clone();
        let def = live.def;
        node.edit_element(def.id(), def.version(), |candidate| {
            edit(candidate)?;
            def.validate(candidate)
        })?;
        self.commit_card(node, cx)?;
        if let Some(active) = &self.canvas.active
            && let Some(live) = &active.live
            && let Some(node) = active.selected_node()
            && let Some(element) = node.element()?
        {
            live.view.refresh(element.data, cx);
        }
        Ok(())
    }

    pub(super) fn cancel_widget_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = &mut self.canvas.active else {
            return false;
        };
        if active.picker.take().is_some() {
            active.focus.focus(window, cx);
        } else if active.form.take().is_some() {
            if let Some(live) = &active.live {
                live.focus.focus(window, cx);
            }
        } else if let Some(live) = &active.live {
            if active.drag.is_none() && !live.view.cancel(cx) {
                active.live = None;
                active.focus.focus(window, cx);
            }
            active.drag = None;
            active.gesture = None;
            active.connection = Default::default();
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn widget_body(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        resolved: Resolved<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = active.viewport.zoom as f32;
        let mut body = div().flex().flex_col().size_full().overflow_hidden();
        let caption = node.text("text").unwrap_or_default().to_owned();
        let def = match resolved {
            Resolved::Widget(def) => def,
            Resolved::Unavailable(reason) => {
                return body
                    .p_3()
                    .gap_1()
                    .child(div().truncate().child(caption))
                    .child(div().text_xs().text_color(rgb(MUTED)).child(reason));
            }
            _ => return body,
        };
        let live = active.live.as_ref().filter(|v| v.id == node.id);
        let id = node.id.clone();
        let rect = active.rect_for(node);
        let compact = rect.width as f32 * zoom < 155. || rect.height as f32 * zoom < 90.;
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(if live.is_some() {
                38.
            } else {
                (38. * zoom).min(42.)
            }))
            .bg(rgb(NAV))
            .child(icon(def.spec().icon, 16, ACCENT_HOVER))
            .child(div().flex_1().min_w_0().truncate().text_sm().child(caption))
            .when(
                (!compact || live.is_some())
                    && active.tool.is_none()
                    && !active.connection.picking(),
                |bar| {
                    let interacting = live.is_some();
                    let label = if interacting { "Done" } else { "Interact" };
                    bar.child(
                        div()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                action(SharedString::from(format!("widget-{id}")), label).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if interacting {
                                            if let Some(active) = &mut this.canvas.active {
                                                active.live = None;
                                                active.focus.focus(window, cx);
                                                cx.notify();
                                            }
                                        } else {
                                            this.start_widget(&id, window, cx);
                                        }
                                    }),
                                ),
                            ),
                    )
                },
            );
        body = body.child(header);
        if let Some(live) = live {
            body.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    // Keep the resize handles clear of the widget's controls.
                    .mb(px(14.))
                    .overflow_hidden()
                    .id("widget-body")
                    .track_focus(&live.focus)
                    .when(
                        !active.space_pan && active.tool.is_none() && !active.connection.picking(),
                        |inner| {
                            inner
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(|_, _, cx| cx.stop_propagation())
                        },
                    )
                    .child(live.view.render(node, cx))
                    .when(active.space_pan || active.connection.picking(), |inner| {
                        inner.child(div().absolute().inset_0().occlude())
                    }),
            )
        } else if !compact {
            body.child(def.preview(node.element().unwrap().unwrap().data, zoom))
        } else {
            body
        }
    }
}
