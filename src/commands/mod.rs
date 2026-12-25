//! Command implementations and dispatch.

pub mod add;
pub mod clean;
pub mod completions;
pub mod config_cmd;
pub mod download;
pub mod extract;
pub mod files;
pub mod init;
pub mod lock;
pub mod order;
pub mod remove;
pub mod reset;
pub mod show;
pub mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;

use crate::cli::{Cli, Command};
use crate::config::Config;
use crate::nexus::NexusClient;

/// How long cached mod metadata stays fresh.
const MOD_CACHE_TTL: Duration = Duration::from_hours(1);

static REFRESH: AtomicBool = AtomicBool::new(false);

/// Force fresh API calls (ignore the metadata cache) for this run.
pub fn set_refresh(refresh: bool) {
    REFRESH.store(refresh, Ordering::Relaxed);
}

pub fn run(cli: Cli) -> Result<()> {
    let project = cli.project;
    match cli.command {
        Command::Init(args) => init::run(args, &project),
        Command::Add(args) => add::run(&args, &project),
        Command::Remove(args) => remove::run(&args, &project),
        Command::Reset => reset::run(&project),
        Command::Clean(args) => clean::run(&args, &project),
        Command::Show(args) => show::run(&args, &project),
        Command::Files(args) => files::run(args, &project),
        Command::Order(args) => order::run(&args, &project),
        Command::Update(args) => update::run(&args, &project),
        Command::Download(args) => download::run(&args, &project),
        Command::Lock(args) => lock::run(&args, &project),
        Command::Extract(args) => extract::run(&args, &project),
        Command::Config(args) => config_cmd::run(args),
        Command::Completions(args) => completions::run(args.shell),
    }
}

/// Build a `NexusMods` client from the configured API key and session cookie
/// (both optional), with the on-disk metadata cache enabled.
pub fn nexus_client() -> Result<NexusClient> {
    build_client(REFRESH.load(Ordering::Relaxed))
}

/// Like [`nexus_client`], but ignoring cached metadata (used by `update`).
pub fn nexus_client_refreshed() -> Result<NexusClient> {
    build_client(true)
}

fn build_client(refresh: bool) -> Result<NexusClient> {
    let config = Config::load()?;
    let mut client = NexusClient::new(config.api_key(), config.cookies())?;
    if let Some(dir) = mod_cache_dir() {
        client = client.with_cache(dir, MOD_CACHE_TTL);
    }
    if refresh {
        client = client.refreshing();
    }
    Ok(client)
}

/// Where cached mod metadata lives (`~/.cache/nmc/mods`).
fn mod_cache_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join("nmc").join("mods"))
}
