//! A reversible, stationary dissolve. Keep the fragments in the stone's
//! own paint layer, behind its words and inside its rounded corners.

use std::time::Instant;

use gpui::{Bounds, ContentMask, Corners, Pixels, Rgba, Window, ease_in_out, fill, point};

use super::{Glitch, Place, block::noise};

/// Seconds to disperse, and as long again to reappear.
const DURATION: f32 = 0.12;

pub(super) struct Dissolve {
    pub(super) from: Option<(Place, Bounds<Pixels>)>,
    /// -1 is the old stone, 0 is dark, 1 is the new stone.
    progress: f32,
    stepped_at: Instant,
}

impl Dissolve {
    pub(super) fn start(
        from: Option<(Place, Bounds<Pixels>)>,
        to: Option<&(Place, Bounds<Pixels>)>,
        previous: Option<Self>,
        now: Instant,
    ) -> Self {
        // A quick change of mind can bring the same stone straight back.
        // For a different one, finish fading the visible stone first.
        if let Some(mut previous) = previous {
            if previous.leaving() {
                if previous.from.as_ref().map(|(p, _)| p) == to.map(|(p, _)| p) {
                    previous.progress = -previous.progress;
                }
            } else {
                previous.from = from;
                previous.progress = -previous.progress;
            }
            return previous;
        }
        Self {
            progress: if from.as_ref().is_some_and(|(_, bounds)| !bounds.is_empty()) {
                -1.
            } else {
                0.
            },
            from,
            stepped_at: now,
        }
    }

    pub(super) fn advance(&mut self, now: Instant, has_target: bool) -> bool {
        let elapsed = now.saturating_duration_since(self.stepped_at);
        self.stepped_at = now;
        self.progress += elapsed.as_secs_f32() / DURATION;
        self.progress >= if has_target { 1. } else { 0. }
    }

    pub(super) fn leaving(&self) -> bool {
        self.progress < 0.
    }

    pub(super) fn shown(&self) -> f32 {
        ease_in_out(self.progress.abs())
    }

    pub(super) fn covers_words(&self) -> bool {
        // Text is laid out one frame before the background is painted.
        // Switch ink just ahead of the midpoint in either direction.
        self.shown() >= if self.leaving() { 0.7 } else { 0.35 }
    }
}

/// A fixed pattern at every frame so reversing retraces the same fragments.
/// Bound the work even when a zoomed card fills the window.
pub(super) fn paint(
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    color: Rgba,
    shown: f32,
    glitch: Glitch,
    window: &mut Window,
) {
    if shown <= 0. || bounds.is_empty() {
        return;
    }
    if shown >= 1. || glitch == Glitch::Off {
        window.paint_quad(fill(bounds, color.opacity(shown)).corner_radii(corners));
        return;
    }
    // Let the solid face fade underneath the fragments so gaps open softly.
    if shown > 0.5 {
        window.paint_quad(fill(bounds, color.opacity(2. * shown - 1.)).corner_radii(corners));
    }
    let columns = (f32::from(bounds.size.width) / 24.).round().clamp(1., 24.) as usize;
    let rows = (f32::from(bounds.size.height) / 4.).round().clamp(1., 48.) as usize;
    let y = |i| bounds.top() + bounds.size.height * (i as f32 / rows as f32);
    let stagger = 0.26 * glitch.amount();
    let radius = corners.max();
    let view = window.content_mask().bounds;
    for row in 0..rows {
        let mut right = bounds.left();
        for column in 0..columns {
            let seed = (row * 24 + column) as f32;
            let left = right;
            right = if column + 1 == columns {
                bounds.right()
            } else {
                let cut = column as f32 + 0.6 + 0.8 * noise(seed + 2048.);
                bounds.left() + bounds.size.width * (cut / columns as f32)
            };
            let opacity = ((shown - stagger * noise(seed)) / (1. - stagger)).clamp(0., 1.);
            if opacity == 0. {
                continue;
            }
            let lost = (right - left) * ((1. - opacity).powi(2) * glitch.amount().min(1.));
            let inset = lost * noise(seed + 1024.);
            let clip = Bounds::from_corners(
                point(left + inset, y(row)),
                point(right - lost + inset, y(row + 1)),
            );
            if !clip.intersects(&view) {
                continue;
            }
            let color = color.opacity(opacity);
            // Only fragments at a corner need the rounded silhouette as a mask.
            if (clip.left() < bounds.left() + radius || clip.right() > bounds.right() - radius)
                && (clip.top() < bounds.top() + radius || clip.bottom() > bounds.bottom() - radius)
            {
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    window.paint_quad(fill(bounds, color).corner_radii(corners));
                });
            } else {
                window.paint_quad(fill(clip, color));
            }
        }
    }
}
