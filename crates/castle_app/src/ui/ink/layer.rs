//! Strokes that are pinned to places on a page. The page says where each
//! place is on the screen, so ink follows it when the layout changes.
use super::{ERASER_RADIUS, Mark, Position, Tool, Tools};
use crate::ui::canvas::{geometry::Rect, viewport::CanvasViewport};
use castle_runtime::{DrawingChange, DrawingFile, DrawingPage};
use gpui::{Bounds, ContentMask, Pixels, Point, Window, point, px};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::HashSet,
    hash::{BuildHasher, Hasher, RandomState},
    rc::Rc,
};

const SCREEN: CanvasViewport = CanvasViewport {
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
}

pub(in crate::ui) trait Pin:
    Clone + PartialEq + Serialize + DeserializeOwned
{
}
impl<P: Clone + PartialEq + Serialize + DeserializeOwned> Pin for P {}

pub(in crate::ui) struct Stroke<P> {
    id: String,
    pub(in crate::ui) pin: P,
    mark: Mark,
    /// As it is in the file, with anything a newer Castle added.
    value: Value,
    on_screen: RefCell<Option<((f64, f64), Rc<(Mark, Rect)>)>>,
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

impl<P: Pin> Stroke<P> {
    fn new(pin: P, mark: Mark) -> Self {
        let id = new_id();
        let mut value = mark.write(&id);
        value["pin"] = serde_json::to_value(&pin).unwrap_or_default();
        Self {
            id,
            pin,
            mark,
            value,
            on_screen: RefCell::default(),
        }
    }

    /// `None` for what this version cannot draw. It stays in the file.
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str().filter(|id| !id.is_empty())?.to_owned(),
            pin: P::deserialize(&value["pin"]).ok()?,
            mark: Mark::read(value)?,
            value: value.clone(),
            on_screen: RefCell::default(),
        })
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
        removed: HashSet<String>,
    },
}

enum Step<P> {
    Drew(Rc<Stroke<P>>),
    Erased(Vec<Rc<Stroke<P>>>),
}

/// Strokes that a step added to the page and took from it.
pub(in crate::ui) struct Change<P> {
    put: Vec<Rc<Stroke<P>>>,
    remove: Vec<Rc<Stroke<P>>>,
}

impl<P: Pin> Change<P> {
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
                change.put.push(stroke.value.clone());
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

impl<P: Pin> Layer<P> {
    /// Replaces the strokes of one file, which are those that `belongs` tells.
    pub(in crate::ui) fn load(&mut self, belongs: impl Fn(&P) -> bool, file: &DrawingFile) {
        self.strokes.retain(|stroke| !belongs(&stroke.pin));
        let strokes = file.strokes.iter().filter_map(Stroke::read);
        self.strokes
            .extend(strokes.filter(|stroke| belongs(&stroke.pin)).map(Rc::new));
    }

    pub(in crate::ui) fn any(&self, matches: impl Fn(&P) -> bool) -> bool {
        self.strokes.iter().any(|stroke| matches(&stroke.pin))
    }

    pub(in crate::ui) fn is_drawing(&self) -> bool {
        self.draft.is_some()
    }

    /// Starts a stroke at a pin, or a sweep of the eraser.
    pub(in crate::ui) fn begin(
        &mut self,
        tools: &Tools,
        at: Point<Pixels>,
        (pin, frame): (P, Frame),
        frame_of: impl Fn(&P) -> Option<Frame>,
    ) {
        self.draft = match tools.tool {
            Some(Tool::Draw(kind)) => Some(Draft::Draw {
                pin,
                mark: tools.mark(kind, 1., frame.local(at)),
                frame,
            }),
            Some(Tool::Erase) => Some(Draft::Erase {
                previous: at,
                removed: HashSet::new(),
            }),
            None => None,
        };
        self.extend(at, false, frame_of);
    }

    pub(in crate::ui) fn extend(
        &mut self,
        at: Point<Pixels>,
        last: bool,
        frame_of: impl Fn(&P) -> Option<Frame>,
    ) {
        match &mut self.draft {
            Some(Draft::Draw { pin, frame, mark }) => {
                *frame = frame_of(pin).unwrap_or(*frame);
                mark.extend_scaled(frame.local(at), frame.scale, last);
            }
            Some(Draft::Erase { previous, removed }) => {
                for stroke in &self.strokes {
                    if removed.contains(&stroke.id) {
                        continue;
                    }
                    let Some(frame) = frame_of(&stroke.pin) else {
                        continue;
                    };
                    let (from, to) = (frame.offset(*previous), frame.offset(at));
                    if (frame.clip.contains(previous) || frame.clip.contains(&at))
                        && stroke.on_screen(frame.scale).0.hit(from, to, ERASER_RADIUS)
                    {
                        removed.insert(stroke.id.clone());
                    }
                }
                *previous = at;
            }
            None => {}
        }
    }

    /// Ends the stroke or the sweep and tells what it changed.
    pub(in crate::ui) fn finish(
        &mut self,
        at: Point<Pixels>,
        frame_of: impl Fn(&P) -> Option<Frame>,
    ) -> Option<Change<P>> {
        self.extend(at, true, frame_of);
        let step = match self.draft.take()? {
            Draft::Draw { pin, mark, .. } => {
                if !mark.complete() {
                    return None;
                }
                Step::Drew(Rc::new(Stroke::new(pin, mark)))
            }
            Draft::Erase { removed, .. } => {
                let erased = self.strokes.iter().filter(|s| removed.contains(&s.id));
                let erased: Vec<_> = erased.cloned().collect();
                if erased.is_empty() {
                    return None;
                }
                Step::Erased(erased)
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
        let (strokes, put) = match step {
            Step::Drew(stroke) => (vec![stroke.clone()], forward),
            Step::Erased(strokes) => (strokes.clone(), !forward),
        };
        self.strokes
            .retain(|old| !strokes.iter().any(|stroke| stroke.id == old.id));
        if put {
            self.strokes.extend(strokes.iter().cloned());
        }
        let (put, remove) = if put {
            (strokes, Vec::new())
        } else {
            (Vec::new(), strokes)
        };
        Change { put, remove }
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
        let removed = match &self.draft {
            Some(Draft::Erase { removed, .. }) => Some(removed),
            _ => None,
        };
        let strokes = self.strokes.iter().filter(|stroke| {
            shown(&stroke.pin) && !removed.is_some_and(|removed| removed.contains(&stroke.id))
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

impl<P: Pin> Picture<P> {
    pub(in crate::ui) fn paint(&self, frame_of: impl Fn(&P) -> Option<Frame>, window: &mut Window) {
        for stroke in &self.strokes {
            let Some(frame) = frame_of(&stroke.pin) else {
                continue;
            };
            let on_screen = stroke.on_screen(frame.scale);
            let (mark, bounds) = &*on_screen;
            let corner = |x: f64, y: f64| frame.origin + point(px(x as f32), px(y as f32));
            let (left, top) = (bounds.x as f64, bounds.y as f64);
            let (width, height) = (bounds.width as f64, bounds.height as f64);
            let bounds =
                Bounds::from_corners(corner(left, top), corner(left + width, top + height));
            if bounds.intersects(&frame.clip) {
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
