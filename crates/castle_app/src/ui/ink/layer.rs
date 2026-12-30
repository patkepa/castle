//! Strokes that are pinned to places on a page. The page says where each
//! place is on the screen, so ink follows it when the layout changes.
use super::{
    Edit, Eraser, Erasure, Key, Lasers, Mark, Nib, Position, Selection, Target, Tool, Tools, Trace,
};
use crate::ui::canvas::{geometry::Rect, viewport::CanvasViewport};
use castle_runtime::{DrawingChange, DrawingFile, DrawingPage};
use gpui::{Bounds, ContentMask, Pixels, Point, Window, point, px};
use serde::Serialize;
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{BuildHasher, Hasher, RandomState},
    rc::Rc,
};

pub(super) const SCREEN: CanvasViewport = CanvasViewport {
    x: 0.,
    y: 0.,
    zoom: 1.,
};

/// Where a place is on the screen. Its strokes are measured from `origin`,
/// in units `scale` pixels wide and high, and show only within `clip`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct Frame {
    pub(in crate::ui) origin: Point<Pixels>,
    pub(in crate::ui) scale: (f64, f64),
    pub(in crate::ui) clip: Bounds<Pixels>,
}

fn screen(at: Point<Pixels>) -> Position {
    (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)))
}

impl Frame {
    /// A point on the screen, in pixels from the origin.
    fn offset(&self, at: Point<Pixels>) -> Position {
        let offset = at - self.origin;
        (
            f64::from(f32::from(offset.x)),
            f64::from(f32::from(offset.y)),
        )
    }

    fn store(&self, mark: &Mark) -> Mark {
        let (x, y) = screen(self.origin);
        mark.moved(|(u, v)| ((u - x) / self.scale.0, (v - y) / self.scale.1))
    }

    fn project(&self, mark: &Mark) -> Mark {
        let (x, y) = screen(self.origin);
        mark.mapped(|(u, v)| (x + u * self.scale.0, y + v * self.scale.1))
    }

    fn translate(&self, scaled_bounds: Rect) -> Rect {
        let (x, y) = screen(self.origin);
        scaled_bounds.translated(x.round() as i64, y.round() as i64)
    }

    /// Pixels from the origin as they are on the screen.
    fn on_screen(&self, rect: Rect) -> Bounds<Pixels> {
        let corner = |x: i64, y: i64| self.origin + point(px(x as f32), px(y as f32));
        Bounds::from_corners(
            corner(rect.x, rect.y),
            corner(rect.x + rect.width, rect.y + rect.height),
        )
    }
}

/// A stroke in pixels with its bounds, and the scale it was made for.
type OnScreen = ((f64, f64), Rc<(Mark, Rect)>);

pub(in crate::ui) struct Stroke<P> {
    id: String,
    pub(in crate::ui) pin: P,
    mark: Mark,
    /// As it was in the file, with anything a newer Castle added.
    value: Value,
    on_screen: RefCell<Option<OnScreen>>,
}

fn scaled(mark: &Mark, (x, y): (f64, f64)) -> Mark {
    mark.mapped(|point| (point.0 * x, point.1 * y))
}

/// Several devices add strokes to one file, so an ID has to be unique
/// without asking anyone.
fn new_id() -> String {
    let random = || RandomState::new().build_hasher().finish();
    format!("ink-{:016x}{:016x}", random(), random())
}

impl<P> Stroke<P> {
    fn new(pin: P, mark: Mark) -> Self {
        let id = new_id();
        Self {
            value: mark.write(&id),
            id,
            pin,
            mark,
            on_screen: RefCell::default(),
        }
    }

    /// `None` for what this version cannot draw. It stays in the file.
    fn read(value: &Value, pin: impl Fn(&Value) -> Option<P>) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str().filter(|id| !id.is_empty())?.to_owned(),
            pin: pin(&value["pin"])?,
            mark: Mark::read(value)?,
            value: value.clone(),
            on_screen: RefCell::default(),
        })
    }

    /// As it goes into the file, where `pin` is what it belongs to.
    fn value(&self, pin: Value) -> Value {
        let mut value = self.value.clone();
        value["pin"] = pin;
        value
    }

    /// The stroke in pixels from its frame's origin, with its bounds.
    fn on_screen(&self, scale: (f64, f64)) -> Rc<(Mark, Rect)> {
        if let Some((previous, mark)) = &*self.on_screen.borrow()
            && *previous == scale
        {
            return mark.clone();
        }
        let mark = scaled(&self.mark, scale);
        let bounds = mark.bounds();
        let mark = Rc::new((mark, bounds));
        self.on_screen.replace(Some((scale, mark.clone())));
        mark
    }
}

enum Draft<P> {
    Draw {
        pin: P,
        /// Where the pin was last seen, should it leave the screen.
        frame: Frame,
        mark: Box<Trace>,
    },
    Erase {
        previous: Point<Pixels>,
        eraser: Eraser,
        edits: HashMap<String, Option<Rc<Stroke<P>>>>,
    },
}

struct Step<P> {
    before: Vec<Rc<Stroke<P>>>,
    after: Vec<Rc<Stroke<P>>>,
}

/// Strokes that a step added to the page and took from it.
pub(in crate::ui) struct Change<P> {
    put: Vec<Rc<Stroke<P>>>,
    remove: Vec<Rc<Stroke<P>>>,
}

impl<P: Serialize> Change<P> {
    /// The change to each file, given the page that a pin belongs to.
    pub(in crate::ui) fn by_page(
        self,
        page: impl Fn(&P) -> DrawingPage,
    ) -> Vec<(DrawingPage, DrawingChange)> {
        let mut pages: Vec<(DrawingPage, DrawingChange)> = Vec::new();
        let strokes = self.put.into_iter().map(|stroke| (stroke, true));
        for (stroke, put) in strokes.chain(self.remove.into_iter().map(|stroke| (stroke, false))) {
            let page = page(&stroke.pin);
            let index = pages
                .iter()
                .position(|(other, _)| *other == page)
                .unwrap_or_else(|| {
                    pages.push((page, DrawingChange::default()));
                    pages.len() - 1
                });
            let change = &mut pages[index].1;
            if put {
                let pin = serde_json::to_value(&stroke.pin).unwrap_or_default();
                change.put.push(stroke.value(pin));
            } else {
                change.remove.push(stroke.id.clone());
            }
        }
        pages
    }
}

pub(in crate::ui) struct Layer<P> {
    strokes: Vec<Rc<Stroke<P>>>,
    draft: Option<Draft<P>>,
    undo: Vec<Step<P>>,
    redo: Vec<Step<P>>,
}

impl<P> Default for Layer<P> {
    fn default() -> Self {
        Self {
            strokes: Vec::new(),
            draft: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl<P: Clone> Layer<P> {
    /// Replaces the strokes of one file, which are those that `belongs` tells.
    /// `pin` reads what a stroke in it belongs to. Returns the strokes that
    /// could be read, by ID.
    pub(in crate::ui) fn load(
        &mut self,
        belongs: impl Fn(&P) -> bool,
        file: &DrawingFile,
        pin: impl Fn(&Value) -> Option<P>,
    ) -> HashMap<String, Value> {
        self.strokes.retain(|stroke| !belongs(&stroke.pin));
        self.merge(file, &HashMap::new(), |value| pin(value).filter(&belongs))
    }

    /// Takes over what changed in a file since it held the `known` strokes,
    /// and keeps what was drawn, moved or erased here in the meantime.
    pub(in crate::ui) fn merge(
        &mut self,
        file: &DrawingFile,
        known: &HashMap<String, Value>,
        pin: impl Fn(&Value) -> Option<P>,
    ) -> HashMap<String, Value> {
        let theirs = file.strokes.iter();
        let theirs = theirs.filter_map(|value| Stroke::read(value, &pin));
        let mut theirs: Vec<_> = theirs.map(Rc::new).collect();
        let read = theirs.iter();
        let read = read.map(|stroke| (stroke.id.clone(), stroke.value.clone()));
        let read: HashMap<_, _> = read.collect();
        theirs.retain(|it| self.holds(&it.id) || !known.contains_key(&it.id));
        self.strokes.retain(|ours| {
            let before = known.get(&ours.id);
            match read.get(&ours.id) {
                Some(now) => before == Some(now),
                None => before.is_none(),
            }
        });
        theirs.retain(|it| !self.holds(&it.id));
        self.strokes.extend(theirs);
        read
    }

    pub(in crate::ui) fn any(&self, matches: impl Fn(&P) -> bool) -> bool {
        self.strokes.iter().any(|stroke| matches(&stroke.pin))
    }

    pub(in crate::ui) fn holds(&self, id: &str) -> bool {
        self.strokes.iter().any(|stroke| stroke.id == id)
    }

    /// Every stroke as it goes into the file, by ID.
    pub(in crate::ui) fn values(&self, pin: impl Fn(&P) -> Value) -> Vec<(String, Value)> {
        let strokes = self.strokes.iter();
        strokes
            .map(|stroke| (stroke.id.clone(), stroke.value(pin(&stroke.pin))))
            .collect()
    }

    pub(in crate::ui) fn is_drawing(&self) -> bool {
        self.draft.is_some()
    }

    /// Starts a stroke at a pin, or a sweep of the eraser.
    pub(in crate::ui) fn begin(
        &mut self,
        tools: &Tools,
        at: Point<Pixels>,
        nib: Option<Nib>,
        (pin, frame): (P, Frame),
        frame_of: impl Fn(&P) -> Option<Frame>,
    ) {
        self.draft = match tools.tool {
            Some(Tool::Erase) => Some(Draft::Erase {
                previous: at,
                eraser: tools.eraser(1.),
                edits: HashMap::new(),
            }),
            Some(_) => Some(Draft::Draw {
                pin,
                frame,
                mark: Box::new(tools.trace(screen(at), 1., nib)),
            }),
            None => None,
        };
        self.extend(at, false, nib, frame_of);
    }

    #[cfg(any(target_os = "ios", test))]
    pub(in crate::ui) fn correct(&mut self, nib: Nib) {
        if let Some(Draft::Draw { mark, .. }) = &mut self.draft {
            mark.mark.correct(nib);
        }
    }

    pub(in crate::ui) fn extend(
        &mut self,
        at: Point<Pixels>,
        last: bool,
        nib: Option<Nib>,
        frame_of: impl Fn(&P) -> Option<Frame>,
    ) {
        match &mut self.draft {
            Some(Draft::Draw { pin, frame, mark }) => {
                *frame = frame_of(pin).unwrap_or(*frame);
                mark.extend(screen(at), last, nib);
            }
            Some(Draft::Erase {
                previous,
                eraser,
                edits,
            }) => {
                for original in &self.strokes {
                    let Some(stroke) = edits
                        .get(&original.id)
                        .map_or(Some(original), Option::as_ref)
                    else {
                        continue;
                    };
                    let Some(frame) = frame_of(&stroke.pin) else {
                        continue;
                    };
                    if !frame.clip.contains(previous) && !frame.clip.contains(&at) {
                        continue;
                    }
                    let (from, to) = (frame.offset(*previous), frame.offset(at));
                    let screen = stroke.on_screen(frame.scale);
                    let sweep =
                        Rect::around(from, eraser.radius).union(Rect::around(to, eraser.radius));
                    if !screen.1.intersects(sweep) {
                        continue;
                    }
                    let edit = match screen.0.erase(from, to, *eraser) {
                        Erasure::Miss => continue,
                        Erasure::All => None,
                        Erasure::Cut(mark) => {
                            let mark = scaled(&mark, (1. / frame.scale.0, 1. / frame.scale.1));
                            let mut value = original.value.clone();
                            mark.write_cut(&mut value);
                            Some(Rc::new(Stroke {
                                id: original.id.clone(),
                                pin: original.pin.clone(),
                                mark,
                                value,
                                on_screen: RefCell::default(),
                            }))
                        }
                    };
                    edits.insert(original.id.clone(), edit);
                }
                *previous = at;
            }
            None => {}
        }
    }

    /// Ends the stroke or the sweep and tells what it changed. `settle` can
    /// pin the stroke elsewhere, now that it is clear where it is.
    pub(in crate::ui) fn finish(
        &mut self,
        at: Point<Pixels>,
        frame_of: impl Fn(&P) -> Option<Frame>,
        settle: impl FnOnce(Bounds<Pixels>) -> Option<(P, Frame)>,
        tools: &mut Tools,
    ) -> Option<Change<P>> {
        self.extend(at, true, None, &frame_of);
        let step = match self.draft.take()? {
            Draft::Draw { pin, frame, mark } => {
                if mark.tool == Tool::Laser {
                    return None;
                }
                if mark.editing() {
                    let search = mark.search_area();
                    let tap = mark.short() || matches!(mark.tool, Tool::Pick | Tool::Fill);
                    let targets = self
                        .strokes
                        .iter()
                        .filter_map(|s| {
                            let search = search?;
                            let frame = frame_of(&s.pin)?;
                            if tap && !frame.clip.contains(&at) {
                                return None;
                            }
                            let screen = s.on_screen(frame.scale);
                            if !frame.translate(screen.1).intersects(search)
                                || !frame.on_screen(screen.1).intersects(&frame.clip)
                            {
                                return None;
                            }
                            Some(Target {
                                key: Key::Page(s.id.clone()),
                                mark: frame.project(&s.mark),
                            })
                        })
                        .collect();
                    let edit = tools.select_edit(&mark, targets, 1.)?;
                    return self.edit(tools, edit, frame_of);
                }
                if !mark.complete() || matches!(mark.tool, Tool::Shape(_)) && !mark.usable_shape() {
                    return None;
                }
                let bounds = mark.bounds();
                let bounds = Bounds::from_corners(
                    point(px(bounds.x as f32), px(bounds.y as f32)),
                    point(
                        px((bounds.x + bounds.width) as f32),
                        px((bounds.y + bounds.height) as f32),
                    ),
                );
                let (pin, frame) = settle(bounds).unwrap_or((pin, frame));
                let mark = frame.store(&mark);
                if !mark.complete() {
                    return None;
                }
                Step {
                    before: Vec::new(),
                    after: vec![Rc::new(Stroke::new(pin, mark))],
                }
            }
            Draft::Erase { mut edits, .. } => {
                if edits.is_empty() {
                    return None;
                }
                let mut step = Step {
                    before: Vec::new(),
                    after: Vec::new(),
                };
                for stroke in &self.strokes {
                    if let Some(edit) = edits.remove(&stroke.id) {
                        step.before.push(stroke.clone());
                        step.after.extend(edit);
                    }
                }
                step
            }
        };
        self.record(step)
    }

    pub(in crate::ui) fn take_trace(&mut self, at: Point<Pixels>) -> Option<Trace> {
        let Draft::Draw { mut mark, .. } = self.draft.take()? else {
            return None;
        };
        mark.extend(screen(at), true, None);
        Some(*mark)
    }

    pub(in crate::ui) fn release_laser(
        &mut self,
        at: Point<Pixels>,
        tools: &Tools,
        cx: &gpui::App,
    ) {
        if let Some(trace) = self.take_trace(at) {
            tools
                .lasers
                .release(Rc::new(trace.mark), cx.background_executor().now());
        }
    }

    pub(in crate::ui) fn add_group(&mut self, strokes: Vec<(P, Mark)>) -> Option<Change<P>> {
        let after = strokes
            .into_iter()
            .map(|(pin, mark)| Rc::new(Stroke::new(pin, mark)))
            .collect();
        self.record(Step {
            before: Vec::new(),
            after,
        })
    }

    pub(in crate::ui) fn edit(
        &mut self,
        tools: &mut Tools,
        edit: Edit,
        frame_of: impl Fn(&P) -> Option<Frame>,
    ) -> Option<Change<P>> {
        let mut step = Step {
            before: Vec::new(),
            after: Vec::new(),
        };
        let mut targets = Vec::new();
        for stroke in &self.strokes {
            if !tools.selection.keys.contains(&Key::Page(stroke.id.clone())) {
                continue;
            }
            let Some(frame) = frame_of(&stroke.pin) else {
                continue;
            };
            let copy = matches!(edit, Edit::Duplicate);
            if matches!(edit, Edit::Delete) {
                step.before.push(stroke.clone());
                continue;
            }
            let screen = frame
                .project(&stroke.mark)
                .edited(&edit, tools.edit_center(), 1.);
            let mark = if edit.transforms() {
                frame.store(&screen)
            } else {
                stroke.mark.edited(&edit, tools.edit_center(), 1.)
            };
            if !mark.complete() {
                continue;
            }
            let id = if copy { new_id() } else { stroke.id.clone() };
            let mut value = stroke.value.clone();
            mark.replace(&mut value, &id);
            targets.push(Target {
                key: Key::Page(id.clone()),
                mark: screen,
            });
            if value == stroke.value {
                continue;
            }
            if !copy {
                step.before.push(stroke.clone());
            }
            step.after.push(Rc::new(Stroke {
                id,
                pin: stroke.pin.clone(),
                mark,
                value,
                on_screen: RefCell::default(),
            }));
        }
        tools.edited(&targets);
        self.record(step)
    }

    fn record(&mut self, step: Step<P>) -> Option<Change<P>> {
        if step.before.is_empty() && step.after.is_empty() {
            return None;
        }
        let change = self.apply(&step, true);
        self.undo.push(step);
        self.redo.clear();
        Some(change)
    }

    /// Drops an unfinished stroke.
    pub(in crate::ui) fn cancel(&mut self) -> bool {
        self.draft.take().is_some()
    }

    fn apply(&mut self, step: &Step<P>, forward: bool) -> Change<P> {
        let (before, after) = if forward {
            (&step.before, &step.after)
        } else {
            (&step.after, &step.before)
        };
        let mut replacements: HashMap<_, _> = after.iter().map(|s| (&s.id, s)).collect();
        let remove: Vec<_> = before
            .iter()
            .filter(|s| !replacements.contains_key(&s.id))
            .cloned()
            .collect();
        // A cut replaces its original stroke in place, keeping the paint order.
        self.strokes.retain_mut(|old| {
            if let Some(new) = replacements.remove(&old.id) {
                *old = new.clone();
                true
            } else {
                !remove.iter().any(|s| s.id == old.id)
            }
        });
        self.strokes.extend(
            after
                .iter()
                .filter(|s| replacements.contains_key(&s.id))
                .cloned(),
        );
        Change {
            put: after.clone(),
            remove,
        }
    }

    pub(in crate::ui) fn step(&mut self, forward: bool) -> Option<Change<P>> {
        let from = if forward {
            &mut self.redo
        } else {
            &mut self.undo
        };
        let step = from.pop()?;
        let change = self.apply(&step, forward);
        let to = if forward {
            &mut self.undo
        } else {
            &mut self.redo
        };
        to.push(step);
        Some(change)
    }

    /// Undo stops here.
    pub(in crate::ui) fn forget_steps(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// What to paint of the strokes whose pins are shown.
    pub(in crate::ui) fn picture(&self, tools: &Tools, shown: impl Fn(&P) -> bool) -> Picture<P> {
        let edits = match &self.draft {
            Some(Draft::Erase { edits, .. }) => Some(edits),
            _ => None,
        };
        let strokes = self
            .strokes
            .iter()
            .filter(|stroke| shown(&stroke.pin))
            .filter_map(|stroke| {
                edits
                    .and_then(|items| items.get(&stroke.id))
                    .map_or(Some(stroke), Option::as_ref)
            });
        Picture {
            lasers: tools.lasers.clone(),
            selected: tools.selection.bounds.clone(),
            strokes: strokes
                .map(|stroke| {
                    let keys = &tools.selection.keys;
                    let selected = !keys.is_empty() && keys.contains(&Key::Page(stroke.id.clone()));
                    (stroke.clone(), selected)
                })
                .collect(),
            draft: match &self.draft {
                Some(Draft::Draw { pin, mark, .. }) if shown(pin) => {
                    Some((pin.clone(), mark.tool, mark.preview_mark(&tools.selection)))
                }
                _ => None,
            },
        }
    }
}

pub(in crate::ui) struct Picture<P> {
    strokes: Vec<(Rc<Stroke<P>>, bool)>,
    draft: Option<(P, Tool, Mark)>,
    selected: Rc<Cell<Option<Rect>>>,
    lasers: Lasers,
}

impl<P> Picture<P> {
    pub(in crate::ui) fn paint(
        &self,
        frame_of: impl Fn(&P) -> Option<Frame>,
        window: &mut Window,
        cx: &gpui::App,
    ) {
        let mut selection = None;
        for (stroke, selected) in &self.strokes {
            let Some(frame) = frame_of(&stroke.pin) else {
                continue;
            };
            let on_screen = stroke.on_screen(frame.scale);
            let (mark, bounds) = &*on_screen;
            if frame.on_screen(*bounds).intersects(&frame.clip) {
                paint(mark, &frame, window);
                if *selected {
                    let rect = frame.translate(*bounds);
                    selection = Some(selection.map_or(rect, |s| Rect::union(s, rect)));
                }
            }
        }
        let origin = Point::default();
        self.lasers.paint(SCREEN, origin, window, cx);
        self.selected.set(selection);
        if let Some(selected) = selection {
            Selection::paint(selected, SCREEN, origin, window);
        }
        if let Some((pin, tool, mark)) = &self.draft
            && let Some(frame) = frame_of(pin)
        {
            window.with_content_mask(Some(ContentMask { bounds: frame.clip }), |window| {
                if *tool == Tool::Laser {
                    mark.paint_laser(SCREEN, origin, window);
                } else {
                    mark.paint(SCREEN, origin, window);
                }
            });
        }
    }
}

fn paint(mark: &Mark, frame: &Frame, window: &mut Window) {
    let mask = ContentMask { bounds: frame.clip };
    window.with_content_mask(Some(mask), |window| {
        mark.paint(SCREEN, frame.origin, window)
    });
}
