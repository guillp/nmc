//! `nmc init` — create a new project.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::cli::InitArgs;
use crate::manifest::{Manifest, ProjectInfo};
use crate::project::Project;
use crate::util;

struct FileBackup {
    path: PathBuf,
    contents: Option<Vec<u8>>,
}

impl FileBackup {
    fn read(path: PathBuf) -> Result<Self> {
        let contents = match std::fs::read(&path) {
            Ok(contents) => Some(contents),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(error).with_context(|| format!("failed to back up {}", path.display()));
            }
        };
        Ok(Self { path, contents })
    }

    fn restore(&self) -> Result<()> {
        match &self.contents {
            Some(contents) => util::atomic_write(&self.path, contents),
            None => match std::fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.into()),
            },
        }
        .with_context(|| format!("failed to restore {}", self.path.display()))
    }
}

pub fn run(args: InitArgs, project_path: &Path) -> Result<()> {
    let dir = args.path.unwrap_or_else(|| project_path.to_path_buf());
    let root = std::path::absolute(&dir)?;
    std::fs::create_dir_all(&root)
        .with_context(|| format!("failed to create {}", root.display()))?;
    let manifest_path = root.join(Project::MANIFEST);
    if manifest_path.exists() && !args.force {
        bail!(
            "{} already exists (use --force to overwrite)",
            manifest_path.display()
        );
    }
    let manifest_backup = FileBackup::read(manifest_path.clone())?;
    let lock_path = root.join(Project::LOCK);
    let lock_backup = FileBackup::read(lock_path)?;

    let name = args.name.unwrap_or_else(|| {
        root.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "modpack".to_string())
    });

    let game = match args.game {
        Some(game) => game,
        None => {
            let answer = util::prompt("NexusMods game domain (e.g. baldursgate3): ")?;
            if answer.is_empty() {
                bail!("a game domain is required");
            }
            answer
        }
    };

    let manifest = Manifest {
        project: ProjectInfo {
            name,
            game,
            target: args.target,
            excluded_mods: Vec::new(),
            ignore_files: Vec::new(),
        },
        collections: Vec::new(),
        mods: Vec::new(),
        files: std::collections::BTreeMap::new(),
    };
    let mut project = Project {
        root,
        manifest,
        lock: None,
    };
    let manifest_text = toml::to_string_pretty(&project.manifest)?;
    let transaction = (|| -> Result<()> {
        util::atomic_write(&manifest_path, manifest_text.as_bytes())?;
        // A lock from the previous project would no longer match this manifest.
        project.invalidate_lock()?;

        // Keep downloaded archives out of version control.
        let cache = project.cache_dir();
        std::fs::create_dir_all(&cache)?;
        let ignore = cache.join(".gitignore");
        if !ignore.exists() {
            util::atomic_write(&ignore, b"*\n")?;
        }
        Ok(())
    })();
    if let Err(error) = transaction {
        let manifest_rollback = manifest_backup.restore();
        let lock_rollback = lock_backup.restore();
        return match (manifest_rollback, lock_rollback) {
            (Ok(()), Ok(())) => Err(error),
            (manifest, lock) => {
                let mut messages = Vec::new();
                if let Err(rollback) = manifest {
                    messages.push(format!("{rollback:#}"));
                }
                if let Err(rollback) = lock {
                    messages.push(format!("{rollback:#}"));
                }
                Err(error.context(format!(
                    "initialization failed and rollback also failed: {}",
                    messages.join("; ")
                )))
            }
        };
    }

    println!(
        "Initialized nmc project `{}` for game `{}`",
        project.manifest.project.name, project.manifest.project.game
    );
    println!("  manifest: {}", project.manifest_path().display());
    println!("  target:   {}", project.target_dir().display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_removes_a_stale_lock() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(Project::MANIFEST), "").unwrap();
        std::fs::write(dir.path().join(Project::LOCK), "{}").unwrap();

        run(
            InitArgs {
                path: Some(dir.path().to_path_buf()),
                game: Some("g".into()),
                name: Some("t".into()),
                target: None,
                force: true,
            },
            dir.path(),
        )
        .unwrap();

        assert!(!dir.path().join(Project::LOCK).exists());
        assert!(dir.path().join(Project::MANIFEST).is_file());
    }

    #[test]
    fn failed_force_restores_the_manifest_and_lock() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join(Project::MANIFEST);
        let lock = dir.path().join(Project::LOCK);
        std::fs::write(&manifest, b"old manifest").unwrap();
        std::fs::write(&lock, b"old lock").unwrap();
        // Cache initialization fails after the replacement has started.
        std::fs::write(dir.path().join(Project::CACHE_DIR), b"not a directory").unwrap();

        let result = run(
            InitArgs {
                path: Some(dir.path().to_path_buf()),
                game: Some("new-game".into()),
                name: Some("new-name".into()),
                target: None,
                force: true,
            },
            dir.path(),
        );

        assert!(result.is_err());
        assert_eq!(std::fs::read(manifest).unwrap(), b"old manifest");
        assert_eq!(std::fs::read(lock).unwrap(), b"old lock");
    }
}
