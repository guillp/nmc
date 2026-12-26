//! `nmc download` — download every archive the project needs.
//!
//! When a lock file exists it is the only input needed: it lists every archive
//! to fetch, so this command works without `nmc.toml`. Without a lock the
//! manifest is resolved against the API instead.
//!
//! A lock that no longer matches the manifest is rejected unless `--relock`
//! is passed, in which case the lock is regenerated before downloading.

use std::path::Path;

use anyhow::{Result, bail};

use crate::cli::DownloadArgs;
use crate::commands::{lock, nexus_client};
use crate::error::Error;
use crate::lockfile::{LockFile, cache_file_name, expected_archive_path};
use crate::nexus::NexusClient;
use crate::progress::{Collecting, Downloads};
use crate::project::{LockedProject, Project};
use crate::resolve::{self, ResolvedFile};
use crate::util;

pub fn run(args: &DownloadArgs, project_path: &Path) -> Result<()> {
    run_inner(args, project_path, false)
}

/// Download missing archives for another command, without standalone summaries
/// or next-step hints. A fully cached lock returns before creating a client.
pub fn ensure_downloaded(project_path: &Path, relock: bool) -> Result<()> {
    run_inner(
        &DownloadArgs {
            force: false,
            relock,
        },
        project_path,
        true,
    )
}

fn run_inner(args: &DownloadArgs, project_path: &Path, quiet: bool) -> Result<()> {
    // Prefer the lock file: it is all that is needed to download, so a checkout
    // that ships only `nmc.lock` works.
    let locked = match LockedProject::try_load_at(project_path) {
        Ok(locked) => locked,
        Err(error) if args.relock && Error::is_stale_lock(&error) => {
            util::print_warning("lock file does not match the manifest; regenerating it");
            lock::regenerate(project_path)?;
            Some(LockedProject::load_at(project_path)?)
        }
        Err(error) => return Err(error),
    };
    if let Some(mut locked) = locked {
        let downloads_dir = resolve::prepare_downloads_dir(&locked.root, &locked.downloads_dir())?;
        let pending = has_pending_work(&locked.lock, &downloads_dir, args.force)?;
        if quiet && !pending {
            return Ok(());
        }
        let client = nexus_client()?;
        // Check download credentials up front (when there is anything to
        // download) rather than failing once per file. The lock lets us check
        // the cache without any network calls, so a fully-cached project needs
        // no credentials.
        if pending {
            client.ensure_can_download()?;
        }
        let targets = collect_from_lock(&locked.lock);
        let force = args.force;
        execute(
            args,
            &client,
            &locked.lock.game,
            &locked.root,
            &downloads_dir,
            targets,
            quiet,
        )?;
        if update_lock_from_cache(&mut locked, &downloads_dir, force)? {
            locked.lock.validate()?;
            let text = serde_json::to_string_pretty(&locked.lock)?;
            util::atomic_write(&locked.root.join(Project::LOCK), text.as_bytes())?;
        }
        if !quiet {
            println!("\nNext: run `nmc extract` to extract the downloaded archives.");
        }
        return Ok(());
    }

    // No lock: resolve the manifest against the API.
    let project = Project::load_at(project_path)?;
    let client = nexus_client()?;
    let game = project.manifest.project.game.clone();
    if !project.manifest.mods.is_empty() {
        client.ensure_can_download()?;
    }
    let targets = collect_from_manifest(&project, &client, &game);
    let downloads_dir = resolve::prepare_downloads_dir(&project.root, &project.downloads_dir())?;
    execute(
        args,
        &client,
        &game,
        &project.root,
        &downloads_dir,
        targets,
        quiet,
    )?;
    if !quiet {
        println!("\nNext: run `nmc lock` to record checksums and conflicts, then `nmc extract`.");
    }
    Ok(())
}

/// Record archive paths and checksums for files that are now on disk, so a
/// lock written without downloading becomes complete after `nmc download`.
fn update_lock_from_cache(
    locked: &mut LockedProject,
    downloads: &Path,
    force: bool,
) -> Result<bool> {
    let mut changed = false;
    for locked_mod in &mut locked.lock.mods {
        let mod_id = locked_mod.id;
        for file in &mut locked_mod.files {
            util::validate_file_name(&file.file_name)?;
            let dir = downloads.join(mod_id.to_string());
            let path = dir.join(cache_file_name(file.file_id, &file.file_name));
            if !path.is_file() {
                continue;
            }
            let dir = util::canonicalize_inside(&dir, downloads)?;
            if std::fs::symlink_metadata(&path)?.file_type().is_symlink() {
                anyhow::bail!("refusing to use symlinked cache archive {}", path.display());
            }
            let path = util::canonicalize_inside(&path, &dir)?;
            let archive = expected_archive_path(mod_id, file.file_id, &file.file_name)
                .to_string_lossy()
                .replace('\\', "/");
            if file.archive.as_deref() != Some(archive.as_str()) {
                file.archive = Some(archive);
                changed = true;
            }
            if file.blake3.is_none() || force {
                let hash = util::hash_file(&path)?;
                if file.blake3.as_deref() != Some(hash.as_str()) {
                    file.blake3 = Some(hash);
                    changed = true;
                }
            }
        }
    }
    Ok(changed)
}

/// Download a planned batch, showing progress and reporting what was skipped.
fn execute(
    args: &DownloadArgs,
    client: &NexusClient,
    game: &str,
    project_root: &Path,
    downloads_dir: &Path,
    mut targets: Targets,
    quiet: bool,
) -> Result<()> {
    sort_smallest_first(&mut targets.files);
    let skipped = &targets.skipped;

    for skip in skipped {
        util::print_warning(&format!(
            "skipping mod {} ({}): {}",
            skip.id,
            util::sanitize(skip.name.as_deref().unwrap_or("unknown name")),
            util::sanitize(&skip.reason)
        ));
    }

    if targets.files.is_empty() {
        if skipped.is_empty() {
            if !quiet {
                println!("Nothing to download.");
            }
            return Ok(());
        }
        bail!(
            "download incomplete: {} could not be resolved",
            util::pluralize(skipped.len(), "mod", "mods")
        );
    }

    let files = &targets.files;
    // Files already on disk (and not being re-downloaded) are excluded from the
    // progress totals: counting them would inflate the percentage and the
    // speed. They are still listed in `--no-progress` details mode.
    let cached: Vec<bool> = files
        .iter()
        .map(|(mod_id, file)| is_cached(downloads_dir, *mod_id, file, args.force))
        .collect::<Result<_>>()?;
    let already_present = cached.iter().filter(|cached| **cached).count();
    let files_remaining = files.len() - already_present;
    if quiet && files_remaining == 0 && skipped.is_empty() {
        return Ok(());
    }
    let files_total = files_remaining as u64;
    let total_bytes: u64 = files
        .iter()
        .zip(&cached)
        .filter(|(_, cached)| !**cached)
        .filter_map(|((_, file), _)| file.size)
        .sum();
    crate::vlog!(
        "downloading {} ({} already present), {} total",
        util::pluralize(files_remaining, "file", "files"),
        already_present,
        util::human_size(total_bytes)
    );
    let progress = Downloads::new(files_total, total_bytes);
    // Per-file lines would fight with the progress bars.
    let details = !quiet && !crate::progress::enabled();

    let jobs: Vec<(&(u64, ResolvedFile), &bool)> = files.iter().zip(&cached).collect();
    let results: Vec<Result<(std::path::PathBuf, bool)>> =
        util::parallel_map(&jobs, |((mod_id, file), cached)| {
            let path = resolve::download_file(
                client,
                game,
                *mod_id,
                file,
                downloads_dir,
                args.force,
                Some(&progress),
            )?;
            Ok((path, **cached))
        });
    let mut downloaded = 0;
    for (result, (_, file)) in results.into_iter().zip(files) {
        let (path, was_cached) = result?;
        if !was_cached {
            downloaded += 1;
        }
        if details {
            let size = file
                .size
                .unwrap_or_else(|| std::fs::metadata(&path).map_or(0, |meta| meta.len()));
            println!(
                "  {} ({})",
                util::sanitize(&file.file_name),
                util::human_size(size)
            );
        }
    }
    progress.finish();

    if !quiet {
        util::print_success(&format!(
            "Downloaded {} into {}",
            util::pluralize(downloaded, "file", "files"),
            util::sanitize(&util::display_path(project_root, downloads_dir))
        ));
        if already_present > 0 {
            println!(
                "{} already present.",
                util::pluralize(already_present, "file was", "files were")
            );
        }
    }
    if !skipped.is_empty() {
        bail!(
            "download incomplete: {} could not be resolved",
            util::pluralize(skipped.len(), "mod", "mods")
        );
    }
    Ok(())
}

/// Whether a file's archive is already on disk (and not being re-downloaded).
fn is_cached(downloads_dir: &Path, mod_id: u64, file: &ResolvedFile, force: bool) -> Result<bool> {
    let dir = downloads_dir.join(mod_id.to_string());
    let current = resolve::archive_path(&dir, file)?;
    Ok(!force && current.exists())
}

/// Whether the locked project has files that still need downloading.
///
/// This is exact and needs no network: a file is pending when its archive is
/// missing from the cache (or when `force` asks for a re-download).
fn has_pending_work(lock: &LockFile, downloads_dir: &Path, force: bool) -> Result<bool> {
    for locked_mod in &lock.mods {
        let dir = downloads_dir.join(locked_mod.id.to_string());
        for file in &locked_mod.files {
            util::validate_file_name(&file.file_name)?;
            let current = dir.join(cache_file_name(file.file_id, &file.file_name));
            if force || !current.exists() {
                return Ok(true);
            }
        }
    }
    Ok(false)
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

/// The files to download, taken straight from the lock file.
fn collect_from_lock(lock: &LockFile) -> Targets {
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
                    blake3: file.blake3.clone(),
                },
            ));
        }
    }
    Targets {
        files,
        skipped: Vec::new(),
    }
}

/// Resolve the manifest into a download batch.
///
/// Mods that fail to resolve (for example because they were deleted from
/// `NexusMods`) are skipped rather than aborting the whole batch.
fn collect_from_manifest(project: &Project, client: &NexusClient, game: &str) -> Targets {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let progress = Collecting::new("Resolving mods", project.manifest.mods.len() as u64);
    let results: Vec<(u64, Option<String>, Result<resolve::ResolvedMod>)> =
        util::parallel_map(&project.manifest.mods, |entry| {
            let label = entry
                .name
                .clone()
                .unwrap_or_else(|| format!("mod {}", entry.id));
            progress.tick(&label);
            (
                entry.id,
                entry.name.clone(),
                resolve::resolve_mod(client, game, entry),
            )
        });
    progress.finish();
    for (id, name, result) in results {
        match result {
            Ok(resolved) => {
                for file in resolved.files {
                    files.push((id, file));
                }
            }
            Err(error) => skipped.push(SkippedMod {
                id,
                name,
                reason: format!("{error:#}"),
            }),
        }
    }
    Targets { files, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lockfile::{LOCK_VERSION, LockedFile, LockedMod};
    use crate::manifest::FileOptions;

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
                blake3: None,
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

    fn lock_with_file(file_name: &str) -> LockFile {
        LockFile {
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
                    file_name: file_name.into(),
                    version: None,
                    category: None,
                    size: None,
                    blake3: None,
                    archive: None,
                    options: FileOptions::default(),
                }],
            }],
            conflicts: Vec::new(),
        }
    }

    #[test]
    fn pending_work_follows_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        let downloads_dir = dir.path().join(".nmc/downloads");
        let lock = lock_with_file("x.zip");

        // Missing archive -> work to do.
        assert!(has_pending_work(&lock, &downloads_dir, false).unwrap());
        // Present archive -> nothing to download, so no credentials needed.
        std::fs::write(downloads.join("1-x.zip"), b"x").unwrap();
        assert!(!has_pending_work(&lock, &downloads_dir, false).unwrap());
        // `--force` re-downloads everything.
        assert!(has_pending_work(&lock, &downloads_dir, true).unwrap());
    }

    #[test]
    fn downloading_from_a_lock_records_archive_and_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::write(downloads.join("1-x.zip"), b"x").unwrap();
        let mut locked = LockedProject {
            root: dir.path().to_path_buf(),
            lock: lock_with_file("x.zip"),
        };

        let downloads_dir = dir.path().join(".nmc/downloads");
        assert!(update_lock_from_cache(&mut locked, &downloads_dir, false).unwrap());
        let file = &locked.lock.mods[0].files[0];
        assert_eq!(file.archive.as_deref(), Some(".nmc/downloads/125/1-x.zip"));
        let expected = blake3::hash(b"x").to_hex().to_string();
        assert_eq!(file.blake3.as_deref(), Some(expected.as_str()));
        // A second pass has nothing left to change.
        assert!(!update_lock_from_cache(&mut locked, &downloads_dir, false).unwrap());
    }

    #[test]
    fn unresolved_mods_make_the_download_fail() {
        let dir = tempfile::tempdir().unwrap();
        let client = NexusClient::new(None, None).unwrap();
        let targets = Targets {
            files: Vec::new(),
            skipped: vec![SkippedMod {
                id: 1,
                name: None,
                reason: "missing".into(),
            }],
        };

        let error = execute(
            &DownloadArgs {
                force: false,
                relock: false,
            },
            &client,
            "game",
            dir.path(),
            dir.path(),
            targets,
            false,
        )
        .unwrap_err();
        assert!(error.to_string().contains("download incomplete"));
    }

    #[test]
    fn lock_targets_are_collected_without_the_manifest() {
        let lock = lock_with_file("x.zip");
        let targets = collect_from_lock(&lock);
        assert_eq!(targets.files.len(), 1);
        assert_eq!(targets.files[0].0, 125);
        assert_eq!(targets.files[0].1.file_name, "x.zip");
        assert!(targets.skipped.is_empty());
    }

    /// A project whose lock digest does not match its manifest. The manifest
    /// has no mods, so regenerating the lock needs no network access.
    fn stale_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(Project::MANIFEST),
            "[project]\nname = \"test\"\ngame = \"game\"\n",
        )
        .unwrap();
        let lock = LockFile {
            version: LOCK_VERSION,
            generated_at: 0,
            game: "game".into(),
            manifest_digest: Some("a".repeat(64)),
            target: None,
            collections: Vec::new(),
            mods: Vec::new(),
            conflicts: Vec::new(),
        };
        std::fs::write(
            dir.path().join(Project::LOCK),
            serde_json::to_string_pretty(&lock).unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn stale_lock_errors_are_distinguished_from_other_failures() {
        let stale = anyhow::Error::from(Error::StaleLock {
            lock: "nmc.lock".into(),
            manifest: "nmc.toml".into(),
        });
        assert!(Error::is_stale_lock(&stale));
        assert!(!Error::is_stale_lock(&anyhow::anyhow!("other failure")));
    }

    #[test]
    fn download_refuses_a_stale_lock_without_relock() {
        let dir = stale_project();
        let error = run(
            &DownloadArgs {
                force: false,
                relock: false,
            },
            dir.path(),
        )
        .unwrap_err();
        assert!(Error::is_stale_lock(&error));
    }

    #[test]
    fn download_relock_regenerates_a_stale_lock() {
        let dir = stale_project();
        run(
            &DownloadArgs {
                force: false,
                relock: true,
            },
            dir.path(),
        )
        .unwrap();
        // The regenerated lock matches the manifest, so lock-driven commands
        // accept it again.
        LockedProject::load_at(dir.path()).unwrap();
    }
}
