//! Metadata tying downloaded cache entries to their `NexusMods` file IDs.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::util;

#[derive(Debug, Serialize, Deserialize)]
struct Metadata {
    file_id: u64,
    cache_name: String,
}

pub fn metadata_path(archive: &Path) -> PathBuf {
    let mut name = archive.file_name().unwrap_or_default().to_os_string();
    name.push(".nmc.json");
    archive.with_file_name(name)
}

/// Record an identity established by a download, verified cache reuse, or explicit
/// configuration.
pub fn write(archive: &Path, expected_id: u64) -> Result<()> {
    if file_id(archive) == Some(expected_id) {
        return Ok(());
    }
    let cache_name = archive
        .file_name()
        .context("cache archive has no filename")?
        .to_string_lossy()
        .into_owned();
    let metadata = Metadata {
        file_id: expected_id,
        cache_name,
    };
    let contents = serde_json::to_vec(&metadata)?;
    util::atomic_write(&metadata_path(archive), &contents)
        .with_context(|| format!("failed to write metadata for {}", archive.display()))
}

/// Read an identity only when the sidecar belongs to this exact cache filename.
pub fn file_id(archive: &Path) -> Option<u64> {
    let contents = std::fs::read(metadata_path(archive)).ok()?;
    let metadata: Metadata = serde_json::from_slice(&contents).ok()?;
    let cache_name = archive.file_name()?.to_string_lossy();
    (metadata.cache_name == cache_name).then_some(metadata.file_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_bound_to_the_cache_filename() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("42-mod.zip");
        std::fs::write(&archive, b"archive").unwrap();
        write(&archive, 42).unwrap();
        assert_eq!(file_id(&archive), Some(42));

        let other = dir.path().join("other.zip");
        std::fs::write(&other, b"archive").unwrap();
        assert_eq!(file_id(&other), None);
        std::fs::copy(metadata_path(&archive), metadata_path(&other)).unwrap();
        assert_eq!(file_id(&other), None);
    }
}
