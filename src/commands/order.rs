//! `nmc order` — change the load order of a mod.

use std::path::Path;

use anyhow::{Result, anyhow};

use crate::cli::{OrderArgs, Position};
use crate::project::Project;

pub fn run(args: OrderArgs, project_path: &Path) -> Result<()> {
    let mut project = Project::load_at(project_path)?;
    if args.mod_id == args.other_mod_id {
        return Ok(());
    }

    let mods = &mut project.manifest.mods;
    let from = mods
        .iter()
        .position(|entry| entry.id == args.mod_id)
        .ok_or_else(|| anyhow!("mod {} is not part of this project", args.mod_id))?;
    let entry = mods.remove(from);
    let to = mods
        .iter()
        .position(|entry| entry.id == args.other_mod_id)
        .ok_or_else(|| anyhow!("mod {} is not part of this project", args.other_mod_id))?;
    let insert_at = match args.position {
        Position::Before => to,
        Position::After => to + 1,
    };
    mods.insert(insert_at, entry);

    project.save_manifest()?;
    let relation = match args.position {
        Position::Before => "before",
        Position::After => "after",
    };
    println!(
        "Moved mod {} {relation} mod {}",
        args.mod_id, args.other_mod_id
    );
    Ok(())
}
