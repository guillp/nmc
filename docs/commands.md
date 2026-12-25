---
icon: lucide/terminal-square
---

# Commands

Every command accepts the global options below.
Run `nmc <command> --help` for the complete, version-specific option list.

## Project Commands

| Command  | Purpose                                                       | Example                        |
| -------- | ------------------------------------------------------------- | ------------------------------ |
| `init`   | Create `nmc.toml` and the local cache.                        | `nmc init --game baldursgate3` |
| `add`    | Add a mod or public collection.                               | `nmc add 1234 --file 42`       |
| `remove` | Remove a mod ID or collection slug.                           | `nmc remove abc123`            |
| `reset`  | Clear mods, collections, options, and target; keep downloads. | `nmc reset`                    |
| `show`   | Display the current load order or manifest JSON.              | `nmc show --files`             |

### Initialize a Project

```sh
nmc init [DIR] --game GAME --name NAME --target PATH
```

`DIR` defaults to the project path.
`--force` replaces an existing project and invalidates its stale lock.
Initialization uses backups so a failed overwrite can restore the previous manifest and lock.

### Add with Precise File Selections

```sh
nmc add 1234 --file 42 --file 43
nmc add 5678 --file-ids 99,100
nmc add abc123 --optional
```

Explicit file selections stay pinned.
A direct mod added without a file selection remains unpinned so `nmc update` can advance its default file.

## Resolution Commands

| Command    | Purpose                                               | Example                  |
| ---------- | ----------------------------------------------------- | ------------------------ |
| `download` | Fetch every required archive, smallest first.         | `nmc download --force`   |
| `lock`     | Resolve and write versions, checksums, and conflicts. | `nmc lock --no-download` |
| `extract`  | Verify and extract archives in load order.            | `nmc extract --clean`    |
| `update`   | Refresh collections and mod file selections.          | `nmc update --check`     |

`download` uses the lock when present, so lock-only checkouts work without a manifest.
`lock --no-download` records expected archive paths but warns that conflict information may be incomplete.

`extract` merges with an existing target by default.
`--clean` replaces it, `--target` overrides the configured directory,
and `--no-verify` explicitly bypasses checksum verification.

## Inspection Commands

| Command | Purpose                                     | Example                     |
| ------- | ------------------------------------------- | --------------------------- |
| `files` | List archive paths or configure extraction. | `nmc files 1234 --tree`     |
| `order` | Move a mod before or after another mod.     | `nmc order 1234 after 5678` |
| `clean` | Remove cached archives no longer needed.    | `nmc clean --dry-run`       |

Useful file listings:

```sh
nmc files 1234
nmc files 1234 --folders
nmc files 1234 --tree
nmc files --all
nmc files --conflicts
```

Configure one archive with the `files config` subcommand:

```sh
nmc files config 1234 --file 42 --strip-levels 1
nmc files config 1234 --file 42 --add-level Data
nmc files config 1234 --file 42 --ignore 'docs/*'
nmc files config 1234 --file 42 --clear
```

The first ID is the **mod ID**; `--file` selects the **file ID**.
The file option is required when the mod has several possible archives.

Return a manually positioned mod to collection-managed ordering:

```sh
nmc order 1234 --clear
```

## Setup Commands

| Command       | Purpose                                     | Example                |
| ------------- | ------------------------------------------- | ---------------------- |
| `config`      | Store, inspect, and validate credentials.   | `nmc config check`     |
| `completions` | Generate a dynamic shell completion script. | `nmc completions bash` |

Credential subcommands are `set-key`, `set-cookie`, `show`, `check`, and `path`.
Supported completion shells are Bash, Elvish, Fish, PowerShell, and Zsh.

## Global Options

| Option                 | Effect                                                            |
| ---------------------- | ----------------------------------------------------------------- |
| `-C, --project <PATH>` | Select a project instead of searching from the current directory. |
| `-v, --verbose`        | Print HTTP requests and diagnostic details to stderr.             |
| `-p, --no-progress`    | Disable progress bars and show per-file download details.         |
| `-L, --no-links`       | Disable clickable terminal hyperlinks.                            |
| `-P, --no-pager`       | Disable paging for `show` and `files`.                            |
| `-r, --refresh`        | Ignore cached metadata and fetch fresh API results.               |
| `-h, --help`           | Print command help.                                               |
| `-V, --version`        | Print the nmc version.                                            |

!!! tip "Scripting and CI"

    Redirected output stays plain without terminal hyperlinks or status symbols.
    Add `--no-progress` and `--no-pager` for predictable logs.
