use castle_runtime::{AppSnapshot, Shortcut};
use gpui::{Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{CastleApp, elastic::elastic};
use crate::{route::Route, theme::*};

impl CastleApp {
    pub(super) fn render_home(
        &self,
        library: &AppSnapshot,
        window: &gpui::Window,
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
            .overflow_y_scroll()
            .track_scroll(&self.home_scroll);
        let stretch = |page| elastic(page, &self.home_scroll, &self.home_stretch);
        let Some(selected) = selected else {
            return stretch(
                page.child(
                    div()
                        .p_8()
                        .child(div().text_xl().child("No shortcuts configured"))
                        .child(div().text_sm().text_color(rgb(MUTED)).child(
                            "Add a shortcut collection Markdown file under library/shortcuts/.",
                        )),
                ),
            )
            .into_any_element();
        };

        let sidebar = if self.sidebar_collapsed() {
            60.
        } else {
            super::view_settings::SIDEBAR_WIDTH
        };
        let available = (f32::from(window.viewport_size().width) - sidebar - 40.).max(1.);
        let max_columns = ((available + 8.) / 100.).floor().max(1.) as usize;
        let tabs = div()
            .id("shortcut-tabs")
            .overflow_x_scroll()
            .flex_none()
            .bg(rgb(NAV))
            .flex()
            .border_b_1()
            .border_color(rgb(LINE))
            .children(collections.iter().map(|collection| {
                let id = collection.id.clone();
                let active = id == selected.id;
                div()
                    .id(SharedString::from(format!("shortcut-collection-{id}")))
                    .tab_index(0)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(128.))
                    .h(px(40.))
                    .px(px(18.))
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .bg(rgb(if active { CANVAS } else { NAV }))
                    .hover(|style| style.bg(rgb(HOVER)))
                    .focus(|style| style.bg(rgb(HOVER)))
                    .text_color(rgb(if active { TEXT } else { MUTED }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shortcut_collection = Some(id.clone());
                        cx.notify();
                    }))
                    .child(collection.label.clone())
            }));

        div()
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .child(tabs)
            .child(stretch(
                page.child(
                    div().flex().flex_col().gap_4().p_5().children(
                        group_shortcuts(&selected.shortcuts)
                            .into_iter()
                            .enumerate()
                            .map(|(category_index, (category, shortcuts))| {
                                let columns = max_columns.min(shortcuts.len());
                                let hue = category_hue(category, category_index);
                                let side = (available + 8.) / columns as f32 - 8.;
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(9.))
                                            .child(
                                                div()
                                                    .size(px(9.))
                                                    .bg(gpui::hsla(hue, 0.68, 0.58, 0.86)),
                                            )
                                            .font_weight(FontWeight::EXTRA_BOLD)
                                            .text_size(px(13.))
                                            .child(category.to_uppercase())
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .h(px(1.))
                                                    .bg(gpui::hsla(hue, 0.58, 0.58, 0.38)),
                                            ),
                                    )
                                    .child(div().grid().grid_cols(columns as u16).gap_2().children(
                                        shortcuts.into_iter().map(|(index, shortcut)| {
                                            self.shortcut_tile(
                                                library,
                                                shortcut,
                                                side,
                                                hue,
                                                index * 157 + category_index * 389,
                                                cx,
                                            )
                                        }),
                                    ))
                            }),
                    ),
                ),
            ))
            .into_any_element()
    }

    fn shortcut_tile(
        &self,
        library: &AppSnapshot,
        shortcut: &Shortcut,
        side: f32,
        hue: f32,
        seed_offset: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let href = shortcut.href.clone();
        let external = href.starts_with("https://") || href.starts_with("http://");
        let route = Route::from_path(&href, |path| {
            library.note_by_route(path).map(|note| note.id.clone())
        });
        div()
            .id(SharedString::from(format!("shortcut-{href}")))
            .group("shortcut-tile")
            .tab_index(0)
            .w_full()
            .h(px(side))
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(gpui::hsla(hue, 0.38, 0.48, 0.28))
            .bg(rgb(PANEL))
            .p_3()
            .cursor_pointer()
            .hover(|style| {
                style
                    .border_color(gpui::hsla(hue, 0.52, 0.58, 0.46))
                    .bg(rgb(HOVER))
            })
            .focus(|style| style.border_color(gpui::hsla(hue, 0.58, 0.60, 0.58)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if external {
                    cx.open_url(&href);
                } else {
                    this.navigate(route.clone(), cx);
                    if this.route != Route::Home {
                        this.focus_shell(window, cx);
                    }
                }
            }))
            .child(
                div()
                    .absolute()
                    .inset(px(7.))
                    .opacity(0.9)
                    .group_hover("shortcut-tile", |art| art.opacity(1.))
                    .child(shortcut_art(shortcut, hue, seed_offset as u32)),
            )
            .child(
                div()
                    .relative()
                    .when(cfg!(target_os = "ios"), |label| {
                        label.w_full().whitespace_normal()
                    })
                    .text_center()
                    .text_size(px(20.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(shortcut.label.clone()),
            )
    }
}

fn group_shortcuts(shortcuts: &[Shortcut]) -> Vec<(&str, Vec<(usize, &Shortcut)>)> {
    let mut groups: Vec<(&str, Vec<(usize, &Shortcut)>)> = Vec::new();
    for (index, shortcut) in shortcuts.iter().enumerate() {
        if let Some((_, group)) = groups
            .iter_mut()
            .find(|(category, _)| *category == shortcut.category)
        {
            group.push((index, shortcut));
        } else {
            groups.push((&shortcut.category, vec![(index, shortcut)]));
        }
    }
    groups
}

fn shortcut_seed(text: &str) -> u32 {
    text.chars().fold(17, |hash, ch| {
        (hash * 31 + u32::from(ch.encode_utf16(&mut [0; 2])[0])) % 9973
    })
}

fn category_hue(category: &str, index: usize) -> f32 {
    let hues = [
        204, 18, 142, 288, 54, 232, 96, 332, 176, 30, 258, 118, 304, 70, 214, 350,
    ];
    ((hues[index % hues.len()]
        + index / hues.len() * 23
        + shortcut_seed(category) as usize % 9
        + 356)
        % 360) as f32
        / 360.
}

// The same seeded tetrominoes and walks used by the web shortcut grid.
fn shortcut_art(shortcut: &Shortcut, hue: f32, offset: u32) -> impl IntoElement {
    use gpui::{Bounds, canvas, fill, hsla, point, size};
    let mut seed = shortcut_seed(&format!(
        "{}:{}:{}",
        shortcut.category, shortcut.label, shortcut.href
    )) * 97
        + offset;
    let mut next = |limit: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed % limit
    };
    let mut pixels = [None; 100];
    let mut put = |x: i32, y: i32, color: usize| {
        if (0..10).contains(&x) && (0..10).contains(&y) {
            pixels[(10 * y + x) as usize] = Some(color % 3);
        }
    };
    let shapes = [
        [(0, 0), (1, 0), (0, 1), (1, 1)],
        [(0, 0), (1, 0), (2, 0), (3, 0)],
        [(0, 0), (0, 1), (0, 2), (1, 2)],
        [(1, 0), (0, 1), (1, 1), (2, 1)],
        [(1, 0), (2, 0), (0, 1), (1, 1)],
        [(0, 0), (1, 0), (1, 1), (2, 1)],
    ];
    for _ in 0..5 + next(5) {
        let mut shape = shapes[next(6) as usize];
        for _ in 0..next(4) {
            shape = shape.map(|(x, y)| (y, -x));
        }
        let min_x = shape.iter().map(|p| p.0).min().unwrap();
        let min_y = shape.iter().map(|p| p.1).min().unwrap();
        let shape = shape.map(|(x, y)| (x - min_x, y - min_y));
        let x = next(10 - shape.iter().map(|p| p.0 as u32).max().unwrap()) as i32;
        let y = next(10 - shape.iter().map(|p| p.1 as u32).max().unwrap()) as i32;
        let color = next(3) as usize;
        for (i, (dx, dy)) in shape.into_iter().enumerate() {
            put(x + dx, y + dy, color + i);
        }
    }
    let directions = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    for walk in 0..2 + next(4) {
        let (mut x, mut y, mut dir) = (next(10) as i32, next(10) as i32, next(4) as usize);
        for step in 0..5 + next(12) {
            let color = (walk + step) as usize;
            let (dx, dy) = directions[dir];
            put(x, y, color);
            if next(100) < 28 {
                let sign = if next(2) == 0 { 1 } else { -1 };
                put(x + dy * sign, y - dx * sign, color);
            }
            if next(100) < 42 {
                dir = (dir + if next(2) == 0 { 1 } else { 3 }) % 4;
            }
            x += directions[dir].0;
            y += directions[dir].1;
            if !(0..10).contains(&x) || !(0..10).contains(&y) {
                x = x.clamp(0, 9);
                y = y.clamp(0, 9);
                dir = (dir + 2) % 4;
            }
        }
    }
    for _ in 0..5 + next(8) {
        let x = next(10) as i32;
        let y = next(10) as i32;
        let (dx, dy) = directions[next(4) as usize];
        for step in 0..1 + next(3) as i32 {
            let (x, y) = (x + dx * step, y + dy * step);
            if (0..10).contains(&x) && (0..10).contains(&y) {
                pixels[(y * 10 + x) as usize] = None;
            }
        }
    }
    let target = match next(100) {
        0..18 => 8 + next(13),
        18..38 => 21 + next(17),
        38..65 => 38 + next(20),
        65..86 => 58 + next(18),
        _ => 76 + next(17),
    };
    let mut filled = pixels.iter().flatten().count() as u32;
    while filled > target {
        if pixels[next(100) as usize].take().is_some() {
            filled -= 1;
        }
    }
    while filled < target {
        let cell = &mut pixels[next(100) as usize];
        if cell.is_none() {
            *cell = Some(next(3) as usize);
            filled += 1;
        }
    }
    let spread = (12 + shortcut_seed(&shortcut.category) % 12) as f32 / 360.;
    let colors = [
        hsla(hue, 0.58, 0.50, 0.34),
        hsla((hue + spread) % 1., 0.56, 0.45, 0.30),
        hsla((hue - spread).rem_euclid(1.), 0.46, 0.55, 0.27),
    ];
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.paint_quad(fill(bounds, rgb(0x0f1115)));
            let step = bounds.size.width / 10.;
            for (index, color) in pixels.iter().enumerate() {
                if let Some(color) = color {
                    let origin = bounds.origin
                        + point(step * (index % 10) as f32, step * (index / 10) as f32);
                    window.paint_quad(fill(
                        Bounds::new(origin, size(step - px(1.), step - px(1.))),
                        colors[*color],
                    ));
                }
            }
        },
    )
    .size_full()
}
