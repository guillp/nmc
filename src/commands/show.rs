//! `nmc show` — display the current project contents.
//!
//! Human-readable output downloads missing archives first unless `--offline`
//! is passed. JSON output always reads only the manifest.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use crate::cli::ShowArgs;
use crate::commands::{download, nexus_client};
use crate::nexus::url;
use crate::project::Project;
use crate::util;

#[allow(clippy::too_many_lines)]
pub fn run(args: &ShowArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;

    if args.json {
        let json = serde_json::to_string_pretty(&project.manifest)?;
        return util::page(&format!("{json}\n"));
    }

    if !args.offline {
        download::ensure_downloaded(project_path, false)?;
        project = Project::load_at(project_path)?;
    }

    // Locked versions are shown below; never present them as current when the
    // manifest has changed. JSON output above reads only the manifest.
    project.ensure_lock_current()?;

    let game = project.manifest.project.game.clone();
    let mut out = String::new();

    let _ = writeln!(
        out,
        "Project: {}",
        util::sanitize(&project.manifest.project.name)
    );
    let _ = writeln!(out, "Game:    {}", util::sanitize(&game));
    let _ = writeln!(
        out,
        "Target:  {}",
        util::sanitize(&util::display_path(&project.root, &project.target_dir()))
    );

    if !project.manifest.collections.is_empty() {
        let _ = writeln!(out, "\nCollections:");
        for collection in &project.manifest.collections {
            let suffix = collection
                .name
                .as_deref()
                .map(|name| format!(" — {}", util::sanitize(name)))
                .unwrap_or_default();
            let slug = util::hyperlink(
                &collection.slug,
                &url::collection_page(&game, &collection.slug),
            );
            let _ = writeln!(out, "  {slug} (revision {}){suffix}", collection.revision);
        }
    }

    let _ = writeln!(
        out,
        "\nMods (load order, {} total):",
        project.manifest.mods.len()
    );
    if project.manifest.mods.is_empty() {
        let _ = writeln!(out, "  (none)");
        return util::page(&out);
    }

    let client = if args.optional || args.files {
        Some(nexus_client()?)
    } else {
        None
    };

    // Display collections by name where known, falling back to the slug.
    let collection_label = |slug: &str| -> String {
        project
            .manifest
            .find_collection(slug)
            .and_then(|collection| collection.name.clone())
            .unwrap_or_else(|| slug.to_string())
    };

    for (index, entry) in project.manifest.mods.iter().enumerate() {
        let version = project
            .lock
            .as_ref()
            .and_then(|lock| lock.find_mod(entry.id))
            .and_then(|locked| locked.version.clone())
            .or_else(|| entry.version.clone());

        let name = entry
            .name
            .clone()
            .unwrap_or_else(|| format!("mod {}", entry.id));
        let name = util::hyperlink(&name, &url::mod_page(&game, entry.id));
        let mut line = format!("  {:>3}. {} [{}]", index + 1, name, entry.id);
        if let Some(version) = version {
            let _ = write!(line, " v{}", util::sanitize(&version));
        }
        if entry.direct {
            line.push_str(" (direct)");
        }
        if !entry.collections.is_empty() {
            let names: Vec<String> = entry
                .collections
                .iter()
                .map(|slug| {
                    util::hyperlink(&collection_label(slug), &url::collection_page(&game, slug))
                })
                .collect();
            let _ = write!(line, " (from {})", names.join(", "));
        }
        let _ = writeln!(out, "{line}");

        if let Some(client) = &client {
            let files = client
                .mod_files(&project.manifest.project.game, entry.id)?
                .files;
            for file in &files {
                let show = if args.files { true } else { file.is_optional() };
                if !show {
                    continue;
                }
                let category = util::sanitize(file.category_name.as_deref().unwrap_or("?"));
                let size = file.size.map_or_else(|| "?".to_string(), util::human_size);
                let _ = writeln!(
                    out,
                    "        - [{category}] {} (file_id {}, {size})",
                    util::sanitize(&file.name),
                    file.file_id
                );
            }
        }
    }
    util::page(&out)
}
