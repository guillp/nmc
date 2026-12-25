//! `nmc order` — change the load order of a mod.

use std::path::Path;

use anyhow::{Result, anyhow, bail};

use crate::cli::{OrderArgs, Position};
use crate::project::Project;

pub fn run(args: OrderArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;

    if args.clear {
        return clear_manual_order(&mut project, args.mod_id);
    }

    let (Some(position), Some(other_mod_id)) = (args.position, args.other_mod_id) else {
        bail!("expected a position (`before`/`after`) and a reference mod, or `--clear`");
    };
    if args.mod_id == other_mod_id {
        return Ok(());
    }

    let mods = &mut project.manifest.mods;
    let from = mods
        .iter()
        .position(|entry| entry.id == args.mod_id)
        .ok_or_else(|| anyhow!("mod {} is not part of this project", args.mod_id))?;
    let entry = mods.remove(from);
    let to = mods
        .iter()
        .position(|entry| entry.id == other_mod_id)
        .ok_or_else(|| anyhow!("mod {} is not part of this project", other_mod_id))?;
    let insert_at = match position {
        Position::Before => to,
        Position::After => to + 1,
    };
    mods.insert(insert_at, entry);
    // Record that this placement is the user's, so collection syncs keep it
    // instead of snapping the mod back to the collection's own order.
    mods[insert_at].ordered = true;

    project.save_manifest()?;
    let relation = match position {
        Position::Before => "before",
        Position::After => "after",
    };
    crate::util::print_success(&format!(
        "Moved mod {} {relation} mod {other_mod_id} (now at position {})",
        args.mod_id,
        insert_at + 1
    ));
    warn_on_collection_conflicts(&project, args.mod_id);
    Ok(())
}

/// Forget a mod's manual placement and re-apply the order of every collection
/// that includes it, so it returns to collection-managed ordering.
fn clear_manual_order(project: &mut Project, mod_id: u64) -> Result<()> {
    let Some(entry) = project.manifest.find_mod_mut(mod_id) else {
        bail!("mod {mod_id} is not part of this project");
    };
    if !entry.ordered {
        println!("Mod {mod_id} is not manually ordered; nothing to clear");
        return Ok(());
    }
    entry.ordered = false;
    let slugs = entry.collections.clone();

    // Collections remember their own order from the last sync; re-apply it so
    // the mod snaps back into place right away (other pinned mods still win).
    for slug in slugs {
        let order = project
            .manifest
            .find_collection(&slug)
            .map(|collection| collection.mod_order.clone())
            .unwrap_or_default();
        if !order.is_empty() {
            crate::commands::add::reorder_collection_mods(&mut project.manifest.mods, &order);
        }
    }

    let position = project
        .manifest
        .mods
        .iter()
        .position(|entry| entry.id == mod_id)
        .map(|index| index + 1);
    project.save_manifest()?;
    if let Some(position) = position {
        crate::util::print_success(&format!(
            "Cleared the manual order of mod {mod_id} (now at position {position})"
        ));
    } else {
        crate::util::print_success(&format!("Cleared the manual order of mod {mod_id}"));
    }
    Ok(())
}

/// Warn for every collection that includes `mod_id` whose own mod order the
/// manifest no longer matches.
fn warn_on_collection_conflicts(project: &Project, mod_id: u64) {
    for collection in project.manifest.conflicting_collections(mod_id) {
        let name = crate::util::sanitize(
            collection
                .name
                .as_deref()
                .unwrap_or(collection.slug.as_str()),
        );
        crate::util::print_warning(&format!(
            "mod {mod_id}'s new position disagrees with the order defined by \
             collection `{name}`"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{CollectionRef, Manifest, ModEntry, ProjectInfo};
    use std::collections::BTreeMap;

    fn entry(id: u64, ordered: bool) -> ModEntry {
        ModEntry {
            id,
            name: None,
            version: None,
            direct: false,
            ordered,
            collections: vec!["abc".into()],
            file_ids: vec![],
            collection_files: BTreeMap::new(),
        }
    }

    /// A project whose collection wants mod 5 before mod 1, while the manifest
    /// currently lists mod 1 first (because the user pinned it).
    fn project(dir: &Path) -> Project {
        Project {
            root: dir.to_path_buf(),
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: vec![CollectionRef {
                    slug: "abc".into(),
                    revision: 1,
                    name: Some("My Collection".into()),
                    include_optional: false,
                    mod_order: vec![5, 1],
                }],
                mods: vec![entry(1, true), entry(5, false)],
                files: BTreeMap::new(),
            },
            lock: None,
        }
    }

    #[test]
    fn clear_restores_collection_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = project(dir.path());
        assert!(project.manifest.order_conflicts(&[5, 1]));

        clear_manual_order(&mut project, 1).unwrap();

        assert!(!project.manifest.find_mod(1).unwrap().ordered);
        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![5, 1]);
        assert!(!project.manifest.order_conflicts(&[5, 1]));
    }

    #[test]
    fn clear_is_a_noop_when_not_ordered() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = project(dir.path());

        clear_manual_order(&mut project, 5).unwrap();

        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![1, 5]);
    }
}
