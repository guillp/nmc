//! `nmc extract` — extract downloaded archives into the target directory.
//!
//! Extraction is driven entirely by the lock file: it records every archive,
//! its path, and how to extract it, so this command works without `nmc.toml`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::archive;
use crate::cli::ExtractArgs;
use crate::lockfile::{CACHE_ID_LOCK_VERSION, LOCK_VERSION, LockedFile};
use crate::progress::Collecting;
use crate::project::{LockedProject, Project};
use crate::util;

pub fn run(args: ExtractArgs, project_path: &Path) -> Result<()> {
    let project = LockedProject::load_at(project_path)?;
    let lock = &project.lock;

    // Extraction options live in the lock; a lock written before they were
    // recorded would extract with defaults, so warn rather than do it silently.
    if lock.version < LOCK_VERSION {
        eprintln!(
            "warning: {} is out of date (lock v{} < v{}); extraction options may be missing. \
             Run `nmc lock` to refresh it.",
            project.root.join(Project::LOCK).display(),
            lock.version,
            LOCK_VERSION
        );
    }

    let total: u64 = lock.mods.iter().map(|m| m.files.len() as u64).sum();

    // Preflight every input before creating or replacing the target.
    let mut archives: Vec<(&LockedFile, PathBuf)> = Vec::new();
    let mut warned_missing_checksum = false;
    let mut cache_root: Option<PathBuf> = None;
    for locked_mod in &lock.mods {
        for file in &locked_mod.files {
            let Some(archive_rel) = &file.archive else {
                bail!(
                    "mod {} file {} has no downloaded archive; run `nmc download`",
                    locked_mod.id,
                    file.file_id
                );
            };
            let path = project.root.join(archive_rel);
            if !path.exists() {
                bail!("archive {} is missing; run `nmc download`", path.display());
            }
            let root = match &cache_root {
                Some(root) => root.clone(),
                None => {
                    let root = util::canonicalize_inside(
                        &project.root.join(Project::CACHE_DIR).join("downloads"),
                        &project.root,
                    )?;
                    cache_root = Some(root.clone());
                    root
                }
            };
            let path = util::canonicalize_inside(&path, &root)?;
            if !args.no_verify {
                match file.blake3.as_deref() {
                    Some(expected) => {
                        let actual = util::hash_file(&path)?;
                        if actual != expected {
                            bail!(
                                "archive {} failed checksum verification (expected {expected}, got {actual}); run `nmc download --force`",
                                path.display()
                            );
                        }
                    }
                    None if lock.version >= CACHE_ID_LOCK_VERSION => {
                        bail!(
                            "mod {} file {} has no BLAKE3 checksum; run `nmc download` or pass `--no-verify` to skip verification",
                            locked_mod.id,
                            file.file_id
                        );
                    }
                    None => {
                        if !warned_missing_checksum {
                            eprintln!(
                                "warning: legacy lock has missing checksums; verification is incomplete. Run `nmc download` or `nmc lock` to refresh it"
                            );
                            warned_missing_checksum = true;
                        }
                    }
                }
            }
            archives.push((file, path));
        }
    }

    let requested_target = match &args.target {
        Some(target) => util::resolve_path(&project.root, target),
        None => project.target_dir(),
    };
    let target = normalize_target(&requested_target)?;
    if target.exists() {
        // Replacement is destructive even without `--clean`: the old directory
        // is moved aside during the final swap.
        ensure_safe_clean_target(&target, &project.root)?;
    }
    let target_existed = target.exists();
    if target_existed && !std::fs::symlink_metadata(&target)?.is_dir() {
        bail!("extraction target {} is not a directory", target.display());
    }
    let target_permissions = if target_existed {
        Some(std::fs::metadata(&target)?.permissions())
    } else {
        None
    };
    if archives.is_empty() && target_existed && !args.clean {
        println!(
            "Extracted 0 archive(s) into {}",
            util::sanitize(&target.display().to_string())
        );
        return Ok(());
    }

    let parent = target
        .parent()
        .context("extraction target has no parent directory")?;
    let staging = private_tempdir(parent, ".nmc-extract-")?;
    if target_existed && !args.clean {
        copy_directory(&target, staging.path())?;
    }

    let progress = Collecting::new("Extracting archives", total);
    // Mods are extracted in load order, so later mods overwrite earlier ones.
    for (file, path) in &archives {
        progress.tick(&file.file_name);
        archive::extract(path, staging.path(), &file.options)?;
    }
    progress.finish();
    if target_existed && !args.clean {
        restore_directory_permissions(&target, staging.path())?;
    }

    replace_target(staging, &target, target_existed, target_permissions)?;
    println!(
        "Extracted {} archive(s) into {}",
        archives.len(),
        util::sanitize(&target.display().to_string())
    );
    Ok(())
}

fn normalize_target(target: &Path) -> Result<PathBuf> {
    let parent = target
        .parent()
        .context("extraction target has no parent directory")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("failed to create {}", parent.display()))?;
    let parent = std::fs::canonicalize(parent)?;
    let name = target
        .file_name()
        .context("extraction target has no final path component")?;
    let normalized = parent.join(name);
    match std::fs::symlink_metadata(&normalized) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            bail!(
                "refusing to replace final-component symlink {}; pass the real directory path instead",
                normalized.display()
            );
        }
        Ok(metadata) if !metadata.is_dir() => {
            bail!(
                "extraction target {} is not a directory",
                normalized.display()
            );
        }
        Ok(_) => Ok(normalized),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(normalized),
        Err(error) => Err(error.into()),
    }
}

fn private_tempdir(parent: &Path, prefix: &str) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    Ok(builder.tempdir_in(parent)?)
}

fn copy_directory(source: &Path, dest: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let dest_path = dest.join(entry.file_name());
        let metadata = std::fs::symlink_metadata(&source_path)?;
        if metadata.file_type().is_symlink() {
            copy_symlink(&source_path, &dest_path)?;
        } else if metadata.is_dir() {
            std::fs::create_dir(&dest_path)?;
            copy_directory(&source_path, &dest_path)?;
        } else if metadata.is_file() {
            std::fs::copy(&source_path, &dest_path)?;
            std::fs::set_permissions(&dest_path, metadata.permissions())?;
        } else {
            bail!("cannot copy special file {}", source_path.display());
        }
    }
    Ok(())
}

/// Reapply directory modes only after extraction, so read-only source directories
/// do not make their staging copies unwritable while new files are added.
fn restore_directory_permissions(source: &Path, dest: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let metadata = std::fs::symlink_metadata(&source_path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        let dest_path = dest.join(entry.file_name());
        if !std::fs::symlink_metadata(&dest_path)
            .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
        {
            continue;
        }
        restore_directory_permissions(&source_path, &dest_path)?;
        std::fs::set_permissions(&dest_path, metadata.permissions())?;
    }
    Ok(())
}

#[cfg(unix)]
fn copy_symlink(source: &Path, dest: &Path) -> Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(source)?, dest)?;
    Ok(())
}

#[cfg(windows)]
fn copy_symlink(source: &Path, dest: &Path) -> Result<()> {
    let target = std::fs::read_link(source)?;
    if std::fs::metadata(source)?.is_dir() {
        std::os::windows::fs::symlink_dir(target, dest)?;
    } else {
        std::os::windows::fs::symlink_file(target, dest)?;
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn copy_symlink(source: &Path, _dest: &Path) -> Result<()> {
    bail!("cannot copy symlink {} on this platform", source.display())
}

#[cfg(unix)]
fn make_owner_writable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Ok(());
    }
    let mut permissions = metadata.permissions();
    permissions.set_mode(permissions.mode() | 0o700);
    std::fs::set_permissions(path, permissions)?;
    for entry in std::fs::read_dir(path)? {
        make_owner_writable(&entry?.path())?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_owner_writable(_path: &Path) -> Result<()> {
    Ok(())
}

fn replace_target(
    staging: tempfile::TempDir,
    target: &Path,
    target_existed: bool,
    target_permissions: Option<std::fs::Permissions>,
) -> Result<()> {
    if let Some(permissions) = target_permissions {
        std::fs::set_permissions(staging.path(), permissions)?;
    }
    let parent = target
        .parent()
        .context("extraction target has no parent directory")?;
    if !target_existed {
        std::fs::rename(staging.path(), target)?;
        let _ = staging.keep();
        return Ok(());
    }

    let backup = private_tempdir(parent, ".nmc-backup-")?;
    let previous = backup.path().join("previous");
    std::fs::rename(target, &previous)?;
    if let Err(error) = std::fs::rename(staging.path(), target) {
        return match std::fs::rename(&previous, target) {
            Ok(()) => Err(error).with_context(|| {
                format!(
                    "failed to replace {}; the original was restored",
                    target.display()
                )
            }),
            Err(restore) => {
                let previous = previous.display().to_string();
                let _ = backup.keep();
                Err(anyhow::Error::new(error).context(format!(
                    "failed to replace {} and restore the original ({restore}); the original remains at {previous}",
                    target.display()
                )))
            }
        };
    }
    let _ = staging.keep();
    let backup_path = backup.path().to_path_buf();
    if let Err(error) = make_owner_writable(backup.path()) {
        let _ = backup.keep();
        eprintln!(
            "warning: extraction succeeded but old target cleanup failed at {}; the backup was preserved: {error}",
            backup_path.display()
        );
    } else if let Err(error) = backup.close() {
        eprintln!(
            "warning: extraction succeeded but old target cleanup failed at {}: {error}",
            backup_path.display()
        );
    }
    Ok(())
}

/// Refuse to recursively delete a directory that is obviously not a mod target.
fn ensure_safe_clean_target(target: &Path, project_root: &Path) -> Result<()> {
    // This guard runs only for existing targets. Canonicalizing both sides is
    // essential: `absolute` preserves `..` and does not resolve symlinks.
    let target = std::fs::canonicalize(target)
        .with_context(|| format!("failed to resolve clean target {}", target.display()))?;
    let project_root = std::fs::canonicalize(project_root)
        .with_context(|| format!("failed to resolve project root {}", project_root.display()))?;

    if target.parent().is_none() {
        bail!("refusing to clean the filesystem root");
    }
    if let Some(home) = dirs::home_dir()
        && let Ok(home) = std::fs::canonicalize(home)
        && home.starts_with(&target)
    {
        bail!(
            "refusing to clean {}: it contains the home directory",
            target.display()
        );
    }
    if project_root.starts_with(&target) {
        bail!(
            "refusing to clean {}: it contains the project directory",
            target.display()
        );
    }
    let cache = std::fs::canonicalize(project_root.join(Project::CACHE_DIR))
        .unwrap_or_else(|_| project_root.join(Project::CACHE_DIR));
    if cache.starts_with(&target) {
        bail!(
            "refusing to clean {}: it contains the project cache",
            target.display()
        );
    }
    if target.starts_with(&cache) {
        bail!(
            "refusing to clean {}: it is inside the project cache",
            target.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, contents) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(contents).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn write_lock(root: &Path, files: &[(&str, &[u8])]) {
        let downloads = root.join(Project::CACHE_DIR).join("downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        let locked_files: Vec<serde_json::Value> = files
            .iter()
            .enumerate()
            .map(|(index, (name, contents))| {
                let file_id = index as u64 + 1;
                let cache_name = format!("{file_id}-{name}");
                std::fs::write(downloads.join(&cache_name), contents).unwrap();
                serde_json::json!({
                    "file_id": file_id,
                    "name": *name,
                    "file_name": *name,
                    "blake3": blake3::hash(contents).to_hex().to_string(),
                    "archive": format!(".nmc/downloads/125/{cache_name}")
                })
            })
            .collect();
        std::fs::write(
            root.join(Project::LOCK),
            serde_json::to_string(&serde_json::json!({
                "version": LOCK_VERSION,
                "generated_at": 0,
                "game": "game",
                "target": "mods",
                "mods": [{
                    "id": 125,
                    "name": "mod",
                    "files": locked_files
                }]
            }))
            .unwrap(),
        )
        .unwrap();
    }

    fn extract_args(clean: bool) -> ExtractArgs {
        ExtractArgs {
            target: None,
            clean,
            no_verify: false,
        }
    }

    #[test]
    fn current_lock_requires_a_checksum_unless_verification_is_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let good = zip_bytes(&[("new.txt", b"new")]);
        write_lock(dir.path(), &[("good.zip", &good)]);
        let lock_path = dir.path().join(Project::LOCK);
        let mut lock: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&lock_path).unwrap()).unwrap();
        lock["mods"][0]["files"][0]
            .as_object_mut()
            .unwrap()
            .remove("blake3");
        std::fs::write(&lock_path, serde_json::to_string(&lock).unwrap()).unwrap();

        assert!(run(extract_args(false), dir.path()).is_err());
        assert!(!dir.path().join("mods").exists());

        let mut args = extract_args(false);
        args.no_verify = true;
        run(args, dir.path()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("mods/new.txt")).unwrap(),
            b"new"
        );
    }

    #[test]
    fn missing_archive_path_is_reported_before_cache_resolution() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(Project::LOCK),
            serde_json::to_string(&serde_json::json!({
                "version": LOCK_VERSION,
                "generated_at": 0,
                "game": "game",
                "mods": [{
                    "id": 125,
                    "name": "mod",
                    "files": [{
                        "file_id": 1,
                        "name": "f",
                        "file_name": "x.zip"
                    }]
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        let error = run(extract_args(false), dir.path()).unwrap_err();
        assert!(
            format!("{error:#}").contains("has no downloaded archive"),
            "{error:#}"
        );
    }

    #[test]
    fn failed_extraction_leaves_the_original_target_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let good = zip_bytes(&[("new.txt", b"new")]);
        write_lock(
            dir.path(),
            &[("good.zip", &good), ("bad.zip", b"not an archive")],
        );
        let target = dir.path().join("mods");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("old.txt"), b"old").unwrap();

        assert!(run(extract_args(false), dir.path()).is_err());

        assert_eq!(std::fs::read(target.join("old.txt")).unwrap(), b"old");
        assert!(!target.join("new.txt").exists());
    }

    #[test]
    fn successful_extraction_preserves_unrelated_files_without_clean() {
        let dir = tempfile::tempdir().unwrap();
        let good = zip_bytes(&[("new.txt", b"new")]);
        write_lock(dir.path(), &[("good.zip", &good)]);
        let target = dir.path().join("mods");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("old.txt"), b"old").unwrap();

        run(extract_args(false), dir.path()).unwrap();

        assert_eq!(std::fs::read(target.join("old.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(target.join("new.txt")).unwrap(), b"new");
    }

    #[test]
    fn successful_clean_extraction_replaces_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let good = zip_bytes(&[("new.txt", b"new")]);
        write_lock(dir.path(), &[("good.zip", &good)]);
        let target = dir.path().join("mods");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("old.txt"), b"old").unwrap();

        run(extract_args(true), dir.path()).unwrap();

        assert!(!target.join("old.txt").exists());
        assert_eq!(std::fs::read(target.join("new.txt")).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn clean_rejects_final_target_symlink_without_touching_its_referent() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let good = zip_bytes(&[("new.txt", b"new")]);
        write_lock(dir.path(), &[("good.zip", &good)]);
        let external = dir.path().join("external");
        std::fs::create_dir_all(&external).unwrap();
        let sentinel = external.join("keep.txt");
        std::fs::write(&sentinel, b"keep").unwrap();
        let target = dir.path().join("mods");
        symlink(&external, &target).unwrap();

        assert!(run(extract_args(true), dir.path()).is_err());

        assert_eq!(std::fs::read(sentinel).unwrap(), b"keep");
        assert!(!external.join("new.txt").exists());
        assert!(
            std::fs::symlink_metadata(target)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn extraction_preserves_existing_permissions_and_private_staging() {
        use std::os::unix::fs::PermissionsExt;

        fn mode(path: &Path) -> u32 {
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        let dir = tempfile::tempdir().unwrap();
        let staging = private_tempdir(dir.path(), ".nmc-test-").unwrap();
        assert_eq!(mode(staging.path()), 0o700);
        drop(staging);

        let good = zip_bytes(&[("private/new.txt", b"new")]);
        write_lock(dir.path(), &[("good.zip", &good)]);
        let target = dir.path().join("mods");
        let private = target.join("private");
        std::fs::create_dir_all(&private).unwrap();
        let old_file = private.join("old.txt");
        std::fs::write(&old_file, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o555)).unwrap();
        std::fs::set_permissions(&old_file, std::fs::Permissions::from_mode(0o640)).unwrap();

        run(extract_args(false), dir.path()).unwrap();

        assert_eq!(mode(&target), 0o700);
        assert_eq!(mode(&private), 0o555);
        assert_eq!(mode(&old_file), 0o640);
        assert_eq!(std::fs::read(old_file).unwrap(), b"old");
        assert_eq!(std::fs::read(private.join("new.txt")).unwrap(), b"new");
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let name = entry.unwrap().file_name();
            let name = name.to_string_lossy();
            assert!(!name.starts_with(".nmc-backup-"), "leftover {name}");
            assert!(!name.starts_with(".nmc-extract-"), "leftover {name}");
        }
    }

    #[test]
    fn clean_refuses_dangerous_targets() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let target = project.join("mods");
        std::fs::create_dir_all(&target).unwrap();

        assert!(ensure_safe_clean_target(&target, &project).is_ok());
        assert!(ensure_safe_clean_target(&project, &project).is_err());
        assert!(ensure_safe_clean_target(dir.path(), &project).is_err());
        assert!(ensure_safe_clean_target(&project.join(".."), &project).is_err());
        assert!(ensure_safe_clean_target(Path::new("/"), &project).is_err());
    }

    #[test]
    fn clean_refuses_targets_inside_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let downloads = project.join(Project::CACHE_DIR).join("downloads");
        std::fs::create_dir_all(&downloads).unwrap();

        assert!(ensure_safe_clean_target(&downloads, &project).is_err());
        assert!(ensure_safe_clean_target(&project.join(Project::CACHE_DIR), &project).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn clean_refuses_symlinked_project_ancestors() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let target = project.join("target");
        symlink(dir.path(), &target).unwrap();

        assert!(ensure_safe_clean_target(&target, &project).is_err());
    }
}
