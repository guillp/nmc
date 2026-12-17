//! `nmc remove` — remove a mod or a collection.

use std::collections::HashSet;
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
        prune_file_options(&mut project);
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
        prune_file_options(&mut project);
        project.save_manifest()?;
        println!("Removed collection `{target}`");
    }
    Ok(())
}

/// Drop extraction options for file ids no longer pinned by any mod.
fn prune_file_options(project: &mut Project) {
    let used: HashSet<u64> = project
        .manifest
        .mods
        .iter()
        .flat_map(|entry| entry.effective_file_ids())
        .collect();
    project
        .manifest
        .files
        .retain(|file_id, _| used.contains(file_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{FileOptions, Manifest, ModEntry, ProjectInfo};
    use std::collections::BTreeMap;

    #[test]
    fn prune_drops_options_for_unpinned_files() {
        let mut project = Project {
            root: std::path::PathBuf::from("/tmp/x"),
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: Vec::new(),
                mods: vec![ModEntry {
                    id: 1,
                    name: None,
                    version: None,
                    direct: true,
                    ordered: false,
                    collections: Vec::new(),
                    file_ids: vec![10],
                    collection_files: BTreeMap::new(),
                }],
                files: BTreeMap::from([(10, FileOptions::default()), (20, FileOptions::default())]),
            },
            lock: None,
        };

        prune_file_options(&mut project);

        assert!(project.manifest.files.contains_key(&10));
        assert!(!project.manifest.files.contains_key(&20));
    }
}
