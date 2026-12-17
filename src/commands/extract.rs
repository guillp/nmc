//! `nmc extract` — extract downloaded archives into the target directory.
//!
//! Extraction is driven entirely by the lock file: it records every archive,
//! its path, and how to extract it, so this command works without `nmc.toml`.

use std::path::Path;

use anyhow::{Result, bail};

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
            if let Some(expected) = &file.blake3 {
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
