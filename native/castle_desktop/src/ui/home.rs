use castle_runtime::{AppSnapshot, Shortcut};
use gpui::{Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb};

use super::CastleApp;
use crate::{route::Route, theme::*};

impl CastleApp {
    pub(super) fn render_home(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let collections = &library.shortcut_collections;
        let selected = collections
            .iter()
            .find(|collection| Some(&collection.id) == self.shortcut_collection.as_ref())
            .or_else(|| collections.first());

        let page = div()
            .id("home-shortcuts")
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .overflow_y_scroll();
        let Some(selected) = selected else {
            return page.child(
                div()
                    .p_8()
                    .child(div().text_xl().child("No shortcuts configured"))
                    .child(div().text_sm().text_color(rgb(MUTED)).child(
                        "Add a shortcut collection Markdown file under library/shortcuts/.",
                    )),
            );
        };

        let tabs = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .children(collections.iter().map(|collection| {
                let id = collection.id.clone();
                let active = id == selected.id;
                div()
                    .id(SharedString::from(format!("shortcut-collection-{id}")))
                    .tab_index(0)
                    .rounded_md()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .bg(rgb(if active { ACTIVE } else { CANVAS }))
                    .hover(|style| style.bg(rgb(HOVER)))
                    .focus(|style| style.bg(rgb(HOVER)))
                    .text_color(rgb(if active { TEXT } else { TEXT_SECONDARY }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shortcut_collection = Some(id.clone());
                        cx.notify();
                    }))
                    .child(collection.label.clone())
            }));

        page.child(tabs).child(
            div().flex().flex_col().gap_6().p_6().children(
                group_shortcuts(&selected.shortcuts)
                    .into_iter()
                    .map(|(category, shortcuts)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(category.to_owned()),
                            )
                            .child(
                                div().flex().flex_wrap().gap_3().children(
                                    shortcuts
                                        .into_iter()
                                        .map(|shortcut| self.shortcut_tile(library, shortcut, cx)),
                                ),
                            )
                    }),
            ),
        )
    }

    fn shortcut_tile(
        &self,
        library: &AppSnapshot,
        shortcut: &Shortcut,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let href = shortcut.href.clone();
        let external = href.starts_with("https://") || href.starts_with("http://");
        let route = Route::from_path(&href, |path| {
            library.note_by_route(path).map(|note| note.id.clone())
        });
        div()
            .id(SharedString::from(format!("shortcut-{href}")))
            .tab_index(0)
            .w(px(224.0))
            .flex()
            .flex_col()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .p_3()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(HOVER)))
            .focus(|style| style.border_color(rgb(ACCENT)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if external {
                    cx.open_url(&href);
                } else {
                    this.navigate(route.clone(), cx);
                    if this.route != Route::Home {
                        this.focus_shell(window);
                    }
                }
            }))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(shortcut.label.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(shortcut.description.clone()),
            )
    }
}

fn group_shortcuts(shortcuts: &[Shortcut]) -> Vec<(&str, Vec<&Shortcut>)> {
    let mut groups: Vec<(&str, Vec<&Shortcut>)> = Vec::new();
    for shortcut in shortcuts {
        if let Some((_, group)) = groups
            .iter_mut()
            .find(|(category, _)| *category == shortcut.category)
        {
            group.push(shortcut);
        } else {
            groups.push((&shortcut.category, vec![shortcut]));
        }
    }
    groups
}
