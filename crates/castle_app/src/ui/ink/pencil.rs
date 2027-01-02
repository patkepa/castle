//! Native Pencil input shares the same stroke and toolbar callbacks as a
//! finger. Only a visible drawing surface subscribes to UIKit interactions.
use super::{Action, Pointer, Tools};
use gpui::{App, Div, FocusHandle, Pixels, Point, Window};

pub(in crate::ui) fn only() -> bool {
    #[cfg(target_os = "ios")]
    return gpui_ios::ios::pencil::prefers_pencil_only();
    #[cfg(not(target_os = "ios"))]
    false
}

/// GPUI synthesizes a mouse click when an unclaimed finger lifts in place.
pub(in crate::ui) fn finger_tap(window: &Window) -> bool {
    window.last_input_was_touch() && only()
}

#[cfg(not(target_os = "ios"))]
pub(in crate::ui) fn overlay(
    _: &Tools,
    _: &FocusHandle,
    _: &mut Window,
    _: &mut App,
    _: impl Fn(&mut Window, &mut App) -> Option<Tools> + 'static,
    _: impl Fn(Pointer, Point<Pixels>, &mut Window, &mut App) -> bool + 'static,
    _: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> Option<Div> {
    None
}

#[cfg(target_os = "ios")]
pub(in crate::ui) use ipad::overlay;

#[cfg(target_os = "ios")]
mod ipad {
    use super::*;
    use crate::ui::ink::{Nib, Tool, layer::SCREEN, tools};
    use gpui::{
        Hitbox, HitboxBehavior, TouchPhase, anchored, canvas, deferred, div, point, prelude::*, px,
    };
    use gpui_ios::ios::pencil::{self, Event, Sample};
    use objc2_ui_kit::UIPencilPreferredAction as Preferred;
    use std::rc::Rc;

    type Resume = Box<dyn Fn(&mut Window, &mut App) -> Option<Tools>>;
    type Draw = Box<dyn Fn(Pointer, Point<Pixels>, &mut Window, &mut App) -> bool>;
    type Choose = Rc<dyn Fn(Action, &mut Window, &mut App)>;

    struct Surface {
        subscription: Option<pencil::Subscription>,
        hitbox: Option<Hitbox>,
        focus: FocusHandle,
        tools: Tools,
        resume: Resume,
        draw: Draw,
        choose: Choose,
        hover: Option<Sample>,
        palette: Option<Point<Pixels>>,
    }

    fn tip(tool: Tool, sample: Sample) -> Option<Nib> {
        let kind = match tool {
            Tool::Draw(kind) => kind,
            Tool::Brush(super::super::Brush::Marker) => super::super::Kind::Highlighter,
            Tool::Brush(_) => super::super::Kind::Pen,
            _ => return None,
        };
        let mut nib = Nib::new(
            kind,
            sample.force,
            sample.angle,
            sample.altitude,
            sample.index,
        );
        if tool == Tool::Brush(super::super::Brush::Pencil) {
            nib.size = (f32::from(nib.size) + sample.altitude.cos().abs() * 55.).min(160.) as u8;
        }
        Some(nib)
    }

    impl Surface {
        fn handle(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) -> bool {
            let Some(page) = &self.hitbox else {
                return false;
            };
            if self.tools.tool.is_none() {
                let (Event::Hover(Some(sample)) | Event::Touch(TouchPhase::Started, sample)) =
                    &event
                else {
                    return false;
                };
                if !window.is_window_active() || !page.is_hovered_at(sample.position, window) {
                    return false;
                }
                // A touch can arrive without a hover, or before the next frame.
                // Calculate the first nib and all coalesced samples with the restored tool.
                let Some(tools) = (self.resume)(window, cx) else {
                    return false;
                };
                self.tools = tools;
                if let Some(subscription) = &self.subscription {
                    subscription.set_actions_enabled(true);
                }
            }
            let Some(tool) = self.tools.tool else {
                return false;
            };
            let on_page = |p| page.is_hovered_at(p, window);
            match event {
                Event::Touch(phase, sample) => {
                    let at = sample.position;
                    // Claim once at the tip, then follow it over controls or outside the page.
                    let pointer = match phase {
                        TouchPhase::Started if !on_page(at) => return false,
                        TouchPhase::Started => {
                            self.hover = None;
                            self.palette = None;
                            cx.notify();
                            Pointer::Down(tip(tool, sample))
                        }
                        TouchPhase::Moved => Pointer::Move(tip(tool, sample)),
                        TouchPhase::Ended => Pointer::Up,
                        TouchPhase::Cancelled => Pointer::Cancel,
                    };
                    (self.draw)(pointer, at, window, cx)
                }
                Event::Correction(sample) => tip(tool, sample).is_some_and(|nib| {
                    (self.draw)(Pointer::Correct(nib), sample.position, window, cx)
                }),
                Event::Hover(sample) => {
                    let next = sample.filter(|s| self.palette.is_none() && on_page(s.position));
                    if self.hover.is_some() || next.is_some() {
                        self.hover = next;
                        cx.notify();
                    }
                    next.is_some()
                }
                Event::Action(action, at) => {
                    if !self.focus.is_focused(window) || !window.is_window_active() {
                        return false;
                    }
                    let action = match action {
                        Preferred::ShowContextualPalette => {
                            let anchor = at
                                .filter(|p| page.bounds.contains(p))
                                .unwrap_or_else(|| page.bounds.center());
                            self.palette = self.palette.is_none().then_some(anchor);
                            self.hover = None;
                            cx.notify();
                            return true;
                        }
                        Preferred::ShowColorPalette => Action::Palette,
                        Preferred::ShowInkAttributes => Action::Size,
                        Preferred::SwitchEraser | Preferred::SwitchPrevious => {
                            let Some(next) = self.tools.switch(action == Preferred::SwitchEraser)
                            else {
                                return false;
                            };
                            Action::Tool(next)
                        }
                        _ => return false,
                    };
                    self.palette = None;
                    (self.choose)(action, window, cx);
                    true
                }
            }
        }

        fn preview(&self, window: &mut Window) {
            let (Some(sample), Some(tool)) = (self.hover, self.tools.tool) else {
                return;
            };
            let at = sample.position;
            match tool {
                Tool::Draw(kind) => self
                    .tools
                    .mark(kind, 1., (0., 0.), tip(tool, sample))
                    .paint(SCREEN, at, window),
                Tool::Erase => self.tools.eraser(1.).preview(at, window),
                _ => self
                    .tools
                    .trace((0., 0.), 1., tip(tool, sample))
                    .paint(SCREEN, at, window),
            }
        }
    }

    pub(in crate::ui) fn overlay(
        tools: &Tools,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
        resume: impl Fn(&mut Window, &mut App) -> Option<Tools> + 'static,
        draw: impl Fn(Pointer, Point<Pixels>, &mut Window, &mut App) -> bool + 'static,
        choose: impl Fn(Action, &mut Window, &mut App) + 'static,
    ) -> Option<Div> {
        let choose = Rc::new(choose);
        let state = window.use_keyed_state(focus, cx, |window, cx| {
            let surface = cx.weak_entity();
            let app = window.to_async(cx);
            let subscription = pencil::listen(window, move |event| {
                app.clone()
                    .update(|window, cx| {
                        surface
                            .update(cx, |state: &mut Surface, cx| {
                                state.handle(event, window, cx)
                            })
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            });
            Surface {
                subscription,
                focus: focus.clone(),
                tools: tools.clone(),
                resume: Box::new(resume),
                draw: Box::new(draw),
                choose: choose.clone(),
                hitbox: None,
                palette: None,
                hover: None,
            }
        });
        state
            .read(cx)
            .subscription
            .as_ref()?
            .set_actions_enabled(tools.tool.is_some());
        let palette = state.update(cx, |state, _| {
            if tools.tool != state.tools.tool || tools.panel != state.tools.panel {
                state.palette = None;
            }
            if tools.tool.is_none() {
                state.hover = None;
            }
            state.tools = tools.clone();
            state.palette
        });
        let page = state.clone();
        let preview = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, cx| {
                page.update(cx, |state, _| {
                    state.hitbox = Some(hitbox);
                    state.preview(window);
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let mut layer = div().absolute().inset_0().child(preview);
        if let Some(at) = palette {
            let current = tools.tool;
            let rail = tools::Toolbar::new(tools, "pencil", px(36.), move |action, window, cx| {
                state.update(cx, |state, cx| {
                    state.palette = None;
                    cx.notify();
                });
                // The board toggles a selected tool off when tapped on the rail.
                if !matches!(action, Action::Tool(t) if Some(t) == current) {
                    choose(action, window, cx);
                }
            })
            .rail(4, true, None);
            layer = layer.child(deferred(
                anchored()
                    .position(at + point(px(12.), px(12.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(rail),
            ));
        }
        Some(layer)
    }
}

/// Exercise the same contact, move and delayed estimate on each surface.
#[cfg(test)]
pub(in crate::ui) fn test_stroke(
    from: Point<Pixels>,
    to: Point<Pixels>,
    finish: Pointer,
    mut draw: impl FnMut(Pointer, Point<Pixels>) -> bool,
) {
    use super::{Kind, Nib};
    let nib = |i, p| Nib::new(Kind::Pen, Some(p), 0., 0., Some(i));
    for (event, at) in [
        (Pointer::Down(Some(nib(1, 0.))), from),
        (Pointer::Move(Some(nib(2, 0.))), to),
        (Pointer::Correct(nib(1, 1.)), from),
        (Pointer::Correct(nib(99, 1.)), to),
        (finish, to),
    ] {
        assert!(draw(event, at));
    }
}
