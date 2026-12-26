//! `nmc lock` — resolve the project and write a reproducible lock file.

use std::path::Path;

use anyhow::Result;

use crate::cli::LockArgs;
use crate::commands::nexus_client;
use crate::lockfile::{
    LOCK_VERSION, LockFile, LockedCollection, LockedFile, LockedMod, expected_archive_path,
};
use crate::nexus::NexusClient;
use crate::progress::{Collecting, Downloads, Hashing, hashing_label};
use crate::project::Project;
use crate::resolve::{self, ResolvedFile, ResolvedMod};
use crate::util;
use crate::{archive, conflict};

pub fn run(args: &LockArgs, project_path: &Path) -> Result<()> {
    let (project, lock) = resolve_and_write(project_path, !args.no_download)?;

    let file_count: usize = lock.mods.iter().map(|m| m.files.len()).sum();
    util::print_success(&format!(
        "Wrote {} ({}, {}, {})",
        util::sanitize(&util::display_path(&project.root, &project.lock_path())),
        util::pluralize(lock.mods.len(), "mod", "mods"),
        util::pluralize(file_count, "file", "files"),
        util::pluralize(lock.conflicts.len(), "conflict", "conflicts")
    ));
    if args.no_download {
        println!(
            "\nNext: run `nmc download` to fetch the archives, then `nmc lock` without `--no-download`."
        );
    } else if !lock.conflicts.is_empty() {
        println!("\nNext: run `nmc files --conflicts` to review conflicts, then `nmc extract`.");
    } else {
        println!("\nNext: run `nmc extract` to extract the downloaded archives.");
    }
    Ok(())
}

/// Resolve the manifest and write a fresh lock file, downloading missing
/// archives so checksums and conflicts are recorded. Used by `download --relock`
/// to replace a lock that no longer matches the manifest.
pub fn regenerate(project_path: &Path) -> Result<()> {
    resolve_and_write(project_path, true)?;
    Ok(())
}

fn resolve_and_write(project_path: &Path, download: bool) -> Result<(Project, LockFile)> {
    let project = Project::load_at(project_path)?;
    let client = nexus_client()?;
    let resolved = resolve_all(&project, &client)?;
    let lock = build_lock(&project, &client, &resolved, download)?;
    project.save_lock(&lock)?;
    Ok((project, lock))
}

/// Resolve every mod in the manifest, showing progress. The result is reused by
/// callers that need the resolved mods more than once (for example `update`).
pub fn resolve_all(project: &Project, client: &NexusClient) -> Result<Vec<ResolvedMod>> {
    let game = project.manifest.project.game.clone();
    let progress = Collecting::new("Resolving mods", project.manifest.mods.len() as u64);
    let results: Vec<Result<ResolvedMod>> = util::parallel_map(&project.manifest.mods, |entry| {
        let label = entry
            .name
            .clone()
            .unwrap_or_else(|| format!("mod {}", entry.id));
        progress.tick(&label);
        resolve::resolve_mod(client, &game, entry)
    });
    progress.finish();
    results.into_iter().collect()
}

/// Build a lock file from already-resolved mods.
///
/// When `download` is true, missing archives are fetched so their checksums and
/// contents (for conflict detection) can be recorded. Downloading and hashing
/// run as two sequential phases, each with its own progress view.
#[allow(clippy::too_many_lines)]
pub fn build_lock(
    project: &Project,
    client: &NexusClient,
    resolved_mods: &[ResolvedMod],
    download: bool,
) -> Result<LockFile> {
    let game = project.manifest.project.game.clone();
    let old_lock = project.lock.as_ref();
    let downloads_dir = if download {
        resolve::prepare_downloads_dir(&project.root, &project.downloads_dir())?
    } else {
        // Offline locks record expected paths without creating or reading caches.
        project.downloads_dir()
    };

    if download {
        download_archives(client, &game, resolved_mods, &downloads_dir, old_lock)?;
    }

    // Progress by bytes: a count of files would race to the total while the few
    // multi-gigabyte archives are still being hashed, and then sit there. The
    // total is the on-disk size of every archive we are about to hash.
    let hashing = if download {
        let mut total_bytes = 0u64;
        for resolved in resolved_mods {
            let dir = downloads_dir.join(resolved.id.to_string());
            for file in &resolved.files {
                let path = resolve::archive_path(&dir, file)?;
                total_bytes += archive_size(&path, file);
            }
        }
        Some(Hashing::new("Hashing archives", total_bytes))
    } else {
        None
    };

    // Hash and inspect every archive. A single archive is hashed with BLAKE3's
    // parallel implementation over buffered blocks, so a multi-gigabyte archive
    // uses the whole pool instead of one core — files are walked one at a time
    // rather than in parallel, since the parallelism lives inside each file.
    let mut locked_mods: Vec<LockedMod> = Vec::with_capacity(resolved_mods.len());
    let mut contents: Vec<(u64, Vec<String>)> = Vec::new();
    for resolved in resolved_mods {
        let mut files = Vec::with_capacity(resolved.files.len());
        for file in &resolved.files {
            let dir = downloads_dir.join(resolved.id.to_string());
            let path = resolve::archive_path(&dir, file)?;
            let old_file = old_lock
                .and_then(|lock| lock.find_mod(resolved.id))
                .and_then(|locked| locked.files.iter().find(|f| f.file_id == file.file_id));
            let mut locked = LockedFile {
                file_id: file.file_id,
                name: file.name.clone(),
                file_name: file.file_name.clone(),
                version: file.version.clone(),
                category: file.category.clone(),
                size: file.size,
                // Keep the previous checksum when we are not re-hashing.
                blake3: old_file.and_then(|file| file.blake3.clone()),
                // Recorded even without downloading, so a later `nmc download`
                // makes the lock directly extractable.
                archive: Some(
                    expected_archive_path(resolved.id, file.file_id, &file.file_name)
                        .to_string_lossy()
                        .replace('\\', "/"),
                ),
                // Recorded so `nmc extract` can run from the lock alone.
                options: project.manifest.effective_file_options(file.file_id),
            };
            if download {
                if let Some(hashing) = &hashing {
                    hashing.set_current(&hashing_label(&resolved.name, &file.file_name, file.size));
                }
                locked.blake3 = Some(util::hash_file_with(&path, |bytes| {
                    if let Some(hashing) = &hashing {
                        hashing.advance(bytes);
                    }
                })?);
                contents.push((resolved.id, archive::list(&path, &locked.options)?));
            }
            files.push(locked);
        }
        locked_mods.push(LockedMod {
            id: resolved.id,
            name: resolved.name.clone(),
            version: resolved.version.clone(),
            collections: resolved.collections.clone(),
            files,
        });
    }

    if let Some(hashing) = &hashing {
        hashing.finish();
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

    let mut new_lock = LockFile {
        version: LOCK_VERSION,
        generated_at: util::now_epoch(),
        game,
        manifest_digest: Some(project.manifest.digest()?),
        target: project.manifest.project.target.clone(),
        collections,
        mods: locked_mods,
        conflicts: Vec::new(),
    };
    if download {
        new_lock.conflicts = conflict::detect(&contents);
    } else {
        // Offline conflict data is reusable only for an identical resolution.
        if let Some(old_lock) = old_lock
            && old_lock.same_resolution(&new_lock)
        {
            new_lock.conflicts.clone_from(&old_lock.conflicts);
        }
        util::print_warning(
            "conflict information may be incomplete with `--no-download`; run `nmc lock` without it to recompute conflicts",
        );
    }

    Ok(new_lock)
}

/// The on-disk size of an archive, falling back to the size the API reported.
fn archive_size(path: &Path, file: &ResolvedFile) -> u64 {
    std::fs::metadata(path).map_or_else(|_| file.size.unwrap_or(0), |meta| meta.len())
}

/// Download every archive that is missing from the cache, showing progress.
fn download_archives(
    client: &NexusClient,
    game: &str,
    resolved_mods: &[ResolvedMod],
    downloads_dir: &Path,
    old_lock: Option<&LockFile>,
) -> Result<()> {
    let jobs: Vec<(u64, ResolvedFile)> = resolved_mods
        .iter()
        .flat_map(|resolved| {
            resolved.files.iter().map(move |file| {
                let mut file = file.clone();
                file.blake3 = old_lock
                    .and_then(|lock| lock.find_mod(resolved.id))
                    .and_then(|locked| {
                        locked
                            .files
                            .iter()
                            .find(|candidate| candidate.file_id == file.file_id)
                    })
                    .and_then(|locked| locked.blake3.clone());
                (resolved.id, file)
            })
        })
        .collect();

    // Files already on disk are not part of the progress totals: counting them
    // would inflate the percentage and the speed.
    let mut files_total = 0u64;
    let mut total_bytes = 0u64;
    for (mod_id, file) in &jobs {
        let dir = downloads_dir.join(mod_id.to_string());
        if resolve::archive_path(&dir, file)?.exists() {
            continue;
        }
        files_total += 1;
        total_bytes += file.size.unwrap_or(0);
    }

    if files_total > 0 {
        client.ensure_can_download()?;
    }
    let progress = Downloads::new(files_total, total_bytes);
    let results: Vec<Result<()>> = util::parallel_map(&jobs, |(mod_id, file)| {
        resolve::download_file(
            client,
            game,
            *mod_id,
            file,
            downloads_dir,
            false,
            Some(&progress),
        )
        .map(|_| ())
    });
    for result in results {
        result?;
    }
    progress.finish();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lockfile::Conflict;
    use crate::manifest::Manifest;

    fn resolved_mod(id: u64, file_id: u64) -> ResolvedMod {
        ResolvedMod {
            id,
            name: format!("mod {id}"),
            version: None,
            collections: Vec::new(),
            files: vec![ResolvedFile {
                file_id,
                name: format!("file {file_id}"),
                file_name: format!("{file_id}.zip"),
                version: None,
                category: None,
                size: None,
                blake3: None,
            }],
        }
    }

    #[test]
    fn offline_lock_does_not_create_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let manifest: Manifest =
            toml::from_str("[project]\nname = \"test\"\ngame = \"game\"\n").unwrap();
        let project = Project {
            root: dir.path().to_path_buf(),
            manifest,
            lock: None,
        };
        let client = NexusClient::new(None, None).unwrap();

        build_lock(&project, &client, &[], false).unwrap();

        assert!(!project.cache_dir().exists());
    }

    #[test]
    fn offline_conflicts_require_the_same_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let manifest: Manifest =
            toml::from_str("[project]\nname = \"test\"\ngame = \"game\"\n").unwrap();
        let mut project = Project {
            root: dir.path().to_path_buf(),
            manifest,
            lock: None,
        };
        let client = NexusClient::new(None, None).unwrap();
        let forward = vec![resolved_mod(1, 10), resolved_mod(2, 20)];
        let mut old = build_lock(&project, &client, &forward, false).unwrap();
        old.conflicts.push(Conflict {
            path: "Data/shared.esp".into(),
            mods: vec![1, 2],
            winner: 2,
        });
        project.lock = Some(old);

        let reused = build_lock(&project, &client, &forward, false).unwrap();
        assert_eq!(reused.conflicts.len(), 1);

        let reversed = vec![resolved_mod(2, 20), resolved_mod(1, 10)];
        let rebuilt = build_lock(&project, &client, &reversed, false).unwrap();
        assert!(rebuilt.conflicts.is_empty());
    }
}
