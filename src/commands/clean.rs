//! `nmc clean` — remove cached downloads that the project no longer needs.
//!
//! Archives live in `.nmc/downloads/{mod_id}/{file_id}-{file_name}`. When a lock file is
//! present its exact archive list is authoritative; without one, nmc keeps
//! everything under a mod that is still in the project.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::cache as cache_metadata;
use crate::cli::CleanArgs;
use crate::lockfile::{CACHE_ID_LOCK_VERSION, cache_file_name, legacy_archive_path};
use crate::project::Project;
use crate::util;

/// What the download cache is allowed to keep.
enum Keep {
    /// The exact archive paths (relative to the downloads directory) recorded in
    /// the lock file.
    Exact(HashSet<PathBuf>),
    /// Everything inside these mod-id directories (used when there is no lock).
    ByMod(HashSet<String>),
}

impl Keep {
    fn contains(&self, relative: &Path) -> bool {
        match self {
            Keep::Exact(paths) => paths.contains(relative),
            Keep::ByMod(mods) => relative
                .components()
                .next()
                .map(|first| mods.contains(&first.as_os_str().to_string_lossy().to_string()))
                .unwrap_or(false),
        }
    }
}

pub fn run(args: CleanArgs, project_path: &Path) -> Result<()> {
    let project = Project::load_at(project_path)?;
    project.ensure_lock_current()?;
    let downloads = project.downloads_dir();
    if !ensure_downloads_root(&project.root, &downloads)? {
        println!("Nothing to clean (no downloads cached).");
        return Ok(());
    }
    let downloads = util::canonicalize_inside(&downloads, &project.root)?;

    let keep = build_keep(&project);

    let mut stale = Vec::new();
    collect_stale(&downloads, &downloads, &keep, &mut stale)?;

    if stale.is_empty() {
        println!("Nothing to clean: every cached file is still referenced by the project.");
        return Ok(());
    }

    let mut freed = 0u64;
    for path in &stale {
        let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        freed += size;
        if args.dry_run {
            println!(
                "  would remove {} ({})",
                util::sanitize(&project.relative(path)),
                util::human_size(size)
            );
        } else {
            std::fs::remove_file(path)
                .with_context(|| format!("failed to remove {}", path.display()))?;
            println!(
                "  removed {} ({})",
                util::sanitize(&project.relative(path)),
                util::human_size(size)
            );
        }
    }

    if args.dry_run {
        println!(
            "{} stale file(s); {} would be freed (dry run, nothing deleted)",
            stale.len(),
            util::human_size(freed)
        );
    } else {
        prune_empty_dirs(&downloads)?;
        println!(
            "Removed {} stale file(s), freeing {}",
            stale.len(),
            util::human_size(freed)
        );
    }
    Ok(())
}

fn ensure_downloads_root(project_root: &Path, downloads: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(downloads) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                bail!(
                    "refusing to clean symlinked or non-directory cache root {}",
                    downloads.display()
                );
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    }

    let canonical = util::canonicalize_inside(downloads, project_root)?;
    let cache = util::canonicalize_inside(&project_root.join(Project::CACHE_DIR), project_root)?;
    if !canonical.starts_with(cache) {
        bail!(
            "refusing to clean cache root {} outside .nmc",
            canonical.display()
        );
    }
    Ok(true)
}

fn keep_archive(paths: &mut HashSet<PathBuf>, relative: &Path) {
    paths.insert(relative.to_path_buf());
    paths.insert(cache_metadata::metadata_path(relative));
}

fn build_keep(project: &Project) -> Keep {
    match &project.lock {
        Some(lock) => {
            let mut paths = HashSet::new();
            for locked_mod in &lock.mods {
                for file in &locked_mod.files {
                    let current_relative = match &file.archive {
                        Some(archive) => {
                            let absolute = project.root.join(archive);
                            absolute
                                .strip_prefix(project.downloads_dir())
                                .ok()
                                .map(Path::to_path_buf)
                        }
                        None if lock.version < CACHE_ID_LOCK_VERSION => {
                            Some(Path::new(&locked_mod.id.to_string()).join(&file.file_name))
                        }
                        None => Some(
                            Path::new(&locked_mod.id.to_string())
                                .join(cache_file_name(file.file_id, &file.file_name)),
                        ),
                    };
                    let current_exists = current_relative
                        .as_ref()
                        .is_some_and(|relative| project.downloads_dir().join(relative).exists());
                    if let Some(relative) = &current_relative {
                        keep_archive(&mut paths, relative);
                    }

                    // A current lock can be written before its verified legacy
                    // archive has been copied to the new file-id path.
                    if file.blake3.is_some() && !current_exists {
                        let legacy = legacy_archive_path(locked_mod.id, &file.file_name);
                        let legacy_absolute = project.root.join(&legacy);
                        if legacy_absolute.is_file()
                            && let Ok(relative) =
                                legacy_absolute.strip_prefix(project.downloads_dir())
                        {
                            keep_archive(&mut paths, relative);
                        }
                    }
                }
            }
            crate::vlog!("lock file references {} cache path(s)", paths.len());
            if paths.is_empty() {
                // A lock with no file entries must not make every cached file stale.
                println!(
                    "The lock file records no archive paths: keeping every file under a mod that is still in the project. Run `nmc lock` first for a precise clean."
                );
                return Keep::ByMod(
                    project
                        .manifest
                        .mods
                        .iter()
                        .map(|entry| entry.id.to_string())
                        .collect(),
                );
            }
            Keep::Exact(paths)
        }
        None => {
            println!(
                "No lock file found: keeping every file under a mod that is still in the project. \
                 Run `nmc lock` first for a precise clean."
            );
            Keep::ByMod(
                project
                    .manifest
                    .mods
                    .iter()
                    .map(|entry| entry.id.to_string())
                    .collect(),
            )
        }
    }
}

fn collect_stale(dir: &Path, base: &Path, keep: &Keep, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in
        std::fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))?
    {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            // Never follow a symlink out of the cache.
            continue;
        }
        if metadata.is_dir() {
            collect_stale(&path, base, keep, out)?;
        } else {
            let relative = path.strip_prefix(base).unwrap_or(&path);
            if !keep.contains(relative) {
                out.push(path);
            }
        }
    }
    Ok(())
}

/// Remove directories that are now empty. Returns true if `dir` is empty.
fn prune_empty_dirs(dir: &Path) -> Result<bool> {
    let mut empty = true;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            empty = false;
        } else if metadata.is_dir() {
            if prune_empty_dirs(&path)? {
                std::fs::remove_dir(&path)?;
                crate::vlog!("removed empty directory {}", path.display());
            } else {
                empty = false;
            }
        } else {
            empty = false;
        }
    }
    Ok(empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_archive_includes_its_metadata_sidecar() {
        let mut paths = HashSet::new();
        keep_archive(&mut paths, Path::new("125/1-x.zip"));
        assert!(paths.contains(Path::new("125/1-x.zip")));
        assert!(paths.contains(Path::new("125/1-x.zip.nmc.json")));
    }

    #[test]
    fn exact_keep_matches_paths() {
        let keep = Keep::Exact(HashSet::from([PathBuf::from("125/a.zip")]));
        assert!(keep.contains(Path::new("125/a.zip")));
        assert!(!keep.contains(Path::new("125/b.zip")));
        assert!(!keep.contains(Path::new("999/a.zip")));
    }

    #[test]
    fn by_mod_keep_matches_the_first_component() {
        let keep = Keep::ByMod(HashSet::from(["125".to_string()]));
        assert!(keep.contains(Path::new("125/anything.zip")));
        assert!(keep.contains(Path::new("125/nested/thing.7z")));
        assert!(!keep.contains(Path::new("999/anything.zip")));
    }

    #[cfg(unix)]
    #[test]
    fn collect_stale_does_not_follow_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("downloads");
        let external = dir.path().join("external");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&external).unwrap();
        let outside = external.join("keep.txt");
        std::fs::write(&outside, b"keep").unwrap();
        std::os::unix::fs::symlink(&external, downloads.join("link")).unwrap();

        let mut stale = Vec::new();
        collect_stale(
            &downloads,
            &downloads,
            &Keep::Exact(HashSet::new()),
            &mut stale,
        )
        .unwrap();

        assert!(stale.is_empty());
        assert!(outside.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn clean_rejects_a_symlinked_downloads_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(Project::MANIFEST),
            "[project]\nname = \"test\"\ngame = \"game\"\n",
        )
        .unwrap();
        let external = dir.path().join("external");
        std::fs::create_dir_all(&external).unwrap();
        let sentinel = external.join("keep.txt");
        std::fs::write(&sentinel, b"keep").unwrap();
        std::fs::create_dir_all(dir.path().join(Project::CACHE_DIR)).unwrap();
        std::os::unix::fs::symlink(
            &external,
            dir.path().join(Project::CACHE_DIR).join("downloads"),
        )
        .unwrap();

        assert!(run(CleanArgs { dry_run: false }, dir.path()).is_err());
        assert_eq!(std::fs::read(sentinel).unwrap(), b"keep");
    }

    #[test]
    fn a_lock_without_archive_paths_keeps_the_expected_cache_path() {
        use crate::lockfile::{LOCK_VERSION, LockFile, LockedFile, LockedMod};
        use crate::manifest::{Manifest, ModEntry, ProjectInfo};
        use std::collections::BTreeMap;

        let project = Project {
            root: PathBuf::from("/tmp/x"),
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: Vec::new(),
                mods: vec![ModEntry {
                    id: 125,
                    name: None,
                    version: None,
                    direct: true,
                    ordered: false,
                    collections: Vec::new(),
                    file_ids: Vec::new(),
                    collection_files: BTreeMap::new(),
                }],
                files: BTreeMap::new(),
            },
            lock: Some(LockFile {
                version: LOCK_VERSION,
                generated_at: 0,
                game: "g".into(),
                manifest_digest: None,
                target: None,
                collections: Vec::new(),
                mods: vec![LockedMod {
                    id: 125,
                    name: "m".into(),
                    version: None,
                    collections: Vec::new(),
                    files: vec![LockedFile {
                        file_id: 1,
                        name: "f".into(),
                        file_name: "x.zip".into(),
                        version: None,
                        category: None,
                        size: None,
                        blake3: None,
                        archive: None,
                        options: Default::default(),
                    }],
                }],
                conflicts: Vec::new(),
            }),
        };

        let keep = build_keep(&project);
        assert!(keep.contains(Path::new("125/1-x.zip")));
        assert!(!keep.contains(Path::new("125/x.zip")));
        assert!(!keep.contains(Path::new("999/1-x.zip")));
    }

    #[test]
    fn mixed_locks_keep_both_archived_and_unarchived_files() {
        use crate::lockfile::{LOCK_VERSION, LockFile, LockedFile, LockedMod};
        use crate::manifest::{Manifest, ModEntry, ProjectInfo};
        use std::collections::BTreeMap;

        let project = Project {
            root: PathBuf::from("/tmp/x"),
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: Vec::new(),
                mods: vec![ModEntry {
                    id: 125,
                    name: None,
                    version: None,
                    direct: true,
                    ordered: false,
                    collections: Vec::new(),
                    file_ids: Vec::new(),
                    collection_files: BTreeMap::new(),
                }],
                files: BTreeMap::new(),
            },
            lock: Some(LockFile {
                version: LOCK_VERSION,
                generated_at: 0,
                game: "g".into(),
                manifest_digest: None,
                target: None,
                collections: Vec::new(),
                mods: vec![LockedMod {
                    id: 125,
                    name: "m".into(),
                    version: None,
                    collections: Vec::new(),
                    files: vec![
                        LockedFile {
                            file_id: 1,
                            name: "a".into(),
                            file_name: "a.zip".into(),
                            version: None,
                            category: None,
                            size: None,
                            blake3: None,
                            archive: Some(".nmc/downloads/125/1-a.zip".into()),
                            options: Default::default(),
                        },
                        LockedFile {
                            file_id: 2,
                            name: "b".into(),
                            file_name: "b.zip".into(),
                            version: None,
                            category: None,
                            size: None,
                            blake3: None,
                            archive: None,
                            options: Default::default(),
                        },
                    ],
                }],
                conflicts: Vec::new(),
            }),
        };

        let keep = build_keep(&project);
        assert!(keep.contains(Path::new("125/1-a.zip")));
        assert!(keep.contains(Path::new("125/2-b.zip")));
    }

    #[test]
    fn old_locks_without_archive_paths_keep_the_legacy_path() {
        use crate::lockfile::{LockFile, LockedFile, LockedMod};
        use crate::manifest::{Manifest, ModEntry, ProjectInfo};
        use std::collections::BTreeMap;

        let project = Project {
            root: PathBuf::from("/tmp/x"),
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: Vec::new(),
                mods: vec![ModEntry {
                    id: 125,
                    name: None,
                    version: None,
                    direct: true,
                    ordered: false,
                    collections: Vec::new(),
                    file_ids: Vec::new(),
                    collection_files: BTreeMap::new(),
                }],
                files: BTreeMap::new(),
            },
            lock: Some(LockFile {
                version: 3,
                generated_at: 0,
                game: "g".into(),
                manifest_digest: None,
                target: None,
                collections: Vec::new(),
                mods: vec![LockedMod {
                    id: 125,
                    name: "m".into(),
                    version: None,
                    collections: Vec::new(),
                    files: vec![LockedFile {
                        file_id: 1,
                        name: "f".into(),
                        file_name: "x.zip".into(),
                        version: None,
                        category: None,
                        size: None,
                        blake3: None,
                        archive: None,
                        options: Default::default(),
                    }],
                }],
                conflicts: Vec::new(),
            }),
        };

        let keep = build_keep(&project);
        assert!(keep.contains(Path::new("125/x.zip")));
    }
}
