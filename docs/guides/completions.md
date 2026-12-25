---
icon: lucide/sparkles
---

# Shell Completions

nmc generates dynamic completions for Bash, Elvish, Fish, PowerShell, and Zsh.
The generated script calls back into the current nmc executable while you type.

## Install a Completion Script

=== "Bash"

    ```sh
    mkdir -p ~/.local/share/bash-completion/completions
    nmc completions bash > ~/.local/share/bash-completion/completions/nmc
    ```

    Restart Bash or source the generated file in your shell configuration.

=== "Zsh"

    ```sh
    nmc completions zsh > "${fpath[1]}/_nmc"
    ```

    Restart Zsh or reload your completion system.

=== "Fish"

    ```sh
    mkdir -p ~/.config/fish/completions
    nmc completions fish > ~/.config/fish/completions/nmc.fish
    ```

    Restart Fish or source the generated file.

=== "PowerShell"

    Add this line to your `$PROFILE`:

    ```powershell
    nmc completions powershell | Out-String | Invoke-Expression
    ```

=== "Elvish"

    Save `nmc completions elvish` in your module search path and load it from `rc.elv`.

## Project-Aware Candidates

Completions read the nearest manifest or lockfile and can suggest:

- Mod IDs for `files`, `files config`, and `order`.
- Mod IDs and collection slugs for `add` and `remove`.
- File IDs for `files config --file`.
- Game domains for `init --game`.

Project values work offline and include lock-only checkouts.
Candidate help uses mod, collection, and file names when available.

Use a project outside the current directory with the same global option as the CLI,
then press Tab to request candidates:

```sh
nmc -C ~/modpacks/my-modpack remove
nmc --project ~/modpacks/my-modpack files config
```

`-C PATH`, `--project PATH`, and `--project=PATH` are recognized during completion.

## Online Game Domains

`init --game` can complete domains from the authenticated NexusMods game catalog.
Configure an API key first:

```sh
nmc config set-key
```

A successful catalog result is cached on disk.
Later completions can reuse that result offline.
The current project's game is always included as a fallback, even without credentials or a cached catalog.

!!! note "Authentication and timeouts"

    The game catalog requires an API key.
    Online completion uses a short timeout so a slow connection does not hold up your shell;
    cached and current-project candidates remain available when the request fails.

## Refresh After Upgrading

Regenerate and re-source the script after upgrading or moving the nmc binary.
The registration records the executable's absolute path so completions continue to work after you change directories.

```sh
nmc completions bash > ~/.local/share/bash-completion/completions/nmc
source ~/.local/share/bash-completion/completions/nmc
```

## Troubleshoot Empty Completions

1. Confirm you are inside a project or pass `-C/--project`.
2. Check that `nmc.toml` or `nmc.lock` contains the expected mods and files.
3. For online game domains, run `nmc config check` and confirm an API key is set.
4. Regenerate the script if you upgraded or moved the executable.
5. Run the underlying command with `--verbose` to diagnose project discovery.
