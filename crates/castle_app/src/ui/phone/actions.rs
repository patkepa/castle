use super::PhoneTab;
use crate::ui::brick;
use crate::{
    theme::*,
    ui::{
        CastleApp,
        haptics::{self, Impact},
        icons::icon,
        library_creation::EntryKind,
    },
};
use gpui::{App, ClickEvent, Context, Div, Window, div, prelude::*, px, rgb};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionRow {
    Header,
    Bottom,
    EditingTabs,
}

fn action(
    id: &'static str,
    glyph: &'static str,
    label: &'static str,
    row: ActionRow,
    primary: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let colors = ButtonCustomVariant::new(cx)
        .color(rgb(if primary { BUTTON } else { RAISED }).into())
        .foreground(rgb(TEXT).into())
        .hover(rgb(BUTTON_HOVER).into())
        .active(rgb(ACTIVE).into());
    Button::new(id)
        .custom(colors)
        .accessibility_label(label)
        .h(px(44.))
        .rounded(brick::CORNER)
        .bg(rgb(if primary { BUTTON } else { RAISED }))
        .when(row == ActionRow::Header, |b| b.w(px(44.)))
        .when(row != ActionRow::Header, |b| b.min_w_0().flex_1())
        .child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(icon(glyph, 18, QUIET))
                .when(row == ActionRow::EditingTabs, |row| {
                    row.child(
                        div()
                            .debug_selector(move || format!("{id}-label"))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(label),
                    )
                }),
        )
        .on_click(on_click)
}

impl CastleApp {
    pub(super) fn phone_actions(
        &self,
        tab: PhoneTab,
        row: ActionRow,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let root = self.phone_depth(tab) == 0;
        let (id, label, enabled) = match tab {
            PhoneTab::Todo if root => ("phone-new-task", "New task", self.client.is_some()),
            PhoneTab::Calendar if root => ("phone-new-event", "New event", !self.calendar.busy()),
            PhoneTab::People if root => ("phone-new-person", "New person", self.client.is_some()),
            PhoneTab::Documents if self.route.is_library() => (
                "phone-new-note",
                "New note",
                self.can_create_library_entry(EntryKind::Note),
            ),
            _ => return None,
        };
        let search = action(
            "phone-project-search",
            "search",
            "Search project",
            row,
            false,
            cx,
            cx.listener(|this, _, window, cx| this.begin_project_search(window, cx)),
        );
        let create = enabled.then(|| {
            action(
                id,
                "plus",
                label,
                row,
                true,
                cx,
                cx.listener(move |this, _, window, cx| {
                    haptics::impact(Impact::Light, 0.7);
                    match tab {
                        PhoneTab::Todo => this.open_quick_task(window, cx),
                        PhoneTab::Calendar => this.new_calendar_event_at_anchor(window, cx),
                        PhoneTab::People => this.start_creating_person(window, cx),
                        PhoneTab::Documents => {
                            this.open_library_creation(EntryKind::Note, window, cx);
                        }
                        _ => {}
                    }
                }),
            )
        });
        Some(
            div()
                .debug_selector(|| "phone-actions".into())
                .flex_none()
                .flex()
                .gap(px(brick::GAP))
                .child(search)
                .children(create),
        )
    }
}
