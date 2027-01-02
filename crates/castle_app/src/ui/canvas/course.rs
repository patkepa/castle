//! Board title, presence, history, actions and zoom.

use castle_runtime::{CanvasNodeKind, LiveView};
use gpui::{
    Anchor, Context, Div, Stateful, anchored, deferred, div, prelude::*, px, relative, rgb,
};
use gpui_kit::component::{Disableable, Selectable, button::Button};

use super::{CastleApp, OpenCanvas, PlacementTool, canvas_button, toolbars::Palette};
use crate::{
    theme::*,
    ui::{
        brick::aside,
        controls::{glyph_button, stone_button, words},
        motion::popover,
        panel::afloat,
    },
};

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
    pub(super) fn compact_toolbar(&self) -> bool {
        let width = self.scroll.bounds().size.width;
        width > px(0.) && width < px(640.)
    }
}

impl CastleApp {
    pub(super) fn board_course(
        &self,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let course = self
            .course()
            // Keep the board height stable while the window is being resized.
            .flex_nowrap()
            .id("board-toolbar")
            .debug_selector(|| "board-toolbar".into());
        self.document_drag_source(course, cx)
            .when(self.on_phone(), |row| {
                row.child(self.on_stone(self.phone_board_picker(cx)))
            })
            .child(self.board_stone(active, cx))
            .when(
                !active.compact_toolbar() && self.policy().show_canvas_zoom_controls,
                |row| row.child(self.zoom_stones(active, cx)),
            )
    }

    /// The title, or what to do next while something is under way.
    fn board_stone(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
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
        let find = (!active.compact_toolbar()).then(|| {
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
                                spot.child(self.canvas_document_menu(active, cx))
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

    pub(super) fn zoom_stones(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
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
            (!active.compact_toolbar())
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
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let item = |id: &'static str, label: &'static str, act: MenuAction| {
            canvas_button(id, label, false)
                .debug_selector(move || id.into())
                .aria_label(label)
                .min_h(self.metrics().menu_row)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_canvas_menu(cx);
                    act(this, window, cx);
                }))
        };
        let [elements, drawing] = self.library_state.canvas_tools_visible();
        let discards = active.dirty(cx) && !active.saving && !self.canvas.importing;
        let menu = afloat(div())
            .debug_selector(|| "canvas-document-menu".into())
            .occlude()
            .p(px(5.))
            .min_w(px(190.))
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_canvas_menu(cx)))
            .when(active.compact_toolbar(), |menu| {
                menu.child(item("canvas-find", "Find on board", |this, window, cx| {
                    this.open_canvas_find(window, cx)
                }))
            })
            .child(item(
                "canvas-toggle-elements",
                if elements {
                    "Hide element tools"
                } else {
                    "Show element tools"
                },
                |this, window, cx| this.toggle_canvas_palette(Palette::Elements, window, cx),
            ))
            .child(item(
                "canvas-toggle-drawing",
                if drawing {
                    "Hide drawing tools"
                } else {
                    "Show drawing tools"
                },
                |this, window, cx| this.toggle_canvas_palette(Palette::Drawing, window, cx),
            ))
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
    fn everyone_on_the_board_is_named_or_counted() {
        assert_eq!(company(&[]), None);
        let says = |names: &[&str]| company(names).unwrap();
        assert_eq!(says(&["Maya"]), "Maya is here");
        assert_eq!(says(&["Maya", "Tom"]), "Maya and Tom are here");
        assert_eq!(says(&["Maya", "Tom", "Jo"]), "Maya and 2 others are here");
    }
}
