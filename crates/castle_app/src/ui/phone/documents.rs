//! The iPhone Documents tab: the library as full-screen lists, one screen per
//! section or folder, named in the top bar.

use std::sync::Arc;

use super::{PhoneNavigation, PhoneTab, TopBar, icon_action, text_action};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        icons::icon,
        library::title_case,
        route_history::{HistoryDirection, Navigation},
    },
};
use castle_runtime::AppSnapshot;
use gpui::{AnyElement, Context, Div, SharedString, Window, div, prelude::*, px, rgb};

/// Matches the People tab's rows, a comfortable touch target.
const ROW_HEIGHT: f32 = 60.;

impl CastleApp {
    pub(super) fn render_phone_documents(
        &self,
        library: &AppSnapshot,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let back = self
            .history()
            .previous()
            .map(|previous| phone_documents_title(library, &previous.route))
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| "Back".to_owned());
        let bar = TopBar::new()
            .when(
                self.history().step(HistoryDirection::Back).is_some(),
                |bar| {
                    bar.back(
                        back,
                        cx.listener(|this, _, window, cx| this.phone_pop(window, cx)),
                    )
                },
            )
            .when_some(self.note_draw_button(px(44.), cx), |bar, button| {
                bar.action(button.rounded_full())
            })
            .when(self.route.is_note() && self.editor.is_none(), |bar| {
                if self.showing_bundled_help() {
                    bar.action(text_action("phone-customize-help", "Customize").on_click(
                        cx.listener(|this, _, window, cx| this.start_editing(window, cx)),
                    ))
                } else {
                    bar.action(
                        icon_action("phone-note-actions", "more", "Note actions").on_click(
                            cx.listener(|this, _, window, cx| this.show_note_actions(window, cx)),
                        ),
                    )
                }
            });
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(bar)
            .children(self.note_ink_bar(cx))
            .children(self.library_entry_form(cx))
            .child(self.render_content(heading, window, cx))
    }

    /// The screen a back step returns to: the section or folder the
    /// current screen was opened from, drawn as it was left. Other screens,
    /// such as a note that linked here, show only their top bar.
    pub(super) fn render_phone_documents_beneath(
        &self,
        library: &Arc<AppSnapshot>,
        phone: &PhoneNavigation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let history = self.history();
        let Some(previous) = history.previous() else {
            return div().flex_1();
        };
        let before = history
            .index()
            .checked_sub(2)
            .and_then(|index| {
                history
                    .destination(&Navigation::Traverse(index))
                    .map(|destination| phone_documents_title(library, &destination.route))
            })
            .map(|label| {
                if label.is_empty() {
                    "Back".to_owned()
                } else {
                    label
                }
            });
        let route = &previous.route;
        let bar = TopBar::new().when_some(before, |bar, label| bar.back(label, |_, _, _| {}));
        let page = div().min_h_0().flex_1().flex().flex_col().child(bar);
        if !route.is_library() {
            return page;
        }
        let scroll = phone.folders.get(route).cloned().unwrap_or_default();
        page.child(self.render_library(library, route, &scroll, window, cx))
    }

    /// The height of one row in the library's lists.
    pub(in crate::ui) fn library_row_height(&self, columns: usize) -> f32 {
        match (columns, self.on_phone()) {
            (3, _) => 108.,
            (_, true) => ROW_HEIGHT,
            _ => 64.,
        }
    }

    /// A section, folder or note as a full-width list row, with its divider
    /// inset past the icon like a UIKit table.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn phone_library_row(
        &self,
        id: SharedString,
        icon_name: &str,
        title: String,
        detail: Option<String>,
        note: bool,
        destination: Route,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.library_context_target(div().id(id), destination.clone(), false, cx)
            .h(px(ROW_HEIGHT))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .bg(rgb(CANVAS))
            .cursor_pointer()
            .active(|row| row.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_shell(window, cx);
                this.navigate(destination.clone(), cx)
            }))
            .child(self.library_icon(icon_name, note))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_color(rgb(TEXT)).child(title))
                            .when_some(detail, |content, detail| {
                                content.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(detail),
                                )
                            }),
                    )
                    .child(icon("chevron-right", 16, MUTED)),
            )
            .into_any_element()
    }
}

/// What the top bar calls `route`: the folder or section it lists, or the
/// tab's name at the library root. A note's reader shows its own title.
fn phone_documents_title(library: &AppSnapshot, route: &Route) -> String {
    match route {
        Route::Library {
            section: Some(section),
            directory,
        } => directory
            .last()
            .map(|name| title_case(name))
            .unwrap_or_else(|| {
                library
                    .section(section)
                    .map(|section| section.label.clone())
                    .unwrap_or_else(|| title_case(section))
            }),
        Route::Note(_) => String::new(),
        _ => PhoneTab::Documents.label().to_owned(),
    }
}
