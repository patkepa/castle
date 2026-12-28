//! Strokes that are pinned to places on a page. The page says where each
//! place is on the screen, so ink follows it when the layout changes.
use super::{Eraser, Erasure, Mark, Nib, Position, Tool, Tools};
use crate::ui::canvas::{geometry::Rect, viewport::CanvasViewport};
use castle_runtime::{DrawingChange, DrawingFile, DrawingPage};
use gpui::{Bounds, ContentMask, Pixels, Point, Window, point, px};
use serde::Serialize;
use serde_json::Value;
use std::{
    cell::RefCell,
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

impl Frame {
    /// A point on the screen, in pixels from the origin.
    fn offset(&self, at: Point<Pixels>) -> Position {
        let offset = at - self.origin;
        (
            f64::from(f32::from(offset.x)),
            f64::from(f32::from(offset.y)),
        )
    }

    fn local(&self, at: Point<Pixels>) -> Position {
        let (x, y) = self.offset(at);
        (x / self.scale.0, y / self.scale.1)
    }

    /// The same place, as measured from another frame.
    fn within(&self, (x, y): Position, other: &Self) -> Position {
        let (left, top) = other.offset(self.origin);
        (
            (x * self.scale.0 + left) / other.scale.0,
            (y * self.scale.1 + top) / other.scale.1,
        )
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
        mark: Mark,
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
            Some(Tool::Draw(kind)) => Some(Draft::Draw {
                pin,
                mark: tools.mark(kind, 1., frame.local(at), nib),
                frame,
            }),
            Some(Tool::Erase) => Some(Draft::Erase {
                previous: at,
                eraser: tools.eraser(1.),
                edits: HashMap::new(),
            }),
            None => None,
        };
        self.extend(at, false, nib, frame_of);
    }

    #[cfg(any(target_os = "ios", test))]
    pub(in crate::ui) fn correct(&mut self, nib: Nib) {
        if let Some(Draft::Draw { mark, .. }) = &mut self.draft {
            mark.correct(nib);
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
                mark.extend_scaled(frame.local(at), frame.scale, last, nib);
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
    ) -> Option<Change<P>> {
        self.extend(at, true, None, frame_of);
        let step = match self.draft.take()? {
            Draft::Draw { pin, frame, mark } => {
                if !mark.complete() {
                    return None;
                }
                let bounds = frame.on_screen(scaled(&mark, frame.scale).bounds());
                let (pin, mark) = match settle(bounds) {
                    Some((pin, to)) => (pin, mark.moved(|at| frame.within(at, &to))),
                    None => (pin, mark),
                };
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
    pub(in crate::ui) fn picture(&self, shown: impl Fn(&P) -> bool) -> Picture<P> {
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
            strokes: strokes.cloned().collect(),
            draft: match &self.draft {
                Some(Draft::Draw { pin, mark, .. }) if shown(pin) => {
                    Some((pin.clone(), mark.clone()))
                }
                _ => None,
            },
        }
    }
}

pub(in crate::ui) struct Picture<P> {
    strokes: Vec<Rc<Stroke<P>>>,
    draft: Option<(P, Mark)>,
}

impl<P> Picture<P> {
    pub(in crate::ui) fn paint(&self, frame_of: impl Fn(&P) -> Option<Frame>, window: &mut Window) {
        for stroke in &self.strokes {
            let Some(frame) = frame_of(&stroke.pin) else {
                continue;
            };
            let on_screen = stroke.on_screen(frame.scale);
            let (mark, bounds) = &*on_screen;
            if frame.on_screen(*bounds).intersects(&frame.clip) {
                paint(mark, &frame, window);
            }
        }
        if let Some((pin, mark)) = &self.draft
            && let Some(frame) = frame_of(pin)
        {
            paint(&scaled(mark, frame.scale), &frame, window);
        }
    }
}

fn paint(mark: &Mark, frame: &Frame, window: &mut Window) {
    let mask = ContentMask { bounds: frame.clip };
    window.with_content_mask(Some(mask), |window| {
        mark.paint(SCREEN, frame.origin, window)
    });
}
