//! Connect controller commands to the same actions used by the Castle shell.
use castle_controller::{Command, Target};
use gpui::{AnyView, App, Context, Entity, Pixels, Point, Window, px};

use super::{CastleApp, actions, open_request::view_in_root, phone::PhoneTab};

pub(super) fn install(cx: &mut App) {
    castle_controller::bind_focus(
        cx,
        "Castle",
        actions::FocusPrevious,
        actions::FocusNext,
        actions::FocusRegionLeft,
        actions::FocusRegionRight,
    );
    #[cfg(not(test))]
    if let Some(input) = castle_controller::connect() {
        castle_controller::listen::<CastleApp>(input, cx);
    }
}

impl Target for CastleApp {
    fn from_root(root: AnyView, cx: &App) -> Option<Entity<Self>> {
        view_in_root(root, cx)
    }

    fn scroll_target(&self, window: &Window, cx: &App) -> Point<Pixels> {
        let mut position = window.fully_visible_bounds().center();
        if self.search_palette.is_none() {
            if self.focus_regions.sidebar.contains_focused(window, cx) {
                position.x = self.focus_regions.sidebar_scroll.bounds().center().x;
            } else {
                position.x += px(self.sidebar_width() / 2.);
            }
        }
        position
    }

    fn handle(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        match command {
            StartPushToTalk => self.start_push_to_talk(window, cx),
            FinishPushToTalk | CancelPushToTalk => {
                self.end_push_to_talk(command == CancelPushToTalk, cx)
            }
            ToggleSidebar => window.dispatch_action(Box::new(actions::ToggleSidebar), cx),
            _ if self.on_phone() => {
                if !self.phone_shows_tabs() || !self.can_navigate_from_shell() {
                    return;
                }
                match command {
                    PreviousApp | NextApp => {
                        let Some(phone) = &self.phone else { return };
                        let order = phone.order;
                        let Some(index) = order.iter().position(|tab| *tab == phone.active) else {
                            return;
                        };
                        let step = if command == NextApp { 1 } else { -1 };
                        let next = (index as isize + step).rem_euclid(order.len() as isize);
                        self.tap_phone_tab(order[next as usize], window, cx);
                    }
                    Search => self.tap_phone_tab(PhoneTab::Search, window, cx),
                    Back => self.phone_pop(window, cx),
                    _ => {}
                }
            }
            Search => self.toggle_search_palette(&actions::ToggleSearchPalette, window, cx),
            Back => window.dispatch_action(Box::new(actions::NavigateBack), cx),
            PreviousApp => window.dispatch_action(Box::new(actions::PreviousAppTab), cx),
            NextApp => window.dispatch_action(Box::new(actions::NextAppTab), cx),
            PreviousDocument => window.dispatch_action(Box::new(actions::PreviousDocument), cx),
            NextDocument => window.dispatch_action(Box::new(actions::NextDocument), cx),
        }
    }
}
