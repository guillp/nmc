//! Locating and loading an nmc project on disk.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::error::Error;
use crate::lockfile::LockFile;
use crate::manifest::Manifest;
use crate::util;

pub struct Project {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub lock: Option<LockFile>,
}

impl Project {
    pub const MANIFEST: &'static str = "nmc.toml";
    pub const LOCK: &'static str = "nmc.lock";
    pub const CACHE_DIR: &'static str = ".nmc";

    /// Walk up from `start` looking for `nmc.toml`.
    pub fn discover_from(start: &Path) -> Result<PathBuf> {
        let origin = std::path::absolute(start)
            .with_context(|| format!("could not resolve {}", start.display()))?;
        let mut dir = origin.clone();
        loop {
            if dir.join(Self::MANIFEST).is_file() {
                crate::vlog!("project root: {}", dir.display());
                return Ok(dir);
            }
            if !dir.pop() {
                break;
            }
        }
        Err(Error::ProjectNotFound {
            manifest: Self::MANIFEST.to_string(),
            start: origin.display().to_string(),
        }
        .into())
    }

    /// Load the project rooted at `root`.
    pub fn load(root: PathBuf) -> Result<Self> {
        let manifest_path = root.join(Self::MANIFEST);
        let text = std::fs::read_to_string(&manifest_path)
            .with_context(|| format!("failed to read {}", manifest_path.display()))?;
        let mut manifest: Manifest = toml::from_str(&text)
            .with_context(|| format!("failed to parse {}", manifest_path.display()))?;
        manifest.migrate();

        let lock_path = root.join(Self::LOCK);
        let lock = if lock_path.is_file() {
            let text = std::fs::read_to_string(&lock_path)
                .with_context(|| format!("failed to read {}", lock_path.display()))?;
            Some(
                serde_json::from_str(&text)
                    .with_context(|| format!("failed to parse {}", lock_path.display()))?,
            )
        } else {
            None
        };

        Ok(Self {
            root,
            manifest,
            lock,
        })
    }

    /// Discover and load the project starting from `start`.
    pub fn load_at(start: &Path) -> Result<Self> {
        Self::load(Self::discover_from(start)?)
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(Self::MANIFEST)
    }

    pub fn lock_path(&self) -> PathBuf {
        self.root.join(Self::LOCK)
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join(Self::CACHE_DIR)
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.cache_dir().join("downloads")
    }

    /// Directory archives are extracted into.
    pub fn target_dir(&self) -> PathBuf {
        match &self.manifest.project.target {
            Some(target) => util::resolve_path(&self.root, target),
            None => self.root.join("mods"),
        }
    }

    pub fn save_manifest(&self) -> Result<()> {
        let text = toml::to_string_pretty(&self.manifest)?;
        util::atomic_write(&self.manifest_path(), text.as_bytes())
    }

    pub fn save_lock(&self, lock: &LockFile) -> Result<()> {
        let text = serde_json::to_string_pretty(lock)?;
        util::atomic_write(&self.lock_path(), text.as_bytes())
    }

    /// Express `path` relative to the project root, if possible.
    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }
}
