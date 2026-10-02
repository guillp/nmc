//! `nmc add` — add a mod or a collection.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::cli::AddArgs;
use crate::commands::nexus_client;
use crate::manifest::{CollectionRef, ModEntry};
use crate::nexus::models::{CollectionManifest, ModFile};
use crate::nexus::url::{self, Target};
use crate::project::Project;

pub fn run(args: AddArgs, project_path: &Path) -> Result<()> {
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
            let files = client
                .mod_files(&game, id)
                .with_context(|| format!("could not list files for mod {id}"))?
                .files;

            // File ids come from the URL, `--file` or `--file-ids`; when none
            // are given, pin the mod's single mandatory (primary) file.
            let mut file_ids = args.file.clone();
            file_ids.extend(args.file_ids.iter().copied());
            if let Some(file_id) = file_id {
                file_ids.push(file_id);
            }
            let mut seen = HashSet::new();
            file_ids.retain(|file_id| seen.insert(*file_id));

            if file_ids.is_empty() {
                // The GraphQL `primary` field is always 0 in practice; the
                // mandatory files are the MAIN ones.
                let mandatory: Vec<&ModFile> = files
                    .iter()
                    .filter(|file| file.is_primary || file.category_name.as_deref() == Some("MAIN"))
                    .collect();
                match mandatory.as_slice() {
                    [] => {}
                    [only] => file_ids.push(only.file_id),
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

            add_mod(&mut project, id, Some(info.name.clone()), file_ids);
            project.save_manifest()?;
            println!("Added mod {id} ({})", info.name);
        }
        Target::Collection { slug, .. } => {
            let manifest = client
                .collection(&slug)
                .with_context(|| format!("could not load collection `{slug}`"))?;
            let revision = manifest.revision;
            let outcome = sync_collection(&mut project, &manifest, args.optional)?;
            project.save_manifest()?;
            println!(
                "Added collection `{slug}` (revision {revision}) with {} mod(s)",
                outcome.mods
            );
            print_removed(&outcome.removed);
        }
    }
    Ok(())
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

fn add_mod(project: &mut Project, id: u64, name: Option<String>, file_ids: Vec<u64>) {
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
    } else {
        project.manifest.mods.push(ModEntry {
            id,
            name,
            version: None,
            direct: true,
            collections: Vec::new(),
            file_ids,
            collection_files: BTreeMap::new(),
        });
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
            Some(name) => println!("  removed mod {id} ({name})"),
            None => println!("  removed mod {id}"),
        }
    }
}

/// Sync a resolved collection into the manifest, returning what it contributes
/// and which mods it dropped. Mods the user removed (`excluded_mods`) are not
/// re-added.
pub fn sync_collection(
    project: &mut Project,
    manifest: &CollectionManifest,
    include_optional: bool,
) -> Result<SyncOutcome> {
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
            if manifest.name.is_some() {
                existing.name = manifest.name.clone();
            }
        }
        None => project.manifest.collections.push(CollectionRef {
            slug: slug.to_string(),
            revision: manifest.revision,
            name: manifest.name.clone(),
        }),
    }

    // Group the collection's entries by mod: a mod may pin several files.
    let mut wanted: Vec<(u64, Option<String>, Vec<u64>)> = Vec::new();
    for entry in &manifest.mods {
        if entry.optional && !include_optional {
            continue;
        }
        match wanted.iter_mut().find(|(id, _, _)| *id == entry.mod_id) {
            Some((_, name, file_ids)) => {
                if name.is_none() {
                    *name = entry.name.clone();
                }
                if let Some(file_id) = entry.file_id
                    && !file_ids.contains(&file_id)
                {
                    file_ids.push(file_id);
                }
            }
            None => wanted.push((
                entry.mod_id,
                entry.name.clone(),
                entry.file_id.into_iter().collect(),
            )),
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
                existing.name = name.clone();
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
                collections: vec![slug.to_string()],
                file_ids: Vec::new(),
                collection_files,
            });
        }
    }

    let wanted_ids: Vec<u64> = wanted.iter().map(|(id, _, _)| *id).collect();
    // Mods that only came from this collection and are no longer in it.
    let removed: Vec<(u64, Option<String>)> = project
        .manifest
        .mods
        .iter()
        .filter(|entry| {
            entry.collections.iter().any(|c| c == slug)
                && !entry.direct
                && !wanted_ids.contains(&entry.id)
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
            || wanted_ids.contains(&entry.id)
            || entry.collections.iter().any(|c| c != slug)
    });
    // Mods that left this collection lose the membership and its file pins.
    // They may still survive as a direct mod, or because another collection
    // includes them.
    for entry in &mut project.manifest.mods {
        if !wanted_ids.contains(&entry.id) {
            entry.collections.retain(|c| c != slug);
            entry.collection_files.remove(slug);
        }
    }

    let mut distinct: Vec<u64> = wanted.iter().map(|(id, _, _)| *id).collect();
    distinct.sort_unstable();
    distinct.dedup();
    Ok(SyncOutcome {
        mods: distinct.len(),
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Manifest, ProjectInfo};
    use crate::nexus::models::CollectionModEntry;
    use std::collections::BTreeMap;

    fn mod_entry(id: u64, name: &str, direct: bool, collections: &[&str]) -> ModEntry {
        ModEntry {
            id,
            name: Some(name.into()),
            version: None,
            direct,
            collections: collections.iter().map(|c| c.to_string()).collect(),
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
    fn sync_reports_mods_that_left_the_collection() {
        let mut project = project();
        let outcome = sync_collection(&mut project, &collection(&[(1, "Keep")]), false).unwrap();

        assert_eq!(outcome.mods, 1);
        assert_eq!(outcome.removed, vec![(2, Some("Gone".to_string()))]);

        let ids: Vec<u64> = project.manifest.mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
        // The direct mod survives but loses the collection membership.
        assert!(project.manifest.find_mod(3).unwrap().collections.is_empty());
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
        let outcome = sync_collection(&mut project, &collection(&[(1, "Keep")]), false).unwrap();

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
        sync_collection(&mut project, &manifest, false).unwrap();

        let entry = project.manifest.find_mod(1).unwrap();
        assert_eq!(entry.collection_files.get("abc"), Some(&vec![11]));
        assert_eq!(entry.effective_file_ids(), vec![11]);
    }
}
