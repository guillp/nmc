//! Detection of file conflicts between mods.
//!
//! A conflict is a path that is provided by more than one mod. Because mods are
//! extracted in load order, the last mod to provide a path wins.

use std::collections::BTreeMap;

use crate::lockfile::Conflict;

/// Given `(mod_id, paths)` pairs in load order, return every path provided by
/// more than one mod, with the mods listed in load order.
///
/// A mod that provides the same path from more than one of its own files is
/// counted once: that is not a conflict between mods.
pub fn detect(mods: &[(u64, Vec<String>)]) -> Vec<Conflict> {
    let mut providers: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for (mod_id, paths) in mods {
        for path in paths {
            let entry = providers.entry(path.clone()).or_default();
            // A mod's files are visited together, so a repeated id is adjacent.
            if entry.last() != Some(mod_id) {
                entry.push(*mod_id);
            }
        }
    }
    providers
        .into_iter()
        .filter(|(_, mods)| mods.len() > 1)
        .map(|(path, mods)| Conflict {
            winner: *mods.last().expect("non-empty"),
            path,
            mods,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_conflicts_in_load_order() {
        let mods = vec![
            (1, vec!["a.txt".into(), "shared.txt".into()]),
            (2, vec!["b.txt".into()]),
            (3, vec!["shared.txt".into(), "c.txt".into()]),
        ];
        let conflicts = detect(&mods);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].path, "shared.txt");
        assert_eq!(conflicts[0].mods, vec![1, 3]);
        assert_eq!(conflicts[0].winner, 3);
    }

    #[test]
    fn no_conflicts_when_disjoint() {
        let mods = vec![(1, vec!["a.txt".into()]), (2, vec!["b.txt".into()])];
        assert!(detect(&mods).is_empty());
    }

    #[test]
    fn a_mod_conflicting_with_itself_is_not_a_conflict() {
        // The same mod provides `shared.txt` from two of its own files.
        let mods = vec![(
            1,
            vec!["shared.txt".into(), "shared.txt".into(), "a.txt".into()],
        )];
        assert!(detect(&mods).is_empty());
    }
}
