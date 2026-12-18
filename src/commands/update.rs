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
    let progress = Collecting::new("Checking collections", collections.len() as u64);
    let mut changed = false;
    for collection in &collections {
        progress.tick(&collection.slug);
        let manifest = client
            .collection(&collection.slug)
            .with_context(|| format!("could not load collection `{}`", collection.slug))?;
        if manifest.revision != collection.revision {
            changed = true;
            println!(
                "Collection `{}`: revision {} -> {}",
                crate::util::sanitize(&collection.slug),
                collection.revision,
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
    for resolved_mod in &resolved {
        let new_ids: Vec<u64> = resolved_mod.files.iter().map(|file| file.file_id).collect();
        let old_ids: Vec<u64> = project
            .lock
            .as_ref()
            .and_then(|lock| lock.find_mod(resolved_mod.id))
            .map(|locked| locked.files.iter().map(|file| file.file_id).collect())
            .unwrap_or_default();
        if !old_ids.is_empty() && old_ids != new_ids {
            changed = true;
            println!(
                "Mod {} ({}): files {} -> {}",
                resolved_mod.id,
                crate::util::sanitize(&resolved_mod.name),
                join_ids(&old_ids),
                join_ids(&new_ids)
            );
        }
    }

    if args.check {
        if !changed {
            println!("Everything is up to date.");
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
    println!(
        "Lock file updated ({} mods, {} conflicts)",
        new_lock.mods.len(),
        new_lock.conflicts.len()
    );
    Ok(())
}

fn join_ids(ids: &[u64]) -> String {
    ids.iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}
