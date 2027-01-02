//! The iPhone board picker fits beside the title of the open canvas.

use crate::ui::{CastleApp, canvas::board_title};
use gpui::{Context, prelude::*};
use gpui_kit::component::menu::DropdownMenu;

impl CastleApp {
    pub(in crate::ui) fn phone_board_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let dropdown = self.dropdown();
        super::icon_action("phone-boards", "grid-view", "Boards").dropdown_menu_with_anchor(
            gpui::Anchor::TopLeft,
            move |menu, window, cx| {
                let menu = dropdown.menu(menu, window);
                let Some(app) = owner.upgrade() else {
                    return menu;
                };
                let app = app.read(cx);
                let create = owner.clone();
                let mut menu =
                    menu.item(dropdown.item("New board").on_click(move |_, window, cx| {
                        let _ = create.update(cx, |this, cx| this.begin_new_canvas(window, cx));
                    }));
                if let Ok(files) = app.code_canvas_catalog() {
                    let current = app.current_board();
                    for file in files {
                        let owner = owner.clone();
                        let path = file.relative_path.clone();
                        menu = menu.item(
                            dropdown
                                .item(board_title(&file.name))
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
        )
    }
}
