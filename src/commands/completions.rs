//! Shell completion script generation.

use clap::CommandFactory;
use clap_complete::{Generator, Shell};

use crate::cli::Cli;
use crate::error::Result;

/// Write a completion script for `shell` to standard output.
pub fn run(shell: Shell) -> Result<()> {
    let mut command = Cli::command();
    let bin_name = command.get_name().to_owned();
    command.set_bin_name(bin_name);
    command.build();

    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    shell.try_generate(&command, &mut output)?;
    Ok(())
}
