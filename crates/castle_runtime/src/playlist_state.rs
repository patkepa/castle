use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;
const MAX_PROGRESS_ENTRIES: usize = 500;
const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistFolderState {
    pub active_video_id: String,
    pub autoplay_next: bool,
}

impl Default for PlaylistFolderState {
    fn default() -> Self {
        Self {
            active_video_id: String::new(),
            autoplay_next: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistProgress {
    pub completed: bool,
    pub duration_seconds: u64,
    pub position_seconds: u64,
    pub updated_at_ms: u64,
}

impl PlaylistProgress {
    pub fn from_position(position_seconds: f64, duration_seconds: f64, ended: bool) -> Self {
        let duration_seconds = if duration_seconds.is_finite() {
            duration_seconds as u64
        } else {
            0
        };
        let position_seconds = if position_seconds.is_finite() {
            position_seconds as u64
        } else {
            0
        };
        let completed = ended
            || (duration_seconds > 0 && position_seconds as f64 / duration_seconds as f64 >= 0.95);
        Self {
            completed,
            duration_seconds,
            position_seconds: if completed && duration_seconds > 0 {
                duration_seconds
            } else {
                position_seconds
            },
            updated_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        }
    }

    pub fn resume_seconds(&self) -> u64 {
        if self.completed
            || self.position_seconds < 5
            || (self.duration_seconds > 0
                && self.position_seconds >= self.duration_seconds.saturating_sub(10))
        {
            0
        } else {
            self.position_seconds
        }
    }

    pub fn ratio(&self) -> f64 {
        if self.completed {
            1.
        } else if self.duration_seconds == 0 {
            0.
        } else {
            (self.position_seconds as f64 / self.duration_seconds as f64).min(1.)
        }
    }

    pub fn same_position(&self, other: &Self) -> bool {
        self.completed == other.completed
            && self.duration_seconds == other.duration_seconds
            && self.position_seconds == other.position_seconds
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistState {
    schema_version: u32,
    #[serde(default)]
    pub folders: BTreeMap<String, PlaylistFolderState>,
    #[serde(default)]
    pub videos: BTreeMap<String, PlaylistProgress>,
}

impl Default for PlaylistState {
    fn default() -> Self {
        Self {
            schema_version: VERSION,
            folders: BTreeMap::new(),
            videos: BTreeMap::new(),
        }
    }
}

impl PlaylistState {
    pub fn update_progress(&mut self, id: &str, progress: PlaylistProgress) -> bool {
        if self
            .videos
            .get(id)
            .is_some_and(|previous| progress.same_position(previous))
        {
            return false;
        }
        self.videos.insert(id.to_owned(), progress);
        if self.videos.len() > MAX_PROGRESS_ENTRIES
            && let Some(oldest) = self
                .videos
                .iter()
                .filter(|(candidate, _)| candidate.as_str() != id)
                .min_by_key(|(_, entry)| entry.updated_at_ms)
                .map(|(key, _)| key.clone())
        {
            self.videos.remove(&oldest);
        }
        true
    }
}

pub struct PlaylistStore {
    path: PathBuf,
}

impl PlaylistStore {
    pub fn new(cache_root: &Path, library_root: &Path) -> Self {
        let library_identity = format!("{:?}", library_root.as_os_str());
        let hash = castle_core::source_revision(&library_identity);
        Self {
            path: cache_root
                .join("desktop-state")
                .join("playlists")
                .join(format!("{hash}.json")),
        }
    }

    pub fn load(&self) -> Result<PlaylistState> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(PlaylistState::default());
            }
            Err(error) => return Err(error).context("Could not read the playlist state."),
        };
        let mut bytes = Vec::new();
        file.take(MAX_STATE_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_STATE_BYTES,
            "The playlist state exceeds its storage limit."
        );
        let state: PlaylistState =
            serde_json::from_slice(&bytes).context("Invalid playlist state.")?;
        ensure!(
            state.schema_version == VERSION,
            "Unsupported playlist state version."
        );
        Ok(state)
    }

    pub fn save(&self, state: &PlaylistState) -> Result<()> {
        let parent = self
            .path
            .parent()
            .context("The playlist state has no directory.")?;
        let bytes = serde_json::to_vec(state)?;
        ensure!(
            bytes.len() as u64 <= MAX_STATE_BYTES,
            "The playlist state exceeds its storage limit."
        );
        fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(&self.path).map_err(|error| error.error)?;
        // Some platforms can't sync an open directory handle.
        let _ = File::open(parent).and_then(|directory| directory.sync_all());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_selection_autoplay_and_progress_in_the_same_library_only() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("cache");
        let root = temp.path().join("first");
        let store = PlaylistStore::new(&cache, &root);
        let mut state = store.load().unwrap();
        state.folders.insert(
            "playlists/travel".into(),
            PlaylistFolderState {
                active_video_id: "video".into(),
                autoplay_next: false,
            },
        );
        assert!(state.update_progress("video", PlaylistProgress::from_position(29.9, 100., false)));
        store.save(&state).unwrap();
        let reopened = PlaylistStore::new(&cache, &root).load().unwrap();
        assert_eq!(reopened.folders, state.folders);
        assert_eq!(reopened.videos, state.videos);
        assert_eq!(reopened.videos["video"].resume_seconds(), 29);
        assert!(
            PlaylistStore::new(&cache, &temp.path().join("second"))
                .load()
                .unwrap()
                .videos
                .is_empty()
        );
    }

    #[test]
    fn clamps_and_restarts_at_the_reference_thresholds() {
        assert_eq!(
            PlaylistProgress::from_position(4.99, 120., false).resume_seconds(),
            0
        );
        assert_eq!(
            PlaylistProgress::from_position(5., 120., false).resume_seconds(),
            5
        );
        assert_eq!(
            PlaylistProgress::from_position(110., 120., false).resume_seconds(),
            0
        );
        let ended = PlaylistProgress::from_position(95., 100., false);
        assert!(ended.completed);
        assert_eq!(ended.position_seconds, 100);
        assert_eq!(ended.ratio(), 1.);
        assert_eq!(
            PlaylistProgress::from_position(f64::NAN, f64::INFINITY, false).ratio(),
            0.
        );
    }

    #[test]
    fn evicts_only_old_video_progress_without_changing_folder_settings() {
        let mut state = PlaylistState::default();
        for index in 0..=MAX_PROGRESS_ENTRIES {
            let item = PlaylistProgress {
                completed: false,
                duration_seconds: 100,
                position_seconds: 10,
                updated_at_ms: index as u64,
            };
            assert!(state.update_progress(&format!("video-{index}"), item));
        }
        assert_eq!(state.videos.len(), MAX_PROGRESS_ENTRIES);
        assert!(!state.videos.contains_key("video-0"));
        let previous = state.videos["video-1"].clone();
        assert!(!state.update_progress("video-1", previous));
    }
}
