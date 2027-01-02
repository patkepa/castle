//! Keep the last confirmed problem visible while the next read is running.
use super::*;
use crate::ui::{brick, controls::stone_button};
use gpui_kit::component::Disableable;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    NeedsPermission,
    Denied,
    Restricted,
    ReadFailed,
    Missing(usize),
}

impl Problem {
    pub(super) fn message(self) -> String {
        match self {
            Self::NeedsPermission => "Calendar access needed".into(),
            Self::Denied => "Calendar access is off".into(),
            Self::Restricted => "Calendar access restricted".into(),
            Self::ReadFailed => "Couldn’t read calendars".into(),
            Self::Missing(1) => "1 calendar unavailable".into(),
            Self::Missing(n) => format!("{n} calendars unavailable"),
        }
    }

    fn action(self) -> &'static str {
        match self {
            Self::Denied => "Settings ↗",
            Self::ReadFailed => "Try again",
            Self::Restricted => "Details",
            Self::NeedsPermission | Self::Missing(_) => "Review",
        }
    }

    fn ink(self) -> u32 {
        if self == Self::ReadFailed {
            DANGER
        } else {
            WAITING
        }
    }
}

impl Connections {
    pub(super) fn problem(&self) -> Option<Problem> {
        if self.choices.connected.is_empty() || !self.checked {
            return None;
        }
        match self.catalog.access {
            Access::Ask => Some(Problem::NeedsPermission),
            Access::Denied => Some(Problem::Denied),
            Access::Restricted => Some(Problem::Restricted),
            Access::Error => Some(Problem::ReadFailed),
            Access::Granted => match self.missing_ids().count() {
                0 => None,
                count => Some(Problem::Missing(count)),
            },
        }
    }

    pub(in crate::ui::calendar) fn label(&self) -> String {
        let count = self.choices.connected.len();
        if let Some(problem) = self.problem() {
            format!("External calendars, {}", problem.message())
        } else if count > 0 {
            let shown = self.visible_count();
            format!("External calendars, {shown} of {count} visible")
        } else {
            "External calendars".into()
        }
    }
}

impl CastleApp {
    /// This lives with the grid so it remains reachable with a collapsed
    /// sidebar and on the phone. A failure never covers the user's own events.
    pub(in crate::ui::calendar) fn calendar_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let problem = self.connections.problem()?;
        let message = problem.message();
        let ink = problem.ink();
        let loading = self.connections.pending.is_some();
        let status = self
            .brick
            .slab()
            .id("calendar-health")
            .debug_selector(|| "calendar-health".into())
            .role(gpui::Role::Status)
            .aria_label(message.clone())
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(6.))
            .text_color(rgb(ink))
            .child(brick::mark(false, ink))
            .child(div().min_w_0().flex_1().child(message));
        let action = stone_button("calendar-recover", cx)
            .debug_selector(|| "calendar-recover".into())
            .accessibility_label(match problem {
                Problem::Denied => "Open calendar access settings",
                Problem::ReadFailed => "Retry reading calendars",
                Problem::Restricted => "Calendar access restrictions",
                _ => "Review calendar connections",
            })
            .disabled(loading && problem == Problem::ReadFailed)
            .child(words(problem.action()))
            .on_click(cx.listener(move |app, _, _, cx| match problem {
                Problem::Denied => native::open_permissions(cx),
                Problem::ReadFailed => {
                    app.connections.invalidate();
                    cx.notify();
                }
                _ => app.show_calendars(cx),
            }));
        Some(
            div()
                .flex_none()
                .flex()
                .gap(px(GAP))
                .child(status)
                .child(self.on_stone(action)),
        )
    }
}
