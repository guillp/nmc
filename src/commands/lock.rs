//! `nmc lock` — resolve the project and write a reproducible lock file.

use std::path::Path;

use anyhow::Result;

use crate::cli::LockArgs;
use crate::commands::nexus_client;
use crate::lockfile::{LOCK_VERSION, LockFile, LockedCollection, LockedFile, LockedMod};
use crate::nexus::NexusClient;
use crate::progress::{Collecting, Downloads};
use crate::project::Project;
use crate::resolve::{self, ResolvedMod};
use crate::util;
use crate::{archive, conflict};

pub fn run(args: LockArgs, project_path: &Path) -> Result<()> {
    let project = Project::load_at(project_path)?;
    let client = nexus_client()?;
    let resolved = resolve_all(&project, &client)?;
    let lock = build_lock(&project, &client, &resolved, !args.no_download)?;
    project.save_lock(&lock)?;

    let file_count: usize = lock.mods.iter().map(|m| m.files.len()).sum();
    println!(
        "Wrote {} ({} mods, {} files, {} conflicts)",
        project.lock_path().display(),
        lock.mods.len(),
        file_count,
        lock.conflicts.len()
    );
    Ok(())
}

/// Resolve every mod in the manifest, showing progress. The result is reused by
/// callers that need the resolved mods more than once (for example `update`).
pub fn resolve_all(project: &Project, client: &NexusClient) -> Result<Vec<ResolvedMod>> {
    let game = project.manifest.project.game.clone();
    let progress = Collecting::new("Resolving mods", project.manifest.mods.len() as u64);
    let mut resolved = Vec::new();
    for entry in &project.manifest.mods {
        let label = entry
            .name
            .clone()
            .unwrap_or_else(|| format!("mod {}", entry.id));
        progress.tick(&label);
        resolved.push(resolve::resolve_mod(client, &game, entry)?);
    }
    progress.finish();
    Ok(resolved)
}

/// Build a lock file from already-resolved mods.
///
/// When `download` is true, missing archives are fetched so their checksums and
/// contents (for conflict detection) can be recorded. Downloading and hashing
/// run as two sequential phases, each with its own progress view.
pub fn build_lock(
    project: &Project,
    client: &NexusClient,
    resolved_mods: &[ResolvedMod],
    download: bool,
) -> Result<LockFile> {
    let game = project.manifest.project.game.clone();

    if download {
        download_archives(project, client, &game, resolved_mods)?;
    }

    let total_files: u64 = resolved_mods.iter().map(|m| m.files.len() as u64).sum();
    let progress = download.then(|| Collecting::new("Hashing archives", total_files));

    // Hash and inspect every archive in parallel: hashing is CPU-bound, so a
    // large collection benefits from spreading the files over the cores.
    let inspected = util::parallel_map(resolved_mods, |resolved| {
        let mut locked_files = Vec::new();
        let mut contents = Vec::new();
        for file in &resolved.files {
            if let Some(progress) = &progress {
                progress.tick(&file.file_name);
            }
            let mut locked = LockedFile {
                file_id: file.file_id,
                name: file.name.clone(),
                file_name: file.file_name.clone(),
                version: file.version.clone(),
                category: file.category.clone(),
                size: file.size,
                sha256: None,
                archive: None,
                url: file.url.clone(),
            };
            if download {
                let dir = project.downloads_dir().join(resolved.id.to_string());
                let path = resolve::archive_path(&dir, file);
                locked.sha256 = Some(util::hash_file(&path)?);
                locked.archive = Some(project.relative(&path));
                let options = project.manifest.effective_file_options(file.file_id);
                contents.push((resolved.id, archive::list(&path, &options)?));
            }
            locked_files.push(locked);
        }
        Ok((
            LockedMod {
                id: resolved.id,
                name: resolved.name.clone(),
                version: resolved.version.clone(),
                collections: resolved.collections.clone(),
                files: locked_files,
            },
            contents,
        ))
    })?;

    if let Some(progress) = &progress {
        progress.finish();
    }

    let mut locked_mods = Vec::new();
    let mut contents: Vec<(u64, Vec<String>)> = Vec::new();
    for (locked, mut mod_contents) in inspected {
        locked_mods.push(locked);
        contents.append(&mut mod_contents);
    }

    let collections = project
        .manifest
        .collections
        .iter()
        .map(|collection| LockedCollection {
            slug: collection.slug.clone(),
            revision: collection.revision,
            name: collection.name.clone(),
        })
        .collect();

    Ok(LockFile {
        version: LOCK_VERSION,
        generated_at: util::now_epoch(),
        game,
        target: project.manifest.project.target.clone(),
        collections,
        mods: locked_mods,
        conflicts: conflict::detect(&contents),
    })
}

/// Download every archive that is missing from the cache, showing progress.
fn download_archives(
    project: &Project,
    client: &NexusClient,
    game: &str,
    resolved_mods: &[ResolvedMod],
) -> Result<()> {
    // Files already on disk are not part of the progress totals: counting them
    // would inflate the percentage and the speed.
    let mut files_total = 0u64;
    let mut total_bytes = 0u64;
    for resolved in resolved_mods {
        let dir = project.downloads_dir().join(resolved.id.to_string());
        for file in &resolved.files {
            if resolve::archive_path(&dir, file).exists() {
                continue;
            }
            files_total += 1;
            total_bytes += file.size.unwrap_or(0);
        }
    }

    let progress = Downloads::new(files_total, total_bytes);
    for resolved in resolved_mods {
        let dir = project.downloads_dir().join(resolved.id.to_string());
        for file in &resolved.files {
            resolve::download_file(
                client,
                game,
                resolved.id,
                file,
                &dir,
                false,
                Some(&progress),
            )?;
        }
    }
    progress.finish();
    Ok(())
}
