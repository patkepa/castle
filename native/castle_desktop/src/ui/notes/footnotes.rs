use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Div, FocusHandle, MouseButton, Pixels, ScrollHandle, SharedString,
    Stateful, Window, canvas, div, prelude::*, px, rgb,
};

use crate::{
    theme::{ACCENT_HOVER, LINE, MUTED, TEXT},
    ui::markdown::{Block, Footnote},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Definition(usize),
    Reference(usize, usize),
}

impl Target {
    fn id(self) -> SharedString {
        match self {
            Self::Definition(number) => format!("footnote-{number}").into(),
            Self::Reference(number, occurrence) => {
                format!("footnote-{number}-reference-{occurrence}").into()
            }
        }
    }
}

struct Location {
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
}

#[derive(Default)]
struct Layout {
    scroll: Option<ScrollHandle>,
    targets: HashMap<Target, Location>,
}

#[derive(Clone, Default)]
pub(in crate::ui) struct FootnoteNavigation(Rc<RefCell<Layout>>);

impl FootnoteNavigation {
    pub(in crate::ui) fn for_scroll(scroll: ScrollHandle) -> Self {
        Self(Rc::new(RefCell::new(Layout {
            scroll: Some(scroll),
            targets: HashMap::new(),
        })))
    }

    fn jump(&self, target: Target, window: &mut Window, cx: &mut App) {
        let layout = self.0.borrow();
        let (Some(scroll), Some(location)) = (&layout.scroll, layout.targets.get(&target)) else {
            return;
        };
        let mut offset = scroll.offset();
        offset.y = (offset.y + scroll.bounds().center().y - location.bounds.center().y)
            .clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(offset);
        location.focus.focus(window, cx);
        window.refresh();
    }
}

#[derive(IntoElement)]
pub(in crate::ui) struct FootnoteScroll {
    pub(in crate::ui) content: Stateful<Div>,
    pub(in crate::ui) navigation: FootnoteNavigation,
}

impl RenderOnce for FootnoteScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_state(cx, |_, _| ScrollHandle::new());
        let scroll = state.read(cx);
        self.navigation.0.borrow_mut().scroll = Some(scroll.clone());
        self.content.track_scroll(scroll)
    }
}

#[derive(IntoElement)]
struct FootnoteAnchor {
    target: Target,
    destination: Option<Target>,
    navigation: FootnoteNavigation,
    content: Div,
    canvas: bool,
}

impl RenderOnce for FootnoteAnchor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.target.id();
        let interactive = self.destination.is_some();
        let state = window.use_keyed_state(id.clone(), cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(interactive)
        });
        let focus = state.read(cx).clone();
        let navigation = self.navigation;
        let target = self.target;
        self.content
            .id(id)
            .relative()
            .track_focus(&focus)
            .focus(|style| style.text_color(rgb(TEXT)).underline())
            .when_some(self.destination, |content, destination| {
                let navigation = navigation.clone();
                content
                    .cursor_pointer()
                    .text_color(rgb(ACCENT_HOVER))
                    .hover(|style| style.text_color(rgb(TEXT)).underline())
                    .when(self.canvas, |content| {
                        content.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    })
                    .on_click(move |_, window, cx| {
                        if self.canvas {
                            cx.stop_propagation();
                        }
                        navigation.jump(destination, window, cx);
                    })
            })
            .child(
                canvas(
                    move |bounds, _, _| {
                        navigation
                            .0
                            .borrow_mut()
                            .targets
                            .insert(target, Location { bounds, focus });
                    },
                    |_, (), _, _| (),
                )
                .absolute()
                .inset_0(),
            )
    }
}

pub(in crate::ui) fn render_reference(
    number: usize,
    occurrence: usize,
    navigation: Option<&FootnoteNavigation>,
    canvas: bool,
) -> AnyElement {
    let marker = div()
        .text_xs()
        .line_height(px(14.))
        .when(canvas, |marker| marker.line_height(gpui::rems(0.875)))
        .child(number.to_string());
    let Some(navigation) = navigation else {
        return marker.into_any_element();
    };
    FootnoteAnchor {
        target: Target::Reference(number, occurrence),
        destination: Some(Target::Definition(number)),
        navigation: navigation.clone(),
        content: marker,
        canvas,
    }
    .into_any_element()
}

pub(in crate::ui) fn render_section(
    notes: Vec<Footnote>,
    navigation: Option<&FootnoteNavigation>,
    canvas: bool,
    mut render: impl FnMut(Vec<Block>) -> Vec<AnyElement>,
) -> Div {
    div()
        .mt_5()
        .pt_3()
        .border_t_1()
        .when(canvas, |section| section.border_t(gpui::rems(1. / 16.)))
        .border_color(rgb(LINE))
        .flex()
        .flex_col()
        .gap_3()
        .child(div().text_sm().text_color(rgb(MUTED)).child("Footnotes"))
        .children(notes.into_iter().map(|note| {
            let number = note.number;
            let marker = div()
                .text_sm()
                .text_color(rgb(MUTED))
                .child(format!("{number}."));
            let marker = match navigation {
                Some(navigation) => FootnoteAnchor {
                    target: Target::Definition(number),
                    destination: None,
                    navigation: navigation.clone(),
                    content: marker,
                    canvas,
                }
                .into_any_element(),
                None => marker.into_any_element(),
            };
            div()
                .id(("footnote-entry", number))
                .flex()
                .items_start()
                .gap_2()
                .child(marker)
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(render(note.blocks))
                        .when_some(navigation, |body, navigation| {
                            body.child(div().flex().flex_wrap().gap_2().children(
                                (1..=note.references).map(|occurrence| {
                                    let target = Target::Reference(number, occurrence);
                                    div()
                                        .id(("footnote-back", occurrence))
                                        .tab_index(0)
                                        .text_xs()
                                        .cursor_pointer()
                                        .text_color(rgb(ACCENT_HOVER))
                                        .focus(|style| style.text_color(rgb(TEXT)).underline())
                                        .when(canvas, |link| {
                                            link.on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                        })
                                        .on_click({
                                            let navigation = navigation.clone();
                                            move |_, window, cx| {
                                                if canvas {
                                                    cx.stop_propagation();
                                                }
                                                navigation.jump(target, window, cx);
                                            }
                                        })
                                        .child(if occurrence == 1 {
                                            "↩".into()
                                        } else {
                                            format!("↩{occurrence}")
                                        })
                                }),
                            ))
                        }),
                )
        }))
}
