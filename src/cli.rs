//! Command-line interface definition.

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::ArgValueCompleter;
use std::path::PathBuf;

use crate::commands;
use crate::completion;
use crate::error::Result;

#[derive(Parser, Debug)]
#[allow(clippy::struct_excessive_bools)]
#[command(
    name = "nmc",
    version,
    about = "Manage NexusMods mods and collections like a package manager",
    propagate_version = true
)]
pub struct Cli {
    /// Path to the project directory (defaults to the current directory)
    #[arg(
        short = 'C',
        long = "project",
        global = true,
        default_value = ".",
        value_name = "PATH"
    )]
    pub project: PathBuf,

    /// Print more details about what nmc is doing
    #[arg(short = 'v', long, global = true)]
    pub verbose: bool,

    /// Do not show download progress bars
    #[arg(short = 'p', long, global = true)]
    pub no_progress: bool,

    /// Do not render clickable hyperlinks in the output
    #[arg(short = 'L', long, global = true)]
    pub no_links: bool,

    /// Do not page long output
    #[arg(short = 'P', long, global = true)]
    pub no_pager: bool,

    /// Ignore cached mod metadata and re-fetch it from the API
    #[arg(short = 'r', long, global = true)]
    pub refresh: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Initialize a new nmc project in the current directory
    Init(InitArgs),
    /// Add a mod or a public collection (mandatory mods only by default)
    Add(AddArgs),
    /// Remove a mod or a collection
    Remove(RemoveArgs),
    /// Remove every mod and collection from the project (downloaded files are kept)
    Reset,
    /// Remove cached downloads that no longer match the project
    Clean(CleanArgs),
    /// Show the current list of mods
    Show(ShowArgs),
    /// List files in a mod's archives or configure extraction
    Files(FilesArgs),
    /// Change the load order of a mod
    Order(OrderArgs),
    /// Check for and apply updates to mods and collections
    Update(UpdateArgs),
    /// Download all files required by the project
    Download(DownloadArgs),
    /// Resolve the project and write a lock file
    Lock(LockArgs),
    /// Extract downloaded archives into the target directory
    Extract(ExtractArgs),
    /// Manage nmc configuration (API key, ...)
    Config(ConfigArgs),
    /// Generate a shell completion script
    Completions(CompletionsArgs),
}

#[derive(Args, Debug)]
#[allow(clippy::doc_markdown)]
pub struct InitArgs {
    /// Directory to initialize (defaults to the project path)
    #[arg(value_name = "PATH")]
    pub path: Option<PathBuf>,
    /// NexusMods game domain (e.g. baldursgate3)
    #[arg(short = 'g', long, add = ArgValueCompleter::new(completion::complete_games))]
    pub game: Option<String>,
    /// Project name (defaults to the directory name)
    #[arg(short = 'n', long)]
    pub name: Option<String>,
    /// Directory to extract mods into (defaults to ./mods)
    #[arg(short = 't', long)]
    pub target: Option<String>,
    /// Overwrite an existing nmc.toml
    #[arg(short = 'f', long)]
    pub force: bool,
}

#[derive(Args, Debug)]
pub struct AddArgs {
    /// URL or id of a mod, or slug/URL of a collection
    #[arg(add = ArgValueCompleter::new(completion::complete_targets))]
    pub target: String,
    /// Pin specific file ids (mods only); repeatable or comma-separated
    #[arg(short = 'f', long, value_delimiter = ',', value_name = "IDS")]
    pub file: Vec<u64>,
    /// Also add the optional mods of a collection
    #[arg(short = 'o', long)]
    pub optional: bool,
    /// Download required archives after updating the manifest
    #[arg(long)]
    pub download: bool,
}

#[derive(Args, Debug)]
pub struct RemoveArgs {
    /// Mod id (numeric) or collection slug
    #[arg(add = ArgValueCompleter::new(completion::complete_targets))]
    pub target: String,
}

#[derive(Args, Debug)]
pub struct CleanArgs {
    /// List what would be removed without deleting anything
    #[arg(short = 'n', long)]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct ShowArgs {
    /// Show the optional files of each mod
    #[arg(short = 'o', long)]
    pub optional: bool,
    /// Show all files of each mod
    #[arg(short = 'f', long)]
    pub files: bool,
    /// Output the manifest as JSON
    #[arg(short = 'j', long, conflicts_with_all = ["files", "optional"])]
    pub json: bool,
    /// Do not automatically download missing archives (JSON is always read-only)
    #[arg(long)]
    pub offline: bool,
}

#[derive(Args, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct FilesArgs {
    #[command(subcommand)]
    pub command: Option<FilesCommand>,
    /// Mod id (required unless --all or --conflicts is given)
    #[arg(add = ArgValueCompleter::new(completion::complete_mods))]
    pub mod_id: Option<u64>,
    /// List the files of every mod, naturally sorted, with the mod id next to each file
    #[arg(short = 'a', long)]
    pub all: bool,
    /// Show only the folder hierarchy, not the individual files
    #[arg(short = 'd', long)]
    pub folders: bool,
    /// Show the files as a tree (folders and files together)
    #[arg(short = 't', long, conflicts_with_all = ["all", "folders", "conflicts"])]
    pub tree: bool,
    /// Show only the files that conflict between mods (implies --all)
    #[arg(short = 'x', long, conflicts_with_all = ["folders", "tree"])]
    pub conflicts: bool,
}

#[derive(Subcommand, Debug)]
pub enum FilesCommand {
    /// Configure how a mod's downloaded archive is extracted
    Config(FilesConfigArgs),
}

#[derive(Args, Debug)]
pub struct FilesConfigArgs {
    /// Mod id
    #[arg(add = ArgValueCompleter::new(completion::complete_mods))]
    pub mod_id: u64,
    /// File id to configure (required when the mod has several files)
    #[arg(short = 'f', long, add = ArgValueCompleter::new(completion::complete_files))]
    pub file: Option<u64>,
    /// Drop this many leading path components when extracting
    #[arg(short = 's', long, value_name = "N")]
    pub strip_levels: Option<u32>,
    /// Prepend this folder to every extracted path
    #[arg(short = 'l', long, value_name = "FOLDER")]
    pub add_level: Option<String>,
    /// Skip paths matching this glob when extracting (repeatable, cumulative)
    #[arg(short = 'i', long, value_name = "GLOB")]
    pub ignore: Vec<String>,
    /// Remove the extraction options for the file
    #[arg(
        short = 'c',
        long,
        conflicts_with_all = ["strip_levels", "add_level", "ignore"]
    )]
    pub clear: bool,
}

#[derive(Args, Debug)]
pub struct OrderArgs {
    /// The mod to move
    #[arg(add = ArgValueCompleter::new(completion::complete_mods))]
    pub mod_id: u64,
    /// Where to move it relative to the other mod
    #[arg(
        value_enum,
        required_unless_present = "clear",
        conflicts_with = "clear"
    )]
    pub position: Option<Position>,
    /// The reference mod
    #[arg(
        required_unless_present = "clear",
        conflicts_with = "clear",
        add = ArgValueCompleter::new(completion::complete_mods)
    )]
    pub other_mod_id: Option<u64>,
    /// Forget this mod's manual placement, letting collections order it again
    #[arg(short = 'c', long)]
    pub clear: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum Position {
    Before,
    After,
}

#[derive(Args, Debug)]
pub struct UpdateArgs {
    /// Only report available updates; do not rewrite the lock file
    #[arg(short = 'c', long)]
    pub check: bool,
}

#[derive(Args, Debug)]
pub struct DownloadArgs {
    /// Re-download files even if they are already cached
    #[arg(short = 'f', long)]
    pub force: bool,
    /// Regenerate a lock file that no longer matches the manifest before downloading
    #[arg(long)]
    pub relock: bool,
}

#[derive(Args, Debug)]
pub struct LockArgs {
    /// Do not download missing archives (conflict information will be incomplete)
    #[arg(short = 'n', long)]
    pub no_download: bool,
}

#[derive(Args, Debug)]
pub struct ExtractArgs {
    /// Target directory (overrides the project target)
    #[arg(short = 't', long)]
    pub target: Option<String>,
    /// Remove the target directory before extracting
    #[arg(short = 'c', long)]
    pub clean: bool,
    /// Skip verifying archive checksums against the lock file
    #[arg(long)]
    pub no_verify: bool,
}

#[derive(Args, Debug)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Subcommand, Debug)]
#[allow(clippy::doc_markdown)]
pub enum ConfigCommand {
    /// Store a NexusMods API key in the global config
    SetKey {
        /// Your personal API key (omit to read it from stdin)
        key: Option<String>,
        /// Save the key without validating it against the NexusMods API
        #[arg(short = 'n', long)]
        no_check: bool,
    },
    /// Store the www.nexusmods.com session cookie used for non-premium downloads
    SetCookie {
        /// The whole cookie string (e.g. `nexusmods_session=…; cf_clearance=…`); omit to read it from stdin
        cookie: Option<String>,
        /// Save the cookie without verifying it against www.nexusmods.com
        #[arg(short = 'n', long)]
        no_check: bool,
    },
    /// Show the configured API key (masked)
    Show,
    /// Validate the configured API key against the NexusMods API
    Check,
    /// Print the path of the global config file
    Path,
}

#[derive(Args, Debug)]
pub struct CompletionsArgs {
    /// Shell to generate completions for
    #[arg(value_enum)]
    pub shell: clap_complete::Shell,
}

pub fn run() -> Result<()> {
    clap_complete::CompleteEnv::with_factory(Cli::command).complete();
    let cli = Cli::parse();
    crate::verbose::set(cli.verbose);
    crate::progress::set_enabled(!cli.no_progress);
    crate::util::set_links_enabled(!cli.no_links);
    crate::util::set_pager_enabled(!cli.no_pager);
    commands::set_refresh(cli.refresh);
    commands::run(cli)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn parsed_file_ids(args: &[&str]) -> Vec<u64> {
        let cli = Cli::try_parse_from(args).unwrap();
        match cli.command {
            Command::Add(args) => args.file,
            _ => unreachable!("expected the add command"),
        }
    }

    #[test]
    fn file_accepts_repeated_and_comma_separated_ids() {
        let cases: &[&[&str]] = &[
            &["nmc", "add", "1234", "--file", "42", "--file", "43"],
            &["nmc", "add", "1234", "--file", "42,43"],
            &["nmc", "add", "1234", "-f", "42", "-f", "43"],
            &["nmc", "add", "1234", "-f", "42,43"],
        ];

        for args in cases {
            assert_eq!(parsed_file_ids(args), [42, 43], "{args:?}");
        }
    }

    #[test]
    fn redundant_file_options_are_removed() {
        assert!(Cli::try_parse_from(["nmc", "add", "1234", "--file-ids", "42,43"]).is_err());
        assert!(Cli::try_parse_from(["nmc", "add", "1234", "-F", "42,43"]).is_err());
    }
}
