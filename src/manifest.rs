//! The project manifest (`nmc.toml`): the user-authored, human-editable
//! description of what the project should contain.
//!
//! The manifest is intentionally small. It records:
//! * which collections are included (and at which revision),
//! * the flat, ordered list of mods (the load order),
//! * which mods the user explicitly asked for (`direct`) versus which were
//!   pulled in by a collection,
//! * mods the user removed that would otherwise be re-added by a collection
//!   (`project.excluded_mods`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub project: ProjectInfo,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<CollectionRef>,

    /// Mods in load order. Mods later in the list are extracted later and
    /// therefore win file conflicts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<ModEntry>,

    /// Per-file extraction options, keyed by file id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<u64, FileOptions>,
}

/// How to extract a specific archive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileOptions {
    /// Leading path components to drop, so a wrapping folder is not extracted.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub strip_levels: u32,
    /// A folder prepended to every extracted path (e.g. `Data` or `Data/Sub`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_level: Option<String>,
    /// Glob patterns of paths to skip, matched after `strip_levels` is applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    /// NexusMods game domain, e.g. `baldursgate3`.
    pub game: String,
    /// Directory archives are extracted into (relative to the project root
    /// unless absolute). Defaults to `mods`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Mod ids the user removed which are still part of an included collection.
    /// They are skipped when syncing collections so `nmc update` does not
    /// resurrect them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_mods: Vec<u64>,
    /// Glob patterns of files to skip in every archive (e.g. `info.json`), on
    /// top of the per-file `[files.<id>]` options.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionRef {
    pub slug: String,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModEntry {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// True when the user added this mod explicitly (rather than via a collection).
    #[serde(default, skip_serializing_if = "is_false")]
    pub direct: bool,
    /// Slugs of the collections that include this mod.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<String>,
    /// File ids the user pinned directly (`nmc add --file`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_ids: Vec<u64>,
    /// File ids pinned by each collection that includes this mod, keyed by slug.
    /// Kept separate from `file_ids` so a collection update can prune exactly
    /// the pins it contributed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub collection_files: BTreeMap<String, Vec<u64>>,
}

impl ModEntry {
    /// Every file id that applies to this mod: the direct pins plus each
    /// collection's pins, de-duplicated (direct pins first).
    pub fn effective_file_ids(&self) -> Vec<u64> {
        let mut ids = self.file_ids.clone();
        for files in self.collection_files.values() {
            for id in files {
                if !ids.contains(id) {
                    ids.push(*id);
                }
            }
        }
        ids
    }
}

impl Manifest {
    pub fn find_mod(&self, id: u64) -> Option<&ModEntry> {
        self.mods.iter().find(|m| m.id == id)
    }

    pub fn find_mod_mut(&mut self, id: u64) -> Option<&mut ModEntry> {
        self.mods.iter_mut().find(|m| m.id == id)
    }

    pub fn find_collection(&self, slug: &str) -> Option<&CollectionRef> {
        self.collections.iter().find(|c| c.slug == slug)
    }

    pub fn is_excluded(&self, id: u64) -> bool {
        self.project.excluded_mods.contains(&id)
    }

    /// Extraction options for a file id (defaults when none are configured).
    pub fn file_options(&self, file_id: u64) -> FileOptions {
        self.files.get(&file_id).cloned().unwrap_or_default()
    }

    /// Move file ids written by older versions (which stored collection pins in
    /// `file_ids`) into `collection_files`, so a collection update can prune
    /// exactly the pins it contributed. Direct mods keep their `file_ids`.
    ///
    /// This preserves the effective file set, so resolution is unaffected.
    pub fn migrate(&mut self) {
        for entry in &mut self.mods {
            if entry.direct
                || entry.file_ids.is_empty()
                || entry.collections.is_empty()
                || !entry.collection_files.is_empty()
            {
                continue;
            }
            let collections = entry.collections.clone();
            for slug in collections {
                entry.collection_files.insert(slug, entry.file_ids.clone());
            }
            entry.file_ids.clear();
        }
    }

    /// Like [`Self::file_options`], but with the project-wide `ignore_files`
    /// folded in. Use this for anything that reads or writes the archives.
    pub fn effective_file_options(&self, file_id: u64) -> FileOptions {
        let mut options = self.file_options(file_id);
        for pattern in &self.project.ignore_files {
            if !options.ignore.contains(pattern) {
                options.ignore.push(pattern.clone());
            }
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest {
            project: ProjectInfo {
                name: "test".into(),
                game: "baldursgate3".into(),
                target: None,
                excluded_mods: vec![7],
                ignore_files: Vec::new(),
            },
            collections: vec![CollectionRef {
                slug: "abc".into(),
                revision: 3,
                name: Some("My Collection".into()),
            }],
            mods: vec![
                ModEntry {
                    id: 1,
                    name: Some("A".into()),
                    version: None,
                    direct: true,
                    collections: vec![],
                    file_ids: vec![],
                    collection_files: BTreeMap::new(),
                },
                ModEntry {
                    id: 2,
                    name: Some("B".into()),
                    version: None,
                    direct: false,
                    collections: vec!["abc".into()],
                    file_ids: vec![],
                    collection_files: BTreeMap::from([("abc".to_string(), vec![42])]),
                },
            ],
            files: BTreeMap::new(),
        }
    }

    #[test]
    fn round_trips_through_toml() {
        let manifest = sample();
        let text = toml::to_string_pretty(&manifest).unwrap();
        let parsed: Manifest = toml::from_str(&text).unwrap();
        assert_eq!(parsed.mods.len(), 2);
        assert_eq!(parsed.mods[1].effective_file_ids(), vec![42]);
        assert_eq!(parsed.mods[1].collection_files.get("abc"), Some(&vec![42]));
        assert!(parsed.mods[0].direct);
        assert!(!parsed.mods[1].direct);
        assert_eq!(parsed.project.excluded_mods, vec![7]);
        assert_eq!(parsed.collections[0].revision, 3);
    }

    #[test]
    fn effective_file_ids_unions_direct_and_collections() {
        let entry = ModEntry {
            id: 1,
            name: None,
            version: None,
            direct: true,
            collections: vec!["a".into(), "b".into()],
            file_ids: vec![1, 2],
            collection_files: BTreeMap::from([
                ("a".to_string(), vec![2, 3]),
                ("b".to_string(), vec![4]),
            ]),
        };
        // Direct pins first, then collection pins, de-duplicated.
        assert_eq!(entry.effective_file_ids(), vec![1, 2, 3, 4]);
    }

    #[test]
    fn migrate_moves_collection_pins_out_of_file_ids() {
        let text = r#"
[project]
name = "x"
game = "g"

[[mods]]
id = 1
collections = ["abc"]
file_ids = [10, 11]

[[mods]]
id = 2
direct = true
file_ids = [20]
"#;
        let mut manifest: Manifest = toml::from_str(text).unwrap();
        manifest.migrate();

        // The collection mod's pins move to `collection_files`...
        let m1 = manifest.find_mod(1).unwrap();
        assert!(m1.file_ids.is_empty());
        assert_eq!(m1.collection_files.get("abc"), Some(&vec![10, 11]));
        // ...and the effective set is unchanged.
        assert_eq!(m1.effective_file_ids(), vec![10, 11]);

        // A direct mod keeps its pins.
        let m2 = manifest.find_mod(2).unwrap();
        assert_eq!(m2.file_ids, vec![20]);
        assert!(m2.collection_files.is_empty());
    }

    #[test]
    fn excluded_lives_under_project() {
        let text = toml::to_string_pretty(&sample()).unwrap();
        // `excluded_mods` must be a `[project]` key, before the first sub-table.
        let project_end = text.find("[[mods]]").unwrap_or(text.len());
        assert!(text[..project_end].contains("excluded_mods = [7]"));
        assert!(!text[project_end..].contains("excluded_mods"));
    }

    #[test]
    fn omits_defaults() {
        let manifest = Manifest {
            project: ProjectInfo {
                name: "x".into(),
                game: "g".into(),
                target: None,
                excluded_mods: vec![],
                ignore_files: vec![],
            },
            collections: vec![],
            mods: vec![],
            files: BTreeMap::new(),
        };
        let text = toml::to_string_pretty(&manifest).unwrap();
        assert!(!text.contains("collections"));
        assert!(!text.contains("excluded_mods"));
        assert!(!text.contains("direct"));
        assert!(!text.contains("files"));
    }

    #[test]
    fn parses_file_options() {
        let text = r#"
[project]
name = "x"
game = "g"

[[mods]]
id = 1

[files.122054]
strip_levels = 1
add_level = "Data"
ignore = ["path/*"]
"#;
        let manifest: Manifest = toml::from_str(text).unwrap();
        let options = manifest.file_options(122054);
        assert_eq!(options.strip_levels, 1);
        assert_eq!(options.add_level.as_deref(), Some("Data"));
        assert_eq!(options.ignore, vec!["path/*"]);
        // Unknown file ids fall back to defaults.
        assert_eq!(manifest.file_options(999).strip_levels, 0);
        assert!(manifest.file_options(999).add_level.is_none());
        assert!(manifest.file_options(999).ignore.is_empty());
    }

    #[test]
    fn effective_options_fold_in_project_ignore_files() {
        let text = r#"
[project]
name = "x"
game = "g"
ignore_files = ["info.json", "*.log"]

[[mods]]
id = 1

[files.122054]
ignore = ["docs/*"]
"#;
        let manifest: Manifest = toml::from_str(text).unwrap();
        // The per-file table is stored untouched...
        assert_eq!(manifest.file_options(122054).ignore, vec!["docs/*"]);
        // ...but the effective options also carry the project-wide patterns.
        assert_eq!(
            manifest.effective_file_options(122054).ignore,
            vec!["docs/*", "info.json", "*.log"]
        );
        // Files with no per-file table still get them.
        assert_eq!(
            manifest.effective_file_options(999).ignore,
            vec!["info.json", "*.log"]
        );
    }
}
