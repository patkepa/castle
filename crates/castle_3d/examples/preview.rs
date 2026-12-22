//! Render a portable model thumbnail without a GPUI window.
use anyhow::{Context, Result};
use castle_3d::{Model, Orbit};
use std::path::PathBuf;

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().context("Expected a GLB or OBJ path")?);
    let output = args.next().context("Expected an output PNG path")?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .context("Missing extension")?;
    let model = Model::decode(extension, &std::fs::read(path.as_path())?)?;
    let mut pixels = model.software_frame(Orbit::default(), 512, 512)?;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    image::save_buffer(output, &pixels, 512, 512, image::ColorType::Rgba8)?;
    Ok(())
}
