//! `nmc files` — list the files contained in a mod's archives, and configure
//! how each archive is extracted.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::archive;
use crate::cache as cache_metadata;
use crate::cli::{FilesArgs, FilesCommand, FilesConfigArgs};
use crate::lockfile::{Conflict, cache_file_name};
use crate::manifest::{FileOptions, ModEntry};
use crate::nexus::url;
use crate::project::Project;
use crate::util;

pub fn run(args: FilesArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;
    project.ensure_lock_current()?;

    if let Some(FilesCommand::Config(config)) = args.command {
        let mut archives = archives_for(&project, config.mod_id);
        return configure(&mut project, config.mod_id, &config, &mut archives);
    }

    if args.all || args.conflicts {
        if args.mod_id.is_some() {
            bail!("--all/--conflicts list every mod; do not pass a mod id");
        }
        if args.conflicts {
            return list_conflicts(&project);
        }
        return list_all(&project, args.folders);
    }

    let Some(mod_id) = args.mod_id else {
        bail!("a mod id is required (or pass --all)");
    };
    let archives = archives_for(&project, mod_id);
    if archives.is_empty() {
        bail!(
            "no downloaded archive found for mod {mod_id}; run `nmc download` (and `nmc lock`) first"
        );
    }

    let game = project.manifest.project.game.clone();
    let mut out = String::new();
    match mod_name(&project, mod_id) {
        Some(name) => {
            let link = util::hyperlink(&name, &url::mod_page(&game, mod_id));
            let _ = writeln!(out, "{mod_id} ({link})");
        }
        None => {
            let _ = writeln!(out, "{mod_id}");
        }
    }
    for (file_id, path) in &archives {
        let label = path
            .file_name()
            .map(|name| util::sanitize(&name.to_string_lossy()))
            .unwrap_or_default();
        let _ = writeln!(out, "  {label}:");
        let options = project.manifest.effective_file_options(*file_id);
        let entries = archive::list(path, &options)?;
        if args.tree {
            let entries: Vec<String> = entries.iter().map(|entry| util::sanitize(entry)).collect();
            for line in render_file_tree(&entries).lines() {
                let _ = writeln!(out, "    {line}");
            }
        } else if args.folders {
            let lines = render_tree(&folder_paths(&entries));
            if lines.is_empty() {
                let _ = writeln!(out, "    (no folders)");
            }
            for line in lines {
                let _ = writeln!(out, "    {line}");
            }
        } else {
            for entry in &entries {
                let _ = writeln!(out, "    {}", util::style_path_separators(entry));
            }
        }
    }
    util::page(&out)
}

/// List the folders produced by every mod's archives as one flat, naturally
/// sorted list, with the mod id shown next to each folder.
fn list_all(project: &Project, folders: bool) -> Result<()> {
    let mut rows: Vec<(String, u64)> = Vec::new();
    let mut found_archive = false;
    for entry in &project.manifest.mods {
        for (file_id, path) in archives_for(project, entry.id) {
            found_archive = true;
            let options = project.manifest.effective_file_options(file_id);
            let entries = archive::list(&path, &options)?;
            if folders {
                for folder in folder_paths(&entries) {
                    rows.push((folder, entry.id));
                }
            } else {
                for archive_entry in entries {
                    rows.push((archive_entry, entry.id));
                }
            }
        }
    }

    if !found_archive {
        bail!("no downloaded archives found; run `nmc download` (and `nmc lock`) first");
    }
    rows.sort_by(|a, b| util::natural_cmp(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));
    if folders {
        if rows.is_empty() {
            println!("No folders found in the downloaded archives.");
            return Ok(());
        }
        // Several files can share a folder; keep one row per (folder, mod).
        rows.dedup();
    }

    let game = &project.manifest.project.game;
    let mut out = String::new();
    for (path, mod_id) in &rows {
        let _ = writeln!(
            out,
            "{}  (mod {mod_id}{})",
            util::style_path_separators(path),
            mod_label(project, game, *mod_id)
        );
    }
    util::page(&out)
}

/// List every path provided by more than one mod, with the mods that provide it
/// and the one that wins (the last in load order).
///
/// Conflicts are recorded in the lock file, so this needs no archive access.
fn list_conflicts(project: &Project) -> Result<()> {
    let Some(lock) = &project.lock else {
        bail!("no lock file found; run `nmc lock` first to detect conflicts");
    };
    let mut out = String::new();
    let mut shown = 0;
    for conflict in &lock.conflicts {
        if let Some(line) = conflict_line(project, conflict) {
            let _ = writeln!(out, "{line}");
            shown += 1;
        }
    }
    if shown == 0 {
        println!("No file conflicts.");
        return Ok(());
    }
    util::page(&out)
}

/// One line describing a conflict: the path, the mods that provide it, and the
/// winner (the last in load order).
///
/// Returns `None` when fewer than two distinct mods provide the path, which can
/// happen in a lock written before self-conflicts were filtered out.
fn conflict_line(project: &Project, conflict: &Conflict) -> Option<String> {
    let mut mods: Vec<u64> = Vec::new();
    for id in &conflict.mods {
        if mods.last() != Some(id) {
            mods.push(*id);
        }
    }
    if mods.len() < 2 {
        return None;
    }

    let game = &project.manifest.project.game;
    let providers: Vec<String> = mods
        .iter()
        .map(|id| format!("mod {id}{}", mod_label(project, game, *id)))
        .collect();
    let winner = format!(
        "mod {}{}",
        conflict.winner,
        mod_label(project, game, conflict.winner)
    );
    Some(format!(
        "{}  ({}; winner: {winner})",
        util::style_path_separators(&conflict.path),
        providers.join(", ")
    ))
}

/// The display name of a mod: the locked name when available, else the
/// manifest's.
fn mod_name(project: &Project, mod_id: u64) -> Option<String> {
    project
        .lock
        .as_ref()
        .and_then(|lock| lock.find_mod(mod_id))
        .map(|locked| locked.name.clone())
        .or_else(|| {
            project
                .manifest
                .find_mod(mod_id)
                .and_then(|entry| entry.name.clone())
        })
}

/// A ` name` suffix for a mod, hyperlinked to its page (empty when unnamed).
fn mod_label(project: &Project, game: &str, mod_id: u64) -> String {
    match mod_name(project, mod_id) {
        Some(name) => format!(" {}", util::hyperlink(&name, &url::mod_page(game, mod_id))),
        None => String::new(),
    }
}

/// The distinct folders containing the given file entries, including every
/// ancestor, as naturally sorted relative paths.
fn folder_paths(entries: &[String]) -> Vec<String> {
    let mut folders = Vec::new();
    for entry in entries {
        let mut parts: Vec<&str> = entry.split('/').collect();
        // Drop the file name; every remaining prefix is a folder.
        parts.pop();
        let mut path = String::new();
        for part in parts {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            folders.push(path.clone());
        }
    }
    folders.sort_by(|a, b| util::natural_cmp(a, b));
    folders.dedup();
    folders
}

/// Render sorted folder paths as an indented tree, each line showing only the
/// folder's own name.
fn render_tree(folders: &[String]) -> Vec<String> {
    folders
        .iter()
        .map(|folder| {
            let folder = util::sanitize(folder);
            let depth = folder.matches('/').count();
            let name = folder.rsplit('/').next().unwrap_or(folder.as_str());
            format!("{}{name}", "  ".repeat(depth))
        })
        .collect()
}

/// Render file paths as a tree, folders and files together, with box-drawing
/// glyphs. Entries are sorted naturally so `file2` precedes `file10`.
fn render_file_tree(entries: &[String]) -> String {
    let mut sorted: Vec<&String> = entries.iter().collect();
    sorted.sort_by(|a, b| util::natural_cmp(a, b));

    let mut root = TreeNode::default();
    for entry in sorted {
        let parts: Vec<&str> = entry.split('/').collect();
        root.insert(&parts);
    }

    let mut out = String::new();
    for child in root.trees() {
        let _ = write!(out, "{child}");
    }
    out
}

/// A node in the path trie used to render the file tree.
#[derive(Default)]
struct TreeNode {
    /// Children in insertion order, which is naturally sorted because entries
    /// are inserted in that order.
    children: Vec<(String, TreeNode)>,
}

impl TreeNode {
    fn insert(&mut self, parts: &[&str]) {
        let Some((head, rest)) = parts.split_first() else {
            return;
        };
        let index = if let Some(index) = self.children.iter().position(|(name, _)| name == head) {
            index
        } else {
            self.children.push((head.to_string(), TreeNode::default()));
            self.children.len() - 1
        };
        self.children[index].1.insert(rest);
    }

    /// Convert this node's children into renderable trees.
    fn trees(&self) -> Vec<termtree::Tree<String>> {
        self.children
            .iter()
            .map(|(name, child)| termtree::Tree::new(name.clone()).with_leaves(child.trees()))
            .collect()
    }
}

/// Write the extraction options requested on the command line into the
/// manifest, validating them against the archive first.
fn configure(
    project: &mut Project,
    mod_id: u64,
    args: &FilesConfigArgs,
    archives: &mut [(u64, PathBuf)],
) -> Result<()> {
    let configuring = args.clear
        || args.strip_levels.is_some()
        || args.add_level.is_some()
        || !args.ignore.is_empty();
    if args.file.is_some() && !configuring {
        bail!("--file requires --clear, --strip-levels, --add-level, or --ignore");
    }
    if !configuring {
        bail!("pass --clear, --strip-levels, --add-level, or --ignore to configure extraction");
    }
    let target = target_file_id(project, mod_id, args.file, archives)?;
    if args.clear {
        project.manifest.files.remove(&target);
        project.save_manifest()?;
        util::print_success(&format!("Cleared extraction options for file {target}"));
        return Ok(());
    }
    let mut persist_file_identity = false;
    let index = match archives.iter().position(|(file_id, _)| *file_id == target) {
        Some(index) => index,
        None if args.file.is_some() && archives.len() == 1 && archives[0].0 == 0 => {
            // An explicit user assertion can identify one otherwise unknown archive.
            archives[0].0 = target;
            persist_file_identity = true;
            0
        }
        None => bail!("no downloaded archive for file {target}; run `nmc download` first"),
    };
    validate_file_identities(project, mod_id, args.file, archives, index)?;
    let path = &archives[index].1;

    // The options as they will be after this command: `strip_levels` and
    // `add_level` replace, `ignore` accumulates.
    let mut options = project.manifest.file_options(target);
    if let Some(levels) = args.strip_levels {
        options.strip_levels = levels;
    }
    if let Some(level) = &args.add_level {
        let Some(normalized) = archive::normalize(level) else {
            bail!("`--add-level {level}` is not a valid folder path");
        };
        options.add_level = Some(normalized);
    }
    for pattern in &args.ignore {
        if !options.ignore.contains(pattern) {
            options.ignore.push(pattern.clone());
        }
    }

    // Validate against the archive so a typo is caught immediately.
    let entries = archive::list(path, &FileOptions::default())?;
    validate_strip_levels(&entries, options.strip_levels)?;
    let stripped: Vec<String> = entries
        .iter()
        .filter_map(|entry| archive::strip_components(entry, options.strip_levels))
        .collect();
    for pattern in &args.ignore {
        if !stripped
            .iter()
            .any(|entry| archive::glob_match(pattern, entry))
        {
            bail!(
                "`--ignore {pattern}` matches nothing in {} (typo?)",
                util::sanitize(&path.display().to_string())
            );
        }
    }

    if persist_file_identity {
        cache_metadata::write(&archives[index].1, target)?;
    }

    if options.is_default() {
        project.manifest.files.remove(&target);
        project.save_manifest()?;
        println!("Cleared extraction options for file {target}");
        return Ok(());
    }
    project.manifest.files.insert(target, options.clone());
    project.save_manifest()?;
    util::print_success(&format!(
        "Updated extraction options for file {target}: {}",
        format_file_options(&options)
    ));
    Ok(())
}

fn format_file_options(options: &FileOptions) -> String {
    let mut settings = Vec::new();
    if options.strip_levels != 0 {
        settings.push(format!("strip_levels = {}", options.strip_levels));
    }
    if let Some(add_level) = &options.add_level {
        settings.push(format!("add_level = {}", util::sanitize(add_level)));
    }
    if !options.ignore.is_empty() {
        settings.push(format!(
            "ignore = [{}]",
            util::sanitize(&options.ignore.join(", "))
        ));
    }
    settings.join(", ")
}

fn validate_file_identities(
    project: &Project,
    mod_id: u64,
    requested: Option<u64>,
    archives: &[(u64, PathBuf)],
    selected: usize,
) -> Result<()> {
    let manifest_pin = {
        let ids = project
            .manifest
            .find_mod(mod_id)
            .map(ModEntry::effective_file_ids)
            .unwrap_or_default();
        (ids.len() == 1).then(|| ids[0])
    };
    for (index, (archive_id, path)) in archives.iter().enumerate() {
        let Some(actual) = cache_metadata::file_id(path) else {
            continue;
        };
        if *archive_id != 0 && *archive_id != actual {
            bail!(
                "archive {} has conflicting file IDs {archive_id} and {actual}",
                path.display()
            );
        }
        for expected in [requested.filter(|_| index == selected), manifest_pin]
            .into_iter()
            .flatten()
        {
            if actual != expected {
                bail!(
                    "archive {} has file ID {actual}, conflicting with pinned ID {expected}",
                    path.display()
                );
            }
        }
    }
    Ok(())
}

/// The file id a directive applies to: the one requested, the mod's only pin,
/// or an unambiguous downloaded archive.
fn target_file_id(
    project: &Project,
    mod_id: u64,
    requested: Option<u64>,
    archives: &[(u64, PathBuf)],
) -> Result<u64> {
    if let Some(file_id) = requested {
        return Ok(file_id);
    }
    let file_ids = project
        .manifest
        .find_mod(mod_id)
        .map(ModEntry::effective_file_ids)
        .unwrap_or_default();
    match file_ids.as_slice() {
        [only] => return Ok(*only),
        [] => {}
        _ => bail!("mod {mod_id} has several files; pass --file <id>"),
    }

    if archives.iter().any(|(file_id, _)| *file_id == 0) {
        bail!(
            "mod {mod_id} has an archive with unknown file identity; pass --file <id> or run `nmc lock`"
        );
    }
    let mut archive_ids: Vec<u64> = archives.iter().map(|(file_id, _)| *file_id).collect();
    archive_ids.sort_unstable();
    archive_ids.dedup();
    if let [only] = archive_ids.as_slice() {
        return Ok(*only);
    }
    bail!("mod {mod_id} has no pinned file or unambiguous downloaded archive; pass --file <id>")
}

/// `strip_levels` must leave something behind for every entry.
fn validate_strip_levels(entries: &[String], levels: u32) -> Result<()> {
    if levels == 0 {
        return Ok(());
    }
    let shallowest = entries
        .iter()
        .map(|entry| entry.split('/').count())
        .min()
        .unwrap_or(0);
    if shallowest <= levels as usize {
        bail!(
            "strip_levels = {levels} is too deep: the archive has entries only {} deep",
            util::pluralize(shallowest, "level", "levels")
        );
    }
    Ok(())
}

/// The archives on disk that belong to `mod_id`, with the file id each came
/// from (0 when unknown).
///
/// The lock file knows the exact archives; without one (or when it has no
/// archive paths) we fall back to whatever is cached for the mod.
fn archives_for(project: &Project, mod_id: u64) -> Vec<(u64, PathBuf)> {
    let dir = project.downloads_dir().join(mod_id.to_string());

    let locked = project.lock.as_ref().and_then(|lock| lock.find_mod(mod_id));
    let mut paths: Vec<(u64, PathBuf)> = if let Some(locked) = locked {
        locked
            .files
            .iter()
            .map(|file| {
                let path = match &file.archive {
                    Some(archive) => project.root.join(archive),
                    None => dir.join(cache_file_name(file.file_id, &file.file_name)),
                };
                (file.file_id, path)
            })
            .collect()
    } else {
        // Without a lock, attach the manifest's file id when the mod has
        // exactly one pinned file, so per-file options still apply.
        let file_id = project
            .manifest
            .find_mod(mod_id)
            .map(ModEntry::effective_file_ids)
            .filter(|ids| ids.len() == 1)
            .map_or(0, |ids| ids[0]);
        match std::fs::read_dir(&dir) {
            Ok(entries) => entries
                .flatten()
                .map(|entry| {
                    let path = entry.path();
                    let file_id = cache_metadata::file_id(&path).unwrap_or(file_id);
                    (file_id, path)
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    };

    paths.retain(|(_, path)| {
        std::fs::symlink_metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
            && archive::detect(path).is_some()
    });
    paths.sort_by(|a, b| a.1.cmp(&b.1));
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Manifest, ProjectInfo};
    use std::collections::BTreeMap;

    fn empty_project(root: PathBuf) -> Project {
        Project {
            root,
            manifest: Manifest {
                project: ProjectInfo {
                    name: "t".into(),
                    game: "g".into(),
                    target: None,
                    excluded_mods: Vec::new(),
                    ignore_files: Vec::new(),
                },
                collections: Vec::new(),
                mods: Vec::new(),
                files: BTreeMap::new(),
            },
            lock: None,
        }
    }

    #[test]
    fn file_options_summary_omits_default_values() {
        let options = FileOptions {
            strip_levels: 2,
            add_level: None,
            ignore: Vec::new(),
        };
        assert_eq!(format_file_options(&options), "strip_levels = 2");

        let options = FileOptions {
            strip_levels: 0,
            add_level: Some("Data".into()),
            ignore: vec!["*.txt".into()],
        };
        assert_eq!(
            format_file_options(&options),
            "add_level = Data, ignore = [*.txt]"
        );
        assert_eq!(format_file_options(&FileOptions::default()), "");
    }

    #[test]
    fn falls_back_to_the_downloads_directory() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::write(downloads.join("notes.txt"), b"not an archive").unwrap();
        std::fs::write(downloads.join("a.zip"), b"x").unwrap();

        let project = empty_project(dir.path().to_path_buf());
        let archives = archives_for(&project, 125);
        // The non-archive is ignored; the .zip is kept.
        assert_eq!(archives.len(), 1);
        assert!(archives[0].1.ends_with("a.zip"));
        assert_eq!(archives_for(&project, 999), [] as [(u64, PathBuf); 0]);
    }

    #[cfg(unix)]
    #[test]
    fn archives_for_ignores_symlinked_archives() {
        use std::io::Write;
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        let outside = dir.path().join("outside.zip");
        {
            let file = std::fs::File::create(&outside).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("Data/foo.esp", options).unwrap();
            writer.write_all(b"x").unwrap();
            writer.finish().unwrap();
        }
        symlink(&outside, downloads.join("42-mod.zip")).unwrap();

        let project = empty_project(dir.path().to_path_buf());
        assert_eq!(archives_for(&project, 125), [] as [(u64, PathBuf); 0]);
    }

    #[test]
    fn unpinned_configuration_infers_only_unambiguous_file_ids() {
        let project = empty_project(PathBuf::from("/tmp"));
        let locked = vec![(42, PathBuf::from("/tmp/archive.zip"))];
        assert_eq!(target_file_id(&project, 125, None, &locked).unwrap(), 42);

        let cached = vec![(0, PathBuf::from("/tmp/42-mod.zip"))];
        assert!(target_file_id(&project, 125, None, &cached).is_err());

        let unknown = vec![(0, PathBuf::from("/tmp/mod.zip"))];
        assert!(target_file_id(&project, 125, None, &unknown).is_err());
        let mixed = vec![
            (42, PathBuf::from("/tmp/42-mod.zip")),
            (0, PathBuf::from("/tmp/unknown.zip")),
        ];
        assert!(target_file_id(&project, 125, None, &mixed).is_err());
        let multiple = vec![
            (1, PathBuf::from("/tmp/1-a.zip")),
            (2, PathBuf::from("/tmp/2-b.zip")),
        ];
        assert!(target_file_id(&project, 125, None, &multiple).is_err());
    }

    #[test]
    fn download_metadata_identifies_an_unpinned_cache_entry() {
        let dir = tempfile::tempdir().unwrap();
        let project = empty_project(dir.path().to_path_buf());
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        let archive = downloads.join("42-mod.zip");
        std::fs::write(&archive, b"x").unwrap();
        cache_metadata::write(&archive, 42).unwrap();

        let archives = archives_for(&project, 125);
        assert_eq!(archives.len(), 1);
        assert_eq!(archives[0].0, 42);
        assert_eq!(target_file_id(&project, 125, None, &archives).unwrap(), 42);
    }

    #[test]
    fn conflicting_manifest_and_sidecar_ids_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = empty_project(dir.path().to_path_buf());
        project.manifest = toml::from_str(
            r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 125
direct = true
file_ids = [42]
"#,
        )
        .unwrap();
        let downloads = dir.path().join(".nmc/downloads/125");
        std::fs::create_dir_all(&downloads).unwrap();
        let archive = downloads.join("7-mod.zip");
        std::fs::write(&archive, b"x").unwrap();
        cache_metadata::write(&archive, 7).unwrap();

        let archives = archives_for(&project, 125);
        assert_eq!(archives[0].0, 7);
        assert!(validate_file_identities(&project, 125, None, &archives, 0).is_err());
        assert!(validate_file_identities(&project, 125, Some(7), &archives, 0).is_err());
    }

    #[test]
    fn requested_file_identity_only_applies_to_the_selected_archive() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = empty_project(dir.path().to_path_buf());
        project.manifest = toml::from_str(
            r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 125
direct = true
file_ids = [42, 43]
"#,
        )
        .unwrap();
        let first = dir.path().join("42-mod.zip");
        let second = dir.path().join("43-mod.zip");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        cache_metadata::write(&first, 42).unwrap();
        cache_metadata::write(&second, 43).unwrap();
        let archives = vec![(42, first), (43, second)];

        assert!(validate_file_identities(&project, 125, Some(42), &archives, 0).is_ok());
        assert!(validate_file_identities(&project, 125, Some(43), &archives, 1).is_ok());
        assert!(validate_file_identities(&project, 125, Some(42), &archives, 1).is_err());
    }

    #[test]
    fn strip_levels_must_leave_something() {
        let entries = vec![
            "Wrapper/Data/a.esp".to_string(),
            "Wrapper/b.txt".to_string(),
        ];
        assert!(validate_strip_levels(&entries, 0).is_ok());
        assert!(validate_strip_levels(&entries, 1).is_ok());
        assert!(validate_strip_levels(&entries, 2).is_err());
    }

    #[test]
    fn folder_paths_include_ancestors_and_dedupe() {
        let entries = vec![
            "Data/Sub/file2.esp".to_string(),
            "Data/Sub/file10.esp".to_string(),
            "Data/other.esp".to_string(),
            "root.esp".to_string(),
        ];
        assert_eq!(
            folder_paths(&entries),
            vec!["Data".to_string(), "Data/Sub".to_string()]
        );
    }

    #[test]
    fn render_tree_indents_by_depth() {
        let folders = vec![
            "Data".to_string(),
            "Data/Sub".to_string(),
            "Shared".to_string(),
        ];
        assert_eq!(
            render_tree(&folders),
            vec![
                "Data".to_string(),
                "  Sub".to_string(),
                "Shared".to_string()
            ]
        );
    }

    #[test]
    fn render_tree_sanitizes_control_characters() {
        let folders = vec!["\x1b[31mData".to_string()];
        assert_eq!(render_tree(&folders), vec!["[31mData".to_string()]);
    }

    #[test]
    fn conflict_line_lists_providers_and_winner() {
        use crate::lockfile::{Conflict, LOCK_VERSION, LockFile};

        let mut project = empty_project(PathBuf::from("/tmp"));
        project.lock = Some(LockFile {
            version: LOCK_VERSION,
            generated_at: 0,
            game: "g".into(),
            manifest_digest: None,
            target: None,
            collections: Vec::new(),
            mods: Vec::new(),
            conflicts: vec![Conflict {
                path: "Data/x.esp".into(),
                mods: vec![1, 2],
                winner: 2,
            }],
        });
        let conflict = &project.lock.as_ref().unwrap().conflicts[0];
        // The path is styled for a terminal, so build the expectation through
        // the same helper to stay independent of whether stdout is a TTY.
        let expected = format!(
            "{}  (mod 1, mod 2; winner: mod 2)",
            util::style_path_separators("Data/x.esp")
        );
        assert_eq!(
            conflict_line(&project, conflict).as_deref(),
            Some(expected.as_str())
        );
    }

    #[test]
    fn conflict_line_ignores_a_self_conflict() {
        use crate::lockfile::Conflict;

        let project = empty_project(PathBuf::from("/tmp"));
        let conflict = Conflict {
            path: "Data/x.esp".into(),
            mods: vec![7, 7],
            winner: 7,
        };
        assert_eq!(conflict_line(&project, &conflict), None);
    }

    #[test]
    fn render_file_tree_nests_and_sorts_naturally() {
        let entries = vec![
            "Data/file10.esp".to_string(),
            "Data/file2.esp".to_string(),
            "Data/Sub/a.esp".to_string(),
            "readme.md".to_string(),
        ];
        let expected = "Data\n├── file2.esp\n├── file10.esp\n└── Sub\n    └── a.esp\nreadme.md\n";
        assert_eq!(render_file_tree(&entries), expected);
    }
}
