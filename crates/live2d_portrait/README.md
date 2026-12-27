# live2d-portrait

A Rust player for layered SVG characters animated with Live2D `.motion3.json`
parameter tracks. Each player owns its clock, gaze and fade. The host supplies
frame timing and pointer coordinates and receives a transparent pixel buffer.
The crate runs without a window, GPU, web view, Cubism SDK or asset directory
at runtime.

## Use it in another application

Copy this directory into your project or point Cargo at it directly. The
manifest, license, Rust sources, examples and built-in artwork travel together.
The default build contains the player and SVG tools. Enable `attrea` to
compile in her artwork, avatar and ten motion tracks.

```toml
[dependencies]
live2d-portrait = { path = "../live2d_portrait", features = ["attrea"] }
```

Keep one player per visible character. Call `render` once per frame with
the elapsed time **since the previous frame**, a physical width and an
optional pointer. With a 200-point portrait centered at (500, 300), a
pointer at (400, 250) gives `[-0.5, -0.25]`.

```rust
use live2d_portrait::{Player, attrea::Clip};
use std::time::Duration;

let mut player = Player::new(Clip::Idle);
let delta = Duration::from_millis(33);
if let Some(frame) = player.render(delta, 400, Some([-0.5, -0.25]))? {
    let (width, height) = (frame.width(), frame.height());
    let rgba = frame.data();
    assert_eq!(rgba.len(), (width * height * 4) as usize);
}
player.play(Clip::Talk);
# Ok::<(), live2d_portrait::RenderError>(())
```

- Subtract the center of the displayed rectangle from the pointer. Divide
  **both** coordinates by its displayed width. Positive y points down. Pass
  `None` when the cursor leaves. The player compensates for crops and rotation.
- Pixels are tightly packed, premultiplied RGBA in row order. Read the actual
  frame height. `Breach` uses half the width. Output dimensions are capped at
  4096 pixels per side. Convert pixel formats in your host adapter.
- `play` switches clips while preserving gaze. `dismiss` starts a 350 ms fade.
  Clear the displayed image when `render` returns `Ok(None)`. The host chooses
  the next clip. Use `advance` in place of `render` for pose data alone.
- `Idle` and `Talk` loop. `Wink` and `Knock` are one-shot gestures. `Left`,
  `Right`, `Ceiling`, `Sill`, `Caught` and `Breach` last 18–20 seconds.
  `Perch` lasts 62 seconds. `attrea::AVATAR_PNG` provides a static portrait.

## Add a character

[The owl example](examples/owl.rs) uses five named layers, an independent
motion file and the default feature set. Run either example from this
directory to write `owl.png` or `attrea.png` in the current directory.

```sh
cargo run --example owl
cargo run --example attrea --features attrea
cargo test --no-default-features
cargo test --all-features
```

1. Give each top-level part in the SVG a unique ID. Load the drawing with
   `Artwork::from_svg` and its tracks with `Motion::from_slice` once.
2. Implement `Animation`. Define the model space in `view`. Use a square view
   or specify a vertical crop in illustration units. Return a finite
   `duration` for a one-shot action.
3. In `pose`, sample `motion.pose(motion.time(elapsed))` for face and placement
   controls. Use `motion.parameters(t)` for custom channels. The player applies
   tracking after sampling. `Pose::breathe` can keep a held pose moving.
4. In `draw`, paint the parts in order using the supplied transform.
   `Artwork::draw` keeps each part at its authored position. `Artwork::path`
   gives access to mask shapes. The crate re-exports `tiny_skia` for custom
   drawing. Multiple players can borrow the same animation with `Player::new(&rig)`.

## Format support

The loader accepts version 3 `Parameter` curves with linear segments. Each
track begins with a time and value, followed by zero or more triples of
`0, time, value`. Key times must increase within the motion duration.
Malformed tracks, non-parameter targets and other segment types return an
error at load time. SVG layers supply the artwork and Rust defines the rig.
Compiled `.moc3` models, Cubism physics and expression files are outside this
player's format.
