//! The lock file (`nmc.lock`): a fully resolved, reproducible snapshot of the
//! project. It records exact mod versions, the archive files for each mod with
//! their checksums, and the file conflicts between mods together with the
//! resolution order.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::manifest::FileOptions;
use crate::util;

pub const LOCK_VERSION: u32 = 5;
pub const CACHE_ID_LOCK_VERSION: u32 = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockFile {
    pub version: u32,
    /// Unix timestamp (seconds) at which the lock was generated.
    pub generated_at: u64,
    pub game: String,
    /// Semantic manifest digest used to reject stale locks when both files exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default)]
    pub collections: Vec<LockedCollection>,
    #[serde(default)]
    pub mods: Vec<LockedMod>,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedCollection {
    pub slug: String,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedMod {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<String>,
    pub files: Vec<LockedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedFile {
    pub file_id: u64,
    pub name: String,
    pub file_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// BLAKE3 checksum of the archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blake3: Option<String>,
    /// Path to the downloaded archive, relative to the project root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<String>,
    /// How to extract this archive. Recorded here so `nmc extract` needs only
    /// the lock file, not the manifest.
    #[serde(default, skip_serializing_if = "FileOptions::is_default")]
    pub options: FileOptions,
}

/// A file provided by more than one mod.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conflict {
    /// The conflicting path inside the archives.
    pub path: String,
    /// Mod ids that provide this path, in load order (ascending priority).
    pub mods: Vec<u64>,
    /// The mod that wins: the last one in load order.
    pub winner: u64,
}

impl LockFile {
    pub fn find_mod(&self, id: u64) -> Option<&LockedMod> {
        self.mods.iter().find(|m| m.id == id)
    }

    /// Validate the version, checksums, and filesystem paths before lock I/O.
    pub fn validate(&self) -> Result<()> {
        if self.version > LOCK_VERSION {
            bail!(
                "unsupported lock file version {} (maximum supported version is {LOCK_VERSION})",
                self.version
            );
        }
        util::validate_game_domain(&self.game).context("invalid game domain in lock file")?;
        if let Some(digest) = &self.manifest_digest
            && (digest.len() != 64
                || !digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
        {
            bail!("invalid manifest digest in lock file");
        }
        let mut seen_mods = HashSet::new();
        for locked_mod in &self.mods {
            if !seen_mods.insert(locked_mod.id) {
                bail!("duplicate mod id {} in lock file", locked_mod.id);
            }
            let mut seen_files = HashSet::new();
            for file in &locked_mod.files {
                if !seen_files.insert(file.file_id) {
                    bail!(
                        "duplicate file id {} for mod {} in lock file",
                        file.file_id,
                        locked_mod.id
                    );
                }
                util::validate_file_name(&file.file_name).with_context(|| {
                    format!(
                        "invalid file name for mod {} file {}",
                        locked_mod.id, file.file_id
                    )
                })?;
                if let Some(checksum) = &file.blake3
                    && (checksum.len() != 64
                        || !checksum
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
                {
                    bail!(
                        "invalid BLAKE3 checksum for mod {} file {}",
                        locked_mod.id,
                        file.file_id
                    );
                }
                if let Some(archive) = &file.archive {
                    let actual = util::validate_relative_path(archive).with_context(|| {
                        format!(
                            "invalid archive path for mod {} file {}",
                            locked_mod.id, file.file_id
                        )
                    })?;
                    let expected =
                        expected_archive_path(locked_mod.id, file.file_id, &file.file_name);
                    let legacy = legacy_archive_path(locked_mod.id, &file.file_name);
                    let valid = actual == expected
                        || (self.version < CACHE_ID_LOCK_VERSION && actual == legacy);
                    if !valid {
                        bail!(
                            "archive path `{archive}` for mod {} file {} does not match `{}`",
                            locked_mod.id,
                            file.file_id,
                            expected.display()
                        );
                    }
                }
            }
        }
        for conflict in &self.conflicts {
            util::validate_relative_path(&conflict.path).with_context(|| {
                format!("invalid conflict path `{}` in lock file", conflict.path)
            })?;
            if conflict.mods.is_empty() {
                bail!("conflict for `{}` has no mods", conflict.path);
            }
            if !conflict.mods.contains(&conflict.winner) {
                bail!(
                    "conflict for `{}` has winner {} not among its mods",
                    conflict.path,
                    conflict.winner
                );
            }
        }
        Ok(())
    }

    /// Whether two locks describe the same ordered archives and extraction options.
    pub fn same_resolution(&self, other: &Self) -> bool {
        self.game == other.game
            && self.target == other.target
            && self.mods.len() == other.mods.len()
            && self.mods.iter().zip(&other.mods).all(|(left, right)| {
                left.id == right.id
                    && left.files.len() == right.files.len()
                    && left.files.iter().zip(&right.files).all(|(left, right)| {
                        left.file_id == right.file_id
                            && left.file_name == right.file_name
                            && left.options == right.options
                    })
            })
    }
}

pub fn cache_file_name(file_id: u64, file_name: &str) -> String {
    format!("{file_id}-{file_name}")
}

pub fn expected_archive_path(mod_id: u64, file_id: u64, file_name: &str) -> PathBuf {
    Path::new(".nmc")
        .join("downloads")
        .join(mod_id.to_string())
        .join(cache_file_name(file_id, file_name))
}

pub fn legacy_archive_path(mod_id: u64, file_name: &str) -> PathBuf {
    Path::new(".nmc")
        .join("downloads")
        .join(mod_id.to_string())
        .join(file_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let lock = LockFile {
            version: LOCK_VERSION,
            generated_at: 1_700_000_000,
            game: "baldursgate3".into(),
            manifest_digest: Some("a".repeat(64)),
            target: Some("mods".into()),
            collections: vec![LockedCollection {
                slug: "abc".into(),
                revision: 2,
                name: None,
            }],
            mods: vec![LockedMod {
                id: 10,
                name: "Mod".into(),
                version: Some("1.2".into()),
                collections: vec!["abc".into()],
                files: vec![LockedFile {
                    file_id: 99,
                    name: "Main".into(),
                    file_name: "mod.zip".into(),
                    version: Some("1.2".into()),
                    category: Some("MAIN".into()),
                    size: Some(1024),
                    blake3: Some("a".repeat(64)),
                    archive: Some(".nmc/downloads/10/99-mod.zip".into()),
                    options: FileOptions::default(),
                }],
            }],
            conflicts: vec![Conflict {
                path: "Data/foo.esp".into(),
                mods: vec![10, 11],
                winner: 11,
            }],
        };
        let text = serde_json::to_string_pretty(&lock).unwrap();
        let parsed: LockFile = serde_json::from_str(&text).unwrap();
        parsed.validate().unwrap();
        assert_eq!(parsed.mods[0].files[0].file_id, 99);
        assert_eq!(parsed.conflicts[0].winner, 11);
        assert_eq!(parsed.version, LOCK_VERSION);
    }

    #[test]
    fn rejects_unsafe_or_mismatched_archive_paths() {
        fn lock(file_name: &str, archive: &str) -> LockFile {
            serde_json::from_value(serde_json::json!({
                "version": LOCK_VERSION,
                "generated_at": 0,
                "game": "g",
                "mods": [{
                    "id": 125,
                    "name": "mod",
                    "files": [{
                        "file_id": 1,
                        "name": "file",
                        "file_name": file_name,
                        "archive": archive
                    }]
                }]
            }))
            .unwrap()
        }

        assert!(
            lock("x.zip", ".nmc/downloads/125/1-x.zip")
                .validate()
                .is_ok()
        );
        assert!(
            lock("x.zip", ".nmc/downloads/125/x.zip")
                .validate()
                .is_err()
        );
        let mut legacy = lock("x.zip", ".nmc/downloads/125/x.zip");
        legacy.version = 3;
        assert!(legacy.validate().is_ok());
        assert!(
            lock("../x.zip", ".nmc/downloads/125/../x.zip")
                .validate()
                .is_err()
        );
        assert!(lock("x.zip", "../x.zip").validate().is_err());
        assert!(lock("x.zip", "/tmp/x.zip").validate().is_err());
        assert!(
            lock("x.zip", ".nmc/downloads/125/1-other.zip")
                .validate()
                .is_err()
        );
        assert!(
            lock("C:/x.zip", ".nmc/downloads/125/C:/x.zip")
                .validate()
                .is_err()
        );
    }

    #[test]
    fn rejects_future_versions_and_invalid_checksums() {
        let mut lock = serde_json::from_value::<LockFile>(serde_json::json!({
            "version": LOCK_VERSION,
            "generated_at": 0,
            "game": "g",
            "mods": [{
                "id": 125,
                "name": "mod",
                "files": [{
                    "file_id": 1,
                    "name": "file",
                    "file_name": "x.zip",
                    "blake3": "abc"
                }]
            }]
        }))
        .unwrap();
        assert!(lock.validate().is_err());

        lock.mods[0].files[0].blake3 = Some("a".repeat(64));
        assert!(lock.validate().is_ok());
        lock.version = LOCK_VERSION + 1;
        assert!(lock.validate().is_err());
    }

    #[test]
    fn rejects_an_invalid_game_domain() {
        let mut lock: LockFile = serde_json::from_value(serde_json::json!({
            "version": LOCK_VERSION,
            "generated_at": 0,
            "game": "../evil",
            "mods": []
        }))
        .unwrap();
        assert!(lock.validate().is_err());
        lock.game = "game".into();
        assert!(lock.validate().is_ok());
    }

    #[test]
    fn rejects_duplicate_mods_files_and_invalid_conflicts() {
        let mut lock: LockFile = serde_json::from_value(serde_json::json!({
            "version": LOCK_VERSION,
            "generated_at": 0,
            "game": "g",
            "mods": [
                {"id": 1, "name": "a", "files": [{"file_id": 1, "name": "f", "file_name": "x.zip"}]},
                {"id": 1, "name": "b", "files": []}
            ]
        }))
        .unwrap();
        assert!(lock.validate().is_err());

        lock.mods[1].id = 2;
        lock.mods[0].files.push(LockedFile {
            file_id: 1,
            name: "f".into(),
            file_name: "y.zip".into(),
            version: None,
            category: None,
            size: None,
            blake3: None,
            archive: None,
            options: Default::default(),
        });
        assert!(lock.validate().is_err());

        lock.mods[0].files.truncate(1);
        lock.conflicts.push(Conflict {
            path: "../escape".into(),
            mods: vec![1, 2],
            winner: 2,
        });
        assert!(lock.validate().is_err());

        lock.conflicts[0].path = "Data/x.esp".into();
        lock.conflicts[0].winner = 3;
        assert!(lock.validate().is_err());

        lock.conflicts[0].winner = 2;
        lock.conflicts[0].mods.clear();
        assert!(lock.validate().is_err());

        lock.conflicts[0].mods = vec![1, 2];
        assert!(lock.validate().is_ok());
    }

    #[test]
    fn resolution_comparison_includes_order_files_and_options() {
        let lock = serde_json::from_value::<LockFile>(serde_json::json!({
            "version": LOCK_VERSION,
            "generated_at": 0,
            "game": "g",
            "mods": [
                {"id": 1, "name": "one", "files": []},
                {"id": 2, "name": "two", "files": [{
                    "file_id": 10,
                    "name": "file",
                    "file_name": "x.zip"
                }]}
            ]
        }))
        .unwrap();
        let mut changed = lock.clone();
        assert!(lock.same_resolution(&changed));

        changed.mods.swap(0, 1);
        assert!(!lock.same_resolution(&changed));
        changed = lock.clone();
        changed.mods[1].files[0].file_id = 11;
        assert!(!lock.same_resolution(&changed));
        changed = lock.clone();
        changed.mods[1].files[0].options.strip_levels = 1;
        assert!(!lock.same_resolution(&changed));
    }

    #[test]
    fn records_extraction_options() {
        let file = LockedFile {
            file_id: 1,
            name: "Main".into(),
            file_name: "mod.zip".into(),
            version: None,
            category: None,
            size: None,
            blake3: None,
            archive: None,
            options: FileOptions {
                strip_levels: 1,
                add_level: Some("Data".into()),
                ignore: vec!["docs/*".into()],
            },
        };
        let text = serde_json::to_string(&file).unwrap();
        let parsed: LockedFile = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.options.strip_levels, 1);
        assert_eq!(parsed.options.add_level.as_deref(), Some("Data"));
        assert_eq!(parsed.options.ignore, vec!["docs/*"]);
    }
}
