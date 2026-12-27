//! A different character built from five named SVG layers and one looping track.
use live2d_portrait::{Animation, Artwork, Motion, Pixmap, Player, Pose, Transform, View};
use std::time::Duration;

struct Owl {
    art: Artwork,
    motion: Motion,
}

impl Animation for Owl {
    fn view(&self) -> View {
        View::square(256.)
    }

    fn pose(&self, elapsed: f32) -> Pose {
        let mut pose = self.motion.pose(self.motion.time(elapsed));
        pose.breathe(elapsed);
        pose.eye_offset = [0., -12. / 256.];
        pose
    }

    fn draw(&self, p: &Pose, image: &mut Pixmap, root: Transform) {
        let head = root
            .pre_translate(6. * p.yaw, 5. * p.pitch - 3. * p.breath)
            .pre_rotate_at(p.roll, 128., 128.);
        let eyes = head
            .pre_translate(0., 116.)
            .pre_scale(1., p.lids[0].max(0.07))
            .pre_translate(0., -116.);
        let pupils = eyes.pre_translate(p.gaze[0] * 11., p.gaze[1] * 11.);
        for (name, transform) in [
            ("body", root),
            ("head", head),
            ("eyes", eyes),
            ("pupils", pupils),
            ("feet", root),
        ] {
            assert!(
                self.art.draw(image, name, transform),
                "missing layer {name}"
            );
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let owl = Owl {
        art: Artwork::from_svg(include_bytes!("owl.svg"))?,
        motion: Motion::from_slice(include_bytes!("owl.motion3.json"))?,
    };
    let mut player = Player::new(owl);
    let frame = player
        .render(Duration::from_secs(1), 512, Some([1., -0.5]))?
        .expect("the owl loops");
    frame.save_png("owl.png")?;
    Ok(())
}
