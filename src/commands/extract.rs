//! `nmc extract` — extract downloaded archives into the target directory.
//!
//! Extraction is driven entirely by the lock file: it records every archive,
//! its path, and how to extract it, so this command works without `nmc.toml`.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::archive;
use crate::cli::ExtractArgs;
use crate::lockfile::LOCK_VERSION;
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

    let target = match &args.target {
        Some(target) => util::resolve_path(&project.root, target),
        None => project.target_dir(),
    };

    if args.clean && target.exists() {
        ensure_safe_clean_target(&target, &project.root)?;
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::create_dir_all(&target)?;

    let total: u64 = lock.mods.iter().map(|m| m.files.len() as u64).sum();
    let progress = Collecting::new("Extracting archives", total);

    // Mods are extracted in load order, so later mods overwrite earlier ones.
    let mut extracted = 0;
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
            let cache_root = util::canonicalize_inside(
                &project.root.join(Project::CACHE_DIR).join("downloads"),
                &project.root,
            )?;
            let path = util::canonicalize_inside(&path, &cache_root)?;
            if !args.no_verify
                && let Some(expected) = &file.blake3
            {
                let actual = util::hash_file(&path)?;
                if &actual != expected {
                    bail!(
                        "archive {} failed checksum verification (expected {expected}, got {actual}); run `nmc download --force`",
                        path.display()
                    );
                }
            }
            progress.tick(&file.file_name);
            archive::extract(&path, &target, &file.options)?;
            extracted += 1;
        }
    }
    progress.finish();

    println!(
        "Extracted {extracted} archive(s) into {}",
        util::sanitize(&target.display().to_string())
    );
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
