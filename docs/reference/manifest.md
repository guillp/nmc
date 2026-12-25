---
icon: lucide/file-code
---

# Manifest & Lockfile

`nmc.toml` declares what you want.
`nmc.lock` records exactly how nmc resolved it.
Keeping those roles separate makes a modpack both editable and reproducible.

## Example Manifest

```toml
[project]
name = "my-modpack"
game = "baldursgate3"
target = "~/Games/BG3/Mods"
excluded_mods = [9001]
ignore_files = ["*info.json"]

[[collections]]
slug = "abc123"
revision = 3
name = "Example Collection"
include_optional = false
mod_order = [1234, 5678]

[[mods]]
id = 1234
name = "Example Mod"
version = "1.2.0"
direct = true
ordered = false
file_ids = [42]

[[mods]]
id = 5678
name = "Collection Mod"
collections = ["abc123"]
collection_files = { abc123 = [99] }

[files.42]
strip_levels = 1
add_level = "Data"
ignore = ["docs/*"]
```

Most collection and mod metadata is managed by nmc.
Use commands for additions, removals, and ordering so exclusions, pins,
and collection relationships stay consistent.

## Project Fields

| Field           | Meaning                                                                            |
| --------------- | ---------------------------------------------------------------------------------- |
| `name`          | Human-readable project name.                                                       |
| `game`          | NexusMods game domain, not the game's display name.                                |
| `target`        | Extraction directory; relative to the project unless absolute. Defaults to `mods`. |
| `excluded_mods` | Collection-owned mod IDs that syncs must not re-add.                               |
| `ignore_files`  | Global path globs applied to every archive.                                        |

A leading `~` in `target` expands to your home directory.

## Collection Fields

| Field              | Meaning                                                         |
| ------------------ | --------------------------------------------------------------- |
| `slug`             | Public NexusMods collection identifier.                         |
| `revision`         | Collection revision used at the last sync.                      |
| `name`             | Optional display name.                                          |
| `include_optional` | Whether optional mods are included and retained across updates. |
| `mod_order`        | Mod IDs in the collection's intended order at the last sync.    |

## Mod Fields

| Field              | Meaning                                            |
| ------------------ | -------------------------------------------------- |
| `id`               | Numeric NexusMods mod ID.                          |
| `name`, `version`  | Optional cached display metadata.                  |
| `direct`           | Whether you added the mod explicitly.              |
| `ordered`          | Whether `nmc order` assigned a manual position.    |
| `collections`      | Slugs of collections that include the mod.         |
| `file_ids`         | File IDs pinned directly by you.                   |
| `collection_files` | File IDs pinned by each collection, keyed by slug. |

The order of `[[mods]]` entries is the load order.
Direct pins are combined with collection pins and de-duplicated when archives are resolved.

## Per-File Fields

Each `[files.<file_id>]` table accepts:

| Field          | Meaning                                      |
| -------------- | -------------------------------------------- |
| `strip_levels` | Number of leading path components to remove. |
| `add_level`    | Folder prepended to every extracted path.    |
| `ignore`       | Path globs skipped after stripping.          |

Default values are omitted.
Project-wide `ignore_files` patterns are added to these options when archives are read.

## Lockfile Contents

`nmc.lock` is generated JSON with format version `1`.
It records:

- The game and semantic manifest digest.
- Collection revisions and exact mod versions.
- File IDs, archive filenames, sizes, and BLAKE3 checksums.
- Project-relative archive paths and effective extraction options.
- File conflicts, providers, and the winning mod.

Do not edit the lock by hand.
Run `nmc lock` after semantic manifest changes.
Other versions are rejected rather than interpreted inconsistently.

## Freshness and Lock-Only Use

When both files exist, lock-driven commands compare the manifest's semantic digest with the lock.
Formatting and comments do not change the digest; mods, order, targets, pins,
and extraction options do.

A stale lock must be regenerated before commands that rely on it.
A checkout with only `nmc.lock` remains valid for `download` and `extract`.

```sh
nmc download
nmc extract
```

## Local Cache

Archives live under `.nmc/downloads/<mod_id>/` and use names based on file ID and filename
so equal filenames from different versions do not collide.

A `.nmc.json` sidecar can bind an archive to its file ID.
This lets `files config` identify downloaded content without guessing from its filename.
