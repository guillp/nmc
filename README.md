# nmc — NexusMods CLI

[![CI](https://github.com/guillp/nmc/actions/workflows/ci.yml/badge.svg)](https://github.com/guillp/nmc/actions/workflows/ci.yml)

`nmc` is a package manager for [NexusMods](https://www.nexusmods.com/) mods and collections.
You declare the mods you want in a small manifest, and `nmc` resolves versions, downloads archives,
records checksums, detects file conflicts,
and extracts everything into your game folder in a reproducible order.

It is deliberately similar to package managers like `uv`/`npm`, and uses the same concepts:

- a human-editable manifest (`nmc.toml`),
- a generated lock file (`nmc.lock`),
- and a local cache (`.nmc/`).

## Requirements

For `nmc` to be able to download files from NexusMods, you either need:

- A **NexusMods API key** (to find Account settings → _API Access_),
  which is better if you are **NexusMods Premium**, so you can download at high speed.
  Configure it using `nmc config set-key <your-api-key>`.
- Or a web session cookie for <https://www.nexusmods.com>, which allows slow speed downloads.
  To obtain it, once logged in, open your browser developer tools, go to the network tab,
  find any request to <https://www.nexusmods.com>, and copy the full "Cookie" value.
  Configure it using `nmc config set-cookie <your-full-cookie-string>`

All archive formats (`.zip`, `.7z`, `.rar`, …) are read by the pure-Rust `unarc-rs` crate —
no external `unrar`/`7z` binary is required.

## Install

Download a prebuilt binary from the [releases](https://github.com/guillp/nmc/releases)
(Linux x86_64/arm64, macOS, Windows — each with a SHA-256 `checksums.txt`):

```sh
curl -LO https://github.com/guillp/nmc/releases/latest/download/nmc-<version>-x86_64-unknown-linux-musl.tar.gz
curl -LO https://github.com/guillp/nmc/releases/latest/download/checksums.txt
sha256sum -c checksums.txt --ignore-missing
tar -xzf nmc-<version>-x86_64-unknown-linux-musl.tar.gz
```

Or build/install from source (also installs from crates.io once published):

```sh
cargo install --path .   # from a checkout
cargo install nmc       # from crates.io
```

### Releasing

Push a tag like `v0.2.0` to build binaries for all targets, publish a GitHub release
with checksums, and (for non-prerelease tags) publish the crate to crates.io.
Tags containing `-` (e.g. `v0.2.0-rc.1`) produce prereleases and skip crates.io.

## Development

Run the local checks with:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets
cargo test --locked --all-targets
```

[`Cargo.toml`](Cargo.toml) forbids unsafe code and denies Rust warnings, standard and pedantic
Clippy lints, and Cargo lints. Targeted allowances cover intentional design and framework
requirements. Duplicate transitive crate versions are allowed.

### Nexus Collection Integration Test and Benchmark

The `nexus_collection` integration test replays a recorded snapshot of
[Debug Tools](https://www.nexusmods.com/games/stardewvalley/collections/zbnrcj), a 17-mod Stardew
Valley collection with pinned files from 2021 through June 2024.
It uses synthetic archives capped at 1 MiB each, so it needs no Nexus credentials, network access,
or mod content.

```sh
cargo test --locked --test nexus_collection
cargo test --locked --release --test nexus_collection benchmark_locked_collection_workflow -- --ignored --nocapture
```

The second command runs five local benchmark iterations and reports cached-download,
conflict-listing, extraction, and total times.
Fixture creation is excluded from timings;
results are informational and are not a CI performance gate.
See [the fixture notes](tests/fixtures/zbnrcj/README.md) for recording and refresh details.
The release workflow appends each version to [PERFORMANCE.md](PERFORMANCE.md).
It attaches the accumulated history to each release.

## Configure

An API key is optional.
If you are a NexusMods Premium user, it enables high-speed downloads.
If you don't have one, you must obtain a web session cookie instead.

```sh
nmc config set-key <YOUR_API_KEY>   # validated, then stored in the user config directory
nmc config set-cookie <YOUR_SESSION_COOKIE>
nmc config check                    # validate the stored key and cookie
```

`set-key` validates the key against the API before saving it and refuses to store one
that is rejected; pass `--no-check` to save it anyway.
Omit the value to read the key or cookie from stdin (or a prompt), keeping it out of
shell history and the process list.
The key can also be supplied via the `NMC_API_KEY` or `NEXUS_API_KEY` environment variables,
which take precedence over the config file.

### Downloading Without Premium

The API only hands out download links to premium members.
If you are not premium, provide your <https://www.nexusmods.com> session cookie
and nmc will fall back to obtaining "slow" download links using the same method used by the Web UI.

```sh
nmc config set-cookie 'nexusmods_session=…; cf_clearance=…'
# or, per-shell:
export NEXUSMODS_COOKIES='nexusmods_session=…; cf_clearance=…'
nmc download
```

The environment variable takes precedence over the stored value.
The cookie is sent only to `https://www.nexusmods.com` for session verification and
applicable web download requests. Web downloads and every redirect must use HTTPS on
approved NexusMods or Nexus CDN hosts; cross-origin redirects strip the cookie, and it is
never sent to a CDN.

`nmc config set-cookie` verifies the cookie before saving it:
it loads the NexusMods homepage with the cookie and only stores it if you are signed in.
No project or premium membership is needed.
Pass `--no-check` to store it without verifying (e.g. when offline).

## Quick Start

```sh
# create a dedicated folder for your local mod pack
mkdir my-modpack
cd my-modpack
# initialize a mod pack
nmc init --game baldursgate3 --target "~/Games/BG3/Mods"
# add existing collections or mods from NexusMods
nmc add https://www.nexusmods.com/games/baldursgate3/collections/abc123
nmc add https://www.nexusmods.com/baldursgate3/mods/1234
# show the current mod list
nmc show
# download the mod files from NexusMods
nmc download
# list all files as they will be extracted
nmc files --all
# reorder mods as needed
nmc order 1234 after 5678
# create the lock file
nmc lock        # resolve + download + record checksums and conflicts
nmc extract     # extract into the target directory, in load order
```

Commands such as `init`, `add`, `download`, and `lock` print a contextual `Next:` hint
with a useful follow-up command.

## Commands

| Command                             | Description                                                                                                                                                                                                                                                                                                                                              |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `nmc init [dir]`                    | Create a project (`nmc.toml`) in `dir` (defaults to the current directory).                                                                                                                                                                                                                                                                              |
| `nmc add <url\|id>`                 | Add a mod or a public collection. Collections add their mandatory mods only; pass `--optional` to include optional mods.                                                                                                                                                                                                                                 |
| `nmc remove <id\|slug>`             | Remove a mod (numeric id) or a collection (slug).                                                                                                                                                                                                                                                                                                        |
| `nmc reset`                         | Remove every mod and collection, keeping only the project name and game. Downloaded files are kept.                                                                                                                                                                                                                                                      |
| `nmc clean`                         | Remove cached downloads that no longer match the project (`--dry-run` to preview).                                                                                                                                                                                                                                                                       |
| `nmc show`                          | Show the current mods in load order. Mod names and collection slugs are clickable (OSC 8 links to their NexusMods pages). `--optional`/`--files` list files, `--json` dumps the manifest.                                                                                                                                                                |
| `nmc files <id>`                    | List the files contained in a mod's downloaded archives. `--all` lists every mod, `--conflicts` lists only conflicting files, `--folders` shows only folders, `--tree` shows a tree.                                                                                                                                                              |
| `nmc files config <id>`             | Configure per-file extraction with `--strip-levels N`, `--add-level <folder>`, and `--ignore <glob>` (repeatable, cumulative); `--clear` removes the options.                                                                                                                                                                                      |
| `nmc order <id> before\|after <id>` | Change the load order of a mod. `nmc order <id> --clear` forgets a manual placement so collections order it again.                                                                                                                                                                                                                                       |
| `nmc update`                        | Move collections to their latest revision and refresh mods. `--check` only reports.                                                                                                                                                                                                                                                                      |
| `nmc download`                      | Download every archive the project needs, smallest files first; unresolved mods make the command fail.                                                                                                                                                                                                                                                   |
| `nmc lock`                          | Resolve the project and write `nmc.lock` (versions, files, checksums, conflicts).                                                                                                                                                                                                                                                                        |
| `nmc extract`                       | Extract downloaded archives into the target directory. Verifies archive checksums against the lock; pass `--no-verify` to skip that.                                                                                                                                                                                                                     |
| `nmc config`                        | Manage credentials (`set-key`, `set-cookie`, `show`, `check`, `path`).                                                                                                                                                                                                                                                                                   |
| `nmc completions <shell>`           | Generate a completion script for Bash, Elvish, Fish, PowerShell, or Zsh.                                                                                                                                                                                                                                                                                 |

Every command accepts `-C, --project <PATH>` to point at a project directory other than the current
one (defaults to `.`).
Discovery walks up from that path to the nearest directory containing `nmc.toml` or `nmc.lock`,
so a subdirectory works too. A nearer manifest or lock is never skipped in favour of an ancestor's.

### Shell Completions

Generate a completion script with `nmc completions <SHELL>`, where `SHELL` is `bash`, `elvish`,
`fish`, `powershell`, or `zsh`.
For example:

```sh
# Bash (create the destination directory if needed)
nmc completions bash > ~/.local/share/bash-completion/completions/nmc
# Zsh
nmc completions zsh > "${fpath[1]}/_nmc"
# Fish (create the destination directory if needed)
nmc completions fish > ~/.config/fish/completions/nmc.fish
```

- PowerShell: add `nmc completions powershell | Out-String | Invoke-Expression` to your `$PROFILE`.
- Elvish: save `nmc completions elvish` in your module search path and load it from `rc.elv`.

Completion scripts call back into `nmc` while you type. Mod ids, collection slugs, and file ids
come from the nearest project (including lock-only checkouts) and honor `-C/--project`; these
project values work offline. `nmc init --game` also completes game domains from the NexusMods
catalog when an API key is configured, with current-project and cached domains available offline.

Restart the shell or reload its configuration after installing a completion script. Regenerate
and re-source the script after upgrading or moving the `nmc` binary, since the registration calls
the executable and the dynamic completion interface can change between versions.

### Mod Order

Mods are extracted in load order, so the last one wins file conflicts.
The mods a collection contributes follow the order the collection defines;
`nmc add` and `nmc update` reproduce that order and keep it across revisions.
`nmc order` records a manual placement that collection updates then respect.
When a manual placement disagrees with a collection's order,
`nmc order` and the next collection sync warn about it,
and `nmc order <id> --clear` gives the mod back to collection-managed ordering.

Pass `-v, --verbose` to print the HTTP requests nmc makes and other diagnostics to stderr.
Downloads show a two-level progress view
(overall + current file); pass `--no-progress` to turn it off.

`nmc add` distinguishes new and updated entries and summarizes collection changes.
`nmc reset` confirms that cached downloads are kept, `nmc show` includes the total
mod count, and `nmc extract` reports the source mod count and whether the target
was created, merged, or replaced.

`nmc update` uses Unicode arrows on capable terminals and ASCII arrows otherwise;
`--check` prints a summary of available updates. `nmc clean` uses a consistent
`Nothing to clean.` message and sends cache-matching notes to stderr.

Mod and collection names in `nmc show` and `nmc files` are rendered as clickable terminal hyperlinks
(OSC 8) pointing at their NexusMods page.
They are emitted only when stdout is a terminal, so piped or redirected output stays plain;
pass `--no-links` to disable them entirely.

Successful status lines use `✓`, warnings use `⚠`, and errors use `✗` on capable
terminals. Piped output keeps plain text and the `warning:`/`error:` prefixes.
Paths inside the project are shown relative to the project root; external paths
remain absolute.

Mod metadata is cached on disk (in the user cache directory, e.g. `~/.cache/nmc/mods` on Linux) for an hour,
so resolving a large collection is fast on repeated runs.
Pass `--refresh` to ignore the cache and re-fetch; `nmc update` always refreshes.

`nmc show` and `nmc files` page their output through `$PAGER`
(default `less -R -F -X`) when stdout is a terminal; pass `--no-pager` to disable that.

## Files

- **`nmc.toml`** — the manifest.
  Records the game, the target directory, the included collections,
  and the flat ordered list of mods.
  Mods added directly are marked `direct`;
  mods pulled in by a collection list the collection in `collections`,
  and the file ids that collection pinned are recorded per mod under `collection_files`
  (so a collection update can prune exactly its own pins).
  A mod positioned by hand with `nmc order` is marked `ordered`,
  and each collection records its own mod order under `mod_order` so `nmc order` can warn
  when a manual placement disagrees with it.
  Mods you removed that a collection would otherwise re-add are listed under `excluded_mods` in the
  `[project]` table.
- **`nmc.lock`** — the resolved, reproducible state: exact mod versions,
  the archive files for each mod with their BLAKE3 checksums,
  and every file conflict with the mods involved and the winner.
  The JSON lock carries a `version` field, currently `1`; any other value is rejected.
  Locks also record a semantic manifest digest. When both files are present,
  lock-driven commands refuse a missing or mismatched digest; run `nmc lock` after
  editing the manifest or changing mods, order, or extraction options. Lock-only
  checkouts remain supported.
- **`.nmc/`** — local cache of downloaded archives (kept out of version control).
  Archives are named `<file_id>-<file_name>` so equal filenames from different
  file versions cannot collide.
  Verified downloads and explicit file configuration record a `.nmc.json` sidecar
  tying each archive to its file ID. Configuration of an unpinned mod uses that
  metadata or lock data; ambiguous caches require `--file <id>` or a fresh
  `nmc lock` rather than guessing from filenames.

### Per-File Extraction Options

Some archives wrap everything in a folder, or ship files you do not want.
Add a `[files.<file_id>]` table to `nmc.toml` to control how that archive is extracted:

```toml
[project]
# ...
ignore_files = ["info.json"]   # skip these paths in *every* archive

[files.122054]
strip_levels = 1        # drop the first path component (unwrap a folder)
add_level = "Data"      # prepend a folder to every extracted path
ignore = ["docs/*"]     # skip these paths (globs, matched after stripping)
```

- `ignore` patterns support `*` (any run of characters, including `/`) and `?` (one character).
  The options apply to both extraction and conflict detection.
- `[project] ignore_files` is applied to every archive on top of each file's own `ignore`
  (e.g. BG3 archives ship an `info.json` in every mod).
- use `*info.json` to match that name at any depth;
- a bare `info.json` matches it only at the archive root, after `strip_levels` is applied.

You can also set them from the command line, which validates them against the archive first:

```sh
nmc files config 122054 --strip-levels 1
nmc files config 122054 --add-level Data    # prepend a folder
nmc files config 122054 --ignore 'docs/*'   # cumulative
nmc files config 122054 --clear             # remove the options
```

Confirmation output lists only non-default options. Setting every option back to its
default removes the file's entry from `nmc.toml`.

### Listing Modes

`nmc files` renders a mod's archive contents in one of several ways:

```sh
nmc files 122054              # flat list of paths (folder separators in bold blue)
nmc files 122054 --folders    # folder hierarchy only
nmc files 122054 --tree       # folders and files as a tree
nmc files --all               # every mod, naturally sorted, with the mod id and name
nmc files --conflicts         # only paths provided by more than one mod (implies --all)
```

`--conflicts` reads the conflicts recorded in `nmc.lock`, so it needs no archive access;
each line lists the path, the mods that provide it, and the winner (the last in load order).

## How Conflicts Are Resolved

Mods are extracted in load order, so when two mods ship the same path the later mod wins.
`nmc lock` records each conflicting path together with the mods that provide it
(in load order) and the winning mod.

## Notes and Limitations

- Mod metadata, file lists, game ids
  and collections come from the v2 GraphQL API (`https://api.nexusmods.com/v2/graphql`).
- The v1 REST API is used only for the premium download-link endpoint and for `config check`
  (API key validation).
- One project targets one game; adding a mod or collection from another game is rejected.
- A mod can resolve to several archives: every pinned file id
  (collections pin the exact files they were built against),
  or the primary file when none is pinned (falling back to the newest `MAIN` file).
  Direct mods added without `--file`/`--file-ids` remain unpinned so `nmc update`
  can advance to a newer default; explicit file selections stay pinned.
- Lockfiles require a BLAKE3 checksum for every extracted archive.
  A lock created with `lock --no-download` may therefore require `nmc download`
  before extraction; `--no-verify` is the explicit bypass. Offline conflict data
  is reused only for an identical resolution and is always accompanied by an
  incomplete-information warning.
- Extraction preflights every archive and checksum, then works in a sibling
  staging directory so a failure leaves the existing target untouched. Without
  `--clean`, existing target contents are copied into staging first; ensure there
  is enough free disk space for that temporary copy.
- Archive extraction validates entry paths and refuses `..`/absolute paths,
  so archives cannot escape the target directory.
- `.zip`, `.7z` and `.rar` are all read natively in pure Rust
  (via `unarc-rs`); no external archive tool is needed.
