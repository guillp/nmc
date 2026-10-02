//! `nmc init` — create a new project.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::cli::InitArgs;
use crate::manifest::{Manifest, ProjectInfo};
use crate::project::Project;
use crate::util;

pub fn run(args: InitArgs, project_path: &Path) -> Result<()> {
    let dir = args.path.unwrap_or_else(|| project_path.to_path_buf());
    let root = std::path::absolute(&dir)?;
    std::fs::create_dir_all(&root)
        .with_context(|| format!("failed to create {}", root.display()))?;
    let manifest_path = root.join(Project::MANIFEST);
    if manifest_path.exists() && !args.force {
        bail!(
            "{} already exists (use --force to overwrite)",
            manifest_path.display()
        );
    }

    let name = args.name.unwrap_or_else(|| {
        root.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "modpack".to_string())
    });

    let game = match args.game {
        Some(game) => game,
        None => {
            let answer = util::prompt("NexusMods game domain (e.g. baldursgate3): ")?;
            if answer.is_empty() {
                bail!("a game domain is required");
            }
            answer
        }
    };

    let manifest = Manifest {
        project: ProjectInfo {
            name,
            game,
            target: args.target,
            excluded_mods: Vec::new(),
            ignore_files: Vec::new(),
        },
        collections: Vec::new(),
        mods: Vec::new(),
        files: std::collections::BTreeMap::new(),
    };
    let project = Project {
        root,
        manifest,
        lock: None,
    };
    project.save_manifest()?;

    // Keep downloaded archives out of version control.
    let cache = project.cache_dir();
    std::fs::create_dir_all(&cache)?;
    let ignore = cache.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, "*\n")?;
    }

    println!(
        "Initialized nmc project `{}` for game `{}`",
        project.manifest.project.name, project.manifest.project.game
    );
    println!("  manifest: {}", project.manifest_path().display());
    println!("  target:   {}", project.target_dir().display());
    Ok(())
}
