//! What kind of device Castle is laid out for, and what follows from it.
//!
//! Shared views read their spacing from [`Metrics`] and their behaviour from
//! [`Policy`] rather than asking whether they run on a phone. Code that draws
//! a different screen altogether still branches on [`FormFactor`], and keeps
//! that screen in a `phone` module beside the shared one.

use gpui::{Pixels, Rems, px, rems};

use super::CastleApp;

/// The layout Castle uses, decided once at launch. iPad runs the desktop
/// layout; only UIKit's phone idiom gets the phone one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum FormFactor {
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    Desktop,
    Tablet,
    Phone,
}

impl FormFactor {
    /// The form factor of this process. UIKit's interface idiom is stable for
    /// the lifetime of the process.
    pub(in crate::ui) fn current() -> Self {
        #[cfg(target_os = "ios")]
        {
            unsafe extern "C" {
                fn castle_is_phone() -> bool;
            }
            if unsafe { castle_is_phone() } {
                Self::Phone
            } else {
                Self::Tablet
            }
        }
        #[cfg(not(target_os = "ios"))]
        Self::Desktop
    }

    pub(in crate::ui) fn is_phone(self) -> bool {
        self == Self::Phone
    }

    pub(in crate::ui) fn metrics(self) -> &'static Metrics {
        match self {
            Self::Desktop => &DESKTOP_METRICS,
            Self::Tablet => &TABLET_METRICS,
            Self::Phone => &PHONE_METRICS,
        }
    }

    pub(in crate::ui) fn policy(self) -> &'static Policy {
        match self {
            Self::Desktop => &DESKTOP_POLICY,
            Self::Tablet => &TABLET_POLICY,
            Self::Phone => &PHONE_POLICY,
        }
    }
}

/// Spacing and sizes that differ between layouts.
#[derive(Debug)]
pub(in crate::ui) struct Metrics {
    /// Padding around a library page. The phone names the place in its top
    /// bar and lists edge to edge.
    pub library_page: Rems,
    /// Space below a library page. Lists scroll through it.
    pub library_page_bottom: Rems,
    /// Inset of the playlist controls within a library page.
    pub library_inset_x: Rems,
    pub library_inset_top: Rems,
    /// Whether lists and empty states sit inside a bordered frame.
    pub framed_lists: bool,
    /// Padding around a note in the reader.
    pub reader_inset_x: Rems,
    pub reader_inset_y: Rems,
    pub note_title_size: Pixels,
    pub note_title_line_height: Pixels,
    /// Hit area for note commands above the software keyboard.
    pub note_touch_target: Pixels,
    /// Padding around the source editor's toolbar and text.
    pub editor_bar_inset_x: Rems,
    pub editor_bar_top: Rems,
    pub editor_inset_x: Rems,
    pub editor_bottom: Rems,
    /// Whether bars and search fields stretch across the whole screen.
    pub controls_fill_width: bool,
    /// Height of a row listing a related task, and of a picker choice.
    pub task_relation_row: Pixels,
    /// The copy target beside a chat message.
    pub message_action: Pixels,
    /// Diff headers, review and attachment controls in the composer.
    pub review_action: Pixels,
    pub canvas_action: Pixels,
    pub sidebar_row: Pixels,
    /// A row of a menu that opens above the page.
    pub menu_row: Pixels,
    /// Height of the stones in a row above a page.
    pub course: Pixels,
}

const DESKTOP_METRICS: Metrics = Metrics {
    library_page: rems(2.),
    library_page_bottom: rems(4.),
    library_inset_x: rems(0.),
    library_inset_top: rems(0.),
    framed_lists: true,
    reader_inset_x: rems(2.75),
    reader_inset_y: rems(3.625),
    note_title_size: px(34.),
    note_title_line_height: px(41.),
    note_touch_target: px(44.),
    editor_bar_inset_x: rems(2.),
    editor_bar_top: rems(1.5),
    editor_inset_x: rems(2.),
    editor_bottom: rems(1.5),
    controls_fill_width: false,
    task_relation_row: px(28.),
    message_action: px(32.),
    review_action: px(28.),
    canvas_action: px(32.),
    sidebar_row: px(30.),
    menu_row: px(34.),
    course: px(42.),
};

const TABLET_METRICS: Metrics = Metrics {
    sidebar_row: px(44.),
    menu_row: px(44.),
    task_relation_row: px(44.),
    message_action: px(44.),
    review_action: px(44.),
    canvas_action: px(44.),
    course: px(44.),
    ..DESKTOP_METRICS
};

const PHONE_METRICS: Metrics = Metrics {
    library_page: rems(0.),
    library_page_bottom: rems(0.),
    library_inset_x: rems(1.),
    library_inset_top: rems(0.5),
    framed_lists: false,
    reader_inset_x: rems(1.),
    reader_inset_y: rems(1.25),
    note_title_size: px(26.),
    note_title_line_height: px(32.),
    note_touch_target: px(44.),
    editor_bar_inset_x: rems(0.75),
    editor_bar_top: rems(0.5),
    editor_inset_x: rems(0.5),
    editor_bottom: rems(0.5),
    controls_fill_width: true,
    task_relation_row: px(44.),
    message_action: px(44.),
    review_action: px(44.),
    canvas_action: px(44.),
    sidebar_row: px(44.),
    menu_row: px(44.),
    course: px(44.),
};

/// Behaviour that differs between layouts.
#[derive(Debug)]
pub(in crate::ui) struct Policy {
    /// macOS provides a direct link to its Internet Accounts pane.
    pub opens_internet_accounts: bool,
    /// Sync can scan a pairing code with the device's camera.
    pub scans_pairing_codes: bool,
    /// Batch derived work and solo updates while keeping direct input responsive.
    pub batch_updates: bool,
    pub remote_agents: bool,
    /// Secondary actions can wait for pointer hover or keyboard focus.
    pub hover_actions: bool,
    /// Tasks open on Today and the calendar on the day, rather than all tasks
    /// and the week.
    pub starts_on_today: bool,
    /// Deleting a task asks for a second tap, rather than deleting at once
    /// and offering Undo.
    pub confirms_task_delete: bool,
    /// Task feedback appears as a toast, rather than a notice in the list.
    pub task_toasts: bool,
    /// The task list selects its first task when it opens.
    pub selects_first_task: bool,
    /// The library always shows a list, whatever the saved view mode.
    pub fixed_list_view: bool,
    /// Library pages offer the Add menu. The phone offers
    /// a dedicated action row instead.
    pub library_creation_buttons: bool,
    /// Focusing a text field raises the on-screen keyboard.
    pub requests_virtual_keyboard: bool,
    /// A hold on a toolbar starts the same move as Alt-drag.
    pub hold_to_move_tools: bool,
    /// A hold on the top bar switches apps as the finger crosses their buttons.
    pub hold_to_scrub_apps: bool,
    /// Holding a calendar event selects it for touch moves and resizes.
    pub hold_to_move_events: bool,
    /// An idle board accepts Apple Pencil without a toolbar selection.
    pub pencil_starts_canvas_drawing: bool,
    pub show_canvas_zoom_controls: bool,
}

const DESKTOP_POLICY: Policy = Policy {
    opens_internet_accounts: true,
    scans_pairing_codes: false,
    batch_updates: false,
    remote_agents: false,
    hover_actions: true,
    starts_on_today: false,
    confirms_task_delete: true,
    task_toasts: false,
    selects_first_task: true,
    fixed_list_view: false,
    library_creation_buttons: true,
    requests_virtual_keyboard: false,
    hold_to_move_tools: false,
    hold_to_scrub_apps: false,
    hold_to_move_events: false,
    pencil_starts_canvas_drawing: false,
    show_canvas_zoom_controls: true,
};

const TABLET_POLICY: Policy = Policy {
    opens_internet_accounts: false,
    scans_pairing_codes: true,
    batch_updates: true,
    remote_agents: true,
    hover_actions: false,
    requests_virtual_keyboard: true,
    hold_to_move_tools: true,
    hold_to_scrub_apps: true,
    hold_to_move_events: true,
    pencil_starts_canvas_drawing: true,
    show_canvas_zoom_controls: false,
    ..DESKTOP_POLICY
};

const PHONE_POLICY: Policy = Policy {
    opens_internet_accounts: false,
    scans_pairing_codes: true,
    batch_updates: true,
    remote_agents: true,
    hover_actions: false,
    starts_on_today: true,
    confirms_task_delete: false,
    task_toasts: true,
    selects_first_task: false,
    fixed_list_view: true,
    library_creation_buttons: false,
    requests_virtual_keyboard: true,
    hold_to_move_tools: false,
    hold_to_scrub_apps: false,
    hold_to_move_events: true,
    pencil_starts_canvas_drawing: false,
    show_canvas_zoom_controls: true,
};

impl CastleApp {
    pub(in crate::ui) fn on_tablet(&self) -> bool {
        self.form_factor == FormFactor::Tablet
    }

    pub(in crate::ui) fn on_phone(&self) -> bool {
        self.form_factor.is_phone()
    }

    pub(in crate::ui) fn metrics(&self) -> &'static Metrics {
        self.form_factor.metrics()
    }

    pub(in crate::ui) fn policy(&self) -> &'static Policy {
        self.form_factor.policy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_without_confirmation_always_offers_undo() {
        for form_factor in [FormFactor::Desktop, FormFactor::Tablet, FormFactor::Phone] {
            let policy = form_factor.policy();
            assert!(
                policy.confirms_task_delete || policy.task_toasts,
                "{form_factor:?} deletes tasks at once without an Undo toast"
            );
        }
    }
}
