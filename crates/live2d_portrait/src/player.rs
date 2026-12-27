use crate::{
    Pixmap, Pose, Transform,
    pose::{Tracking, ease},
};
use std::{fmt, time::Duration};

/// Full model width and vertical crop in the original illustration's units.
/// Keeping the crop here makes the pointer and drawing use the same origin.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub width: f32,
    pub top: f32,
    pub height: f32,
}

impl View {
    pub const fn square(width: f32) -> Self {
        Self {
            width,
            top: 0.,
            height: width,
        }
    }

    pub(crate) fn dimensions(self, width: u32) -> Result<(u32, Transform), RenderError> {
        let scale = width as f32 / self.width;
        let height = (width as f32 * (self.height / self.width)).floor();
        if !(1..=4096).contains(&width)
            || !(0.0..=4096.).contains(&height)
            || !self.top.is_finite()
            || !(scale.is_finite() && scale > 0. && self.height > 0.)
        {
            return Err(RenderError);
        }
        Ok((
            height.max(1.) as u32,
            Transform::from_scale(scale, scale).pre_translate(0., -self.top),
        ))
    }
}

/// A reusable clip. Drawing and sampling are independent of any window,
/// task executor or system clock. Shared artwork can live in an Arc.
pub trait Animation {
    fn view(&self) -> View;

    /// A finite clip ends at this time. An idle loop can run indefinitely.
    fn duration(&self) -> Option<Duration> {
        None
    }

    /// Base pose before interactive tracking. Elapsed time is in seconds.
    fn pose(&self, elapsed: f32) -> Pose;

    /// Paint back to front on a fresh transparent frame. The root transform
    /// maps artwork coordinates into the output buffer.
    fn draw(&self, pose: &Pose, image: &mut Pixmap, root: Transform);
}

// Let several players borrow the same loaded illustration and motion data.
impl<A: Animation + ?Sized> Animation for &A {
    fn view(&self) -> View {
        (**self).view()
    }
    fn duration(&self) -> Option<Duration> {
        (**self).duration()
    }
    fn pose(&self, elapsed: f32) -> Pose {
        (**self).pose(elapsed)
    }
    fn draw(&self, pose: &Pose, image: &mut Pixmap, root: Transform) {
        (**self).draw(pose, image, root);
    }
}

/// Invalid view or requested pixel dimensions. No playback time is consumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderError;
impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid portrait view or output size (1–4096 pixels per side)")
    }
}
impl std::error::Error for RenderError {}

/// Playback state for one instance. Multiple players can use the same rig
/// and follow different pointers without sharing mutable state.
#[derive(Clone, Copy)]
pub struct Player<A> {
    animation: A,
    tracking: Tracking,
    elapsed: Duration,
    fade: Option<Duration>,
}

const FADE: Duration = Duration::from_millis(350);

impl<A: Animation> Player<A> {
    pub fn new(animation: A) -> Self {
        Self {
            animation,
            tracking: Tracking::default(),
            elapsed: Duration::ZERO,
            fade: None,
        }
    }

    pub fn animation(&self) -> &A {
        &self.animation
    }

    /// Start another clip, preserving the current gaze and canceling a fade.
    pub fn play(&mut self, animation: A) {
        self.animation = animation;
        self.elapsed = Duration::ZERO;
        self.fade = None;
    }

    /// Fade out over 350 ms. Repeated calls leave an existing fade in place.
    pub fn dismiss(&mut self) {
        self.fade.get_or_insert(Duration::ZERO);
    }

    pub fn is_finished(&self) -> bool {
        self.fade.is_some_and(|t| t >= FADE)
            || self.animation.duration().is_some_and(|t| self.elapsed >= t)
    }

    /// Advance without rasterizing. Both pointer coordinates are offsets
    /// from the displayed rectangle's center divided by its displayed width.
    /// The pointer can be outside the rectangle. Pass None to relax the gaze.
    pub fn advance(&mut self, delta: Duration, pointer: Option<[f32; 2]>) -> Option<Pose> {
        self.elapsed = self.elapsed.saturating_add(delta);
        if let Some(t) = &mut self.fade {
            *t = t.saturating_add(delta);
        }
        if self.is_finished() {
            return None;
        }
        let view = self.animation.view();
        let pointer = pointer
            .map(|[x, y]| [x, y + (view.top + view.height * 0.5) / view.width - 0.5])
            .filter(|[x, y]| x.is_finite() && y.is_finite());
        let mut pose = self.animation.pose(self.elapsed.as_secs_f32());
        self.tracking
            .follow(&mut pose, pointer, delta.as_secs_f32());
        Some(pose)
    }

    /// Advance once and render premultiplied RGBA at the requested pixel width.
    /// Use zero delta for a still. Finished or dismissed clips return Ok(None).
    pub fn render(
        &mut self,
        delta: Duration,
        width: u32,
        pointer: Option<[f32; 2]>,
    ) -> Result<Option<Pixmap>, RenderError> {
        let (height, root) = self.animation.view().dimensions(width)?;
        let Some(pose) = self.advance(delta, pointer) else {
            return Ok(None);
        };
        let mut image = Pixmap::new(width, height).ok_or(RenderError)?;
        self.animation.draw(&pose, &mut image, root);
        if let Some(t) = self.fade {
            let alpha = (255. * (1. - ease(t.as_secs_f32(), 0., FADE.as_secs_f32()))) as u16;
            // Scale all four premultiplied channels together.
            for c in image.data_mut() {
                *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
            }
        }
        Ok(Some(image))
    }
}
