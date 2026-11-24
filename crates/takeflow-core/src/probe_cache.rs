//! What ffprobe said about a take, kept so a folder is not probed again on every
//! scan.
//!
//! The cache is keyed by the file's size and modification stamp rather than its
//! path. A rename changes neither — it changes the name — so renaming a whole
//! folder costs no probes at all, while a take that was written to, replaced or
//! truncated gets a new stamp and is read again. An entry is handed out once per
//! scan and then put back under the file's current name, so two takes that happen
//! to look alike cannot share one answer.
//!
//! Everything here is an optimization: an unreadable, stale or unwritable cache
//! falls back to probing, and a scan never fails because of it.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{MediaInfo, Recording};
use crate::settings::config_dir;

pub const CACHE_FILE: &str = "probe-cache.json";

/// Bumped when the stored shape changes, so an older file is dropped rather than
/// misread.
const CACHE_VERSION: u32 = 1;

/// Enough for the largest folder the planner accepts, with room for a library
/// that has been renamed across several folders.
pub const MAX_ENTRIES: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedProbe {
    /// Where the take sat the last time it was read or renamed. The path is not
    /// what makes an entry valid; it only lets a scan prefer the entry that names
    /// the file exactly.
    pub path: String,
    pub size_bytes: u64,
    pub modified_at_ms: i64,
    pub media: MediaInfo,
    pub probed_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheFile {
    version: u32,
    entries: Vec<CachedProbe>,
}

/// The metadata earlier scans read, ready to answer for the files that still look
/// the same.
#[derive(Clone, Debug, Default)]
pub struct ProbeCache {
    entries: Vec<CachedProbe>,
}

pub fn cache_path() -> PathBuf {
    config_dir().join(CACHE_FILE)
}

impl CachedProbe {
    /// Whether this entry was read from the file as it is now.
    fn matches(&self, recording: &Recording) -> bool {
        recording.modified_at_ms > 0 && self.size_bytes == recording.size_bytes && self.modified_at_ms == recording.modified_at_ms
    }
}

impl ProbeCache {
    pub fn load() -> Self {
        Self::load_from(&cache_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Some(raw) = fs::read_to_string(path).ok() else {
            return Self::default();
        };
        let Ok(file) = serde_json::from_str::<CacheFile>(&raw) else {
            return Self::default();
        };
        if file.version != CACHE_VERSION {
            return Self::default();
        }
        Self { entries: file.entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The metadata an earlier scan read for this file, when the file still looks
    /// the same. The entry is taken out as it is handed over, so a second file with
    /// the same size and stamp is probed instead of borrowing this answer.
    pub fn take(&mut self, recording: &Recording) -> Option<MediaInfo> {
        let named = self.entries.iter().position(|entry| entry.path == recording.path && entry.matches(recording));
        let index = named.or_else(|| self.entries.iter().position(|entry| entry.matches(recording)))?;
        Some(self.entries.remove(index).media)
    }

    /// Keeps an answer for next time, under the name the file has now.
    pub fn remember(&mut self, recording: &Recording, media: MediaInfo) {
        self.entries.retain(|entry| entry.path != recording.path);
        self.entries.push(CachedProbe {
            path: recording.path.clone(),
            size_bytes: recording.size_bytes,
            modified_at_ms: recording.modified_at_ms,
            media,
            probed_at_ms: chrono::Utc::now().timestamp_millis(),
        });
        self.trim();
    }

    /// Drops the oldest answers once the cache is past what a library can hold, so
    /// it does not grow with every take ever scanned and deleted.
    fn trim(&mut self) {
        if self.entries.len() <= MAX_ENTRIES {
            return;
        }
        self.entries.sort_by_key(|entry| entry.probed_at_ms);
        let excess = self.entries.len() - MAX_ENTRIES;
        self.entries.drain(..excess);
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&cache_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if self.entries.is_empty() {
            // Nothing worth keeping: an empty file would only be read at the next
            // start to find no answers in it.
            let _ = fs::remove_file(path);
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let file = CacheFile { version: CACHE_VERSION, entries: self.entries.clone() };
        let json = serde_json::to_string(&file).map_err(|error| error.to_string())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, json).map_err(|error| error.to_string())?;
        fs::rename(&temp, path).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(name: &str, size: u64, modified: i64) -> Recording {
        Recording {
            path: format!("C:\\rec\\{name}"),
            file_name: name.to_string(),
            ext: ".mkv".to_string(),
            size_bytes: size,
            created_at_ms: modified - 60_000,
            modified_at_ms: modified,
            media: None,
            probe_error: None,
            app: None,
        }
    }

    fn media(duration: f64) -> MediaInfo {
        MediaInfo { fps: Some(60.0), width: Some(1920), height: Some(1080), codec: Some("h264".to_string()), duration_sec: Some(duration), title: None }
    }

    #[test]
    fn an_answer_is_kept_under_the_files_new_name() {
        let mut cache = ProbeCache::default();
        let before = take("a.mkv", 2048, 1_000);
        cache.remember(&before, media(66.5));

        let mut renamed = before.clone();
        renamed.path = "C:\\rec\\Valorant 2026-11-24 18-00-00.mkv".to_string();
        renamed.file_name = "Valorant 2026-11-24 18-00-00.mkv".to_string();

        assert_eq!(cache.take(&renamed), Some(media(66.5)));
        assert!(cache.is_empty());
    }

    #[test]
    fn a_take_written_to_since_the_probe_is_read_again() {
        let mut cache = ProbeCache::default();
        let recording = take("a.mkv", 2048, 1_000);
        cache.remember(&recording, media(66.5));

        // Same length, new content: OBS trims the take in place.
        let mut rewritten = recording.clone();
        rewritten.modified_at_ms = 2_000;
        assert_eq!(cache.take(&rewritten), None);

        // Same stamp, longer file: the take kept being written while it was copied.
        let mut grown = recording.clone();
        grown.size_bytes = 4096;
        assert_eq!(cache.take(&grown), None);

        assert_eq!(cache.take(&recording), Some(media(66.5)));
    }

    #[test]
    fn one_answer_is_not_handed_to_two_files() {
        let mut cache = ProbeCache::default();
        let first = take("a.mkv", 2048, 1_000);
        cache.remember(&first, media(66.5));

        let mut twin = first.clone();
        twin.path = "C:\\rec\\b.mkv".to_string();
        twin.file_name = "b.mkv".to_string();

        assert_eq!(cache.take(&first), Some(media(66.5)));
        assert_eq!(cache.take(&twin), None);
    }

    #[test]
    fn a_saved_cache_is_read_back_and_a_stale_version_is_dropped() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join(CACHE_FILE);

        let mut cache = ProbeCache::default();
        cache.remember(&take("a.mkv", 2048, 1_000), media(66.5));
        cache.save_to(&path).expect("save");

        let loaded = ProbeCache::load_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.clone().take(&take("a.mkv", 2048, 1_000)), Some(media(66.5)));

        let stale = serde_json::json!({
            "version": 0,
            "entries": [{
                "path": "C:\\rec\\a.mkv",
                "sizeBytes": 2048,
                "modifiedAtMs": 1000,
                "media": {"durationSec": 66.5},
                "probedAtMs": 1000
            }]
        });
        fs::write(&path, stale.to_string()).expect("write stale");
        assert!(ProbeCache::load_from(&path).is_empty());

        fs::write(&path, "not json").expect("write junk");
        assert!(ProbeCache::load_from(&path).is_empty());
    }
}
