//! `nmc update` — refresh collections and mods to their latest versions.

use std::path::Path;

use anyhow::{Context, Result};

use crate::cli::UpdateArgs;
use crate::commands::{add, lock, nexus_client_refreshed};
use crate::progress::Collecting;
use crate::project::Project;

pub fn run(args: UpdateArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;
    if args.check {
        // The comparison below uses locked file IDs as its baseline.
        project.ensure_lock_current()?;
    }
    // `update`'s job is to find new versions, so it must not trust the cache.
    let client = nexus_client_refreshed()?;

    // 1. Move collections to their latest revision.
    let collections = project.manifest.collections.clone();
    let mut collection_updates = 0;
    let progress = Collecting::new("Checking collections", collections.len() as u64);
    for collection in &collections {
        progress.tick(&collection.slug);
        let manifest = client
            .collection(&collection.slug)
            .with_context(|| format!("could not load collection `{}`", collection.slug))?;
        if manifest.revision != collection.revision {
            collection_updates += 1;
            println!(
                "Collection `{}`: revision {} {} {}",
                crate::util::sanitize(&collection.slug),
                collection.revision,
                crate::util::arrow(),
                manifest.revision
            );
            let outcome =
                add::sync_collection(&mut project, &manifest, collection.include_optional)?;
            add::print_removed(&outcome.removed);
        }
    }
    progress.finish();

    // 2. Resolve every mod once (showing progress) and report file changes.
    let resolved = lock::resolve_all(&project, &client)?;
    let mut mod_updates = 0;
    for resolved_mod in &resolved {
        let new_ids: Vec<u64> = resolved_mod.files.iter().map(|file| file.file_id).collect();
        let old_ids: Vec<u64> = project
            .lock
            .as_ref()
            .and_then(|lock| lock.find_mod(resolved_mod.id))
            .map(|locked| locked.files.iter().map(|file| file.file_id).collect())
            .unwrap_or_default();
        if !old_ids.is_empty() && old_ids != new_ids {
            mod_updates += 1;
            println!(
                "Mod {} ({}): files {} {} {}",
                resolved_mod.id,
                crate::util::sanitize(&resolved_mod.name),
                join_ids(&old_ids),
                crate::util::arrow(),
                join_ids(&new_ids)
            );
        }
    }

    if args.check {
        if let Some(summary) = updates_summary(collection_updates, mod_updates) {
            println!("{summary}");
        } else {
            println!("No updates available.");
        }
        return Ok(());
    }

    // 3. Rebuild before touching either file. If writing the pair then fails,
    // the old lock's digest no longer matches and lock-driven commands reject it.
    let new_lock = lock::build_lock(&project, &client, &resolved, true)?;
    if !collections.is_empty() {
        project.save_manifest()?;
    }
    project.save_lock(&new_lock)?;
    crate::util::print_success(&format!(
        "Lock file updated ({}, {})",
        crate::util::pluralize(new_lock.mods.len(), "mod", "mods"),
        crate::util::pluralize(new_lock.conflicts.len(), "conflict", "conflicts")
    ));
    Ok(())
}

fn join_ids(ids: &[u64]) -> String {
    const MAX_SHOWN: usize = 6;
    let shown = ids
        .iter()
        .take(MAX_SHOWN)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    if ids.len() > MAX_SHOWN {
        format!("{shown}, … ({} total)", ids.len())
    } else {
        shown
    }
}

fn updates_summary(collection_updates: usize, mod_updates: usize) -> Option<String> {
    let mut updates = Vec::new();
    if collection_updates > 0 {
        let noun = if collection_updates == 1 {
            "collection"
        } else {
            "collections"
        };
        updates.push(format!("{collection_updates} {noun}"));
    }
    if mod_updates > 0 {
        let noun = if mod_updates == 1 { "mod" } else { "mods" };
        updates.push(format!("{mod_updates} {noun}"));
    }
    (!updates.is_empty()).then(|| {
        format!(
            "Updates available: {}. Run `nmc update` to apply.",
            updates.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_file_id_lists_are_compacted() {
        assert_eq!(join_ids(&[1, 2, 3]), "1, 2, 3");
        assert_eq!(
            join_ids(&[1, 2, 3, 4, 5, 6, 7, 8]),
            "1, 2, 3, 4, 5, 6, … (8 total)"
        );
    }

    #[test]
    fn check_summary_counts_only_available_updates() {
        assert_eq!(updates_summary(0, 0), None);
        assert_eq!(
            updates_summary(1, 0).as_deref(),
            Some("Updates available: 1 collection. Run `nmc update` to apply.")
        );
        assert_eq!(
            updates_summary(2, 3).as_deref(),
            Some("Updates available: 2 collections, 3 mods. Run `nmc update` to apply.")
        );
    }
}
