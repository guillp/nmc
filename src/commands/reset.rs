//! `nmc reset` — remove every mod and collection from the project, keeping only
//! the project name and game.
//!
//! Downloaded archives in `.nmc/downloads` are left in place, so re-adding the
//! same mods reuses the cache instead of downloading again.

use std::path::Path;

use anyhow::Result;

use crate::project::Project;

pub fn run(project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;

    let mods = project.manifest.mods.len();
    let collections = project.manifest.collections.len();

    project.manifest.mods.clear();
    project.manifest.collections.clear();
    project.manifest.files.clear();
    project.manifest.project.excluded_mods.clear();
    project.manifest.project.ignore_files.clear();
    project.manifest.project.target = None;
    project.save_manifest()?;

    // The lock describes the mods that were just removed. The download cache
    // under `.nmc/downloads` is deliberately left untouched.
    let lock_path = project.lock_path();
    if lock_path.exists() {
        std::fs::remove_file(&lock_path)?;
        crate::vlog!("removed {}", lock_path.display());
    }

    println!(
        "Reset project `{}` (removed {mods} mod(s) and {collections} collection(s))",
        project.manifest.project.name
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{FileOptions, Manifest, ProjectInfo};
    use std::collections::BTreeMap;

    #[test]
    fn reset_clears_extraction_options() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project {
            root: dir.path().to_path_buf(),
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: Some("mods".into()),
                    excluded_mods: vec![1],
                    ignore_files: vec!["info.json".into()],
                },
                collections: Vec::new(),
                mods: Vec::new(),
                files: BTreeMap::from([(
                    1,
                    FileOptions {
                        strip_levels: 1,
                        ..FileOptions::default()
                    },
                )]),
            },
            lock: None,
        };
        project.save_manifest().unwrap();

        run(dir.path()).unwrap();

        let loaded = Project::load_at(dir.path()).unwrap();
        assert!(loaded.manifest.files.is_empty());
        assert!(loaded.manifest.project.ignore_files.is_empty());
        assert!(loaded.manifest.project.target.is_none());
    }
}
