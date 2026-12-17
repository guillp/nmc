//! Locating and loading an nmc project on disk.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::error::Error;
use crate::lockfile::LockFile;
use crate::manifest::Manifest;
use crate::util;

struct DiscoveredProject {
    root: PathBuf,
    has_manifest: bool,
    has_lock: bool,
}

/// Find the nearest project marker, whether it is a manifest or a lock file.
fn discover(start: &Path) -> Result<Option<DiscoveredProject>> {
    let origin = std::path::absolute(start)
        .with_context(|| format!("could not resolve {}", start.display()))?;
    let mut dir = origin;
    loop {
        let has_manifest = dir.join(Project::MANIFEST).is_file();
        let has_lock = dir.join(Project::LOCK).is_file();
        if has_manifest || has_lock {
            crate::vlog!("project root: {}", dir.display());
            return Ok(Some(DiscoveredProject {
                root: dir,
                has_manifest,
                has_lock,
            }));
        }
        if !dir.pop() {
            return Ok(None);
        }
    }
}

fn read_manifest(root: &Path) -> Result<(Manifest, bool)> {
    let path = root.join(Project::MANIFEST);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut manifest: Manifest =
        toml::from_str(&text).with_context(|| format!("failed to parse {}", path.display()))?;
    util::validate_game_domain(&manifest.project.game)
        .with_context(|| format!("invalid game domain in {}", path.display()))?;
    let migrated = manifest.migrate();
    Ok((manifest, migrated))
}

fn ensure_lock_digest(root: &Path, lock: &LockFile, digest: &str) -> Result<()> {
    if lock.manifest_digest.as_deref() != Some(digest) {
        bail!(
            "{} does not match {}; run `nmc lock` to regenerate it",
            root.join(Project::LOCK).display(),
            root.join(Project::MANIFEST).display()
        );
    }
    Ok(())
}

fn ensure_lock_fresh(root: &Path, lock: &LockFile) -> Result<()> {
    if !root.join(Project::MANIFEST).is_file() {
        return Ok(());
    }
    let (manifest, _) = read_manifest(root)?;
    ensure_lock_digest(root, lock, &manifest.digest()?)
}

pub struct Project {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub lock: Option<LockFile>,
}

impl Project {
    pub const MANIFEST: &'static str = "nmc.toml";
    pub const LOCK: &'static str = "nmc.lock";
    pub const CACHE_DIR: &'static str = ".nmc";

    /// Walk up from `start` to the nearest project, which must have a manifest.
    pub fn discover_from(start: &Path) -> Result<PathBuf> {
        if let Some(found) = discover(start)?
            && found.has_manifest
        {
            return Ok(found.root);
        }
        let origin = std::path::absolute(start)
            .with_context(|| format!("could not resolve {}", start.display()))?;
        Err(Error::ProjectNotFound {
            manifest: Self::MANIFEST.to_string(),
            start: origin.display().to_string(),
        }
        .into())
    }

    /// Load the project rooted at `root`.
    pub fn load(root: PathBuf) -> Result<Self> {
        let (manifest, migrated) = read_manifest(&root)?;
        let lock_path = root.join(Self::LOCK);
        let lock = if lock_path.is_file() {
            let text = std::fs::read_to_string(&lock_path)
                .with_context(|| format!("failed to read {}", lock_path.display()))?;
            let lock: LockFile = serde_json::from_str(&text)
                .with_context(|| format!("failed to parse {}", lock_path.display()))?;
            lock.validate()
                .with_context(|| format!("invalid lock file {}", lock_path.display()))?;
            Some(lock)
        } else {
            None
        };

        let mut project = Self {
            root,
            manifest,
            lock,
        };
        if migrated {
            project.save_manifest()?;
        }
        Ok(project)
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

    pub fn save_manifest(&mut self) -> Result<()> {
        // Keep the previous lock for checksum history. Its older digest makes
        // lock-driven commands reject it if this manifest write succeeds.
        let text = toml::to_string_pretty(&self.manifest)?;
        util::atomic_write(&self.manifest_path(), text.as_bytes())
    }

    pub fn ensure_lock_current(&self) -> Result<()> {
        if let Some(lock) = &self.lock {
            ensure_lock_digest(&self.root, lock, &self.manifest.digest()?)?;
        }
        Ok(())
    }

    pub fn invalidate_lock(&mut self) -> Result<()> {
        let path = self.lock_path();
        match std::fs::remove_file(&path) {
            Ok(()) => crate::vlog!("removed stale {}", path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to remove stale {}", path.display()));
            }
        }
        self.lock = None;
        Ok(())
    }

    pub fn save_lock(&self, lock: &LockFile) -> Result<()> {
        lock.validate()?;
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

/// A project loaded from its lock file alone.
///
/// `nmc download` and `nmc extract` only need the lock, so they work in a
/// checkout that ships `nmc.lock` but not `nmc.toml` (for example a build
/// machine reproducing a locked state).
pub struct LockedProject {
    pub root: PathBuf,
    pub lock: LockFile,
}

impl LockedProject {
    /// Find a lock at the nearest project root, without skipping a nearer
    /// manifest that does not have its own lock.
    fn find_root(start: &Path) -> Result<Option<PathBuf>> {
        Ok(discover(start)?.and_then(|found| found.has_lock.then_some(found.root)))
    }

    /// Load the lock file rooted at `root`.
    pub fn load(root: PathBuf) -> Result<Self> {
        let lock_path = root.join(Project::LOCK);
        let text = std::fs::read_to_string(&lock_path)
            .with_context(|| format!("failed to read {}", lock_path.display()))?;
        let lock: LockFile = serde_json::from_str(&text)
            .with_context(|| format!("failed to parse {}", lock_path.display()))?;
        lock.validate()
            .with_context(|| format!("invalid lock file {}", lock_path.display()))?;
        ensure_lock_fresh(&root, &lock)?;
        Ok(Self { root, lock })
    }

    /// Discover and load the lock file starting from `start`.
    pub fn load_at(start: &Path) -> Result<Self> {
        let root = Self::find_root(start)?.ok_or_else(|| Error::LockNotFound {
            lock: Project::LOCK.to_string(),
            start: start.display().to_string(),
        })?;
        Self::load(root)
    }

    /// Discover and load the lock file, or return `None` when there is none.
    pub fn try_load_at(start: &Path) -> Result<Option<Self>> {
        match Self::find_root(start)? {
            Some(root) => Ok(Some(Self::load(root)?)),
            None => Ok(None),
        }
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.root.join(Project::CACHE_DIR).join("downloads")
    }

    /// Directory archives are extracted into, as recorded in the lock.
    pub fn target_dir(&self) -> PathBuf {
        match &self.lock.target {
            Some(target) => util::resolve_path(&self.root, target),
            None => self.root.join("mods"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_lock(root: &Path) {
        std::fs::write(
            root.join(Project::LOCK),
            serde_json::to_string(&serde_json::json!({
                "version": 3,
                "generated_at": 0,
                "game": "game",
                "mods": []
            }))
            .unwrap(),
        )
        .unwrap();
    }

    fn lock_with_digest(digest: String) -> LockFile {
        serde_json::from_value(serde_json::json!({
            "version": crate::lockfile::LOCK_VERSION,
            "generated_at": 0,
            "game": "game",
            "manifest_digest": digest,
            "mods": []
        }))
        .unwrap()
    }

    #[test]
    fn manifest_edits_make_the_lock_stale_without_deleting_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest: Manifest =
            toml::from_str("[project]\nname = \"test\"\ngame = \"game\"\n").unwrap();
        let lock = lock_with_digest(manifest.digest().unwrap());
        let mut project = Project {
            root: dir.path().to_path_buf(),
            manifest: manifest.clone(),
            lock: Some(lock.clone()),
        };
        project.save_lock(&lock).unwrap();
        project.ensure_lock_current().unwrap();
        let reformatted: Manifest =
            toml::from_str(&toml::to_string_pretty(&manifest).unwrap()).unwrap();
        assert_eq!(reformatted.digest().unwrap(), manifest.digest().unwrap());

        manifest.project.name = "changed".into();
        project.manifest = manifest;
        project.save_manifest().unwrap();

        assert!(project.lock_path().is_file());
        assert!(project.ensure_lock_current().is_err());
        assert!(LockedProject::load(dir.path().to_path_buf()).is_err());
    }

    #[test]
    fn failed_manifest_write_preserves_the_valid_lock() {
        let dir = tempfile::tempdir().unwrap();
        let manifest: Manifest =
            toml::from_str("[project]\nname = \"test\"\ngame = \"game\"\n").unwrap();
        let lock = lock_with_digest(manifest.digest().unwrap());
        let mut project = Project {
            root: dir.path().to_path_buf(),
            manifest,
            lock: Some(lock.clone()),
        };
        project.save_lock(&lock).unwrap();
        let original = std::fs::read(project.lock_path()).unwrap();
        std::fs::create_dir(project.manifest_path()).unwrap();

        assert!(project.save_manifest().is_err());

        assert_eq!(std::fs::read(project.lock_path()).unwrap(), original);
        assert!(project.lock.is_some());
    }

    #[test]
    fn resolution_neutral_migration_preserves_lock_freshness() {
        let dir = tempfile::tempdir().unwrap();
        let original = r#"
[project]
name = "test"
game = "game"

[[collections]]
slug = "abc"
revision = 1

[[mods]]
id = 1
collections = ["abc"]
file_ids = [10]
"#;
        let mut migrated: Manifest = toml::from_str(original).unwrap();
        assert!(migrated.migrate());
        let lock = lock_with_digest(migrated.digest().unwrap());
        std::fs::write(dir.path().join(Project::MANIFEST), original).unwrap();
        std::fs::write(
            dir.path().join(Project::LOCK),
            serde_json::to_string(&lock).unwrap(),
        )
        .unwrap();

        let project = Project::load(dir.path().to_path_buf()).unwrap();

        assert!(project.lock_path().is_file());
        project.ensure_lock_current().unwrap();
    }

    #[test]
    fn rejects_an_invalid_game_domain_in_the_manifest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(Project::MANIFEST),
            "[project]\nname = \"t\"\ngame = \"../evil\"\n",
        )
        .unwrap();
        assert!(Project::load_at(dir.path()).is_err());
    }

    #[test]
    fn nearest_manifest_does_not_fall_through_to_an_ancestor_lock() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        let nested = inner.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(dir.path().join(Project::LOCK), "not valid json").unwrap();
        std::fs::write(inner.join(Project::MANIFEST), "").unwrap();

        assert_eq!(Project::discover_from(&nested).unwrap(), inner);
        assert!(LockedProject::try_load_at(&nested).unwrap().is_none());
        assert!(LockedProject::load_at(&nested).is_err());
    }

    #[test]
    fn nearest_lock_does_not_fall_through_to_an_ancestor_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(dir.path().join(Project::MANIFEST), "").unwrap();
        write_lock(&inner);

        assert!(Project::discover_from(&inner).is_err());
        let locked = LockedProject::load_at(&inner).unwrap();
        assert_eq!(locked.root, inner);
    }

    #[test]
    fn lock_only_checkouts_are_still_discovered() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        write_lock(dir.path());

        let locked = LockedProject::load_at(&nested).unwrap();
        assert_eq!(locked.root, dir.path());
    }
}
