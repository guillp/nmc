mod archive;
mod cli;
mod commands;
mod config;
mod conflict;
mod error;
mod lockfile;
mod manifest;
mod nexus;
mod progress;
mod project;
mod resolve;
mod util;
mod verbose;

fn main() {
    if let Err(err) = cli::run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}
