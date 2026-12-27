//! `nmc init` — create a new project.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::cli::InitArgs;
use crate::manifest::{Manifest, ProjectInfo};
use crate::project::Project;
use crate::util;

struct FileBackup {
    original: PathBuf,
    backup: Option<PathBuf>,
}

impl FileBackup {
    fn move_aside(original: PathBuf, dir: &Path, name: &str) -> Result<Self> {
        let backup = match std::fs::symlink_metadata(&original) {
            Ok(metadata) if !metadata.is_file() && !metadata.file_type().is_symlink() => {
                bail!(
                    "refusing to back up non-file project path {}",
                    original.display()
                );
            }
            Ok(_) => {
                let backup = dir.join(name);
                std::fs::rename(&original, &backup).with_context(|| {
                    format!(
                        "failed to back up {} to {}",
                        original.display(),
                        backup.display()
                    )
                })?;
                Some(backup)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to inspect {}", original.display()));
            }
        };
        Ok(Self { original, backup })
    }

    fn restore(&self) -> Result<()> {
        remove_existing(&self.original)?;
        if let Some(backup) = &self.backup {
            std::fs::rename(backup, &self.original).with_context(|| {
                format!(
                    "failed to restore {} from {}",
                    self.original.display(),
                    backup.display()
                )
            })?;
        }
        Ok(())
    }
}

fn remove_existing(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            std::fs::remove_dir_all(path)?;
        }
        Ok(_) => std::fs::remove_file(path)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn private_backup_dir(root: &Path) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".nmc-init-backup-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    Ok(builder.tempdir_in(root)?)
}

#[allow(clippy::too_many_lines)]
pub fn run(args: InitArgs, project_path: &Path) -> Result<()> {
    let dir = args.path.unwrap_or_else(|| project_path.to_path_buf());
    let root = std::path::absolute(&dir)?;
    std::fs::create_dir_all(&root)
        .with_context(|| format!("failed to create {}", root.display()))?;
    let manifest_path = root.join(Project::MANIFEST);
    let lock_path = root.join(Project::LOCK);
    if std::fs::symlink_metadata(&manifest_path).is_ok() && !args.force {
        bail!(
            "{} already exists (use --force to overwrite)",
            manifest_path.display()
        );
    }
    if std::fs::symlink_metadata(&lock_path).is_ok() && !args.force {
        bail!(
            "{} already exists (use --force to overwrite)",
            lock_path.display()
        );
    }

    let name = args.name.unwrap_or_else(|| {
        root.file_name().map_or_else(
            || "modpack".to_string(),
            |name| name.to_string_lossy().to_string(),
        )
    });

    let game = if let Some(game) = args.game {
        game
    } else {
        let answer = util::prompt("NexusMods game domain (e.g. baldursgate3): ")?;
        if answer.is_empty() {
            bail!("a game domain is required");
        }
        answer
    };
    util::validate_game_domain(&game)?;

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
    let backup_dir = private_backup_dir(&project.root)?;
    let manifest_backup =
        FileBackup::move_aside(manifest_path.clone(), backup_dir.path(), "manifest")?;
    let lock_backup = match FileBackup::move_aside(lock_path, backup_dir.path(), "lock") {
        Ok(backup) => backup,
        Err(error) => {
            return match manifest_backup.restore() {
                Ok(()) => Err(error),
                Err(rollback) => {
                    let backup_path = backup_dir.path().display().to_string();
                    let _ = backup_dir.keep();
                    Err(error.context(format!(
                        "failed to back up the lock and restore the manifest: {rollback:#}; remaining originals are in {backup_path}"
                    )))
                }
            };
        }
    };
    let transaction = (|| -> Result<()> {
        util::atomic_write(&manifest_path, manifest_text.as_bytes())?;
        // A lock from the previous project would no longer match this manifest.
        project.invalidate_lock()?;

        // Keep downloaded archives out of version control.
        let cache = project.cache_dir();
        match std::fs::symlink_metadata(&cache) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                bail!(
                    "refusing to initialize cache at {}: it is a symlink or not a directory",
                    cache.display()
                );
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(&cache)?;
            }
            Err(error) => return Err(error.into()),
        }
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
                let backup_path = backup_dir.path().display().to_string();
                let _ = backup_dir.keep();
                Err(error.context(format!(
                    "initialization failed and rollback also failed: {}; remaining originals are in {}",
                    messages.join("; "),
                    backup_path
                )))
            }
        };
    }

    util::print_success(&format!(
        "Initialized nmc project `{}` for game `{}`",
        util::sanitize(&project.manifest.project.name),
        util::sanitize(&project.manifest.project.game)
    ));
    println!(
        "  manifest: {}",
        util::display_path(&project.root, &project.manifest_path())
    );
    println!(
        "  target:   {}",
        util::display_path(&project.root, &project.target_dir())
    );
    println!("\nNext: run `nmc add <url|id>` to add mods, then `nmc download`.");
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
    fn refuses_to_replace_a_lock_without_force() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join(Project::LOCK);
        std::fs::write(&lock, b"old lock").unwrap();

        let result = run(
            InitArgs {
                path: Some(dir.path().to_path_buf()),
                game: Some("g".into()),
                name: Some("t".into()),
                target: None,
                force: false,
            },
            dir.path(),
        );

        assert!(result.is_err());
        assert_eq!(std::fs::read(lock).unwrap(), b"old lock");
        assert!(!dir.path().join(Project::MANIFEST).exists());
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o600)).unwrap();
            std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o640)).unwrap();
        }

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
        assert_eq!(std::fs::read(&manifest).unwrap(), b"old manifest");
        assert_eq!(std::fs::read(&lock).unwrap(), b"old lock");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&manifest).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(&lock).unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn failed_force_restores_symlink_identity() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join(Project::MANIFEST);
        let lock = dir.path().join(Project::LOCK);
        let external = dir.path().join("external-lock");
        std::fs::write(&manifest, b"old manifest").unwrap();
        std::fs::write(&external, b"old lock").unwrap();
        symlink(&external, &lock).unwrap();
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
        assert!(
            std::fs::symlink_metadata(lock)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(external).unwrap(), b"old lock");
        assert_eq!(std::fs::read(manifest).unwrap(), b"old manifest");
    }

    #[test]
    fn rejects_an_invalid_game_domain() {
        let dir = tempfile::tempdir().unwrap();
        let result = run(
            InitArgs {
                path: Some(dir.path().to_path_buf()),
                game: Some("../evil".into()),
                name: Some("t".into()),
                target: None,
                force: false,
            },
            dir.path(),
        );
        assert!(result.is_err());
        assert!(!dir.path().join(Project::MANIFEST).exists());
    }

    #[cfg(unix)]
    #[test]
    fn init_rejects_a_symlinked_cache_directory() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let external = dir.path().join("external");
        std::fs::create_dir_all(&external).unwrap();
        symlink(&external, dir.path().join(Project::CACHE_DIR)).unwrap();

        let result = run(
            InitArgs {
                path: Some(dir.path().to_path_buf()),
                game: Some("game".into()),
                name: Some("test".into()),
                target: None,
                force: false,
            },
            dir.path(),
        );

        assert!(result.is_err());
        assert!(!external.join(".gitignore").exists());
        assert!(!dir.path().join(Project::MANIFEST).exists());
    }

    #[test]
    fn init_rejects_directory_backups_without_deleting_contents() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join(Project::LOCK);
        std::fs::create_dir_all(&lock).unwrap();
        let important = lock.join("important.txt");
        std::fs::write(&important, b"keep").unwrap();

        let result = run(
            InitArgs {
                path: Some(dir.path().to_path_buf()),
                game: Some("game".into()),
                name: Some("test".into()),
                target: None,
                force: false,
            },
            dir.path(),
        );

        assert!(result.is_err());
        assert_eq!(std::fs::read(important).unwrap(), b"keep");
        assert!(!dir.path().join(Project::MANIFEST).exists());
    }
}
