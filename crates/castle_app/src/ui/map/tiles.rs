use std::{
    fs,
    io::Write,
    path::Path,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, ensure};

use super::model::Tile;

const CACHE_DURATION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The gray that stands for a color of the map. The map is light, so what is
/// bright there gets dark and names get light. Water is darker than land.
fn ink(red: u8, green: u8, blue: u8) -> u8 {
    let light = (u32::from(red) * 54 + u32::from(green) * 183 + u32::from(blue) * 19) / 256;
    let water = light > 180 && blue.saturating_sub(red) > 24;
    if water {
        return (4 + (255 - light) / 12) as u8;
    }
    (10 + (255 - light) * 7 / 8) as u8
}

fn decode(png: &[u8]) -> Result<Arc<gpui::RenderImage>> {
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(png))?;
    ensure!(
        image::ImageDecoder::dimensions(&decoder) == (256, 256),
        "Invalid map tile dimensions"
    );
    let mut pixels = image::DynamicImage::from_decoder(decoder)?.into_rgba8();
    for pixel in pixels.pixels_mut() {
        let [red, green, blue, _] = pixel.0;
        pixel.0[..3].fill(ink(red, green, blue));
    }
    Ok(Arc::new(gpui::RenderImage::new([image::Frame::new(
        pixels,
    )])))
}

pub(super) fn load_image(
    root: &Path,
    tile: Tile,
    cached_only: bool,
) -> Result<Arc<gpui::RenderImage>> {
    let path = root
        .join(tile.z.to_string())
        .join(tile.x.to_string())
        .join(format!("{}.png", tile.y));
    let cached = || decode(&fs::read(&path)?);
    if cached_only {
        return cached();
    }
    if fs::metadata(&path)
        .and_then(|file| file.modified())
        .is_ok_and(|modified| {
            SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default()
                < CACHE_DURATION
        })
        && let Ok(image) = cached()
    {
        return Ok(image);
    }

    match download_tile(&path, tile) {
        Ok(image) => Ok(image),
        Err(_) if path.is_file() => cached(),
        Err(error) => Err(error),
    }
}

fn download_tile(path: &Path, tile: Tile) -> Result<Arc<gpui::RenderImage>> {
    static HTTP: OnceLock<ureq::Agent> = OnceLock::new();
    let client = HTTP.get_or_init(|| {
        ureq::Agent::config_builder()
            .user_agent(concat!(
                "CastleDesktop/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/patkepa/castle)"
            ))
            .timeout_global(Some(Duration::from_secs(12)))
            .max_redirects(0)
            .build()
            .into()
    });
    let url = format!(
        "https://tile.openstreetmap.org/{}/{}/{}.png",
        tile.z, tile.x, tile.y
    );
    let mut response = client
        .get(&url)
        .call()
        .context("Could not load a map tile.")?;
    let data = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()?;
    let image = decode(&data)?;
    let parent = path
        .parent()
        .context("Map tile cache path has no parent.")?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(&data)?;
    temporary.persist(path)?;
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_a_fresh_cached_tile_without_a_network_request() {
        let root = tempfile::tempdir().unwrap();
        let tile = Tile { z: 5, x: 17, y: 10 };
        let path = root.path().join("5/17/10.png");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(256, 256, image::Rgba([255; 4]))
            .save(&path)
            .unwrap();
        let image = load_image(root.path(), tile, false).unwrap();
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[10, 10, 10, 255]);
    }

    #[test]
    fn the_map_is_drawn_in_grays_with_darker_water_and_light_names() {
        let (land, water, names) = (
            ink(0xf2, 0xef, 0xe9),
            ink(0xaa, 0xd3, 0xdf),
            ink(0, 0, 0),
        );
        assert!(land < 30);
        assert!(water < land);
        assert!(names > 220);
    }

    #[test]
    fn rejects_wrong_size_tiles_before_allocating_pixels() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assert!(decode(png.get_ref()).is_err());
    }
}
