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
    project.manifest.project.excluded_mods.clear();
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
