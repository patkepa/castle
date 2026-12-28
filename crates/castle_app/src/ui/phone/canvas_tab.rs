//! The iPhone Canvas tab: the open canvas below the shared top bar.

use crate::ui::{CastleApp, canvas::board_title};
use castle_runtime::AppSnapshot;
use gpui::{Context, Div, Window, div, prelude::*};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};

impl CastleApp {
    pub(super) fn render_phone_canvas(
        &self,
        library: &AppSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let owner = cx.weak_entity();
        let boards = super::text_action("phone-boards", "Boards").dropdown_menu_with_anchor(
            gpui::Anchor::TopRight,
            move |menu, _, cx| {
                let Some(app) = owner.upgrade() else {
                    return menu;
                };
                let app = app.read(cx);
                let create = owner.clone();
                let mut menu = menu.item(PopupMenuItem::new("New board").on_click(
                    move |_, window, cx| {
                        let _ = create.update(cx, |this, cx| this.begin_new_canvas(window, cx));
                    },
                ));
                if let Ok(files) = app.code_canvas_catalog() {
                    let current = app.current_board();
                    for file in files {
                        let owner = owner.clone();
                        let path = file.relative_path.clone();
                        menu = menu.item(
                            PopupMenuItem::new(board_title(&file.name))
                                .checked(current.as_ref() == Some(&path))
                                .on_click(move |_, _, cx| {
                                    let _ = owner
                                        .update(cx, |this, cx| this.open_canvas(path.clone(), cx));
                                }),
                        );
                    }
                }
                menu
            },
        );
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(self.phone_bar("Canvas", cx).action(boards))
            .child(self.render_canvas(library, window, cx))
    }
}
