//! The ink swatches and the hue/saturation wheel. Brightness is independent
//! so dragging to black and back keeps the position on the wheel.
use super::{Act, Action, Panel, Toolbar, activate, button, panel, swatch};
use crate::{
    theme::*,
    ui::{CastleApp, icons::icon},
};
use castle_runtime::UpdateViewPreference;
use gpui::{
    Bounds, Context, Div, HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, RenderImage, Role, Size, TouchDragEvent, TouchPhase, canvas, div,
    hsla, img, linear_color_stop, linear_gradient, prelude::*, px, rgb,
};
use std::{
    cell::Cell,
    f32::consts::TAU,
    rc::Rc,
    sync::{Arc, LazyLock},
};

const COLORS: [(&str, u32); 8] = [
    ("Red", 0xff746b),
    ("Orange", 0xffa456),
    ("Yellow", 0xffda58),
    ("Green", 0x62d997),
    ("Blue", 0x65b3ff),
    ("Purple", 0xbb93ff),
    ("White", TEXT),
    ("Black", 0x121212),
];

#[derive(Clone, Copy)]
pub(in crate::ui) struct Color {
    hue: f32,
    saturation: f32,
    brightness: f32,
}

impl From<u32> for Color {
    fn from(value: u32) -> Self {
        let rgb = rgb(value);
        let brightness = rgb.r.max(rgb.g).max(rgb.b);
        let min = rgb.r.min(rgb.g).min(rgb.b);
        Self {
            hue: Hsla::from(rgb).h,
            saturation: if brightness == 0. {
                0.
            } else {
                1. - min / brightness
            },
            brightness,
        }
    }
}

impl Color {
    fn wheel(x: f32, y: f32, brightness: f32) -> Self {
        // Keep the primary and secondary colors exact at half brightness.
        let turns = f64::from(-y).atan2(f64::from(x)) / std::f64::consts::TAU;
        Self {
            hue: turns.rem_euclid(1.) as f32,
            saturation: x.hypot(y).min(1.),
            brightness,
        }
    }

    pub(super) fn rgb(self) -> u32 {
        let hue = hsla(self.hue, 1., 0.5, 1.).to_rgb();
        let channel =
            |v: f32| (255. * self.brightness * (1. - self.saturation * (1. - v))).round() as u8;
        u32::from_be_bytes([0, channel(hue.r), channel(hue.g), channel(hue.b)])
    }
}

// One full-brightness texture for every tool, display scale and thumbnail.
static WHEEL: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let pixels = image::RgbaImage::from_fn(384, 384, |x, y| {
        let axis = |n: u32| (n as f32 + 0.5) / 192. - 1.;
        let [_, r, g, b] = Color::wheel(axis(x), axis(y), 1.).rgb().to_be_bytes();
        // GPUI takes BGRA. The image element clips the edge of the circle.
        image::Rgba([b, g, r, 255])
    });
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
});

pub(super) fn divider() -> Div {
    div().mx(px(5.)).my(px(3.)).h(px(1.)).bg(rgb(LINE))
}

impl Toolbar<'_> {
    pub(super) fn colors(&self, room: Size<Pixels>, saved: &[u32], cx: &Context<CastleApp>) -> Div {
        let side = self.action;
        let width = side * 5.;
        let current = self.tools.style().color;
        let color = current.rgb();
        let mut controls = div().flex().flex_col().w(width);
        let mut picker = panel();
        if self.tools.panel == Some(Panel::Wheel) {
            let saved_height = if saved.is_empty() {
                px(0.)
            } else {
                side + px(7.)
            };
            let space = room.height - side * 2. - saved_height - px(24.);
            let across = space < px(100.) && room.width >= width + px(110.);
            let diameter = if across {
                (room.height.min(room.width - width) - px(24.)).min(width)
            } else {
                space.min(width - px(16.))
            }
            .max(px(72.));
            let wheel = wheel(current, diameter, self.act.clone());
            controls = controls.child(self.wheel_header(color, saved.contains(&color), cx));
            if across {
                picker = picker.flex_row().items_center().child(wheel);
            } else {
                controls = controls.child(wheel);
            }
            controls = controls.child(brightness(current, width, side, self.act.clone()));
        } else {
            controls = controls
                .children(COLORS.chunks(4).map(|row| {
                    div().flex().children(row.iter().map(|&(label, value)| {
                        self.bind(
                            button(label, label, side, color == value)
                                .w(width / 4.)
                                .child(swatch(value)),
                            Action::Color(value.into()),
                        )
                    }))
                }))
                .child(divider())
                .child(
                    self.bind(
                        button("ink-wheel", "Color wheel", side, false)
                            .w(width)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(px(12.))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child(img(WHEEL.clone()).size(px(18.)).rounded_full())
                                    .child("Color wheel")
                                    .child(icon("chevron-right", 12, MUTED)),
                            ),
                        Action::Wheel,
                    ),
                );
        }
        if !saved.is_empty() {
            controls = controls
                .child(divider())
                .child(self.saved_colors(saved, color));
        }
        picker.child(controls)
    }

    fn wheel_header(&self, color: u32, saved: bool, cx: &Context<CastleApp>) -> Div {
        let app = cx.weak_entity();
        let act = self.act.clone();
        let label = if saved { "Remove" } else { "Save" };
        let save = button(
            "ink-save-color",
            format!("{label} color #{color:06X}"),
            self.action,
            false,
        )
        .w(px(56.))
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(if saved { MUTED } else { ACCENT_HOVER }))
                .child(label),
        );
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(self.bind(
                button("ink-swatches", "Back to swatches", self.action, false).child(icon(
                    "chevron-left",
                    14,
                    TEXT_SECONDARY,
                )),
                Action::Wheel,
            ))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(TEXT))
                    .child(format!("#{color:06X}")),
            )
            .child(activate(save, move |window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.update_preference(
                        UpdateViewPreference::DrawingColor {
                            color,
                            saved: !saved,
                        },
                        cx,
                    )
                });
                if !saved {
                    act(Action::SavedPage(0), window, cx);
                }
            }))
    }

    // Keep every saved swatch reachable without making the picker taller.
    fn saved_colors(&self, saved: &[u32], color: u32) -> Div {
        let paged = saved.len() > 5;
        let count = if paged { 3 } else { 5 };
        let pages = saved.len().div_ceil(count);
        let page = self.tools.saved_page.min(pages - 1);
        let arrow = |id, label, glyph, next| {
            self.bind(
                button(id, label, self.action, false).child(icon(glyph, 13, MUTED)),
                Action::SavedPage(next),
            )
        };
        div()
            .flex()
            .when(paged, |row| {
                row.child(arrow(
                    "ink-previous",
                    "Previous saved colors",
                    "chevron-left",
                    (page + pages - 1) % pages,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .children(saved.iter().skip(page * count).take(count).map(|&value| {
                        self.bind(
                            button(
                                format!("ink-saved-{value:06x}"),
                                format!("Saved color #{value:06X}"),
                                self.action,
                                value == color,
                            )
                            .child(swatch(value)),
                            Action::Color(value.into()),
                        )
                    })),
            )
            .when(paged, |row| {
                row.child(arrow(
                    "ink-next",
                    "Next saved colors",
                    "chevron-right",
                    (page + 1) % pages,
                ))
            })
    }
}

fn handle(x: Pixels, y: Pixels, color: Color) -> Div {
    div()
        .absolute()
        .left(x - px(8.))
        .top(y - px(8.))
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(rgb(CANVAS))
        .child(
            div()
                .size_full()
                .rounded_full()
                .border_2()
                .border_color(rgb(TEXT))
                .bg(rgb(color.rgb())),
        )
}

fn wheel(color: Color, diameter: Pixels, act: Act) -> Div {
    let (sin, cos) = (color.hue * TAU).sin_cos();
    let radius = diameter / 2.;
    div().p(px(8.)).flex().justify_center().child(
        div()
            .id("ink-wheel-disk")
            .debug_selector(|| "ink-wheel-disk".into())
            .role(Role::ColorWell)
            .aria_label("Hue and saturation")
            .aria_value(format!("#{:06X}", color.rgb()))
            .relative()
            .size(diameter)
            .cursor_crosshair()
            .child(img(WHEEL.clone()).size_full().rounded_full())
            .child(handle(
                radius * (1. + cos * color.saturation),
                radius * (1. - sin * color.saturation),
                color,
            ))
            .child(drag("ink-hue", act, move |bounds, at| {
                let d = at - bounds.center();
                let r = bounds.size.width / 2.;
                Color::wheel(d.x / r, d.y / r, color.brightness)
            })),
    )
}

fn brightness(color: Color, width: Pixels, height: Pixels, act: Act) -> impl IntoElement {
    let track = width - px(24.);
    let full = Color {
        brightness: 1.,
        ..color
    };
    div()
        .id("ink-brightness")
        .debug_selector(|| "ink-brightness".into())
        .role(Role::Slider)
        .aria_label("Brightness")
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .aria_numeric_value(f64::from(color.brightness) * 100.)
        .relative()
        .h(height)
        .w(width)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .child(
            div()
                .w(track)
                .h(px(12.))
                .rounded_full()
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(rgb(0), 0.),
                    linear_color_stop(rgb(full.rgb()), 1.),
                ))
                .border_1()
                .border_color(gpui::rgba(0xffffff44)),
        )
        .child(handle(
            px(12.) + track * color.brightness,
            height / 2.,
            color,
        ))
        .child(drag("ink-value", act, move |bounds, at| {
            let brightness = ((at.x - bounds.left() - px(12.)) / track).clamp(0., 1.);
            Color {
                brightness,
                ..color
            }
        }))
}

/// Track the gesture from its initial control, even beyond the edge. A drag
/// across the other control or the page must never start a second gesture.
fn drag(
    id: &'static str,
    act: Act,
    pick: impl Fn(Bounds<Pixels>, Point<Pixels>) -> Color + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let held = window.use_keyed_state(id, cx, |_, _| Cell::new(false));
            (window.insert_hitbox(bounds, HitboxBehavior::Normal), held)
        },
        move |bounds, (hitbox, held), window, _| {
            // Redraw continuously but save only the final choice in the project.
            let choose = Rc::new(
                move |at, commit: bool, window: &mut gpui::Window, cx: &mut gpui::App| {
                    cx.stop_propagation();
                    let color = pick(bounds, at);
                    let action = if commit {
                        Action::Color(color)
                    } else {
                        Action::PreviewColor(color)
                    };
                    act(action, window, cx);
                },
            );
            let (start, down, field) = (choose.clone(), held.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left && field.is_hovered(window) {
                    down.read(cx).set(true);
                    window.prevent_default();
                    start(event.position, false, window, cx);
                }
            });
            let (change, moving) = (choose.clone(), held.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() && moving.read(cx).get() {
                    if event.pressed_button == Some(MouseButton::Left) {
                        change(event.position, false, window, cx);
                    } else {
                        moving.read(cx).set(false);
                    }
                }
            });
            let finish = choose.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase.capture()
                    && event.button == MouseButton::Left
                    && held.read(cx).replace(false)
                {
                    finish(event.position, true, window, cx);
                }
            });
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if phase.bubble()
                    && hitbox.is_hovered(window)
                    && event.phase != TouchPhase::Cancelled
                {
                    window.prevent_default();
                    choose(event.position, event.phase == TouchPhase::Ended, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

#[test]
fn wheel_preserves_preset_and_saved_rgb_values() {
    for rgb in COLORS
        .iter()
        .map(|&(_, color)| color)
        .chain([0, 0x808080, 0x00a3c4, 0x0301fe])
    {
        assert_eq!(Color::from(rgb).rgb(), rgb);
    }
    assert_eq!(Color::wheel(0., 0., 1.).rgb(), 0xffffff);
    assert_eq!(Color::wheel(2., 0., 1.).rgb(), 0xff0000);
    assert_eq!(Color::wheel(-1., 0., 0.5).rgb(), 0x008080);
}
