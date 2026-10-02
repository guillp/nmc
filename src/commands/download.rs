//! `nmc download` — download every archive the project needs.

use std::path::Path;

use anyhow::Result;

use crate::cli::DownloadArgs;
use crate::commands::nexus_client;
use crate::nexus::NexusClient;
use crate::progress::{Collecting, Downloads};
use crate::project::Project;
use crate::resolve::{self, ResolvedFile};
use crate::util;

pub fn run(args: DownloadArgs, project_path: &Path) -> Result<()> {
    let project = Project::load_at(project_path)?;
    let client = nexus_client()?;
    let game = project.manifest.project.game.clone();

    // Check download credentials up front (when there is anything to
    // download) rather than resolving the whole mod list and then failing
    // once per file. A lock file lets us check the cache without any network
    // calls, so a fully-cached project needs no credentials.
    if has_pending_work(&project, args.force) {
        client.ensure_can_download()?;
    }

    let mut targets = collect_targets(&project, &client, &game)?;
    sort_smallest_first(&mut targets.files);
    let skipped = &targets.skipped;

    for skip in skipped {
        eprintln!(
            "warning: skipping mod {} ({}): {}",
            skip.id,
            skip.name.as_deref().unwrap_or("unknown name"),
            skip.reason
        );
    }

    if targets.files.is_empty() {
        if skipped.is_empty() {
            println!("Nothing to download.");
        } else {
            println!(
                "Nothing to download ({} mod(s) could not be resolved).",
                skipped.len()
            );
        }
        return Ok(());
    }

    let files = &targets.files;
    let downloads_dir = project.downloads_dir();
    // Files already on disk (and not being re-downloaded) are excluded from the
    // progress totals: counting them would inflate the percentage and the
    // speed. They are still listed in `--no-progress` details mode.
    let cached: Vec<bool> = files
        .iter()
        .map(|(mod_id, file)| is_cached(&downloads_dir, *mod_id, file, args.force))
        .collect();
    let already_present = cached.iter().filter(|cached| **cached).count();
    let files_total = (files.len() - already_present) as u64;
    let total_bytes: u64 = files
        .iter()
        .zip(&cached)
        .filter(|(_, cached)| !**cached)
        .filter_map(|((_, file), _)| file.size)
        .sum();
    crate::vlog!(
        "downloading {files_total} file(s) ({already_present} already present), {} total",
        util::human_size(total_bytes)
    );
    let progress = Downloads::new(files_total, total_bytes);
    // Per-file lines would fight with the progress bars.
    let details = !crate::progress::enabled();

    let mut downloaded = 0;
    for ((mod_id, file), cached) in files.iter().zip(&cached) {
        let dir = downloads_dir.join(mod_id.to_string());
        let path = resolve::download_file(
            &client,
            &game,
            *mod_id,
            file,
            &dir,
            args.force,
            Some(&progress),
        )?;
        if !*cached {
            downloaded += 1;
        }
        if details {
            let sha256 = util::hash_file(&path)?;
            let size = file
                .size
                .unwrap_or_else(|| std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0));
            println!(
                "  {} ({}) sha256:{}",
                file.file_name,
                util::human_size(size),
                &sha256[..12]
            );
        }
    }
    progress.finish();

    println!(
        "Downloaded {downloaded} file(s) into {}",
        downloads_dir.display()
    );
    if already_present > 0 {
        println!("{already_present} file(s) were already present.");
    }
    if !skipped.is_empty() {
        println!(
            "Skipped {} mod(s) that could not be resolved.",
            skipped.len()
        );
    }
    Ok(())
}

/// Whether a file's archive is already on disk (and not being re-downloaded).
fn is_cached(downloads_dir: &Path, mod_id: u64, file: &ResolvedFile, force: bool) -> bool {
    !force && resolve::archive_path(&downloads_dir.join(mod_id.to_string()), file).exists()
}

/// Whether the project has files that still need downloading.
///
/// With a lock file this is exact and needs no network: a file is pending when
/// its archive is missing from the cache (or when `force` asks for a
/// re-download). Without a lock the archives can only be located after
/// resolving the manifest, so we assume there is work and let the caller fail
/// fast.
fn has_pending_work(project: &Project, force: bool) -> bool {
    match &project.lock {
        Some(lock) => {
            let downloads_dir = project.downloads_dir();
            lock.mods.iter().any(|locked_mod| {
                let dir = downloads_dir.join(locked_mod.id.to_string());
                locked_mod
                    .files
                    .iter()
                    .any(|file| force || !dir.join(&file.file_name).exists())
            })
        }
        None => !project.manifest.mods.is_empty(),
    }
}

/// Order a download batch smallest-first: small files finish quickly, so the
/// batch shows progress early and a failure surfaces sooner. Files whose size
/// is unknown sort last, and the sort is stable so equal sizes keep load order.
fn sort_smallest_first(files: &mut [(u64, ResolvedFile)]) {
    files.sort_by_key(|(_, file)| file.size.unwrap_or(u64::MAX));
}

/// A mod that could not be resolved and was left out of the batch.
struct SkippedMod {
    id: u64,
    name: Option<String>,
    reason: String,
}

/// The outcome of planning a download batch.
struct Targets {
    files: Vec<(u64, ResolvedFile)>,
    skipped: Vec<SkippedMod>,
}

/// Determine which files to download. When a lock file exists it is used, so
/// the download matches the locked state; otherwise the manifest is resolved.
///
/// Mods that fail to resolve (for example because they were deleted from
/// NexusMods) are skipped rather than aborting the whole batch.
fn collect_targets(project: &Project, client: &NexusClient, game: &str) -> Result<Targets> {
    if let Some(lock) = &project.lock {
        let mut files = Vec::new();
        for locked_mod in &lock.mods {
            for file in &locked_mod.files {
                files.push((
                    locked_mod.id,
                    ResolvedFile {
                        file_id: file.file_id,
                        name: file.name.clone(),
                        file_name: file.file_name.clone(),
                        version: file.version.clone(),
                        category: file.category.clone(),
                        size: file.size,
                        url: file.url.clone(),
                    },
                ));
            }
        }
        return Ok(Targets {
            files,
            skipped: Vec::new(),
        });
    }

    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let progress = Collecting::new("Resolving mods", project.manifest.mods.len() as u64);
    for entry in &project.manifest.mods {
        let label = entry
            .name
            .clone()
            .unwrap_or_else(|| format!("mod {}", entry.id));
        progress.tick(&label);
        match resolve::resolve_mod(client, game, entry) {
            Ok(resolved) => {
                for file in resolved.files {
                    files.push((entry.id, file));
                }
            }
            Err(error) => skipped.push(SkippedMod {
                id: entry.id,
                name: entry.name.clone(),
                reason: format!("{error:#}"),
            }),
        }
    }
    progress.finish();
    Ok(Targets { files, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(file_id: u64, size: Option<u64>) -> (u64, ResolvedFile) {
        (
            1,
            ResolvedFile {
                file_id,
                name: format!("file {file_id}"),
                file_name: format!("{file_id}.zip"),
                version: None,
                category: None,
                size,
                url: None,
            },
        )
    }

    fn ids(files: &[(u64, ResolvedFile)]) -> Vec<u64> {
        files.iter().map(|(_, file)| file.file_id).collect()
    }

    #[test]
    fn smallest_files_are_downloaded_first() {
        let mut files = vec![
            file(1, Some(300)),
            file(2, Some(100)),
            file(3, None),
            file(4, Some(200)),
        ];
        sort_smallest_first(&mut files);
        // Ascending by size, with the unknown size last.
        assert_eq!(ids(&files), vec![2, 4, 1, 3]);
    }

    #[test]
    fn equal_sizes_keep_their_order() {
        let mut files = vec![file(1, Some(100)), file(2, Some(100)), file(3, Some(100))];
        sort_smallest_first(&mut files);
        assert_eq!(ids(&files), vec![1, 2, 3]);
    }

    fn project_with_locked_file(root: std::path::PathBuf, file_name: &str) -> Project {
        use crate::lockfile::{LockFile, LockedFile, LockedMod};
        use crate::manifest::{Manifest, ProjectInfo};
        Project {
            root,
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: Vec::new(),
                mods: Vec::new(),
                files: std::collections::BTreeMap::new(),
            },
            lock: Some(LockFile {
                version: 1,
                generated_at: 0,
                game: "g".into(),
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
                        file_name: file_name.into(),
                        version: None,
                        category: None,
                        size: None,
                        sha256: None,
                        archive: None,
                        url: None,
                    }],
                }],
                conflicts: Vec::new(),
            }),
        }
    }

    #[test]
    fn pending_work_follows_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        let project = project_with_locked_file(dir.path().to_path_buf(), "x.zip");

        // Missing archive -> work to do.
        assert!(has_pending_work(&project, false));
        // Present archive -> nothing to download, so no credentials needed.
        std::fs::write(downloads.join("x.zip"), b"x").unwrap();
        assert!(!has_pending_work(&project, false));
        // `--force` re-downloads everything.
        assert!(has_pending_work(&project, true));
    }
}
