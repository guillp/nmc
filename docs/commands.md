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
nmc init [DIR] [--game GAME] [--name NAME] [--target PATH]
```

`DIR` defaults to the project path.
If `--game` is omitted, nmc prompts for a game domain.
`--name` defaults to the directory name, falling back to `modpack`.
By default, extraction writes to `mods/` inside the project for manual copying.
Set `--target` to a game-specific mod folder only when you want nmc to extract directly into it.
`--force` replaces an existing manifest, invalidates its stale lock, and keeps downloaded archives.
Without `--force`, initialization refuses to replace either an existing manifest or lockfile, including in lock-only checkouts.
Initialization uses backups so a failed overwrite can restore the previous manifest and lock.

### Add with Precise File Selections

```sh
nmc add 1234 --file 42 --file 43
nmc add 5678 --file 99,100
nmc add abc123 --optional
```

`--file` accepts repeated IDs or a comma-separated list.
Explicit file selections stay pinned.
A direct mod added without a file selection remains unpinned so `nmc update` can advance its default file.
Re-adding a direct mod adds new unique file IDs to its existing pins; it does not replace them.
See [Pinned and Unpinned Mods](guides/maintenance.md#pinned-and-unpinned-mods) for selection and replacement rules.
Pass `--download` to fetch all required archives after updating the manifest.
If the change made an existing lock stale, `add --download` regenerates that lock before fetching.

### Accepted Mod and Collection Targets

Numeric mod IDs are the IDs shown in NexusMods mod URLs.
For example, the ID in `https://www.nexusmods.com/baldursgate3/mods/1234` is `1234`.

| Input form           | Example                                                                   | Behavior                                                                  |
| -------------------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| Mod URL              | `nmc add https://www.nexusmods.com/baldursgate3/mods/1234`                | Reads the game and mod ID from the URL.                                   |
| Mod URL with file ID | `nmc add 'https://www.nexusmods.com/baldursgate3/mods/1234?file_id=42'`   | Pins file 42 in addition to other `--file` values.                        |
| Collection URL       | `nmc add https://www.nexusmods.com/games/baldursgate3/collections/abc123` | Accepts both `/games/GAME/collections/SLUG` and `/GAME/collections/SLUG`. |
| NXM mod link         | `nmc add 'nxm://baldursgate3/mods/1234/files/42'`                         | Reads the game, mod ID, and optional file ID from the link.               |
| Numeric mod ID       | `nmc add 1234`                                                            | Uses the project's game.                                                  |
| Collection slug      | `nmc add abc123`                                                          | Uses the project's game.                                                  |

Web URLs must use HTTPS on `nexusmods.com` or one of its subdomains.
NXM links are supported for mods only.
A game derived from a URL or NXM link must match the project's game.
`--file` applies only to mods, not collections, and duplicate file IDs are de-duplicated.

### Inspect Project Details

| Mode                  | Behavior                                                                                        |
| --------------------- | ----------------------------------------------------------------------------------------------- |
| `nmc show`            | Shows project metadata, collections, and mods in load order using local manifest and lock data. |
| `nmc show --optional` | Adds each mod's optional files, including category, file ID, and size.                          |
| `nmc show --files`    | Adds every file for each mod with the same details.                                             |
| `nmc show --json`     | Prints the manifest as pretty JSON without checking lock freshness.                             |

The default display includes the project name, game, and target; collection revisions; and each mod's position, ID,
known version, direct flag, and collection labels.
Human-readable `show` output downloads missing archives first; pass `--offline` to skip this automatic download.
`show --json` always reads only the manifest and never downloads archives.
The file modes fetch current file metadata through the NexusMods client and use the metadata cache
unless `--refresh` is set.
They require a current lock when one exists.
`--json` reads only the manifest and conflicts with `--optional` and `--files`.

## Resolution Commands

| Command    | Purpose                                               | Example                  |
| ---------- | ----------------------------------------------------- | ------------------------ |
| `download` | Fetch every required archive, smallest first.         | `nmc download --force`   |
| `lock`     | Resolve and write versions, checksums, and conflicts. | `nmc lock --no-download` |
| `extract`  | Verify and extract archives in load order.            | `nmc extract --clean`    |
| `update`   | Refresh collections and mod file selections.          | `nmc update --check`     |

`download` uses the lock when present, so lock-only checkouts work without a manifest.
After fetching, it records available archive paths and BLAKE3 checksums back into that lock,
completing a lock created with `lock --no-download`.
A fully cached project with a current lock needs neither credentials nor network access.
Without a lock, `download` resolves the manifest but does not write one.
Pass `--relock` to regenerate a lock that no longer matches the manifest before fetching.
`lock --no-download` records expected archive paths but warns that conflict information may be incomplete.

`update --check` uses locked file IDs for mod comparisons when a lock is present,
and any existing lock must match the manifest.
Without a lock, it can report collection revisions but cannot compare mod file changes.
It reports changes without rewriting either project file.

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

## Command Option Aliases

| Command                               | Short options                                                                             |
| ------------------------------------- | ----------------------------------------------------------------------------------------- |
| `init`                                | `-g`/`--game`, `-n`/`--name`, `-t`/`--target`, `-f`/`--force`                             |
| `add`                                 | `-f`/`--file`, `-o`/`--optional`                                                          |
| `clean`                               | `-n`/`--dry-run`                                                                          |
| `show`                                | `-o`/`--optional`, `-f`/`--files`, `-j`/`--json`                                          |
| `files`                               | `-a`/`--all`, `-d`/`--folders`, `-t`/`--tree`, `-x`/`--conflicts`                         |
| `files config`                        | `-f`/`--file`, `-s`/`--strip-levels`, `-l`/`--add-level`, `-i`/`--ignore`, `-c`/`--clear` |
| `order`                               | `-c`/`--clear`                                                                            |
| `update`                              | `-c`/`--check`                                                                            |
| `download`                            | `-f`/`--force`                                                                            |
| `lock`                                | `-n`/`--no-download`                                                                      |
| `extract`                             | `-t`/`--target`, `-c`/`--clean`; `--no-verify` has no short alias                         |
| `config set-key`, `config set-cookie` | `-n`/`--no-check`                                                                         |

`remove`, `reset`, and `completions` have no command-specific short options.
`add --download`, `show --offline`, and `download --relock` are long-only options.
Global short options are listed below.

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
