use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, ensure};

use super::model::Tile;

const CACHE_DURATION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(super) fn load_tile(root: &Path, tile: Tile) -> Result<PathBuf> {
    let path = root
        .join(tile.z.to_string())
        .join(tile.x.to_string())
        .join(format!("{}.png", tile.y));
    if fs::metadata(&path)
        .and_then(|file| file.modified())
        .is_ok_and(|modified| {
            SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default()
                < CACHE_DURATION
        })
    {
        return Ok(path);
    }

    match download_tile(&path, tile) {
        Ok(()) => Ok(path),
        Err(_) if path.is_file() => Ok(path),
        Err(error) => Err(error),
    }
}

fn download_tile(path: &Path, tile: Tile) -> Result<()> {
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
    ensure!(data.starts_with(PNG_SIGNATURE), "Invalid map tile.");
    let parent = path
        .parent()
        .context("Map tile cache path has no parent.")?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(&data)?;
    temporary.persist(path)?;
    Ok(())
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
        fs::write(&path, PNG_SIGNATURE).unwrap();
        assert_eq!(load_tile(root.path(), tile).unwrap(), path);
        assert_eq!(fs::read(path).unwrap(), PNG_SIGNATURE);
    }
}
