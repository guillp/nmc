---
icon: lucide/folder-cog
---

# Files & Extraction

nmc can inspect archives, normalize their paths, skip unwanted content,
and extract them without allowing files to escape the target directory.

## Supported Archives and Safety Limits

nmc reads `.zip`, `.7z`, `.rar`, and the legacy formats supported by the pure-Rust `unarc-rs` crate.
See [`unarc-rs`](https://github.com/guillp/unarc-rs) for the backend and its format details.
No external `unrar`, `7z`, or other archive executable is required.
Format detection uses file content (magic bytes) first and falls back to the filename extension.

Each decompressed archive entry is limited to **16 GiB** to bound decompression-bomb allocations.
Archives containing larger entries are rejected.

## Download and Inspect

```sh
nmc download
nmc files 1234
```

List every project file or focus on a different representation:

```sh
nmc files --all
nmc files 1234 --folders
nmc files 1234 --tree
nmc files --conflicts
```

`--all` naturally sorts paths and includes the mod ID and name.
`--folders` shows only the folder hierarchy, while `--tree` includes folders and files.
`--conflicts` reads the lockfile rather than opening archives.
A mod ID is required unless `--all` or `--conflicts` is used;
those two options list every mod and do not accept a mod ID.
`--tree` cannot be combined with `--all`, `--folders`, or `--conflicts`.
`--conflicts` also cannot be combined with `--folders`.
Default listings omit directory entries; `--folders` and `--tree` synthesize the hierarchy from file paths.

Long output uses `$PAGER` when stdout is a terminal.
Pass `--no-pager` to print directly.

## Configure One Archive

The `files config` subcommand validates options against the downloaded archive before saving them:

```sh
nmc files config 1234 --file 42 --strip-levels 1
nmc files config 1234 --file 42 --add-level Data
nmc files config 1234 --file 42 --ignore 'docs/*'
```

The positional ID is the mod ID.
`--file` is the archive's file ID and is required when the mod has several files or its cached identity is ambiguous.

| Option               | Effect                                                         |
| -------------------- | -------------------------------------------------------------- |
| `--strip-levels N`   | Drop the first `N` path components, such as a wrapping folder. |
| `--add-level FOLDER` | Prepend a folder such as `Data` to every extracted path.       |
| `--ignore GLOB`      | Skip matching paths; repeat to accumulate patterns.            |
| `--clear`            | Remove all extraction options for the selected file.           |

`--strip-levels` and `--add-level` replace their previous values.
Repeated `--ignore` options accumulate.
`--clear` cannot be combined with `--strip-levels`, `--add-level`, or `--ignore`.
A strip level that would remove every path is rejected.
Returning every option to its default removes the file's entry from the manifest.

!!! note "Options affect conflicts too"

    Stripping, adding, and ignoring paths applies to both extraction and conflict detection.
    Inspect `nmc files --conflicts` after changing options and regenerate the lock.

## Project-Wide Ignores

Use `ignore_files` to skip a pattern in every archive:

```toml
[project]
name = "my-modpack"
game = "baldursgate3"
ignore_files = ["*info.json", "*.log"]
```

Patterns support `*` for any run of characters, including `/`, and `?` for one character.
Other characters, including `[` and `]`, are literal; no additional glob syntax is interpreted.
Matching happens after `strip_levels` is applied.

- `*info.json` matches that filename at any depth.
- `info.json` matches only at the archive root.
- `docs/*` matches content below the `docs` directory.

Per-file options are stored separately:

```toml
[files.42]
strip_levels = 1
add_level = "Data"
ignore = ["docs/*", "*.bak"]
```

Project-wide and per-file ignores are combined.

## Extract Safely

```sh
nmc lock
nmc extract
```

By default, nmc extracts into `mods/` inside the project
so you can copy the files to your game-specific mod folder yourself.
Set `--target` during `init` or `extract` to extract directly into that game-specific folder.

Extraction preflights every archive and checksum before touching the target.
It then works in a sibling staging directory:

- Without `--clean`, existing target contents are copied into staging and preserved
    unless a later mod overwrites the same path.
- With `--clean`, the existing target is replaced.
- A failed extraction leaves the original target untouched.
- Unsafe absolute paths and `..` entries are rejected.

Ensure enough free disk space for the staging copy when merging a large target.

```sh
nmc extract --target /path/to/other-mods
nmc extract --clean
```

Existing target permissions are preserved.
If a merge has no archives to extract, the existing target is left unchanged;
`--clean` replaces the target even when the lock contains no archives. nmc refuses a final-component symlink
and existing targets that are the filesystem root, contain the home directory, project, or cache,
or are inside the project cache.
Entry paths are normalized to forward slashes; absolute paths, `..` components,
and colon-containing components are rejected.
Extraction also refuses symlinks that could redirect writes outside the target.

!!! warning "Checksum bypass is explicit"

    `--no-verify` skips BLAKE3 verification.
    Prefer repairing the lock or running `nmc download --force` over bypassing verification.

## Repair Missing or Ambiguous Files

If `files` reports no downloaded archive, run `nmc download` and `nmc lock`.
If configuration cannot identify an archive,
pass `--file <id>` explicitly or create a fresh lock. nmc records a `.nmc.json` sidecar for verified downloads
and explicit file configuration instead of guessing from filenames.
