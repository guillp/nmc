mod archive;
mod cache;
mod cli;
mod commands;
mod completion;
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
    // Size the hashing thread pool up front: half the cores, so a long run
    // leaves the machine responsive.
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(util::worker_count())
        .build_global();

    if let Err(err) = cli::run() {
        util::print_error(&format!("{err:#}"));
        std::process::exit(1);
    }
}
