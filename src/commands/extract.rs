//! `nmc extract` — extract downloaded archives into the target directory.

use std::path::Path;

use anyhow::{Result, anyhow, bail};

use crate::archive;
use crate::cli::ExtractArgs;
use crate::progress::Collecting;
use crate::project::Project;
use crate::util;

pub fn run(args: ExtractArgs, project_path: &Path) -> Result<()> {
    let project = Project::load_at(project_path)?;
    let lock = project
        .lock
        .as_ref()
        .ok_or_else(|| anyhow!("no lock file found; run `nmc lock` first"))?;

    let target = match &args.target {
        Some(target) => util::resolve_path(&project.root, target),
        None => project.target_dir(),
    };

    if args.clean && target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::create_dir_all(&target)?;

    let total: u64 = lock.mods.iter().map(|m| m.files.len() as u64).sum();
    let progress = Collecting::new("Extracting archives", total);

    // Mods are extracted in load order, so later mods overwrite earlier ones.
    let mut extracted = 0;
    for locked_mod in &lock.mods {
        for file in &locked_mod.files {
            let Some(archive_rel) = &file.archive else {
                bail!(
                    "mod {} file {} has no downloaded archive; run `nmc download`",
                    locked_mod.id,
                    file.file_id
                );
            };
            let path = project.root.join(archive_rel);
            if !path.exists() {
                bail!("archive {} is missing; run `nmc download`", path.display());
            }
            progress.tick(&file.file_name);
            let options = project.manifest.effective_file_options(file.file_id);
            archive::extract(&path, &target, &options)?;
            extracted += 1;
        }
    }
    progress.finish();

    println!("Extracted {extracted} archive(s) into {}", target.display());
    Ok(())
}
