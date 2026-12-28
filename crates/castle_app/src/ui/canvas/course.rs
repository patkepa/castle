//! The row above a board: its tools, its title with who is here, and the
//! zoom. What doesn't fit there floats over the board.

use castle_runtime::{CanvasNodeKind, LiveView};
use gpui::{
    Anchor, Context, Div, Pixels, Stateful, anchored, deferred, div, prelude::*, px, relative, rgb,
};
use gpui_kit::component::{Disableable, Selectable, button::Button};

use super::{CastleApp, OpenCanvas, PlacementTool, canvas_button, elements::tools};
use crate::{
    theme::*,
    ui::{
        brick::aside,
        controls::{glyph_button, stone_button, words},
        icons::glyph,
        motion::popover,
        panel::afloat,
    },
};

/// Which tools fit above a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fit {
    pub(super) cards: bool,
    pub(super) pens: bool,
    steps: bool,
    pub(super) map: bool,
}

impl Fit {
    /// Nothing is measured yet when a board opens.
    pub(super) fn new(room: Pixels) -> Self {
        let fits = |width: f32| room <= px(0.) || room >= px(width);
        Self {
            cards: fits(640.),
            pens: fits(930.),
            steps: fits(1060.),
            map: fits(1110.),
        }
    }
}

/// Says who else is on a board.
fn company(names: &[&str]) -> Option<String> {
    Some(match names {
        [] => return None,
        [one] => format!("{one} is here"),
        [one, other] => format!("{one} and {other} are here"),
        [one, rest @ ..] => format!("{one} and {} others are here", rest.len()),
    })
}

impl OpenCanvas {
    pub(super) fn fit(&self) -> Fit {
        Fit::new(self.scroll.bounds().size.width)
    }
}

impl CastleApp {
    pub(super) fn board_course(
        &self,
        active: &OpenCanvas,
        tools: Vec<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let fit = active.fit();
        let course = self
            .course()
            // Tool placement follows the measured board width on the next frame.
            // Keep the board height stable while the window is being resized.
            .flex_nowrap()
            .id("board-toolbar")
            .debug_selector(|| "board-toolbar".into());
        self.document_drag_source(course, cx)
            .children(tools)
            .child(self.board_stone(active, fit, cx))
            .when(
                fit.cards && self.policy().show_canvas_zoom_controls,
                |row| row.child(self.zoom_stones(active, fit, cx)),
            )
    }

    /// The title, or what to do next while something is under way.
    fn board_stone(&self, active: &OpenCanvas, fit: Fit, cx: &mut Context<Self>) -> Div {
        let press = if self.on_tablet() || self.on_phone() {
            "Tap"
        } else {
            "Click"
        };
        let hint = if let Some(tool) = active.tool {
            let what = tool.spec().hint;
            Some(format!(
                "{press} to place {what}, or drag to size it. Esc cancels."
            ))
        } else if active.connection.picking() {
            Some(format!("{press} the card to connect to. Esc cancels."))
        } else {
            None
        };
        let tool = |id, name, label, off: bool| {
            glyph_button(id, name, label, false, cx)
                .size(self.metrics().canvas_action)
                .rounded(px(6.))
                .disabled(off)
                .when(off, |button| button.opacity(0.35))
        };
        let history = [
            ("undo", "Undo", false, active.undo.is_empty()),
            ("redo", "Redo", true, active.redo.is_empty()),
        ]
        .map(|(name, label, redo, off)| {
            tool(name, name, label, off)
                .on_click(cx.listener(move |this, _, _, cx| this.canvas_history_step(redo, cx)))
        });
        let find = fit.cards.then(|| {
            tool("canvas-find", "search", "Find on board", false)
                .on_click(cx.listener(|this, _, w, cx| this.open_canvas_find(w, cx)))
        });
        let more = tool("canvas-menu", "more", "Canvas actions", false)
            .selected(active.document_menu)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(active) = &mut this.canvas.active {
                    active.document_menu = true;
                    cx.notify();
                }
            }));
        self.brick
            .slab()
            .h(self.metrics().course)
            .flex_1()
            .min_w_0()
            .pl(px(15.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(12.))
            .map(|stone| match hint {
                Some(hint) => stone.child(
                    words(hint)
                        .debug_selector(|| "canvas-hint".into())
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                ),
                None => stone.child(self.render_board_title(active, cx)).children(
                    self.board_company(active).map(|here| {
                        aside(here)
                            .debug_selector(|| "canvas-company".into())
                            .flex_none()
                    }),
                ),
            })
            .when(self.canvas.importing, |stone| {
                stone.child(aside("Importing media…").flex_none())
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .children(history)
                    .children(find)
                    .child(
                        div()
                            .relative()
                            .child(more)
                            .when(active.document_menu, |spot| {
                                spot.child(self.canvas_document_menu(active, fit, cx))
                            }),
                    ),
            )
    }

    fn board_company(&self, active: &OpenCanvas) -> Option<String> {
        let file = &active.document.file.relative_path;
        let here = self
            .project_cloud
            .peers
            .iter()
            .filter(|peer| matches!(&peer.view, LiveView::Canvas { path, .. } if path == file));
        company(&here.map(|peer| peer.label.as_str()).collect::<Vec<_>>())
    }

    /// The tools that place cards, and whether each is chosen.
    pub(super) fn card_tools(
        &self,
        active: &OpenCanvas,
        map: bool,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<(Button, bool)> {
        let button = |id: &'static str, shape: &str, label: &'static str, on: bool| {
            let color = if on { TEXT } else { QUIET };
            stone_button(id, cx)
                .debug_selector(move || {
                    if id == "canvas-add-element" {
                        id.into()
                    } else {
                        format!("canvas-tool-{id}")
                    }
                })
                .p_0()
                .w(width)
                .accessibility_label(label)
                .tooltip(label)
                .selected(on)
                .toggled(on)
                .child(glyph(shape, 15., color))
        };
        let tools = tools().filter_map(|spec| {
            let label = match spec.tool {
                PlacementTool::Map if map => "Pinned location",
                PlacementTool::Map => return None,
                _ => spec.shortcut?.1,
            };
            Some((spec.icon, label, Some(spec.tool)))
        });
        let mut stones = std::iter::once(("pointer", "Select (V)", None))
            .chain(tools)
            .map(|(shape, label, tool)| {
                let on = active.tool == tool && active.drawing.tool.is_none();
                let id = if tool.is_none() { "select" } else { shape };
                let button = button(id, shape, label, on).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if let Some(tool) = tool {
                            this.select_element_tool(tool, cx);
                        } else {
                            this.choose_canvas_tool(None, cx);
                        }
                        if let Some(active) = &this.canvas.active {
                            active.focus.focus(window, cx)
                        }
                    },
                ));
                (button, on)
            })
            .collect::<Vec<_>>();
        let label = if active.drawing.tool.is_some() {
            "Add element"
        } else {
            "Add element (A)"
        };
        let more = button("canvas-add-element", "plus", label, false).on_click(
            cx.listener(|this, _, window, cx| this.open_element_picker(None, window, cx)),
        );
        stones.push((more, false));
        stones
    }

    pub(super) fn zoom_stones(&self, active: &OpenCanvas, fit: Fit, cx: &mut Context<Self>) -> Div {
        let zoom = |button: Button, factor: Option<f64>| {
            button.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(active) = &mut this.canvas.active
                    && active.zoom_canvas(None, factor.map_or(1., |f| active.viewport.zoom * f))
                {
                    cx.notify();
                }
            }))
        };
        let step = |id, name, label, factor| {
            fit.steps
                .then(|| zoom(glyph_button(id, name, label, false, cx), Some(factor)))
        };
        let label = "Reset zoom to 100%";
        let percent = stone_button("canvas-zoom", cx)
            .debug_selector(|| "canvas-zoom".into())
            .p_0()
            .w(px(62.))
            .accessibility_label(label)
            .tooltip(label)
            .child(
                words(format!("{:.0}%", active.viewport.zoom * 100.))
                    .figures()
                    .text_color(rgb(QUIET)),
            );
        let whole = glyph_button("canvas-fit", "zoom-to-fit", "Zoom to fit", false, cx)
            .on_click(cx.listener(|this, _, _, cx| this.focus_canvas(false, cx)));
        div()
            .debug_selector(|| "canvas-zoom-controls".into())
            .flex()
            .flex_none()
            .gap(px(crate::ui::brick::GAP))
            .children(
                [
                    step("minus", "minus", "Zoom out", 0.85),
                    Some(zoom(percent, None)),
                    step("plus", "plus", "Zoom in", 1.15),
                    Some(whole),
                ]
                .into_iter()
                .flatten()
                .map(|button| self.on_stone(button)),
            )
    }

    fn canvas_document_menu(
        &self,
        active: &OpenCanvas,
        fit: Fit,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let item = |id: &'static str, label: &'static str, act: MenuAction| {
            canvas_button(id, label, false).on_click(cx.listener(move |this, _, window, cx| {
                this.close_canvas_menu(cx);
                act(this, window, cx);
            }))
        };
        let discards = active.dirty(cx) && !active.saving && !self.canvas.importing;
        let menu = afloat(div())
            .debug_selector(|| "canvas-document-menu".into())
            .occlude()
            .p(px(5.))
            .min_w(px(190.))
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_canvas_menu(cx)))
            .when(!fit.cards, |menu| {
                menu.child(item("canvas-find", "Find on board", |this, window, cx| {
                    this.open_canvas_find(window, cx)
                }))
            })
            .when(!active.selected.is_empty(), |menu| {
                let label = "Zoom to selection";
                menu.child(item("canvas-fit-selection", label, |this, _, cx| {
                    this.focus_canvas(true, cx)
                }))
            })
            .child(item(
                "canvas-add-group",
                "Place group",
                |this, window, cx| {
                    let group = PlacementTool::Card(CanvasNodeKind::Group);
                    this.choose_canvas_tool(Some(group), cx);
                    if let Some(active) = &this.canvas.active {
                        active.focus.focus(window, cx);
                    }
                },
            ))
            .child(item("canvas-import", "Import media…", |this, _, cx| {
                this.pick_canvas_media(None, cx)
            }))
            .child(item(
                "canvas-paste-image",
                "Paste image",
                |this, window, cx| this.paste_canvas_image(None, window, cx),
            ))
            .when(discards, |menu| {
                menu.child(item(
                    "canvas-discard",
                    "Discard changes…",
                    |this, _, cx| {
                        if let Some(active) = &mut this.canvas.active {
                            active.autosave = None;
                        }
                        this.canvas.confirm_reload = true;
                        cx.notify();
                    },
                ))
            });
        below("canvas-menu-in", Anchor::TopRight, menu)
    }

    fn close_canvas_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active {
            active.document_menu = false;
            cx.notify();
        }
    }
}

type MenuAction = fn(&mut CastleApp, &mut gpui::Window, &mut Context<CastleApp>);

/// Hangs a menu below its parent, by the corner `anchor`.
pub(super) fn below(id: &'static str, anchor: Anchor, menu: Div) -> Div {
    div()
        .absolute()
        .top(relative(1.))
        .mt(px(7.))
        .map(|spot| match anchor {
            Anchor::TopRight => spot.right_0(),
            _ => spot.left_0(),
        })
        .child(deferred(
            anchored()
                .anchor(anchor)
                .snap_to_window_with_margin(px(8.))
                .child(popover(id, menu)),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_leave_the_row_from_the_least_used_on() {
        let fit = |width: f32| {
            let fit = Fit::new(px(width));
            [fit.cards, fit.pens, fit.steps, fit.map]
        };
        assert_eq!(fit(1200.), [true; 4]);
        assert_eq!(fit(1080.), [true, true, true, false]);
        assert_eq!(fit(950.), [true, true, false, false]);
        assert_eq!(fit(700.), [true, false, false, false]);
        assert_eq!(fit(390.), [false; 4]);
        // Before the board is measured, it has the usual size.
        assert_eq!(fit(0.), [true; 4]);
    }

    #[test]
    fn everyone_on_the_board_is_named_or_counted() {
        assert_eq!(company(&[]), None);
        let says = |names: &[&str]| company(names).unwrap();
        assert_eq!(says(&["Maya"]), "Maya is here");
        assert_eq!(says(&["Maya", "Tom"]), "Maya and Tom are here");
        assert_eq!(says(&["Maya", "Tom", "Jo"]), "Maya and 2 others are here");
    }
}
