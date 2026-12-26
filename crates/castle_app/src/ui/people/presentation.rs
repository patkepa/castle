//! Visual conventions shared with Electron's relationshipGraphPresentation.
use super::{Edge, Kind, RelationshipEdge, RelationshipNode, parse_color};
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, FillOptions, FillRule, FontWeight, PathBuilder,
    PathStyle, Pixels, Point, RenderImage, StyleRefinement, Window, canvas, div, fill, img, point,
    prelude::*, px, quad, rgb, rgba, size,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub(super) const BACKGROUND: u32 = 0x171717;
const LABEL_WIDTH: f32 = 240.;

/// Visible rectangle in scaled graph coordinates. Before the first layout
/// there is no reliable clip, so keep everything for that frame.
pub(super) struct Viewport {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Viewport {
    pub fn new(origin: Point<Pixels>, size: gpui::Size<Pixels>) -> Self {
        if size.width <= px(0.) || size.height <= px(0.) {
            return Self {
                left: f32::NEG_INFINITY,
                top: f32::NEG_INFINITY,
                right: f32::INFINITY,
                bottom: f32::INFINITY,
            };
        }
        // Leave room for the stroke and rounding at the clip boundary.
        Self {
            left: -f32::from(origin.x) - 2.,
            top: -f32::from(origin.y) - 2.,
            right: f32::from(size.width - origin.x) + 2.,
            bottom: f32::from(size.height - origin.y) + 2.,
        }
    }

    pub fn contains_node(&self, x: f32, y: f32, radius: f32, label: bool) -> bool {
        let reach = (radius + 4.).max(8.);
        let half_width = if label { LABEL_WIDTH / 2. } else { reach };
        // Labels start six pixels below the marker and are at most 17px tall.
        let below = if label { radius + 6. + 17. } else { reach };
        x + half_width >= self.left
            && x - half_width <= self.right
            && y + below >= self.top
            && y - reach <= self.bottom
    }

    pub fn clip_edge(&self, start: Point<f32>, end: Point<f32>) -> Option<ClippedEdge> {
        // Intersect the interval along the segment with each axis of the
        // viewport. GPUI bins the entire path before discarding hidden tiles.
        let mut enter = 0_f32;
        let mut exit = 1_f32;
        for (a, b, low, high) in [
            (start.x, end.x, self.left, self.right),
            (start.y, end.y, self.top, self.bottom),
        ] {
            if a.max(b) < low || a.min(b) > high {
                return None;
            }
            if a.min(b) >= low && a.max(b) <= high {
                continue;
            }
            // A parallel segment has already been accepted or rejected.
            let t1 = (low - a) / (b - a);
            let t2 = (high - a) / (b - a);
            enter = enter.max(t1.min(t2));
            exit = exit.min(t1.max(t2));
        }
        if enter >= exit || start == end {
            return None;
        }
        let delta = end - start;
        let length = delta.x.hypot(delta.y);
        Some(ClippedEdge {
            start,
            direction: delta / length,
            enter: enter * length,
            exit: exit * length,
        })
    }
}

const GRID_STEP: f32 = 20.;
const GRID_DOT: f32 = 1.3;
const GRID_COLOR: u32 = 0x6b72804d;
const STRIP_DOTS: u32 = 8;

// Keep the dot rows thin so the GPU doesn't shade the empty space between
// rows. An aligned strip maps exactly to device pixels at each Apple scale.
fn grid_strip(left: Pixels, scale: f32) -> Option<&'static Arc<RenderImage>> {
    static STRIPS: [OnceLock<Arc<RenderImage>>; 3] = [const { OnceLock::new() }; 3];
    if !(1. ..=3.).contains(&scale)
        || scale.fract() != 0.
        || (f32::from(left) * scale).fract() != 0.
    {
        return None;
    }
    Some(STRIPS[scale as usize - 1].get_or_init(|| {
        let pitch = (GRID_STEP * scale) as u32;
        let ink = (GRID_DOT * scale).round() as u32;
        let [r, g, b, a] = GRID_COLOR.to_be_bytes();
        let pixels = image::RgbaImage::from_fn(STRIP_DOTS * pitch, 4, |x, _| {
            // RenderImage stores BGRA pixels.
            if x % pitch < ink {
                image::Rgba([b, g, r, a])
            } else {
                image::Rgba([0; 4])
            }
        });
        Arc::new(RenderImage::new([image::Frame::new(pixels)]))
    }))
}

pub(super) fn grid() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, (), window, _| {
            let strip = grid_strip(bounds.origin.x, window.scale_factor());
            let strip_size = size(px(STRIP_DOTS as f32 * GRID_STEP), px(GRID_DOT));
            window.paint_layer(|window| {
                let mut y = px(1.);
                while y < bounds.size.height {
                    let mut x = px(1.);
                    while x < bounds.size.width {
                        let origin = bounds.origin + point(x, y);
                        let row = Bounds::new(origin, strip_size);
                        if let Some(strip) = strip
                            && window
                                .paint_image(
                                    bounds.intersect(&row),
                                    row,
                                    Default::default(),
                                    strip.clone(),
                                    0,
                                    false,
                                )
                                .is_ok()
                        {
                            x += strip_size.width;
                        } else {
                            // Let GPUI snap each dot on fractional displays.
                            window.paint_quad(fill(
                                Bounds::new(origin, size(px(GRID_DOT), px(GRID_DOT))),
                                rgba(GRID_COLOR),
                            ));
                            x += px(GRID_STEP);
                        }
                    }
                    y += px(GRID_STEP);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct EdgeStyle {
    focused: bool,
    color: u32,
    width: u8,
    dashed: bool,
}

pub(super) fn edge_style(
    edge: &RelationshipEdge,
    focused: bool,
    has_focus: bool,
    searched: bool,
) -> EdgeStyle {
    let (base, width) = match edge.kind {
        Edge::PersonRelation => (0xb2bcc96b, 130),
        Edge::NoteLink => (0xb2bcc957, 75),
        Edge::Category => (0xc8d2de52, 110),
        Edge::Company => (0xc8d2de40, 95),
        Edge::Department => (0xc8d2de36, 85),
        Edge::Person => (0xc8d2de2e, 75),
    };
    let color = if focused {
        if edge.kind == Edge::PersonRelation {
            0xb2bcc9d1
        } else if edge.color.is_empty() {
            0x60a5fad6
        } else {
            (parse_color(&edge.color) << 8) | 255
        }
    } else if searched {
        if edge.kind == Edge::PersonRelation {
            0xb2bcc99e
        } else {
            0x3b82f694
        }
    } else if has_focus {
        (base & 0xffffff00) | 16
    } else {
        base
    };
    EdgeStyle {
        focused,
        color,
        width: if focused { 155 } else { width },
        dashed: matches!(edge.kind, Edge::PersonRelation | Edge::NoteLink),
    }
}

#[derive(PartialEq)]
pub(super) struct ClippedEdge {
    start: Point<f32>,
    direction: Point<f32>,
    // Distances from the original node in scaled pixels.
    enter: f32,
    exit: f32,
}

impl ClippedEdge {
    fn segments(&self, dashed: bool, mut emit: impl FnMut(f32, f32)) {
        if !dashed {
            emit(self.enter, self.exit);
            return;
        }
        // Anchor dashes to the source even when it is offscreen. Starting a
        // new dash at the viewport boundary would make dashes slide on pan.
        const PITCH: f32 = 9.;
        const DASH: f32 = 4.;
        let mut distance = (self.enter / PITCH).floor() * PITCH;
        while distance < self.exit {
            if distance + DASH > self.enter {
                emit(distance.max(self.enter), (distance + DASH).min(self.exit));
            }
            distance += PITCH;
        }
    }
}

#[derive(Default, PartialEq)]
pub(super) struct Edges(BTreeMap<EdgeStyle, Vec<ClippedEdge>>);

impl Edges {
    pub fn push(&mut self, style: EdgeStyle, line: ClippedEdge) {
        self.0.entry(style).or_default().push(line);
    }

    pub fn layer(self, moving: bool) -> AnyElement {
        // A live simulation changes the paths on every frame. Avoid creating
        // a new cached view just to replace it on the next step.
        if moving {
            return canvas(
                |_, _, _| (),
                move |bounds, (), window, _| self.paint(bounds.origin, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element();
        }
        CachedEdges(self).into_any_element()
    }

    fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        #[cfg(test)]
        EDGE_PAINTS.set(EDGE_PAINTS.get() + 1);
        for (style, group) in &self.0 {
            style.paint(group, origin, window);
        }
    }
}

#[derive(IntoElement)]
struct CachedEdges(Edges);

#[cfg(test)]
thread_local! {
    pub(super) static EDGE_PAINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl RenderOnce for CachedEdges {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Keep only the previous frame. Reusing the view lets GPUI replay
        // its binned paths on unrelated redraws. A new view takes effect in
        // this frame, including when a pin or highlight changes in place.
        let layer = window.with_global_id("people-edges".into(), |id, window| {
            window.with_element_state(id, |previous: Option<Entity<Edges>>, _| {
                let layer = previous
                    .filter(|layer| *layer.read(cx) == self.0)
                    .unwrap_or_else(|| cx.new(|_| self.0));
                (layer.clone(), layer)
            })
        });
        // GPUI also invalidates the cached paint on bounds or clip changes.
        layer.cached(
            StyleRefinement::default()
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
    }
}

impl Render for Edges {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| layer.read(cx).paint(bounds.origin, window),
        )
        .size_full()
    }
}

impl EdgeStyle {
    fn paint(&self, edges: &[ClippedEdge], origin: Point<Pixels>, window: &mut Window) {
        // Every segment is straight with flat caps. Emit its four corners
        // directly, avoiding a general stroke expansion for each dash. Use
        // nonzero winding so overlapping edges of the same style stay filled.
        let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        let half_width = f32::from(self.width) / 200.;
        for edge in edges {
            let start = origin + edge.start.map(px);
            let direction = edge.direction.map(px);
            let normal = point(-direction.y, direction.x) * half_width;
            edge.segments(self.dashed, |from, to| {
                let a = start + direction * from;
                let b = start + direction * to;
                path.move_to(a + normal);
                path.line_to(b + normal);
                path.line_to(b - normal);
                path.line_to(a - normal);
                path.close();
            });
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(self.color));
        }
    }
}

pub(super) fn label_threshold(kind: Kind) -> f32 {
    match kind {
        Kind::Root => 0.,
        Kind::Person => 0.68,
        _ => 0.4,
    }
}

pub(super) fn marker(
    node: &RelationshipNode,
    radius: f32,
    focused: bool,
    searched: bool,
    faded: bool,
    avatar: Option<&PathBuf>,
) -> AnyElement {
    let color = parse_color(&node.color);
    let mix = match node.kind {
        Kind::Category => 0.14,
        Kind::Company => 0.24,
        Kind::Department => 0.38,
        Kind::Person => 0.62,
        Kind::Root => 0.,
    };
    let channel = |shift: u32| {
        ((((color >> shift) & 255) as f32 * mix + 23. * (1. - mix)).round() as u32) << shift
    };
    let (fill, stroke) = if node.kind == Kind::Root {
        (0, 0x3b82f6)
    } else {
        (channel(16) | channel(8) | channel(0), color)
    };
    let round = node.kind == Kind::Person;
    let diameter = px(radius * 2.);
    let opacity = if faded { 0.2 } else { 1. };
    if !focused && !searched && avatar.is_none() {
        // Keep the existing interactive parent and stacking order. GPUI
        // splits a bordered quad into disjoint strips which can share a layer.
        return canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let corner = if round {
                    bounds.size.width.min(bounds.size.height) / 2.
                } else {
                    px(0.)
                };
                window.paint_layer(|window| {
                    window.paint_quad(quad(
                        bounds,
                        corner,
                        rgb(fill).opacity(opacity),
                        px(1.),
                        rgb(stroke).opacity(opacity),
                        Default::default(),
                    ));
                });
            },
        )
        .size(diameter)
        .flex_none()
        .into_any_element();
    }
    let dot = div()
        .size(diameter)
        .flex_none()
        .bg(rgb(fill))
        .border_1()
        .border_color(rgb(stroke))
        .when(round, |dot| dot.rounded_full())
        .when_some(avatar, |dot, path| {
            dot.overflow_hidden().child(
                img(path.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover)
                    .when(round, |image| image.rounded_full()),
            )
        });
    if !focused && !searched {
        return dot.opacity(opacity).into_any_element();
    }
    let gap = px(if focused { 4. } else { 3. });
    div()
        .relative()
        .size(diameter)
        .flex_none()
        .child(
            div()
                .absolute()
                .left(-gap)
                .top(-gap)
                .size(diameter + gap * 2.)
                .border_1()
                .border_color(rgb(0x60a5fa))
                .when(round, |ring| ring.rounded_full()),
        )
        .child(dot)
        .opacity(opacity)
        .into_any_element()
}

pub(super) fn label(
    kind: Kind,
    label: gpui::SharedString,
    radius: f32,
    faded: bool,
    emphasized: bool,
) -> Div {
    let font: f32 = match kind {
        Kind::Root => 14.,
        Kind::Category => 11.5,
        Kind::Company => 10.5,
        Kind::Department => 10.,
        Kind::Person => 10.5,
    };
    let font = if emphasized { font.max(12.) } else { font };
    div()
        .absolute()
        .top(px(radius.max(8.) + radius + 6.))
        .left(px(radius.max(8.) - LABEL_WIDTH / 2.))
        .w(px(LABEL_WIDTH))
        .text_center()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(font))
        .line_height(px(font + 3.))
        .font_weight(if kind == Kind::Person {
            FontWeight::MEDIUM
        } else {
            FontWeight::SEMIBOLD
        })
        .text_color(rgb(if kind == Kind::Root {
            0xffffff
        } else {
            0xe7eaee
        }))
        .opacity(if faded {
            0.12
        } else if emphasized {
            1.
        } else {
            0.72
        })
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_strips_keep_pixel_aligned_dots_and_fall_back_for_fractional_offsets() {
        for (scale, pitch, ink) in [(1., 20, 1), (2., 40, 3), (3., 60, 4)] {
            let strip = grid_strip(px(1.), scale).unwrap();
            let bytes = strip.as_bytes(0).unwrap();
            let row = &bytes[..strip.size(0).width.0 as usize * 4];
            assert_eq!(row.len(), STRIP_DOTS as usize * pitch * 4);
            for (x, &pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                if x % pitch < ink {
                    assert_eq!(pixel, [0x80, 0x72, 0x6b, 0x4d]);
                } else {
                    assert_eq!(pixel[3], 0);
                }
            }
        }
        assert!(grid_strip(px(0.), 1.5).is_none());
        assert!(grid_strip(px(0.5), 1.).is_none());
        assert!(grid_strip(px(0.5), 2.).is_some());
    }

    #[test]
    fn clipped_dashes_keep_their_phase_in_both_directions() {
        let viewport = Viewport::new(point(px(-21.), px(-21.)), size(px(16.), px(16.)));
        let segments = |start, end, dashed| {
            let mut segments = Vec::new();
            viewport
                .clip_edge(start, end)
                .unwrap()
                .segments(dashed, |a, b| {
                    segments.push((a, b));
                });
            segments
        };
        // The padded viewport spans 19..39. Both outer dashes are partial.
        let left = point(0., 25.);
        let right = point(128., 25.);
        assert_eq!(segments(left, right, false), [(19., 39.)]);
        assert_eq!(
            segments(left, right, true),
            [(19., 22.), (27., 31.), (36., 39.)]
        );
        // From the bottom the first visible pixel falls in a gap.
        assert_eq!(
            segments(point(25., 128.), point(25., 0.), true),
            [(90., 94.), (99., 103.), (108., 109.)]
        );
    }
}
