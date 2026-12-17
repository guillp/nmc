//! Resolving manifest entries into concrete mod files, and downloading them.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};

use crate::manifest::ModEntry;
use crate::nexus::NexusClient;
use crate::nexus::models::ModFile;
use crate::progress::Downloads;

/// A concrete archive file selected for a mod.
#[derive(Debug, Clone)]
pub struct ResolvedFile {
    pub file_id: u64,
    pub name: String,
    pub file_name: String,
    pub version: Option<String>,
    pub category: Option<String>,
    pub size: Option<u64>,
    pub url: Option<String>,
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
        .collect();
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
fn to_resolved(file: &ModFile, mod_id: u64) -> ResolvedFile {
    ResolvedFile {
        file_id: file.file_id,
        name: file.name.clone(),
        file_name: file
            .file_name
            .clone()
            .unwrap_or_else(|| format!("{}-{}.zip", mod_id, file.file_id)),
        version: file.version.clone().or_else(|| file.mod_version.clone()),
        category: file.category_name.clone(),
        size: file.size,
        url: None,
        blake3: None,
    }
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
pub fn archive_path(dest_dir: &Path, file: &ResolvedFile) -> PathBuf {
    dest_dir.join(&file.file_name)
}

/// Download a resolved file into `dest_dir`, returning the path to the archive.
///
/// If the archive already exists and `force` is false, the download is skipped.
pub fn download_file(
    client: &NexusClient,
    game: &str,
    mod_id: u64,
    file: &ResolvedFile,
    dest_dir: &Path,
    force: bool,
    progress: Option<&Downloads>,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("failed to create {}", dest_dir.display()))?;
    let dest = archive_path(dest_dir, file);

    if dest.exists() && !force {
        crate::vlog!("using cached {}", dest.display());
        return Ok(dest);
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
