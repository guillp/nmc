//! Resolving manifest entries into concrete mod files, and downloading them.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use cap_std::{ambient_authority, fs::Dir};

use crate::cache;
use crate::lockfile::cache_file_name;
use crate::manifest::ModEntry;
use crate::nexus::NexusClient;
use crate::nexus::models::ModFile;
use crate::progress::Downloads;
use crate::project::Project;
use crate::util;

/// A concrete archive file selected for a mod.
#[derive(Debug, Clone)]
pub struct ResolvedFile {
    pub file_id: u64,
    pub name: String,
    pub file_name: String,
    pub version: Option<String>,
    pub category: Option<String>,
    pub size: Option<u64>,
    /// Expected BLAKE3 checksum, when known from the lock file.
    pub blake3: Option<String>,
}

/// A mod resolved to the exact file(s) that should be downloaded.
#[derive(Debug, Clone)]
pub struct ResolvedMod {
    pub id: u64,
    pub name: String,
    pub version: Option<String>,
    pub collections: Vec<String>,
    pub files: Vec<ResolvedFile>,
}

/// Resolve a manifest entry by querying the API for its metadata and files.
pub fn resolve_mod(client: &NexusClient, game: &str, entry: &ModEntry) -> Result<ResolvedMod> {
    let info = client
        .mod_info(game, entry.id)
        .with_context(|| format!("could not load mod {}", entry.id))?;
    let files = client
        .mod_files(game, entry.id)
        .with_context(|| format!("could not list files for mod {}", entry.id))?
        .files;
    let chosen = choose_files(&files, &entry.effective_file_ids())?;

    let resolved: Vec<ResolvedFile> = chosen
        .iter()
        .copied()
        .map(|file| to_resolved(file, entry.id))
        .collect::<Result<_>>()?;
    for file in &resolved {
        crate::vlog!(
            "mod {} ({}) -> file {} `{}`",
            entry.id,
            info.name,
            file.file_id,
            file.name
        );
    }

    Ok(ResolvedMod {
        id: entry.id,
        name: info.name,
        version: info
            .version
            .or_else(|| resolved.first().and_then(|file| file.version.clone())),
        collections: entry.collections.clone(),
        files: resolved,
    })
}

/// GraphQL `uri` can be an opaque storage path instead of a filename.
/// Preserve valid names, but fall back to IDs and the detected extension.
fn archive_name(file: &ModFile, mod_id: u64) -> String {
    if let Some(name) = file.file_name.as_deref()
        && util::validate_file_name(name).is_ok()
    {
        return name.to_owned();
    }

    let stem = format!("{mod_id}-{}", file.file_id);
    match file.detected_file_extension.as_deref() {
        Some(extension)
            if !extension.is_empty()
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            format!("{stem}.{extension}")
        }
        _ => stem,
    }
}

/// Turn an API file into the archive we will download.
fn to_resolved(file: &ModFile, mod_id: u64) -> Result<ResolvedFile> {
    let file_name = archive_name(file, mod_id);
    util::validate_file_name(&file_name)
        .with_context(|| format!("invalid filename for mod {mod_id} file {}", file.file_id))?;
    Ok(ResolvedFile {
        file_id: file.file_id,
        name: file.name.clone(),
        file_name,
        version: file.version.clone().or_else(|| file.mod_version.clone()),
        category: file.category_name.clone(),
        size: file.size,
        blake3: None,
    })
}

/// Pick the files to download: every pinned file, or the default single file.
fn choose_files<'a>(files: &'a [ModFile], pinned: &[u64]) -> Result<Vec<&'a ModFile>> {
    if !pinned.is_empty() {
        let mut chosen = Vec::new();
        for file_id in pinned {
            let file = files
                .iter()
                .find(|file| file.file_id == *file_id)
                .with_context(|| format!("file {file_id} does not exist for this mod"))?;
            chosen.push(file);
        }
        return Ok(chosen);
    }
    Ok(vec![choose_default_file(files)?])
}

/// Pick the default file: the primary file, otherwise the newest MAIN file,
/// otherwise the newest file that is not superseded history.
fn choose_default_file(files: &[ModFile]) -> Result<&ModFile> {
    if let Some(file) = files.iter().find(|file| file.is_primary) {
        return Ok(file);
    }
    let mut mains: Vec<&ModFile> = files
        .iter()
        .filter(|file| file.category_name.as_deref() == Some("MAIN"))
        .collect();
    mains.sort_by_key(|file| file.uploaded_timestamp.unwrap_or(0));
    if let Some(file) = mains.last() {
        return Ok(file);
    }
    // Else the newest file that is not superseded history.
    let mut current: Vec<&ModFile> = files.iter().filter(|file| !file.is_historical()).collect();
    current.sort_by_key(|file| file.uploaded_timestamp.unwrap_or(0));
    if let Some(file) = current.last() {
        return Ok(file);
    }
    let mut all: Vec<&ModFile> = files.iter().collect();
    all.sort_by_key(|file| file.uploaded_timestamp.unwrap_or(0));
    all.last()
        .copied()
        .ok_or_else(|| anyhow!("this mod has no downloadable files"))
}

/// Where a resolved file's archive is stored under `dest_dir`.
pub fn archive_path(dest_dir: &Path, file: &ResolvedFile) -> Result<PathBuf> {
    util::validate_file_name(&file.file_name)?;
    Ok(dest_dir.join(cache_file_name(file.file_id, &file.file_name)))
}

pub fn legacy_archive_path(dest_dir: &Path, file: &ResolvedFile) -> Result<PathBuf> {
    util::validate_file_name(&file.file_name)?;
    Ok(dest_dir.join(&file.file_name))
}

/// Create and canonicalize the downloads root, rejecting symlinks that lead
/// outside the project. The returned path is safe to use for subsequent I/O.
pub fn prepare_downloads_dir(project_root: &Path, downloads_dir: &Path) -> Result<PathBuf> {
    let absolute_project = std::path::absolute(project_root)?;
    let absolute_downloads = std::path::absolute(downloads_dir)?;
    let expected = absolute_project.join(Project::CACHE_DIR).join("downloads");
    if absolute_downloads != expected {
        bail!("unexpected downloads directory {}", downloads_dir.display());
    }

    let project_root = std::fs::canonicalize(&absolute_project)
        .with_context(|| format!("failed to resolve {}", absolute_project.display()))?;
    let root = Dir::open_ambient_dir(&project_root, ambient_authority())?;
    let cache = ensure_cache_directory(&root, Project::CACHE_DIR)?;
    let _downloads = ensure_cache_directory(&cache, "downloads")?;

    let expected = project_root.join(Project::CACHE_DIR).join("downloads");
    let canonical = std::fs::canonicalize(&expected)
        .with_context(|| format!("failed to resolve {}", expected.display()))?;
    if canonical != expected {
        bail!(
            "downloads directory {} contains a symlink",
            expected.display()
        );
    }
    Ok(canonical)
}

fn ensure_cache_directory(parent: &Dir, name: &str) -> Result<Dir> {
    match parent.symlink_metadata(name) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                bail!("refusing symlinked or non-directory cache component {name}");
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match parent.create_dir(name) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(error) => return Err(error.into()),
    }
    Ok(parent.open_dir(name)?)
}

fn prepare_mod_dir(downloads_dir: &Path, mod_id: u64) -> Result<PathBuf> {
    let dir = downloads_dir.join(mod_id.to_string());
    std::fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let canonical = std::fs::canonicalize(&dir)
        .with_context(|| format!("failed to resolve {}", dir.display()))?;
    if !canonical.starts_with(downloads_dir) {
        bail!(
            "mod cache directory {} escapes the downloads cache",
            canonical.display()
        );
    }
    Ok(canonical)
}

fn cached_file(path: &Path, dir: &Path) -> Result<PathBuf> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        bail!(
            "refusing to use non-regular or symlinked cache archive {}",
            path.display()
        );
    }
    util::canonicalize_inside(path, dir)
}

fn verify_checksum(path: &Path, expected: Option<&str>) -> Result<()> {
    if let Some(expected) = expected {
        let actual = util::hash_file(path)?;
        if actual != expected {
            bail!(
                "archive {} failed checksum verification (expected {expected}, got {actual})",
                path.display()
            );
        }
    }
    Ok(())
}

/// Copy a legacy cache entry to its file-ID-qualified path. The copy is
/// verified before it is accepted; the legacy file is left for `nmc clean`.
fn copy_verified_legacy(
    legacy: &Path,
    dest: &Path,
    dest_dir: &Path,
    expected: &str,
) -> Result<PathBuf> {
    let legacy = cached_file(legacy, dest_dir)?;
    let mut source = std::fs::File::open(&legacy)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut target = options.open(dest)?;
    let copy_result = (|| -> Result<()> {
        std::io::copy(&mut source, &mut target)?;
        target.sync_all()?;
        Ok(())
    })();
    drop(source);
    drop(target);
    if let Err(error) = copy_result {
        let _ = std::fs::remove_file(dest);
        return Err(error).with_context(|| format!("failed to copy {}", legacy.display()));
    }
    if let Err(error) = verify_checksum(dest, Some(expected)) {
        let _ = std::fs::remove_file(dest);
        return Err(error).with_context(|| {
            format!(
                "legacy cache archive {} does not match its locked checksum; run `nmc download --force`",
                legacy.display()
            )
        });
    }
    Ok(dest.to_path_buf())
}

/// Download a resolved file into `downloads_dir`, returning its path.
///
/// Existing files are reused only after checking any known checksum. Legacy
/// paths are considered only when such a checksum establishes their identity.
pub fn download_file(
    client: &NexusClient,
    game: &str,
    mod_id: u64,
    file: &ResolvedFile,
    downloads_dir: &Path,
    force: bool,
    progress: Option<&Downloads>,
) -> Result<PathBuf> {
    let dest_dir = prepare_mod_dir(downloads_dir, mod_id)?;
    let dest = archive_path(&dest_dir, file)?;

    if dest.exists() {
        let canonical = cached_file(&dest, &dest_dir)?;
        if !force {
            verify_checksum(&canonical, file.blake3.as_deref()).with_context(|| {
                format!(
                    "cached archive {} is invalid; run `nmc download --force`",
                    canonical.display()
                )
            })?;
            if file.blake3.is_some() {
                cache::write(&canonical, file.file_id)?;
            }
            crate::vlog!("using cached {}", canonical.display());
            return Ok(canonical);
        }
    } else if !force && let Some(expected) = file.blake3.as_deref() {
        let legacy = legacy_archive_path(&dest_dir, file)?;
        if legacy.exists() {
            let copied = copy_verified_legacy(&legacy, &dest, &dest_dir, expected)?;
            cache::write(&copied, file.file_id)?;
            return Ok(copied);
        }
    }

    let source = client.download_url(game, mod_id, file.file_id)?;
    crate::vlog!(
        "downloading file {} via {}",
        file.file_id,
        if source.via_web { "website" } else { "API" }
    );
    client.download_to(&source.url, &dest, source.via_web, progress)?;
    if let Err(error) = verify_checksum(&dest, file.blake3.as_deref()) {
        let _ = std::fs::remove_file(&dest);
        return Err(error);
    }

    cache::write(&dest, file.file_id)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_root_must_remain_inside_the_project_cache() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(Project::CACHE_DIR).join("downloads");
        let canonical = prepare_downloads_dir(dir.path(), &downloads).unwrap();
        assert!(canonical.starts_with(dir.path().join(Project::CACHE_DIR)));
    }

    fn api_file(file_id: u64, uploaded_timestamp: i64) -> ModFile {
        ModFile {
            file_id,
            name: format!("file {file_id}"),
            version: None,
            category_id: None,
            category_name: Some("MAIN".into()),
            is_primary: false,
            size: None,
            file_name: Some(format!("{file_id}.zip")),
            detected_file_extension: None,
            uploaded_timestamp: Some(uploaded_timestamp),
            mod_version: None,
            description: None,
        }
    }

    #[test]
    fn valid_api_file_names_are_preserved() {
        let file = api_file(22809, 1);

        let resolved = to_resolved(&file, 3394).unwrap();

        assert_eq!(resolved.file_name, "22809.zip");
    }

    #[test]
    fn opaque_file_uris_use_ids_and_the_detected_extension() {
        let mut file = api_file(22809, 1);
        file.file_name = Some("87/2d/bd/872dbdff-b761-453a-9678-52c548a7c4ce".into());
        file.detected_file_extension = Some("zip".into());

        let resolved = to_resolved(&file, 3394).unwrap();

        assert_eq!(resolved.file_name, "3394-22809.zip");
    }

    #[test]
    fn invalid_file_names_and_extensions_are_never_used() {
        let mut file = api_file(22809, 1);
        file.file_name = Some("../outside".into());

        for extension in [None, Some(String::new()), Some("../zip".into())] {
            file.detected_file_extension = extension;
            let resolved = to_resolved(&file, 3394).unwrap();
            assert_eq!(resolved.file_name, "3394-22809");
        }
    }

    #[test]
    fn unpinned_files_follow_the_newest_main_but_explicit_pins_stay_fixed() {
        let files = vec![api_file(100, 1), api_file(101, 2)];

        let default = choose_files(&files, &[]).unwrap();
        assert_eq!(default[0].file_id, 101);
        let pinned = choose_files(&files, &[100]).unwrap();
        assert_eq!(pinned[0].file_id, 100);
    }

    fn resolved_file(file_id: u64, checksum: Option<String>) -> ResolvedFile {
        ResolvedFile {
            file_id,
            name: "file".into(),
            file_name: "same.zip".into(),
            version: None,
            category: None,
            size: None,
            blake3: checksum,
        }
    }

    fn client() -> NexusClient {
        NexusClient::new(None, None).unwrap()
    }

    #[test]
    fn cache_identity_includes_the_file_id() {
        let first = resolved_file(1, None);
        let second = resolved_file(2, None);
        let dir = Path::new("downloads/125");
        assert_ne!(
            archive_path(dir, &first).unwrap(),
            archive_path(dir, &second).unwrap()
        );
        assert!(
            archive_path(dir, &first)
                .unwrap()
                .ends_with("125/1-same.zip")
        );
    }

    #[test]
    fn tampered_current_cache_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = prepare_downloads_dir(
            dir.path(),
            &dir.path().join(Project::CACHE_DIR).join("downloads"),
        )
        .unwrap();
        let mod_dir = downloads.join("125");
        std::fs::create_dir_all(&mod_dir).unwrap();
        let file = resolved_file(1, Some(blake3::hash(b"expected").to_hex().to_string()));
        let path = archive_path(&mod_dir, &file).unwrap();
        std::fs::write(&path, b"tampered").unwrap();

        let error =
            download_file(&client(), "game", 125, &file, &downloads, false, None).unwrap_err();
        assert!(error.to_string().contains("invalid"));
        assert_eq!(std::fs::read(path).unwrap(), b"tampered");
    }

    #[test]
    fn legacy_cache_requires_a_matching_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = prepare_downloads_dir(
            dir.path(),
            &dir.path().join(Project::CACHE_DIR).join("downloads"),
        )
        .unwrap();
        let mod_dir = downloads.join("125");
        std::fs::create_dir_all(&mod_dir).unwrap();
        let legacy = mod_dir.join("same.zip");
        std::fs::write(&legacy, b"legacy").unwrap();
        let file = resolved_file(1, Some(blake3::hash(b"legacy").to_hex().to_string()));

        let copied = download_file(&client(), "game", 125, &file, &downloads, false, None).unwrap();
        assert_eq!(std::fs::read(&copied).unwrap(), b"legacy");
        assert_eq!(cache::file_id(&copied), Some(1));
        assert!(legacy.is_file());

        std::fs::remove_file(archive_path(&mod_dir, &file).unwrap()).unwrap();
        let wrong = resolved_file(1, Some(blake3::hash(b"different").to_hex().to_string()));
        assert!(download_file(&client(), "game", 125, &wrong, &downloads, false, None).is_err());
        assert!(!archive_path(&mod_dir, &wrong).unwrap().exists());
        assert_eq!(std::fs::read(legacy).unwrap(), b"legacy");
    }

    #[cfg(unix)]
    #[test]
    fn downloads_root_rejects_external_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let external = dir.path().join("external");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&external).unwrap();
        std::fs::create_dir_all(project.join(Project::CACHE_DIR)).unwrap();
        std::os::unix::fs::symlink(
            &external,
            project.join(Project::CACHE_DIR).join("downloads"),
        )
        .unwrap();

        assert!(
            prepare_downloads_dir(
                &project,
                &project.join(Project::CACHE_DIR).join("downloads")
            )
            .is_err()
        );
        assert!(!external.join("downloads").exists());
    }

    #[cfg(unix)]
    #[test]
    fn cache_symlink_is_rejected_before_creating_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let external = dir.path().join("external");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&external).unwrap();
        std::os::unix::fs::symlink(&external, project.join(Project::CACHE_DIR)).unwrap();

        assert!(
            prepare_downloads_dir(
                &project,
                &project.join(Project::CACHE_DIR).join("downloads")
            )
            .is_err()
        );
        assert!(!external.join("downloads").exists());
    }
}
