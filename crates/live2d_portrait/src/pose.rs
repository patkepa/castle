use std::f32::consts::TAU;

/// Screen-space controls for a layered portrait. Positive x points right,
/// positive y down. Angles are clockwise degrees. Left/right pairs are in
/// screen order from the viewer's perspective.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// Time on the source motion, independent of breathing and cursor motion.
    pub t: f32,
    /// Placement, in model widths from center.
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    /// Head direction in [-1, 1], and roll in degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    /// Fraction of roll applied to the head by this rig.
    pub head_roll: f32,
    /// Local eye center relative to the pivot, in model widths.
    pub eye_offset: [f32; 2],
    /// Local pupil direction in [-1, 1].
    pub gaze: [f32; 2],
    /// Apertures from closed (0) to open (1).
    pub lids: [f32; 2],
    pub brows: [f32; 2],
    pub smile: f32,
    pub open: f32,
    pub shock: f32,
    pub sway: f32,
    pub breath: f32,
    /// Secondary swing for hair or hanging accessories, in degrees.
    pub lag: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            t: 0.,
            x: 0.,
            y: 0.,
            angle: 0.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
            head_roll: 1.,
            eye_offset: [0.; 2],
            gaze: [0.; 2],
            lids: [1.; 2],
            brows: [0.; 2],
            smile: 0.,
            open: 0.,
            shock: 0.,
            sway: 0.,
            breath: 0.,
            lag: 0.,
        }
    }
}

impl Pose {
    /// Continue subtle idle movement even while holding a key pose.
    pub fn breathe(&mut self, age: f32) {
        self.breath = (age * TAU / 4.).sin() + 0.13 * (age * TAU / 2.).sin();
        self.sway = (age * TAU / 6.).sin();
    }
}

pub(crate) fn ease(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// The eyes lead the turn. All rates are in seconds, independent of how
/// often the window delivers pointer events or the renderer draws.
#[derive(Clone, Copy, Default)]
pub(crate) struct Tracking {
    eyes: [f32; 2],
    head: [f32; 2],
    weight: f32,
}

impl Tracking {
    pub(crate) fn follow(&mut self, p: &mut Pose, pointer: Option<[f32; 2]>, dt: f32) {
        let smooth = |speed: f32| 1. - (-speed * dt).exp();
        let mut goal = [0.; 2];
        if let Some([x, y]) = pointer {
            // Invert the placement rotation before aiming. A ceiling peek
            // and a sideways lean both need to look back into the window.
            let (sin, cos) = (p.angle + p.roll * p.head_roll).to_radians().sin_cos();
            let x = x - p.x;
            let y = y - p.y;
            let dx = x * cos + y * sin - p.eye_offset[0];
            let dy = y * cos - x * sin - p.eye_offset[1];
            let distance = (dx * dx + dy * dy + 0.28).sqrt();
            goal = [dx / distance, dy / distance];
        }
        self.weight += (f32::from(pointer.is_some()) - self.weight) * smooth(9.);
        for (i, target) in goal.iter().enumerate() {
            self.eyes[i] += (target - self.eyes[i]) * smooth(19.);
            self.head[i] += (self.eyes[i] - self.head[i]) * smooth(5.);
            p.gaze[i] += (self.eyes[i] - p.gaze[i]) * self.weight;
        }
        p.yaw = (p.yaw * (1. - 0.58 * self.weight) + self.head[0] * 0.94).clamp(-1., 1.);
        p.pitch = (p.pitch * (1. - 0.54 * self.weight) + self.head[1] * 0.85).clamp(-1., 1.);
        p.roll += 4.2 * self.head[0];
        p.lag = 5. * (self.head[0] - self.eyes[0]) + 1.4 * p.sway;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gaze_leads_the_head_and_returns_to_rest() {
        let mut tracking = Tracking::default();
        for _ in 0..5 {
            tracking.follow(&mut Pose::default(), Some([2., 0.]), 0.033);
        }
        assert!(tracking.eyes[0] > tracking.head[0] && tracking.head[0] > 0.);
        tracking.follow(&mut Pose::default(), None, 1.);
        assert!(tracking.head[0].abs() < 0.01);
    }
}
