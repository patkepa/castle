//! Run with --features attrea to render a transparent PNG in the working directory.
use live2d_portrait::{Player, attrea::Clip};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut player = Player::new(Clip::Perch);
    // Simulate arriving at the lower edge and noticing a cursor on the left.
    player.advance(Duration::from_secs(3), None);
    let frame = player
        .render(Duration::from_millis(300), 512, Some([-1., -0.5]))?
        .expect("she is still visiting");
    frame.save_png("attrea.png")?;
    Ok(())
}
