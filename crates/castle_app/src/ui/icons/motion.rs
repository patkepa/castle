//! Stateful icons. The enclosing button or row supplies the stable GPUI ID.
//! A spring starts at its target on first paint and honours Reduce Motion.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use gpui::{
    AnimationExt, AnimationPhase, Div, LineCap, LineJoin, PathBuilder, PathStyle, Pixels,
    SpringAnimation, SpringConfig, StrokeOptions, Transformation, canvas, div, point, prelude::*,
    px, radians, rgb, size, svg,
};

use super::icon;
use crate::theme::{ACCENT_HOVER, MUTED};

fn transition(active: bool) -> SpringAnimation<bool> {
    SpringAnimation::new(SpringConfig::new(900., 60., 1.))
        .to(active)
        .with_epsilon(0.004)
}

/// The panel already has a spring. Translate the divider over the tinted pane
/// so even a fraction of a pixel of travel is visible on a 1x display.
pub fn sidebar(shown: f32, color: u32) -> Div {
    let offset = 2. * (shown - 1.);
    div()
        .relative()
        .flex_none()
        .size(px(16.))
        .child(
            div()
                .debug_selector(|| "sidebar-glyph-pane".into())
                .absolute()
                .left(px(1.))
                .top(px(2.))
                .bottom(px(2.))
                .w(px(5.25 + offset))
                .rounded_l(px(2.25))
                .bg(rgb(color))
                .opacity(0.32 * shown),
        )
        .child(
            svg()
                .data(include_bytes!("../../../assets/sidebar-frame.svg"))
                .absolute()
                .size_full()
                .text_color(rgb(color)),
        )
        .child(
            svg()
                .data(include_bytes!("../../../assets/sidebar-divider.svg"))
                .absolute()
                .size_full()
                .text_color(rgb(color))
                .with_transformation(Transformation::translate(point(px(offset), px(0.)))),
        )
}

pub fn disclosure(expanded: bool, size: u32, color: u32) -> impl IntoElement {
    icon("chevron-right", size, color).with_spring(
        "disclosure",
        transition(expanded),
        |glyph, phase: AnimationPhase| {
            glyph.with_transformation(Transformation::rotate(radians(phase.0 * FRAC_PI_2)))
        },
    )
}

pub fn pin(subject: String, pinned: bool) -> impl IntoElement {
    // Blueprint's pin points down and left. Stand it upright when pinned.
    icon("pin", 14, MUTED).with_spring(
        subject,
        transition(pinned),
        |glyph, phase: AnimationPhase| {
            let turn = -FRAC_PI_4 * phase.0;
            let scale = phase.interpolate(1., 0.88);
            glyph
                .text_color(phase.interpolate_clamped(rgb(MUTED), rgb(ACCENT_HOVER)))
                .with_transformation(
                    Transformation::scale(size(scale, scale)).with_rotation(radians(turn)),
                )
        },
    )
}

pub fn search(open: bool, color: u32) -> impl IntoElement {
    div().size(px(16.)).flex_none().relative().with_spring(
        "search-dismiss",
        transition(open),
        move |slot, phase: AnimationPhase| {
            let layer = |name: &'static str, amount: f32, turn| {
                let scale = 0.65 + 0.35 * amount;
                icon(name, 16, color)
                    .debug_selector(move || format!("search-glyph-{name}"))
                    .absolute()
                    .with_transformation(
                        Transformation::scale(size(scale, scale))
                            .with_rotation(radians(turn))
                            .with_alpha(amount),
                    )
            };
            let p = phase.0;
            slot.when(p < 1., |slot| {
                slot.child(layer("search", 1. - p, p * FRAC_PI_4))
            })
            .when(p > 0., |slot| {
                slot.child(layer("cross", p, (p - 1.) * FRAC_PI_4))
            })
        },
    )
}

/// Fold the front cover out around its bottom edge.
pub fn folder(open: bool, color: u32) -> impl IntoElement {
    div().size(px(14.)).flex_none().with_spring(
        "folder",
        transition(open),
        move |slot, phase: AnimationPhase| match phase.0 {
            0. => slot.child(icon("folder-close", 14, color)),
            1. => slot.child(icon("folder-open", 14, color)),
            p => slot.child(moving_path(folder_path(p), px(14.), color)),
        },
    )
}

// Interpolate the two covers on Blueprint's 16-unit grid.
fn folder_path(p: f32) -> PathBuilder {
    let at = |x, y| point(px(x), px(y));
    let mut path = PathBuilder::fill();
    let back = 16. - 2. * p;
    path.move_to(at(0., 3.));
    path.curve_to(at(1., 2.), at(0., 2.));
    path.line_to(at(5. - p, 2.));
    path.line_to(at(7. - p, 4.));
    path.line_to(at(back - 1., 4.));
    path.curve_to(at(back, 5.), at(back, 4.));
    path.line_to(at(back, 6.));
    path.line_to(at(3. * p, 6.));
    path.curve_to(at(2.06 * p, 6. + 0.69 * p), at(2.3 * p, 6.));
    path.line_to(at(0., 6. + 6.84 * p));
    path.close();

    path.move_to(at(4. * p, 7.));
    path.line_to(at(16. - p, 7.));
    path.curve_to(at(16., 7. + p), at(16., 7.));
    path.line_to(at(back, 14.));
    path.curve_to(at(back - 1., 15.), at(back, 15.));
    path.line_to(at(1. + p, 15.));
    path.curve_to(at(p, 14.), at(p, 15.));
    path.line_to(at(3.06 * p, 7. + 0.69 * p));
    path.curve_to(at(4. * p, 7.), at(3.3 * p, 7.));
    path.close();
    path
}

/// Overlay the tick on its indicator. Keep the spring mounted when unchecked
/// so reopening a task can reverse an unfinished stroke.
pub fn check(done: bool, side: Pixels, color: u32) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .with_spring(
            "check",
            transition(done),
            move |slot, phase: AnimationPhase| match phase.0 {
                0. => slot,
                1. => slot.child(icon("small-tick", 16, color).size(side)),
                p => slot.child(moving_path(check_path(p, side), side, color)),
            },
        )
}

/// Both legs are diagonal. The first takes three of the eight units of travel.
fn check_path(p: f32, side: Pixels) -> PathBuilder {
    let at = |x, y| point(px(x), px(y));
    let mut path = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: f32::from(side) * 2. / 16.,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }));
    let travel = p * 8.;
    let first = travel.min(3.);
    path.move_to(at(4., 8.));
    path.line_to(at(4. + first, 8. + first));
    if travel > 3. {
        path.line_to(at(4. + travel, 14. - travel));
    }
    path
}

/// Only the intermediate frames need paths. At rest use the cached Blueprint
/// SVGs so lists of completed tasks and pinned folders stay inexpensive.
fn moving_path(mut path: PathBuilder, side: Pixels, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            path.scale(f32::from(side) / 16.);
            path.translate(bounds.origin);
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color));
            }
        },
    )
    .size(side)
    .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, ContentMask, PaintedPath};

    #[test]
    fn the_folder_and_tick_have_visible_outlines_throughout_the_transition() {
        let mask = ContentMask {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(16.), px(16.))),
        };
        // Include the corner where the tick switches from its short to its long leg.
        for p in [0.01, 0.25, 0.375, 0.5, 0.75, 0.99] {
            for path in [folder_path(p), check_path(p, px(16.))] {
                let path = path.build().unwrap();
                let painted = PaintedPath::new(path, 1., mask, rgb(MUTED).into());
                assert!(painted.tile_count() > 0, "missing outline at {p}");
            }
        }
    }
}
