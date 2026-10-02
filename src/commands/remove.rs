//! `nmc remove` — remove a mod or a collection.

use std::path::Path;

use anyhow::{Result, bail};

use crate::cli::RemoveArgs;
use crate::project::Project;

pub fn run(args: RemoveArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;
    let target = args.target.trim();

    if let Ok(id) = target.parse::<u64>() {
        let Some(entry) = project.manifest.find_mod(id) else {
            bail!("mod {id} is not part of this project");
        };
        let from_collection = !entry.collections.is_empty();
        project.manifest.mods.retain(|m| m.id != id);
        // Remember the removal so a collection sync does not resurrect it.
        if from_collection && !project.manifest.project.excluded_mods.contains(&id) {
            project.manifest.project.excluded_mods.push(id);
        }
        project.save_manifest()?;
        println!("Removed mod {id}");
    } else {
        if project.manifest.find_collection(target).is_none() {
            bail!("collection `{target}` is not part of this project");
        }
        project.manifest.collections.retain(|c| c.slug != target);
        for entry in &mut project.manifest.mods {
            entry.collections.retain(|c| c != target);
            entry.collection_files.remove(target);
        }
        project
            .manifest
            .mods
            .retain(|entry| entry.direct || !entry.collections.is_empty());
        project.save_manifest()?;
        println!("Removed collection `{target}`");
    }
    Ok(())
}
