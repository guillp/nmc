//! `nmc add` — add a mod or a collection.
//!
//! With `--download`, required archives are fetched after the manifest is
//! updated, regenerating a stale lock when necessary.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::cli::{AddArgs, DownloadArgs};
use crate::commands::{download, nexus_client};
use crate::manifest::{CollectionRef, ModEntry};
use crate::nexus::models::{CollectionManifest, ModFile};
use crate::nexus::url::{self, Target};
use crate::project::Project;

pub fn run(args: &AddArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;
    let project_game = project.manifest.project.game.clone();
    let target = url::parse(&args.target)?;

    // Validate the game before requiring an API key.
    let game = match &target {
        Target::Mod { game, .. } | Target::Collection { game, .. } => {
            game.clone().unwrap_or_else(|| project_game.clone())
        }
    };
    ensure_game(&project, &game)?;

    let client = nexus_client()?;
    match target {
        Target::Mod { id, file_id, .. } => {
            let info = client
                .mod_info(&game, id)
                .with_context(|| format!("could not load mod {id}"))?;
            // Only explicit URL/`--file`/`--file-ids` selections are pinned.
            // An implicit default stays unpinned so `update` can advance it.
            let mut file_ids = args.file.clone();
            file_ids.extend(args.file_ids.iter().copied());
            if let Some(file_id) = file_id {
                file_ids.push(file_id);
            }
            let mut seen = HashSet::new();
            file_ids.retain(|file_id| seen.insert(*file_id));

            if file_ids.is_empty() {
                let files = client
                    .mod_files(&game, id)
                    .with_context(|| format!("could not list files for mod {id}"))?
                    .files;
                // The GraphQL `primary` field is always 0 in practice; the
                // mandatory files are the MAIN ones. A single MAIN file needs
                // no pin, while an ambiguous set still requires an explicit choice.
                let mandatory: Vec<&ModFile> = files
                    .iter()
                    .filter(|file| file.is_primary || file.category_name.as_deref() == Some("MAIN"))
                    .collect();
                match mandatory.as_slice() {
                    [] | [_] => {}
                    many => bail!(
                        "mod {id} has {} mandatory files; choose with `--file-ids`: {}",
                        many.len(),
                        many.iter()
                            .map(|file| format!("{} ({})", file.file_id, file.name))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                }
            }

            let created = add_mod(&mut project, id, Some(info.name.clone()), file_ids);
            project.save_manifest()?;
            let action = if created { "Added" } else { "Updated" };
            crate::util::print_success(&format!(
                "{action} mod {id} ({})",
                crate::util::sanitize(&info.name)
            ));
        }
        Target::Collection { slug, .. } => {
            if !args.file.is_empty() || !args.file_ids.is_empty() {
                bail!("--file/--file-ids only apply to mods, not collections");
            }
            let manifest = client
                .collection(&slug)
                .with_context(|| format!("could not load collection `{slug}`"))?;
            if let Some(collection_game) = &manifest.game {
                ensure_game(&project, collection_game)?;
            }
            let revision = manifest.revision;
            let collection_existed = project.manifest.find_collection(&slug).is_some();
            // Re-adding an existing collection without `--optional` keeps the
            // optional mods the user already opted into.
            let include_optional = args.optional
                || project
                    .manifest
                    .find_collection(&slug)
                    .is_some_and(|collection| collection.include_optional);
            let existing_mods: HashSet<u64> =
                project.manifest.mods.iter().map(|entry| entry.id).collect();
            let outcome = sync_collection(&mut project, &manifest, include_optional);
            let added = project
                .manifest
                .mods
                .iter()
                .filter(|entry| !existing_mods.contains(&entry.id))
                .count();
            project.save_manifest()?;
            let action = if collection_existed {
                "Updated"
            } else {
                "Added"
            };
            crate::util::print_success(&format!(
                "{action} collection `{}` (revision {revision}): {} ({added} new, {} removed)",
                crate::util::sanitize(&slug),
                crate::util::pluralize(outcome.mods, "mod", "mods"),
                outcome.removed.len()
            ));
            print_removed(&outcome.removed);
        }
    }
    if download_if_requested(args, project_path)? {
        return Ok(());
    }
    println!("\nNext: run `nmc download` to fetch files or `nmc lock` to resolve the project.");
    Ok(())
}

fn download_if_requested(args: &AddArgs, project_path: &Path) -> Result<bool> {
    if !args.download {
        return Ok(false);
    }
    download::run(
        &DownloadArgs {
            force: false,
            relock: true,
        },
        project_path,
    )?;
    Ok(true)
}

fn ensure_game(project: &Project, game: &str) -> Result<()> {
    if project.manifest.project.game != game {
        bail!(
            "this project targets game `{}`, but the target belongs to `{}`",
            project.manifest.project.game,
            game
        );
    }
    Ok(())
}

fn add_mod(project: &mut Project, id: u64, name: Option<String>, file_ids: Vec<u64>) -> bool {
    project
        .manifest
        .project
        .excluded_mods
        .retain(|excluded| *excluded != id);
    if let Some(entry) = project.manifest.find_mod_mut(id) {
        entry.direct = true;
        if name.is_some() {
            entry.name = name;
        }
        for file_id in file_ids {
            if !entry.file_ids.contains(&file_id) {
                entry.file_ids.push(file_id);
            }
        }
        false
    } else {
        project.manifest.mods.push(ModEntry {
            id,
            name,
            version: None,
            direct: true,
            ordered: false,
            collections: Vec::new(),
            file_ids,
            collection_files: BTreeMap::new(),
        });
        true
    }
}

/// The result of syncing a collection into the manifest.
pub struct SyncOutcome {
    /// Number of distinct mods the collection contributes.
    pub mods: usize,
    /// Mods dropped from the project because they left the collection.
    pub removed: Vec<(u64, Option<String>)>,
}

/// Print the mods a collection sync dropped from the project.
pub fn print_removed(removed: &[(u64, Option<String>)]) {
    for (id, name) in removed {
        match name {
            Some(name) => println!("  removed mod {id} ({})", crate::util::sanitize(name)),
            None => println!("  removed mod {id}"),
        }
    }
}

/// Reorder the manifest so the mods a collection contributes follow the
/// collection's own order.
///
/// The collection's mods keep the set of positions they already occupy and are
/// only rearranged among themselves, so mods from other collections and direct
/// mods are never displaced. A mod the user placed by hand with `nmc order`
/// (`ordered`) is left exactly where it is; the caller reports the resulting
/// disagreement with the collection's order.
///
/// This is what makes `nmc add <collection>` and `nmc update` reproduce the
/// collection author's intended load order: mods later in the collection are
/// extracted later and therefore win file conflicts.
pub fn reorder_collection_mods(mods: &mut Vec<ModEntry>, ordered_ids: &[u64]) {
    let wanted: HashSet<u64> = ordered_ids.iter().copied().collect();
    // The positions the collection's mods currently occupy, in manifest order.
    let placed: Vec<(usize, u64)> = mods
        .iter()
        .enumerate()
        .filter(|(_, entry)| wanted.contains(&entry.id))
        .map(|(index, entry)| (index, entry.id))
        .collect();
    if placed.is_empty() {
        return;
    }

    // Pull the contributed mods out, leaving every other mod in its slot.
    let mut entries: Vec<Option<ModEntry>> = mods.drain(..).map(Some).collect();
    let mut taken: BTreeMap<u64, ModEntry> = BTreeMap::new();
    for (index, _) in &placed {
        let entry = entries[*index]
            .take()
            .expect("a contributed slot holds an entry");
        taken.insert(entry.id, entry);
    }

    // Hand-placed mods keep their slot; the rest are laid out in collection
    // order into the remaining slots.
    let locked: HashSet<u64> = ordered_ids
        .iter()
        .copied()
        .filter(|id| taken.get(id).is_some_and(|entry| entry.ordered))
        .collect();
    let free_slots: Vec<usize> = placed
        .iter()
        .filter(|(_, id)| !locked.contains(id))
        .map(|(index, _)| *index)
        .collect();
    let mut seen = HashSet::new();
    let unlocked_order: Vec<u64> = ordered_ids
        .iter()
        .copied()
        .filter(|id| !locked.contains(id) && taken.contains_key(id) && seen.insert(*id))
        .collect();

    for (id, index) in unlocked_order.iter().zip(&free_slots) {
        let entry = taken.remove(id).expect("a contributed mod is present");
        entries[*index] = Some(entry);
    }
    // Hand-placed mods go back to the slot they already held.
    for (index, id) in &placed {
        if let Some(entry) = taken.remove(id) {
            entries[*index] = Some(entry);
        }
    }

    *mods = entries
        .into_iter()
        .map(|entry| entry.expect("every slot is filled"))
        .collect();
}

/// Sync a resolved collection into the manifest, returning what it contributes
/// and which mods it dropped. Mods the user removed (`excluded_mods`) are not
/// re-added.
#[allow(clippy::too_many_lines)]
pub fn sync_collection(
    project: &mut Project,
    manifest: &CollectionManifest,
    include_optional: bool,
) -> SyncOutcome {
    let slug = manifest.slug.as_str();
    crate::vlog!(
        "syncing collection `{slug}` revision {} ({} mods)",
        manifest.revision,
        manifest.mods.len()
    );

    match project
        .manifest
        .collections
        .iter_mut()
        .find(|collection| collection.slug == slug)
    {
        Some(existing) => {
            existing.revision = manifest.revision;
            existing.include_optional = include_optional;
            if manifest.name.is_some() {
                existing.name.clone_from(&manifest.name);
            }
        }
        None => project.manifest.collections.push(CollectionRef {
            slug: slug.to_string(),
            revision: manifest.revision,
            name: manifest.name.clone(),
            include_optional,
            mod_order: Vec::new(),
        }),
    }

    // Group the collection's entries by mod: a mod may pin several files.
    let mut wanted: Vec<(u64, Option<String>, Vec<u64>)> = Vec::new();
    let mut wanted_index: HashMap<u64, usize> = HashMap::new();
    for entry in &manifest.mods {
        if entry.optional && !include_optional {
            continue;
        }
        if let Some(&index) = wanted_index.get(&entry.mod_id) {
            let (_, name, file_ids) = &mut wanted[index];
            if name.is_none() {
                name.clone_from(&entry.name);
            }
            if let Some(file_id) = entry.file_id
                && !file_ids.contains(&file_id)
            {
                file_ids.push(file_id);
            }
        } else {
            wanted_index.insert(entry.mod_id, wanted.len());
            wanted.push((
                entry.mod_id,
                entry.name.clone(),
                entry.file_id.into_iter().collect(),
            ));
        }
    }

    for (id, name, file_ids) in &wanted {
        if project.manifest.is_excluded(*id) {
            crate::vlog!("skipping excluded mod {id}");
            continue;
        }
        if let Some(existing) = project.manifest.find_mod_mut(*id) {
            if !existing.collections.iter().any(|c| c == slug) {
                existing.collections.push(slug.to_string());
            }
            // This collection's pins replace whatever it pinned before.
            if file_ids.is_empty() {
                existing.collection_files.remove(slug);
            } else {
                existing
                    .collection_files
                    .insert(slug.to_string(), file_ids.clone());
            }
            if existing.name.is_none() {
                existing.name.clone_from(name);
            }
        } else {
            let mut collection_files = BTreeMap::new();
            if !file_ids.is_empty() {
                collection_files.insert(slug.to_string(), file_ids.clone());
            }
            project.manifest.mods.push(ModEntry {
                id: *id,
                name: name.clone(),
                version: None,
                direct: false,
                ordered: false,
                collections: vec![slug.to_string()],
                file_ids: Vec::new(),
                collection_files,
            });
        }
    }

    let wanted_ids: Vec<u64> = wanted.iter().map(|(id, _, _)| *id).collect();
    let wanted_set: HashSet<u64> = wanted_ids.iter().copied().collect();
    // Remember the collection's own mod order so `nmc order` can warn when a
    // manual placement disagrees with it.
    if let Some(collection) = project
        .manifest
        .collections
        .iter_mut()
        .find(|collection| collection.slug == slug)
    {
        collection.mod_order.clone_from(&wanted_ids);
    }
    // Mods that only came from this collection and are no longer in it.
    let removed: Vec<(u64, Option<String>)> = project
        .manifest
        .mods
        .iter()
        .filter(|entry| {
            entry.collections.iter().any(|c| c == slug)
                && !entry.direct
                && !wanted_set.contains(&entry.id)
                && !entry.collections.iter().any(|c| c != slug)
        })
        .map(|entry| (entry.id, entry.name.clone()))
        .collect();
    // Drop mods that only came from this collection and are no longer in it.
    // A mod another collection still includes is kept.
    project.manifest.mods.retain(|entry| {
        if !entry.collections.iter().any(|c| c == slug) {
            return true;
        }
        entry.direct
            || wanted_set.contains(&entry.id)
            || entry.collections.iter().any(|c| c != slug)
    });
    // Mods that left this collection lose the membership and its file pins.
    // They may still survive as a direct mod, or because another collection
    // includes them.
    for entry in &mut project.manifest.mods {
        if !wanted_set.contains(&entry.id) {
            entry.collections.retain(|c| c != slug);
            entry.collection_files.remove(slug);
        }
    }
    // Reproduce the collection's own mod order, both on `add` and on `update`.
    // Mods the user placed by hand with `nmc order` stay where they are, so the
    // result can still disagree with the collection; report that.
    reorder_collection_mods(&mut project.manifest.mods, &wanted_ids);
    if project.manifest.order_conflicts(&wanted_ids) {
        let name = crate::util::sanitize(manifest.name.as_deref().unwrap_or(slug));
        crate::util::print_warning(&format!(
            "keeping the `nmc order` placement of some mods in collection `{name}`, \
             which disagree with the order the collection defines"
        ));
    }

    let mut distinct: Vec<u64> = wanted
        .iter()
        .map(|(id, _, _)| *id)
        .filter(|id| !project.manifest.is_excluded(*id))
        .collect();
    distinct.sort_unstable();
    distinct.dedup();
    SyncOutcome {
        mods: distinct.len(),
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Manifest, ProjectInfo};
    use crate::nexus::models::CollectionModEntry;
    use std::collections::BTreeMap;

    fn add_args(download: bool) -> AddArgs {
        AddArgs {
            target: String::new(),
            file: Vec::new(),
            file_ids: Vec::new(),
            optional: false,
            download,
        }
    }

    #[test]
    fn download_flag_runs_the_download_command() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(Project::MANIFEST),
            "[project]\nname = \"test\"\ngame = \"game\"\n",
        )
        .unwrap();

        assert!(!download_if_requested(&add_args(false), dir.path()).unwrap());
        assert!(download_if_requested(&add_args(true), dir.path()).unwrap());
        assert!(
            dir.path()
                .join(Project::CACHE_DIR)
                .join("downloads")
                .is_dir()
        );
    }

    fn mod_entry(id: u64, name: &str, direct: bool, collections: &[&str]) -> ModEntry {
        ModEntry {
            id,
            name: Some(name.into()),
            version: None,
            direct,
            ordered: false,
            collections: collections.iter().map(ToString::to_string).collect(),
            file_ids: vec![],
            collection_files: BTreeMap::new(),
        }
    }

    fn project() -> Project {
        Project {
            root: std::path::PathBuf::from("/tmp/x"),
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
                    name: None,
                    include_optional: false,
                    mod_order: Vec::new(),
                }],
                mods: vec![
                    mod_entry(1, "Keep", false, &["abc"]),
                    mod_entry(2, "Gone", false, &["abc"]),
                    mod_entry(3, "Direct", true, &["abc"]),
                    mod_entry(4, "Other", false, &["other"]),
                    mod_entry(5, "Shared", false, &["abc", "other"]),
                ],
                files: BTreeMap::new(),
            },
            lock: None,
        }
    }

    fn collection(mods: &[(u64, &str)]) -> CollectionManifest {
        CollectionManifest {
            slug: "abc".into(),
            name: Some("My Collection".into()),
            game: None,
            revision: 2,
            mods: mods
                .iter()
                .map(|(id, name)| CollectionModEntry {
                    mod_id: *id,
                    file_id: None,
                    name: Some((*name).into()),
                    version: None,
                    optional: false,
                    category: None,
                    size: None,
                    file_name: None,
                })
                .collect(),
        }
    }

    #[test]
    fn add_mod_reports_created_and_updated_entries() {
        let mut project = project();
        assert!(!add_mod(&mut project, 1, Some("Keep".into()), Vec::new()));
        assert!(add_mod(&mut project, 6, Some("Six".into()), Vec::new()));
    }

    #[test]
    fn sync_reports_mods_that_left_the_collection() {
        let mut project = project();
        let outcome = sync_collection(&mut project, &collection(&[(1, "Keep")]), false);

        assert_eq!(outcome.mods, 1);
        assert_eq!(outcome.removed, vec![(2, Some("Gone".to_string()))]);

        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
        // The direct mod survives but loses the collection membership.
        assert_eq!(
            project.manifest.find_mod(3).unwrap().collections,
            [] as [String; 0]
        );
        // A mod another collection still includes survives, keeping that
        // membership and dropping only this collection's.
        assert_eq!(
            project.manifest.find_mod(5).unwrap().collections,
            vec!["other"]
        );
        // The mod from another collection is untouched.
        assert_eq!(
            project.manifest.find_mod(4).unwrap().collections,
            vec!["other"]
        );
    }

    #[test]
    fn sync_prunes_file_pins_from_a_departed_collection() {
        let mut project = project();
        // Mod 5 is in `abc` and `other`, each pinning its own file.
        {
            let entry = project.manifest.find_mod_mut(5).unwrap();
            entry.collection_files.insert("abc".into(), vec![100]);
            entry.collection_files.insert("other".into(), vec![200]);
        }

        // The new `abc` revision no longer includes mod 5.
        let outcome = sync_collection(&mut project, &collection(&[(1, "Keep")]), false);

        let entry = project.manifest.find_mod(5).unwrap();
        assert_eq!(entry.collections, vec!["other"]);
        // `abc`'s pin is gone; `other`'s remains.
        assert_eq!(entry.collection_files.get("abc"), None);
        assert_eq!(entry.collection_files.get("other"), Some(&vec![200]));
        assert_eq!(entry.effective_file_ids(), vec![200]);
        // It is not reported as removed, since `other` still wants it.
        assert!(!outcome.removed.iter().any(|(id, _)| *id == 5));
    }

    #[test]
    fn sync_replaces_a_collections_pins() {
        let mut project = project();
        project
            .manifest
            .find_mod_mut(1)
            .unwrap()
            .collection_files
            .insert("abc".into(), vec![10]);

        // The new revision pins a different file for mod 1.
        let manifest = CollectionManifest {
            slug: "abc".into(),
            name: None,
            game: None,
            revision: 2,
            mods: vec![CollectionModEntry {
                mod_id: 1,
                file_id: Some(11),
                name: Some("Keep".into()),
                version: None,
                optional: false,
                category: None,
                size: None,
                file_name: None,
            }],
        };
        sync_collection(&mut project, &manifest, false);

        let entry = project.manifest.find_mod(1).unwrap();
        assert_eq!(entry.collection_files.get("abc"), Some(&vec![11]));
        assert_eq!(entry.effective_file_ids(), vec![11]);
    }

    #[test]
    fn sync_respects_collection_order() {
        let mut project = project();
        // The collection lists its mods as 5, 1, 3 (5 and 1 already exist, 3
        // does too). The manifest order must follow the collection.
        let outcome = sync_collection(
            &mut project,
            &collection(&[(5, "Shared"), (1, "Keep"), (3, "Direct")]),
            false,
        );

        assert_eq!(outcome.mods, 3);
        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        // The collection's mods (5, 1, 3) end up in collection order while the
        // unrelated mod from `other` (4) keeps its own slot.
        assert_eq!(ids, vec![5, 1, 4, 3]);
    }

    #[test]
    fn sync_places_new_mods_in_collection_order() {
        let mut project = project();
        // Mods 6 and 7 are new and must land between the existing collection
        // mods, not at the end of the manifest.
        let outcome = sync_collection(
            &mut project,
            &collection(&[
                (1, "Keep"),
                (6, "Six"),
                (5, "Shared"),
                (7, "Seven"),
                (3, "Direct"),
            ]),
            false,
        );

        assert_eq!(outcome.mods, 5);
        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        // The new mods (6, 7) slot into their collection positions, and the
        // unrelated mod (4) keeps its slot.
        assert_eq!(ids, vec![1, 6, 4, 5, 7, 3]);
    }

    #[test]
    fn sync_keeps_unrelated_mods_in_place() {
        let mut project = project();
        // A mod from another collection sits before this collection's mods; it
        // keeps its slot while they are reordered among themselves.
        project.manifest.mods = vec![
            mod_entry(4, "Other", false, &["other"]),
            mod_entry(1, "Keep", false, &["abc"]),
            mod_entry(5, "Shared", false, &["abc", "other"]),
        ];

        sync_collection(
            &mut project,
            &collection(&[(5, "Shared"), (1, "Keep")]),
            false,
        );

        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![4, 5, 1]);
    }

    #[test]
    fn sync_records_the_collection_order() {
        let mut project = project();
        sync_collection(
            &mut project,
            &collection(&[(5, "Shared"), (1, "Keep"), (3, "Direct")]),
            false,
        );

        let collection = project.manifest.find_collection("abc").unwrap();
        assert_eq!(collection.mod_order, vec![5, 1, 3]);
    }

    #[test]
    fn sync_keeps_manually_ordered_mods() {
        let mut project = project();
        // The user placed mod 1 by hand, so the collection's order is not
        // applied to it: the manifest keeps mod 1 first.
        project.manifest.find_mod_mut(1).unwrap().ordered = true;

        sync_collection(
            &mut project,
            &collection(&[(5, "Shared"), (1, "Keep")]),
            false,
        );

        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
        // The disagreement is real, so it would be reported.
        assert!(project.manifest.order_conflicts(&[5, 1]));
    }

    #[test]
    fn sync_does_not_count_excluded_mods() {
        let mut project = project();
        project.manifest.mods.retain(|entry| entry.id != 2);
        project.manifest.project.excluded_mods.push(2);

        let outcome = sync_collection(
            &mut project,
            &collection(&[(1, "Keep"), (2, "Gone")]),
            false,
        );

        assert_eq!(outcome.mods, 1);
        assert!(project.manifest.find_mod(2).is_none());
    }

    #[test]
    fn sync_records_include_optional_and_keeps_optional_mods() {
        let mut project = project();
        let mut manifest = collection(&[(1, "Keep")]);
        manifest.mods.push(CollectionModEntry {
            mod_id: 9,
            file_id: None,
            name: Some("Optional".into()),
            version: None,
            optional: true,
            category: None,
            size: None,
            file_name: None,
        });

        sync_collection(&mut project, &manifest, true);

        assert!(
            project
                .manifest
                .find_collection("abc")
                .unwrap()
                .include_optional
        );
        assert!(project.manifest.find_mod(9).is_some());

        // A later sync using the recorded flag keeps the optional mod.
        let include_optional = project
            .manifest
            .find_collection("abc")
            .unwrap()
            .include_optional;
        sync_collection(&mut project, &manifest, include_optional);
        assert!(project.manifest.find_mod(9).is_some());
    }
}
