//! Exercise only the public API, with no built-in characters enabled.
use live2d_portrait::{Animation, Artwork, Motion, Pixmap, Player, Pose, Transform, View};
use std::time::Duration;

struct Marker {
    layers: Artwork,
    motion: Motion,
}

impl Marker {
    fn load() -> Self {
        let layers = Artwork::from_svg(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
            <path id="dot" d="M8 28h8v8H8Z" fill="red"/>
        </svg>"#,
        )
        .unwrap();
        let motion = Motion::from_slice(
            br#"{"Version":3,"Meta":{"Duration":1},
            "Curves":[{"Target":"Parameter","Id":"Slide","Segments":[0,0,0,1,32]}]}"#,
        )
        .unwrap();
        Self { layers, motion }
    }
}

impl Animation for Marker {
    fn view(&self) -> View {
        View {
            width: 64.,
            top: 16.,
            height: 32.,
        }
    }

    fn duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(self.motion.duration()))
    }

    fn pose(&self, t: f32) -> Pose {
        self.motion.pose(t)
    }

    fn draw(&self, p: &Pose, image: &mut Pixmap, root: Transform) {
        let (id, x) = self.motion.parameters(p.t).next().unwrap();
        assert_eq!(id, "Slide");
        assert!(self.layers.draw(image, "dot", root.pre_translate(x, 0.)));
    }
}

#[test]
fn custom_channel_moves_a_layer_and_leaves_no_old_pixels() {
    let mut player = Player::new(Marker::load());
    let start = player.render(Duration::ZERO, 128, None).unwrap().unwrap();
    assert_eq!((start.width(), start.height()), (128, 64));
    assert_eq!(start.pixel(24, 32).unwrap().alpha(), 255);
    let half = Duration::from_millis(500);
    let next = player.render(half, 128, None).unwrap().unwrap();
    assert_eq!(next.pixel(24, 32).unwrap().alpha(), 0);
    assert_eq!(next.pixel(56, 32).unwrap().alpha(), 255);
    assert!(player.render(half, 128, None).unwrap().is_none());
    assert!(player.is_finished());
}

#[test]
fn shared_artwork_keeps_independent_gaze_and_playback() {
    let marker = Marker::load();
    let mut a = Player::new(&marker);
    let mut b = Player::new(&marker);
    let delta = Duration::from_millis(250);
    let left = a.advance(delta, Some([-2., 0.])).unwrap();
    let right = b.advance(delta, Some([2., 0.])).unwrap();
    assert!(left.gaze[0] < -0.8 && right.gaze[0] > 0.8);
    a.dismiss();
    let faded = a
        .render(Duration::from_millis(175), 64, None)
        .unwrap()
        .unwrap();
    let dot = faded.pixel(26, 16).unwrap();
    assert_eq!(dot.alpha(), 127);
    assert_eq!(dot.red(), dot.alpha());
    a.dismiss();
    assert!(a.advance(Duration::from_millis(175), None).is_none());
    assert!(!b.is_finished());
    b.play(&marker);
    let restarted = b.advance(Duration::ZERO, None).unwrap();
    assert_eq!(restarted.t, 0.);
    assert_eq!(restarted.gaze, right.gaze);
}

#[test]
fn bad_input_does_not_spoil_the_next_frame() {
    assert!(Artwork::from_svg(b"invalid").is_err());
    let mut player = Player::new(Marker::load());
    for width in [0, 4097, u32::MAX] {
        assert!(player.render(Duration::from_secs(2), width, None).is_err());
    }
    let pose = player
        .advance(Duration::from_millis(10), Some([f32::NAN, 0.]))
        .unwrap();
    assert_eq!(pose.gaze, [0.; 2]);
    assert!(player.render(Duration::ZERO, 64, None).unwrap().is_some());
}
