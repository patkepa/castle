//! Selection is transient. A page lends us visible strokes in one coordinate
//! space, then converts the results back to each original anchor.
use super::{Kind, Mark, Position, Tool, Tools, Trace, tools::Panel};
use crate::ui::canvas::{geometry::Rect, viewport::CanvasViewport};
use gpui::{BorderStyle, Bounds, Pixels, Point, Window, outline, px, rgb};
use serde::{Deserialize, Serialize};
use std::{cell::Cell, collections::HashSet, rc::Rc};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::ui) enum Link {
    Note(String),
    Task(String),
    Person(String),
    Canvas(String),
}

#[derive(Clone, Debug)]
pub(in crate::ui) enum Edit {
    Move(f64, f64),
    Resize(f64),
    Rotate,
    Duplicate,
    Delete,
    Recolor(u32),
    Fill(Option<u32>),
    Outline,
    Link(Option<Link>),
}

impl Edit {
    pub(in crate::ui) fn transforms(&self) -> bool {
        matches!(
            self,
            Self::Move(..) | Self::Resize(_) | Self::Rotate | Self::Duplicate
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::ui) enum Key {
    Page(String),
    Canvas(Option<String>, usize),
}

pub(in crate::ui) struct Target {
    pub key: Key,
    pub mark: Mark,
}

#[derive(Clone, Default)]
pub(in crate::ui) struct Selection {
    pub keys: HashSet<Key>,
    pub link: Option<Link>,
    pub marks: Rc<[Mark]>,
    // A note or calendar may scroll or reflow between selection and the
    // next pointer event. The page painter publishes the projected bounds.
    pub bounds: Rc<Cell<Option<Rect>>>,
}

impl Selection {
    fn new(items: &[Target]) -> Self {
        Self {
            marks: items.iter().map(|t| t.mark.clone()).collect(),
            keys: items.iter().map(|t| t.key.clone()).collect(),
            link: items
                .first()
                .and_then(|t| t.mark.link())
                .cloned()
                .filter(|link| items.iter().all(|t| t.mark.link() == Some(link))),
            bounds: Rc::new(Cell::new(
                items.iter().map(|t| t.mark.bounds()).reduce(Rect::union),
            )),
        }
    }

    pub(in crate::ui) fn clear(&mut self) {
        if !self.keys.is_empty() {
            *self = Self::default();
        }
    }

    pub(in crate::ui) fn paint(
        rect: Rect,
        view: CanvasViewport,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        let start = origin + view.position(rect.x, rect.y);
        let end = origin + view.position(rect.x + rect.width, rect.y + rect.height);
        let bounds = Bounds::from_corners(start, end).dilate(px(4.));
        window.paint_quad(
            outline(bounds, rgb(crate::theme::TEXT), BorderStyle::Dashed).corner_radii(px(4.)),
        );
    }
}

impl Tools {
    pub(in crate::ui) fn deselect(&mut self) {
        self.selection.clear();
        if matches!(self.panel, Some(Panel::Selection | Panel::Links(..))) {
            self.dismiss_panel();
        }
    }

    pub(in crate::ui) fn select_edit(
        &mut self,
        trace: &Trace,
        mut items: Vec<Target>,
        zoom: f64,
    ) -> Option<Edit> {
        let at = trace.tip;
        let tap = |mark: &Mark| mark.hit(at, at, 4. / zoom);
        let last = |matches: &dyn Fn(&Mark) -> bool| items.iter().rposition(|t| matches(&t.mark));
        let one = |i: usize| Selection::new(&items[i..=i]);
        match trace.tool {
            Tool::Lasso => {
                if trace.short() {
                    let i = last(&tap);
                    self.selection = i.map(one).unwrap_or_default();
                } else {
                    items.retain(|t| t.mark.enclosed_by(trace));
                    self.selection = Selection::new(&items);
                }
                if !self.selection.keys.is_empty() {
                    self.panel = Some(Panel::Selection);
                }
                None
            }
            Tool::Move => {
                self.panel = Some(Panel::Selection);
                let (x, y) = trace.start;
                (!trace.short()).then_some(Edit::Move(at.0 - x, at.1 - y))
            }
            Tool::Pick => {
                if let Some(i) = last(&tap) {
                    self.picked(items[i].mark.color());
                }
                None
            }
            Tool::Fill => {
                self.selection = one(last(&|m| m.can_fill(at))?);
                Some(Edit::Fill(Some(self.rgb())))
            }
            _ => None,
        }
    }

    pub(in crate::ui) fn edit_center(&self) -> Position {
        self.selection.bounds.get().map_or((0., 0.), |b| {
            (
                b.x as f64 + b.width as f64 / 2.,
                b.y as f64 + b.height as f64 / 2.,
            )
        })
    }

    pub(in crate::ui) fn edited(&mut self, items: &[Target]) {
        if self.tool == Some(Tool::Lasso) && !items.is_empty() {
            self.selection = Selection::new(items);
            self.panel = Some(Panel::Selection);
        } else {
            self.deselect();
        }
    }

    pub(in crate::ui) fn trace(
        &self,
        start: Position,
        zoom: f64,
        nib: Option<super::Nib>,
    ) -> Trace {
        let mut tool = self.tool.unwrap();
        if tool == Tool::Lasso
            && self
                .selection
                .bounds
                .get()
                .is_some_and(|b| b.intersects(Rect::around(start, 4. / zoom)))
        {
            tool = Tool::Move;
        }
        let kind = match tool {
            Tool::Draw(k) => k,
            Tool::Smart => Kind::Highlighter,
            _ => Kind::Pen,
        };
        let nib = if matches!(tool, Tool::Draw(_) | Tool::Brush(_)) {
            nib
        } else {
            None
        };
        let mut trace = Trace::new(tool, self.mark(kind, zoom, start, nib), zoom);
        if tool == Tool::Stamp {
            trace.stamp = self.stamp.clone();
        }
        trace.filled = self.filled;
        trace
    }
}

impl Trace {
    /// Only project and copy strokes near the gesture. A move already has
    /// its selection, so it never needs a second hit test.
    pub(in crate::ui) fn search_area(&self) -> Option<Rect> {
        if self.tool == Tool::Move {
            return None;
        }
        if self.short() || matches!(self.tool, Tool::Pick | Tool::Fill) {
            return Some(Rect::around(self.tip, 4. / self.zoom));
        }
        let ((x, y), (r, b)) = self.extents();
        let radius = self.mark.reach() * 2.;
        Some(Rect::around((x, y), radius).union(Rect::around((r, b), radius)))
    }

    pub(in crate::ui) fn short(&self) -> bool {
        let ((x, y), (r, b)) = self.mark.extents();
        (r - x).hypot(b - y) * self.zoom < 5.
    }

    pub(in crate::ui) fn editing(&self) -> bool {
        matches!(
            self.tool,
            Tool::Lasso | Tool::Move | Tool::Pick | Tool::Fill
        )
    }

    pub(in crate::ui) fn preview_mark(&self, selection: &Selection) -> Mark {
        if self.tool == Tool::Move
            && let Some(bounds) = selection.bounds.get()
        {
            let (dx, dy) = (self.tip.0 - self.start.0, self.tip.1 - self.start.1);
            let start = (bounds.x as f64 + dx, bounds.y as f64 + dy);
            let end = (
                start.0 + bounds.width as f64,
                start.1 + bounds.height as f64,
            );
            let mut line = Mark::new(Kind::Pen, crate::theme::TEXT, 1. / self.zoom, start);
            for p in [(end.0, start.1), end, (start.0, end.1), start] {
                line.extend_scaled(p, (1., 1.), true, None);
            }
            line
        } else {
            self.mark.clone()
        }
    }
}
