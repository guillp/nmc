//! On-disk cache of mod metadata.
//!
//! Resolving a mod costs two API calls (`mod_info` + `mod_files`), so a large
//! collection is slow to resolve. This caches those raw responses on disk,
//! keyed by game and mod id, with a time-to-live so stale data is refreshed.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::util;

/// A time-stamped cache entry.
#[derive(Serialize, Deserialize)]
struct Entry<T> {
    fetched_at: u64,
    value: T,
}

/// A directory-backed cache of mod metadata.
pub struct ModCache {
    dir: PathBuf,
    ttl: Duration,
}

impl ModCache {
    pub fn new(dir: PathBuf, ttl: Duration) -> Self {
        Self { dir, ttl }
    }

    fn path(&self, kind: &str, game: &str, mod_id: u64) -> Option<PathBuf> {
        util::validate_game_domain(game).ok()?;
        Some(self.dir.join(game).join(format!("{mod_id}.{kind}.json")))
    }

    /// Return a cached value when it exists and is still fresh.
    pub fn get<T: DeserializeOwned>(&self, kind: &str, game: &str, mod_id: u64) -> Option<T> {
        let path = self.path(kind, game, mod_id)?;
        let text = std::fs::read_to_string(path).ok()?;
        let entry: Entry<T> = serde_json::from_str(&text).ok()?;
        let age = util::now_epoch().saturating_sub(entry.fetched_at);
        (age < self.ttl.as_secs()).then_some(entry.value)
    }

    /// Store a value. The cache is best-effort: I/O errors are ignored.
    pub fn put<T: Serialize>(&self, kind: &str, game: &str, mod_id: u64, value: &T) {
        let Some(path) = self.path(kind, game, mod_id) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let entry = Entry {
            fetched_at: util::now_epoch(),
            value,
        };
        if let Ok(text) = serde_json::to_string(&entry) {
            let _ = util::atomic_write(&path, text.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_reads_back_a_fresh_value() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModCache::new(dir.path().to_path_buf(), Duration::from_secs(60));
        assert_eq!(cache.get::<Vec<u32>>("files", "game", 1), None);
        cache.put("files", "game", 1, &vec![1u32, 2, 3]);
        assert_eq!(
            cache.get::<Vec<u32>>("files", "game", 1),
            Some(vec![1, 2, 3])
        );
        // A different mod id is a different entry.
        assert_eq!(cache.get::<Vec<u32>>("files", "game", 2), None);
    }

    #[test]
    fn rejects_invalid_game_domains() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModCache::new(dir.path().to_path_buf(), Duration::from_secs(60));
        cache.put("info", "../escape", 1, &"value");
        cache.put("info", "/tmp/escape", 1, &"value");
        assert_eq!(cache.get::<String>("info", "../escape", 1), None);
        assert_eq!(cache.get::<String>("info", "/tmp/escape", 1), None);
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn expired_entries_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        // A zero TTL means everything is immediately stale.
        let cache = ModCache::new(dir.path().to_path_buf(), Duration::from_secs(0));
        cache.put("info", "game", 1, &"value");
        assert_eq!(cache.get::<String>("info", "game", 1), None);
    }
}
