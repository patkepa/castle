//! Keep Kit's menu actions, focus and accessible checks. Size the contents
//! like rows in the surrounding Castle list, including on touch screens.
use crate::{theme::*, ui::CastleApp};
use gpui::{Div, Pixels, SharedString, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Side,
    menu::{PopupMenu, PopupMenuItem},
};

#[derive(Clone, Copy)]
pub(in crate::ui) struct Dropdown {
    height: Pixels,
}

impl CastleApp {
    pub(in crate::ui) fn dropdown(&self) -> Dropdown {
        Dropdown {
            height: self.metrics().menu_row,
        }
    }
}

impl Dropdown {
    pub(in crate::ui) fn menu(self, menu: PopupMenu, window: &Window) -> PopupMenu {
        let inset = window.insets();
        let size = window.viewport_size();
        let available = size.height
            - inset.safe_area.top
            - inset.safe_area.bottom.max(inset.ime.bottom)
            - px(24.);
        let width = (size.width - inset.safe_area.left - inset.safe_area.right - px(24.))
            .clamp(px(1.), px(360.));
        menu.min_w(width.min(px(200.)))
            .max_w(width)
            .max_h(available.clamp(self.height, self.height * 12.))
            .scrollable(true)
            .check_side(Side::Right)
    }

    pub(in crate::ui) fn row(self) -> Div {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h(self.height)
            .items_center()
            .gap_2()
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
    }

    pub(in crate::ui) fn item(self, label: impl Into<SharedString>) -> PopupMenuItem {
        self.choice(label.into(), None)
    }

    pub(in crate::ui) fn counted(self, label: &str, count: usize) -> PopupMenuItem {
        self.choice(label.to_owned().into(), Some(count))
    }

    fn choice(self, label: SharedString, count: Option<usize>) -> PopupMenuItem {
        let spoken = match count {
            Some(n) => format!("{label}, {n}").into(),
            None => label.clone(),
        };
        PopupMenuItem::element(move |_, _| {
            self.row()
                .child(div().min_w_0().flex_1().truncate().child(label.clone()))
                .when_some(count, |row, n| {
                    row.child(
                        div()
                            .flex_none()
                            .figures()
                            .text_color(rgb(QUIET))
                            .child(n.to_string()),
                    )
                })
        })
        .accessibility_label(spoken)
    }
}
