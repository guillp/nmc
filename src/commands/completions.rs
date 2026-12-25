//! Shell completion script generation.

use anyhow::Context as _;
use clap::CommandFactory as _;
use clap_complete::Shell;
use clap_complete::env::Shells;

use crate::cli::Cli;
use crate::error::Result;

/// Write a completion script for `shell` to standard output.
pub fn run(shell: Shell) -> Result<()> {
    let shell_name = shell.to_string();
    let shells = Shells::builtins();
    let env_completer = shells
        .completer(&shell_name)
        .with_context(|| format!("unsupported shell `{shell_name}`"))?;
    let mut command = Cli::command();
    let bin_name = command.get_name().to_owned();
    command.set_bin_name(bin_name.clone());
    command.build();
    let completer = std::env::current_exe().unwrap_or_else(|_| bin_name.clone().into());
    let completer = completer.to_string_lossy();

    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    env_completer.write_registration(
        "COMPLETE",
        &bin_name,
        &bin_name,
        completer.as_ref(),
        &mut output,
    )?;
    Ok(())
}
