//! Move a child between clipped lists without duplicating its focus target,
//! accessibility node or Brick selection.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Point, Window, canvas, prelude::*,
};

/// One frame's moving child. Lay it out in its destination, then draw it
/// above both lists, still inside their common viewport.
#[derive(Clone, Default)]
pub(in crate::ui) struct TravelLayer(Rc<Cell<Option<MovingChild>>>);

struct MovingChild {
    element: AnyElement,
    parent: ElementId,
    offset: Point<Pixels>,
}

impl TravelLayer {
    pub(in crate::ui) fn slot(
        &self,
        child: AnyElement,
        parent: ElementId,
        from: Point<Pixels>,
        remaining: f32,
        position: Rc<Cell<Point<Pixels>>>,
    ) -> impl IntoElement + use<> {
        Slot {
            child: Some(MovingChild {
                element: child,
                parent,
                offset: Point::default(),
            }),
            layer: self.clone(),
            from,
            remaining,
            position,
        }
    }

    /// Run before Brick decides where the white belongs and before any
    /// covering panels, in the same pass as the rest of the page.
    pub(in crate::ui) fn overlay(self) -> impl IntoElement {
        canvas(
            move |_, window, cx| {
                let mut child = self.0.take()?;
                // Preserve the identity assigned during layout in the list.
                window.with_id(child.parent.clone(), |window| {
                    child.element.prepaint_at(child.offset, window, cx);
                });
                Some(child)
            },
            |_, child, window, cx| {
                if let Some(mut child) = child {
                    window.with_id(child.parent, |window| child.element.paint(window, cx));
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

struct Slot {
    child: Option<MovingChild>,
    layer: TravelLayer,
    from: Point<Pixels>,
    remaining: f32,
    position: Rc<Cell<Point<Pixels>>>,
}

impl Element for Slot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            self.child
                .as_mut()
                .unwrap()
                .element
                .request_layout(window, cx),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let origin = bounds.origin + (self.from - bounds.origin) * self.remaining;
        let origin = origin.map(|p| window.pixel_snap(p));
        self.position.set(origin);
        let mut child = self.child.take().unwrap();
        child.offset = window.element_offset() + (origin - bounds.origin);
        self.layer.0.set(Some(child));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
