//! Reconcile the open editor with the project's committed copy without
//! navigating away, moving the camera or saving a received edit back.
use super::super::{cloud::live, ink::Mark};
use super::*;
use anyhow::Context as _;
use castle_runtime::LiveView;
use gpui::{Bounds, Pixels, Point, canvas, fill, point, px, size};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc, time::Instant};

mod cursor;
use cursor::Cursor;

#[derive(Default)]
struct PeerDrawing {
    cursor: Option<Cursor>,
    // Keep the parsed mark and its tessellated outline across cursor frames.
    ink: Vec<(Value, Rc<Mark>)>,
}

impl PeerDrawing {
    fn update_ink(&mut self, ink: &[Value]) {
        if self.ink.iter().map(|(value, _)| value).eq(ink) {
            return;
        }
        self.ink = ink
            .iter()
            .filter_map(|value| {
                let mark = self
                    .ink
                    .iter()
                    .find(|(old, _)| old == value)
                    .map(|(_, mark)| mark.clone())
                    .or_else(|| Mark::read(value).map(Rc::new))?;
                Some((value.clone(), mark))
            })
            .collect();
    }
}

#[derive(Default)]
pub(super) struct SyncedBoard {
    pub base: Option<JsonCanvas>,
    pub pending: bool,
    pub reading: Option<gpui::Task<()>>,
    pub pointer: Option<Point<Pixels>>,
    recent: VecDeque<(Instant, Value, usize)>,
    peers: RefCell<HashMap<String, PeerDrawing>>,
}

impl SyncedBoard {
    pub fn completed(&mut self, preview: Value, now: Instant) {
        let bytes = serde_json::to_vec(&preview).unwrap().len();
        self.recent.push_front((now, preview, bytes));
        self.recent.truncate(8);
    }

    pub fn new(document: &CanvasDocument, managed: bool) -> Self {
        Self {
            base: managed.then(|| document.data.clone()),
            ..Self::default()
        }
    }
}

impl OpenCanvas {
    fn interacting(&self, cx: &App) -> bool {
        self.gesture.is_some()
            || self.drag.is_some()
            || !self.connection.idle()
            || self.card_dialog.is_some()
            || self.has_draft(cx)
    }

    fn reconcile_board(&mut self, document: CanvasDocument) -> anyhow::Result<()> {
        if self.document.revision == document.revision {
            return Ok(());
        }
        let dirty = self.change != self.saved;
        let incoming = document.data;
        let data = if dirty {
            let merged = castle_runtime::merge_canvas(
                serde_json::to_value(self.synced.base.as_ref().context("Missing canvas revision")?)?,
                serde_json::to_value(&self.document.data)?,
                serde_json::to_value(&incoming)?,
            ).context("The same part of this canvas changed on another device. Export your edits before reloading.")?;
            let data: JsonCanvas = serde_json::from_value(merged)?;
            data.serialize()?;
            data
        } else {
            incoming.clone()
        };

        // Preserve the selection and editor for an unchanged card.
        let changed_card = self.selected.iter().any(|id| {
            self.document.data.nodes.iter().find(|node| &node.id == id)
                != data.nodes.iter().find(|node| &node.id == id)
        });
        if changed_card
            || self.selected_edge.is_some()
                && self.selected_edge()
                    != data
                        .edges
                        .iter()
                        .find(|edge| Some(&edge.id) == self.selected_edge.as_ref())
        {
            self.clear_selection();
            self.inline_text = false;
            self.details_open = false;
        }
        // Undo snapshots predate the other device's edit. Reverting to one
        // verbatim would erase their work. Keep our unsaved change undoable.
        self.undo.clear();
        self.redo.clear();
        self.typing_batch = None;
        if dirty && data != incoming {
            self.remember_version(incoming.clone());
        } else {
            self.saved = self.change;
        }
        self.synced.base = Some(incoming);
        self.document = CanvasDocument { data, ..document };
        self.drawing.restore(&self.document.data);
        self.spatial = Default::default();
        self.widget_cache.get_mut().clear();
        self.motion = Default::default();
        Ok(())
    }
}

impl CastleApp {
    pub(in crate::ui) fn showing_shared_canvas(&self, path: &str) -> bool {
        self.route == Route::Canvas
            && !self.library_chooser_visible
            && self.canvas.active.as_ref().is_some_and(|board| {
                board.local_path.is_none() && board.document.file.relative_path == path
            })
    }

    pub(in crate::ui) fn canvas_presence(&self, cx: &App) -> Option<LiveView> {
        let board = self
            .canvas
            .active
            .as_ref()
            .filter(|a| a.local_path.is_none())?;
        let mut cursor = board
            .synced
            .pointer
            .filter(|at| board.scroll.bounds().contains(at))
            .map(|at| board.canvas_world_point(Some(at)));
        let mut ink = Vec::new();
        if let Some(gestures::SurfaceGesture::Drawing(drawing::Draft::Draw { id, mark, .. })) =
            &board.gesture
        {
            cursor = Some(mark.endpoints().1);
            if mark.complete() {
                ink.push(mark.preview(id));
            }
        }
        // Keep newly completed strokes visible across pen-up until their
        // committed counterparts arrive. Erase and undo remove them at once.
        let now = cx.background_executor().now();
        let mut bytes = None;
        for (when, preview, length) in &board.synced.recent {
            if ink.len() == 8 || now.saturating_duration_since(*when) > Duration::from_secs(2) {
                break;
            }
            if board.drawing.ids.contains(preview["id"].as_str()?) {
                let used = bytes.get_or_insert_with(|| serde_json::to_vec(&ink).unwrap().len());
                *used += length + usize::from(!ink.is_empty());
                if *used > 32 * 1024 {
                    break;
                }
                ink.push(preview.clone());
            }
        }
        ink.reverse();
        Some(LiveView::Canvas {
            path: board.document.file.relative_path.clone(),
            cursor,
            ink,
        })
    }

    pub(super) fn track_canvas_pointer(
        &mut self,
        at: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(board) = &mut self.canvas.active
            && board.local_path.is_none()
        {
            board.synced.pointer = at;
            self.schedule_presence(cx);
        }
    }

    pub(super) fn canvas_peers(&self, board: &OpenCanvas, cx: &App) -> Option<gpui::AnyElement> {
        if board.local_path.is_some() {
            return None;
        }
        let mut previews = Vec::new();
        let mut cursors = Vec::new();
        let mut moving = false;
        let now = cx.background_executor().now();
        let mut drawings = board.synced.peers.borrow_mut();
        let file = &board.document.file.relative_path;
        drawings.retain(|id, _| {
            self.project_cloud.peers.iter().any(|peer| {
                peer.id == *id
                    && matches!(&peer.view, LiveView::Canvas { path, .. } if path == file)
            })
        });
        for peer in &self.project_cloud.peers {
            if let LiveView::Canvas { path, cursor, ink } = &peer.view
                && path == file
            {
                let drawing = drawings.entry(peer.id.clone()).or_default();
                drawing.update_ink(ink);
                previews.extend(drawing.ink.iter().filter_map(|(value, mark)| {
                    if board.drawing.ids.contains(value.get("id")?.as_str()?) {
                        return None;
                    }
                    Some(mark.clone())
                }));
                if let Some(&at) = cursor.as_ref() {
                    // The ink is already at the latest sample. Don't leave
                    // its label trailing behind the end of the stroke.
                    let on_tip = drawing
                        .ink
                        .last()
                        .is_some_and(|(_, mark)| mark.endpoints().1 == at);
                    let cursor = drawing.cursor.get_or_insert_with(|| Cursor::new(at, now));
                    let position =
                        cursor.sample(at, now, board.viewport.zoom, on_tip || cx.reduce_motion());
                    moving |= position != at;
                    cursors.push((position, peer.label.clone(), live::peer_color(peer)));
                } else {
                    drawing.cursor = None;
                }
            }
        }
        if previews.is_empty() && cursors.is_empty() {
            return None;
        }
        let view = board.viewport;
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    if moving {
                        window.request_animation_frame();
                    }
                    for mark in previews {
                        mark.paint(view, bounds.origin, window);
                    }
                    for ((x, y), label, color) in cursors {
                        let center = bounds.origin
                            + point(
                                px(geometry::display((x - view.x) * view.zoom)),
                                px(geometry::display((y - view.y) * view.zoom)),
                            );
                        if !bounds.contains(&center) {
                            continue;
                        }
                        for (radius, paint) in [(px(6.), CANVAS), (px(4.5), color)] {
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        center - point(radius, radius),
                                        size(radius * 2., radius * 2.),
                                    ),
                                    rgb(paint),
                                )
                                .corner_radii(radius),
                            );
                        }
                        live::paint_label(
                            &label,
                            color,
                            center + point(px(7.), px(7.)),
                            bounds,
                            window,
                            cx,
                        );
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element(),
        )
    }

    pub(in crate::ui) fn synced_canvas(&mut self, path: Option<&str>, cx: &mut Context<Self>) {
        if path.is_some_and(|p| !p.starts_with("canvas/")) {
            return;
        }
        if let Some(active) = &mut self.canvas.active
            && active.local_path.is_none()
            && path.is_none_or(|p| {
                p.strip_prefix("canvas/") == Some(&active.document.file.relative_path)
            })
        {
            active.synced.pending = true;
            // A single replacement cannot add, rename or remove files.
            // Avoid rescanning the entire folder for each new stroke.
            self.canvas.catalog_changed |= path.is_none() || self.canvas.opening;
        } else {
            self.canvas.catalog_changed = true;
        }
        cx.notify();
    }

    pub(super) fn refresh_synced_board(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.canvas.active.as_mut().filter(|a| a.synced.pending) else {
            return;
        };
        if active.saving
            || active.synced.reading.is_some()
            || active.interacting(cx)
            || self.canvas.opening
            || self.canvas.importing
        {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let path = active.document.file.relative_path.clone();
        let epoch = client.epoch();
        let focus = active.focus.clone();
        active.synced.pending = false;
        let read =
            cx.background_spawn(
                async move { client.open_canvas(path.clone()).map(|doc| (path, doc)) },
            );
        active.synced.reading = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(active) = this.canvas.active.as_mut().filter(|a| a.focus == focus) else {
                    return;
                };
                active.synced.reading = None;
                if active.saving || active.interacting(cx) || active.synced.pending {
                    active.synced.pending = true;
                    cx.notify();
                    return;
                }
                let result = result.and_then(|(path, doc)| {
                    if path == active.document.file.relative_path {
                        active.reconcile_board(doc)?;
                    }
                    Ok(())
                });
                match result {
                    Ok(()) => {
                        if let Some(file) =
                            this.canvas.files.iter_mut().find(|file| {
                                file.relative_path == active.document.file.relative_path
                            })
                        {
                            file.clone_from(&active.document.file);
                        }
                        this.refresh_canvas_web_previews(cx);
                        this.sync_canvas_task_relations(cx);
                        this.continue_after_canvas_save(cx);
                    }
                    Err(error) => {
                        active.after_save = None;
                        active.autosave = None;
                        this.canvas.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        }));
    }
}
