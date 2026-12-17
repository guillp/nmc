//! Resolving manifest entries into concrete mod files, and downloading them.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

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

/// Turn an API file into the archive we will download.
fn to_resolved(file: &ModFile, mod_id: u64) -> Result<ResolvedFile> {
    let file_name = file
        .file_name
        .clone()
        .unwrap_or_else(|| format!("{}-{}.zip", mod_id, file.file_id));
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
    Ok(dest_dir.join(&file.file_name))
}

/// Create and canonicalize the downloads root, rejecting symlinks that lead
/// outside the project. The returned path is safe to use for subsequent I/O.
pub fn prepare_downloads_dir(project_root: &Path, downloads_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(downloads_dir)
        .with_context(|| format!("failed to create {}", downloads_dir.display()))?;
    let project_root = std::fs::canonicalize(project_root)
        .with_context(|| format!("failed to resolve {}", project_root.display()))?;
    let downloads_dir = std::fs::canonicalize(downloads_dir)
        .with_context(|| format!("failed to resolve {}", downloads_dir.display()))?;
    if !downloads_dir.starts_with(project_root.join(Project::CACHE_DIR)) {
        bail!(
            "downloads directory {} escapes the project cache",
            downloads_dir.display()
        );
    }
    Ok(downloads_dir)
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

/// Download a resolved file into `dest_dir`, returning the path to the archive.
///
/// If the archive already exists and `force` is false, the download is skipped.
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
        let canonical = util::canonicalize_inside(&dest, &dest_dir)?;
        if std::fs::symlink_metadata(&dest)?.file_type().is_symlink() {
            bail!("refusing to use symlinked cache archive {}", dest.display());
        }
        if !force {
            crate::vlog!("using cached {}", canonical.display());
            return Ok(canonical);
        }
    }

    let source = client.download_url(game, mod_id, file.file_id)?;
    crate::vlog!(
        "downloading file {} via {}",
        file.file_id,
        if source.via_web { "website" } else { "API" }
    );
    client.download_to(&source.url, &dest, source.via_web, progress)?;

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
    }
}
