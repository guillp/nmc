//! `nmc remove` — remove a mod or a collection.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, bail};

use crate::cli::RemoveArgs;
use crate::manifest::ModEntry;
use crate::project::Project;

pub fn run(args: &RemoveArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;
    let target = args.target.trim();

    if let Ok(id) = target.parse::<u64>() {
        let Some(entry) = project.manifest.find_mod(id) else {
            bail!("mod {id} is not part of this project");
        };
        let from_collection = !entry.collections.is_empty();
        let removed_files = mod_file_ids(&project, id);
        project.manifest.mods.retain(|m| m.id != id);
        // Remember the removal so a collection sync does not resurrect it.
        if from_collection && !project.manifest.project.excluded_mods.contains(&id) {
            project.manifest.project.excluded_mods.push(id);
        }
        prune_file_options(&mut project, &removed_files);
        project.save_manifest()?;
        crate::util::print_success(&format!("Removed mod {id}"));
    } else {
        if project.manifest.find_collection(target).is_none() {
            bail!("collection `{target}` is not part of this project");
        }
        let removed_mods: Vec<u64> = project
            .manifest
            .mods
            .iter()
            .filter(|entry| {
                !entry.direct
                    && !entry.collections.is_empty()
                    && entry.collections.iter().all(|c| c == target)
            })
            .map(|entry| entry.id)
            .collect();
        let removed_files: HashSet<u64> = removed_mods
            .iter()
            .flat_map(|id| mod_file_ids(&project, *id))
            .collect();
        project.manifest.collections.retain(|c| c.slug != target);
        for entry in &mut project.manifest.mods {
            entry.collections.retain(|c| c != target);
            entry.collection_files.remove(target);
        }
        project
            .manifest
            .mods
            .retain(|entry| entry.direct || !entry.collections.is_empty());
        prune_excluded_mods(&mut project);
        prune_file_options(&mut project, &removed_files);
        project.save_manifest()?;
        crate::util::print_success(&format!(
            "Removed collection `{}`",
            crate::util::sanitize(target)
        ));
        if !removed_mods.is_empty() {
            println!(
                "Also removed {} found only in this collection",
                crate::util::pluralize(removed_mods.len(), "mod", "mods")
            );
        }
    }
    Ok(())
}

/// Drop exclusions that no remaining collection can re-add.
fn prune_excluded_mods(project: &mut Project) {
    let remaining: HashSet<u64> = project
        .manifest
        .collections
        .iter()
        .flat_map(|collection| collection.mod_order.iter().copied())
        .collect();
    project
        .manifest
        .project
        .excluded_mods
        .retain(|id| remaining.contains(id));
}

/// File ids associated with a mod: its manifest pins plus the files recorded in
/// the lock (which covers unpinned mods).
fn mod_file_ids(project: &Project, mod_id: u64) -> HashSet<u64> {
    let mut ids: HashSet<u64> = project
        .manifest
        .find_mod(mod_id)
        .map(ModEntry::effective_file_ids)
        .unwrap_or_default()
        .into_iter()
        .collect();
    if let Some(lock) = &project.lock
        && let Some(locked) = lock.find_mod(mod_id)
    {
        ids.extend(locked.files.iter().map(|file| file.file_id));
    }
    ids
}

/// Drop extraction options for file ids that belonged to removed mods and are
/// no longer used by any remaining mod.
fn prune_file_options(project: &mut Project, removed: &HashSet<u64>) {
    let mut used: HashSet<u64> = project
        .manifest
        .mods
        .iter()
        .flat_map(ModEntry::effective_file_ids)
        .collect();
    if let Some(lock) = &project.lock {
        for locked in &lock.mods {
            if project.manifest.find_mod(locked.id).is_some() {
                used.extend(locked.files.iter().map(|file| file.file_id));
            }
        }
    }
    project
        .manifest
        .files
        .retain(|file_id, _| !removed.contains(file_id) || used.contains(file_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{FileOptions, Manifest, ModEntry, ProjectInfo};
    use std::collections::BTreeMap;

    #[test]
    fn prune_drops_options_for_removed_mods_only() {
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

        prune_file_options(&mut project, &HashSet::from([20]));

        assert!(project.manifest.files.contains_key(&10));
        assert!(!project.manifest.files.contains_key(&20));
    }

    #[test]
    fn removing_a_collection_drops_its_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(Project::MANIFEST),
            r#"
[project]
name = "t"
game = "g"
excluded_mods = [1, 2]

[[collections]]
slug = "abc"
revision = 1
mod_order = [1]

[[collections]]
slug = "other"
revision = 1
mod_order = [2]
"#,
        )
        .unwrap();

        run(
            &RemoveArgs {
                target: "abc".into(),
            },
            dir.path(),
        )
        .unwrap();

        let project = Project::load_at(dir.path()).unwrap();
        assert_eq!(project.manifest.project.excluded_mods, vec![2]);
    }

    #[test]
    fn prune_keeps_options_for_unpinned_mods() {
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
                    file_ids: Vec::new(),
                    collection_files: BTreeMap::new(),
                }],
                files: BTreeMap::from([(42, FileOptions::default())]),
            },
            lock: None,
        };

        prune_file_options(&mut project, &HashSet::from([20]));

        assert!(project.manifest.files.contains_key(&42));
    }
}
