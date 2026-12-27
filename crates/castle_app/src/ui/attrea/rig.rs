//! Draw from the original illustrations, in model.js's 1254-unit coordinates.
//! No previous frame or backing image participates in the next draw.
use gpui::RenderImage;
use resvg::{
    tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Stroke, Transform},
    usvg::{Node, Tree},
};
use std::sync::{Arc, LazyLock};

use super::motion::{Clip, Pose, ease};
use crate::ui::media::svg::rendered_frame;

static PARTS: LazyLock<Tree> = LazyLock::new(|| {
    Tree::from_data(
        include_bytes!("../../../assets/attrea/parts.svg"),
        &Default::default(),
    )
    .expect("bundled Attrea artwork")
});

fn part(name: &str) -> &'static Node {
    PARTS
        .node_by_id(name)
        .unwrap_or_else(|| panic!("missing Attrea layer {name}"))
}

fn path(name: &str) -> &'static Path {
    let Node::Path(path) = part(name) else {
        panic!("expected path for {name}")
    };
    path.data()
}

fn draw(image: &mut Pixmap, name: &str, transform: Transform) {
    let node = part(name);
    // render_node places the bounding box at zero. Restore the authored pivot.
    if let Some(bounds) = node.abs_layer_bounding_box() {
        resvg::render_node(
            node,
            transform.pre_translate(bounds.x(), bounds.y()),
            &mut image.as_mut(),
        );
    }
}

fn white(alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(255, 255, 255, alpha);
    paint
}

fn scale_at(m: Transform, sx: f32, sy: f32, x: f32, y: f32) -> Transform {
    m.pre_translate(x, y)
        .pre_scale(sx, sy)
        .pre_translate(-x, -y)
}

fn eye(image: &mut Pixmap, face: Transform, p: &Pose, index: usize, mask: &mut Mask) {
    let (name, x, y, pivot, iris, travel, dir) = if index == 0 {
        ("Far", 456., 714., 520., 464., 32., -1.)
    } else {
        ("Near", 707., 684., 610., 714., 45., 1.)
    };
    let socket = scale_at(face, 1. - dir * p.yaw * 0.052, 1., pivot, y);
    let frame = socket
        .pre_translate(0., 7. * p.smile - 8. * p.shock)
        .pre_rotate_at(dir * 3. * p.smile, x, y);
    let open = p.lids[index] * (1. + 0.15 * p.shock - 0.10 * p.smile);
    if open < 0.09 {
        let closed = if p.lids[1 - index] > 0.7 {
            scale_at(frame, 1., -1., x, y + 14.).pre_rotate_at(-8., x, y + 14.)
        } else {
            frame
        };
        draw(image, &format!("{name}-closed"), closed);
    } else {
        // Only the aperture compresses. The pupil and catchlight travel
        // behind it at full height, including during a half blink.
        let lid = scale_at(frame, 1., open, x, y + 21.);
        let aperture = path(&format!("{name}-aperture"));
        image.fill_path(aperture, &white(255), FillRule::Winding, lid, None);
        mask.clear();
        mask.fill_path(aperture, FillRule::Winding, true, lid);
        let k = 1. - 0.22 * p.shock + 0.045 * p.smile;
        let pupil = frame
            .pre_translate(iris + travel * p.gaze[0], y + 30. * p.gaze[1])
            .pre_scale(k, k);
        let mut ink = Paint::default();
        ink.set_color_rgba8(6, 6, 9, 255);
        image.fill_path(
            path(&format!("{name}-pupil")),
            &ink,
            FillRule::Winding,
            pupil,
            Some(mask),
        );
        image.fill_path(
            path("spark"),
            &white(255),
            FillRule::Winding,
            pupil,
            Some(mask),
        );
        draw(image, &format!("{name}-lash"), lid);
    }
    draw(
        image,
        &format!("{name}-brow"),
        socket
            .pre_translate(0., -29. * p.brows[index])
            .pre_rotate_at(dir * 4. * p.smile, x, y - 118.),
    );
}

fn mouth(image: &mut Pixmap, p: &Pose, face: Transform) {
    let smile = p.smile.max(0.);
    let round = (-p.smile).max(0.);
    let w = 43. + 37. * smile + 21. * p.open - 29. * round;
    let arch = 2. + 27. * smile;
    let tip = -27. - 9. * smile + 14. * round;
    let lip = 10. - 8. * round;
    let gap = 57. * p.open;
    let mut line = PathBuilder::new();
    line.move_to(-w, lip);
    line.quad_to(0., arch - gap * 0.56, w, tip);
    line.cubic_to(
        w - 8. + 12. * p.open,
        tip + 27. + gap,
        -w * 0.12,
        19. + arch + gap,
        -w + 10.,
        lip + 11.,
    );
    line.close();
    let m = face
        .pre_translate(611. + p.yaw * 7., 848. - 5. * smile + 5. * p.open)
        .pre_rotate(-4. * smile);
    image.fill_path(
        &line.finish().unwrap(),
        &white(255),
        FillRule::Winding,
        m,
        None,
    );
}

fn portrait(image: &mut Pixmap, root: Transform, p: &Pose, mask: &mut Mask) {
    let (sin, cos) = p.angle.to_radians().sin_cos();
    let gravity = 2.5 * (1. - cos);
    let k = 1. - 0.16 * sin.abs();
    let place = root
        .pre_translate(627. + p.x * 1254., 627. + p.y * 1254.)
        .pre_rotate(p.angle)
        .pre_scale(k, k)
        .pre_translate(-627., -627.);
    let base = scale_at(place, 0.9, 0.9, 627., 660.);
    let chest = base
        .pre_rotate_at(31. * sin, 627., 660.)
        .pre_translate(6. * p.sway + 9. * p.yaw, -11. * p.breath)
        .pre_rotate_at(0.22 * p.roll, 615., 1240.);
    let head = base
        .pre_translate(7. * p.sway + 17. * p.yaw, 18. * p.pitch - 10. * p.breath)
        .pre_rotate_at(p.roll * 0.82, 606., 820.);
    let face = head.pre_translate(26. * p.yaw, 18. * p.pitch);
    let hair = head.pre_translate(10. * p.yaw, 7. * p.pitch);
    let bob = p.lag - 4. * sin;
    draw(image, "Cape", chest);
    draw(
        image,
        "Collar",
        chest.pre_translate(4. * p.yaw, -2. * p.breath),
    );
    draw(image, "Neck", chest);
    draw(
        image,
        "Left-trail",
        head.pre_rotate_at(bob + gravity, 424., 428.),
    );
    draw(
        image,
        "Right-trail",
        head.pre_rotate_at(bob - gravity, 810., 443.),
    );
    draw(image, "Head", head.pre_translate(9. * p.yaw, 6. * p.pitch));
    draw(image, "Crown", hair);
    for index in 0..2 {
        eye(image, face, p, index, mask);
    }
    draw(image, "Freckles", face);
    mouth(image, p, face);
    draw(
        image,
        "Fringe",
        hair.pre_rotate_at(0.67 * bob + 0.75 * gravity, 624., 407.),
    );
    draw(image, "Keep", hair);
    let key = -p.angle + 4.8 * gravity + 13. * sin.min(0.) - 0.75 * p.roll + 2.6 * p.lag;
    draw(image, "Key", hair.pre_rotate_at(key, 997., 455.));
    draw(
        image,
        "North-pixels",
        hair.pre_translate(-6. * p.sway, 5. * p.breath),
    );
    draw(
        image,
        "West-pixels",
        head.pre_translate(7. * p.sway, 9. * p.breath),
    );
    draw(
        image,
        "East-pixels",
        head.pre_translate(-8. * p.sway, -9. * p.breath),
    );
    draw(
        image,
        "Star",
        chest.pre_rotate_at(0.38 * p.lag, 540., 1109.),
    );
}

fn grip(image: &mut Pixmap, root: Transform, x: f32, y: f32, angle: f32, amount: f32, flip: f32) {
    if amount > 0.01 {
        draw(
            image,
            "grip",
            root.pre_translate(x, y)
                .pre_rotate(angle)
                .pre_scale(flip, amount)
                .pre_translate(-87., -47.),
        );
    }
}

fn hands(image: &mut Pixmap, clip: Clip, root: Transform, t: f32) {
    for (i, at) in [365., 888.].into_iter().enumerate() {
        let (x, y, angle) = match clip {
            Clip::Right | Clip::Caught => (1236., at, -90.),
            Clip::Left => (18., at, 90.),
            Clip::Ceiling => (at, 18., 180.),
            Clip::Sill | Clip::Perch => (at, 1236., 0.),
            _ => return,
        };
        let start = if i == 0 { 0.06 } else { 0.23 };
        let end = if i == 0 { 7.19 } else { 6.98 };
        let amount = if clip == Clip::Caught {
            ease(t, start, start + 0.4) - ease(t, 3.55, 3.88)
                + if i == 0 {
                    ease(t, 5.42, 6.46) - ease(t, 7.22, 7.94)
                } else {
                    0.
                }
        } else {
            ease(t, start, start + 0.29) - ease(t, end, end + 0.29)
        };
        grip(
            image,
            root,
            x,
            y,
            angle,
            amount,
            if i == 0 { 1. } else { -1. },
        );
    }
}

// A clean tear in the surface. Keep the model masked inside it and the
// fingers outside, without compositing the old displaced hair echoes.
fn breach(image: &mut Pixmap, root: Transform, t: f32, mask: &mut Mask) {
    let seam = ease(t, 0., 0.71) - ease(t, 7.03, 7.69);
    let open = ease(t, 0.97, 2.26) - ease(t, 6.12, 6.96);
    let edge = |u: f32, sign: f32| {
        let x = 627. + u * seam * (419. + 124. * open);
        let depth = (1. - u.abs().powf(2.4))
            * (4. + 165. * open * (1. + 0.08 * (u * 4. + sign + t * 0.66).cos()));
        (x, 691. - 19. * u + sign * depth)
    };
    let mut line = PathBuilder::new();
    for sign in [-1., 1.] {
        for i in 0..=32 {
            let (x, y) = edge(sign * (1. - i as f32 / 16.), sign);
            let y = y + if i % 3 == 0 { -7. * seam } else { 3. * seam };
            if i == 0 && sign < 0. {
                line.move_to(x, y);
            } else {
                line.line_to(x, y);
            }
        }
    }
    line.close();
    let line = line.finish().unwrap();
    mask.clear();
    mask.fill_path(&line, FillRule::Winding, true, root);
    image.apply_mask(mask);
    image.stroke_path(
        &line,
        &white((210. * seam) as u8),
        &Stroke {
            width: 5.,
            ..Default::default()
        },
        root,
        None,
    );
    for sign in [-1., 1.] {
        let (x, y) = edge(sign * 0.39, sign);
        grip(
            image,
            root,
            x,
            y,
            if sign < 0. { 169. } else { -11. },
            ease(t, 0.43, 0.9) - ease(t, 6.8, 7.2),
            1.,
        );
    }
}

fn knock(image: &mut Pixmap, root: Transform, p: &Pose) {
    if p.hand > 0. {
        let hand = root.pre_translate(p.wrist[0], p.wrist[1] + (1. - p.hand) * 460.);
        draw(
            image,
            "Sleeve",
            hand.pre_rotate(p.elbow).pre_scale(1., p.sleeve),
        );
        draw(
            image,
            "Knock",
            hand.pre_rotate(p.twist).pre_scale(p.reach, p.reach),
        );
    }
    for tap in [1.17, 1.66] {
        let u = (p.t - tap) / 0.58;
        if (0.0..1.0).contains(&u) {
            let ring = PathBuilder::from_circle(881., 617., 25. + 240. * u).unwrap();
            image.stroke_path(
                &ring,
                &white((230. * (1. - u)) as u8),
                &Stroke {
                    width: 9.,
                    ..Default::default()
                },
                root,
                None,
            );
        }
    }
}

pub(super) fn frame(clip: Clip, p: &Pose, width: u32, opacity: f32) -> Arc<RenderImage> {
    let height = if clip == Clip::Breach {
        width / 2
    } else {
        width
    };
    let mut image = Pixmap::new(width, height).unwrap();
    let mut mask = Mask::new(width, height).unwrap();
    let scale = width as f32 / 1254.;
    let root = Transform::from_scale(scale, scale)
        .pre_translate(0., if clip == Clip::Breach { -391.875 } else { 0. });
    portrait(&mut image, root, p, &mut mask);
    match clip {
        Clip::Breach => breach(&mut image, root, p.t, &mut mask),
        Clip::Knock => knock(&mut image, root, p),
        _ => hands(&mut image, clip, root, p.t),
    }
    let chat = matches!(clip, Clip::Idle | Clip::Wink | Clip::Talk | Clip::Knock);
    if chat || opacity < 1. {
        for (y, row) in mask.data_mut().chunks_mut(width as usize).enumerate() {
            let shade = if chat {
                1. - ease(y as f32 / height as f32, 0.86, 1.)
            } else {
                1.
            };
            row.fill((255. * opacity * shade) as u8);
        }
        image.apply_mask(&mask);
    }
    rendered_frame(image)
}
