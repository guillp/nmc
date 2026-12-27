---
icon: lucide/file-code
---

# Manifest & Lockfile

`nmc.toml` declares what you want.
`nmc.lock` records exactly how nmc resolved it.
Keeping those roles separate makes a modpack both editable and reproducible.

## Top-Level Structure

| Field         | Required | Default when omitted                 |
| ------------- | -------- | ------------------------------------ |
| `project`     | Yes      | None; project metadata is mandatory. |
| `collections` | No       | Empty list.                          |
| `mods`        | No       | Empty list.                          |
| `files`       | No       | Empty per-file options map.          |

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
Use commands for additions, removals, and ordering so exclusions, pins, and collection relationships stay consistent.

## Project Fields

| Field           | Meaning                                                                            |
| --------------- | ---------------------------------------------------------------------------------- |
| `name`          | Human-readable project name.                                                       |
| `game`          | NexusMods game domain, not the game's display name.                                |
| `target`        | Extraction directory; relative to the project unless absolute. Defaults to `mods`. |
| `excluded_mods` | Collection-owned mod IDs that syncs must not re-add.                               |
| `ignore_files`  | Global path globs applied to every archive.                                        |

`name` and `game` are required.
`target`, `excluded_mods`, and `ignore_files` are optional and default to no target override and empty lists.
Game domains must be nonempty and contain only ASCII letters, digits, `-`, or `_`.
Only `~`, `~/`, and `~\` expand to your home directory; other forms such as `~user` are treated as literal path text.

## Collection Fields

| Field              | Meaning                                                         |
| ------------------ | --------------------------------------------------------------- |
| `slug`             | Public NexusMods collection identifier.                         |
| `revision`         | Collection revision used at the last sync.                      |
| `name`             | Optional display name.                                          |
| `include_optional` | Whether optional mods are included and retained across updates. |
| `mod_order`        | Mod IDs in the collection's intended order at the last sync.    |

`slug` and `revision` are required.
`name`, `include_optional`, and `mod_order` are optional and default to no name, `false`, and an empty list.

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

`id` is required and must be unique across all `[[mods]]` entries; duplicate IDs are rejected while loading the project.
Other mod fields are optional and default to no cached metadata, `false`, or empty collections and pins.
The order of `[[mods]]` entries is the load order.
Direct pins are combined with collection pins and de-duplicated when archives are resolved.

## Per-File Fields

Each `[files.<file_id>]` table accepts:

| Field          | Meaning                                      |
| -------------- | -------------------------------------------- |
| `strip_levels` | Number of leading path components to remove. |
| `add_level`    | Folder prepended to every extracted path.    |
| `ignore`       | Path globs skipped after stripping.          |

All three fields are optional: `strip_levels` defaults to `0`, `add_level` to no folder, and `ignore` to an empty list.
Default values are omitted when nmc writes the manifest.
Project-wide `ignore_files` patterns are added to these options when archives are read.

## Lockfile Contents

`nmc.lock` is generated JSON with format version `1`.
Do not edit it by hand; run `nmc lock` after semantic manifest changes.

### Top-Level Fields

| Field             | Meaning                                                                                    |
| ----------------- | ------------------------------------------------------------------------------------------ |
| `version`         | Lockfile format version; currently `1`.                                                    |
| `generated_at`    | Unix timestamp in seconds when the lock was generated.                                     |
| `game`            | NexusMods game domain.                                                                     |
| `manifest_digest` | Optional semantic digest used to reject a stale manifest/lock pair.                        |
| `target`          | Optional configured extraction target, recorded so lock-only extraction needs no manifest. |
| `collections`     | Locked collection revisions; defaults to an empty list when read.                          |
| `mods`            | Locked mods in load order; defaults to an empty list when read.                            |
| `conflicts`       | File conflicts and winners; defaults to an empty list when read.                           |

### Locked Collection Fields

| Field      | Meaning                       |
| ---------- | ----------------------------- |
| `slug`     | Public collection identifier. |
| `revision` | Exact collection revision.    |
| `name`     | Optional display name.        |

### Locked Mod Fields

| Field         | Meaning                                                               |
| ------------- | --------------------------------------------------------------------- |
| `id`          | Numeric mod ID.                                                       |
| `name`        | Display name at resolution time.                                      |
| `version`     | Optional exact mod version.                                           |
| `collections` | Collection slugs that contributed the mod; defaults to an empty list. |
| `files`       | Resolved files for this mod.                                          |

### Locked File Fields

| Field       | Meaning                                                                                   |
| ----------- | ----------------------------------------------------------------------------------------- |
| `file_id`   | Numeric NexusMods file ID.                                                                |
| `name`      | File display name.                                                                        |
| `file_name` | Portable archive filename.                                                                |
| `version`   | Optional file version.                                                                    |
| `category`  | Optional NexusMods category.                                                              |
| `size`      | Optional byte size reported by the API.                                                   |
| `blake3`    | Optional BLAKE3 archive checksum.                                                         |
| `archive`   | Optional project-relative downloaded archive path.                                        |
| `options`   | Effective `strip_levels`, `add_level`, and `ignore` values used for lock-only extraction. |

### Conflict Fields

| Field    | Meaning                                                   |
| -------- | --------------------------------------------------------- |
| `path`   | Conflicting path after extraction options are applied.    |
| `mods`   | Provider mod IDs in load order.                           |
| `winner` | Provider that wins because it appears last in load order. |

### Lock Validation

nmc rejects unsupported format versions and invalid game domains.
Digests and checksums must be 64 lowercase hexadecimal characters when present.
Duplicate mod IDs, duplicate file IDs within a mod, unsafe filenames, and unsafe relative paths are rejected.
An archive path must match `.nmc/downloads/<mod_id>/<file_id>-<file_name>`.
Conflict paths must be safe relative paths, providers must be nonempty, and the winner must be one of the providers.

## Freshness and Lock-Only Use

When both files exist, lock-driven commands compare the manifest's semantic digest with the lock.
Formatting and comments do not change the digest; mods, order, targets, pins, and extraction options do.
Commands that modify the manifest rewrite normalized TOML, so manual comments and formatting are not preserved.

A stale lock must be regenerated before commands that rely on it.
A checkout with only `nmc.lock` remains valid for `download` and `extract`.
Other project commands, including `show`, `files`, and `update`, require `nmc.toml`.
Shell completions can additionally read lock data for candidates.

```sh
nmc download
nmc extract
```

## Local Cache

Archives live under `.nmc/downloads/<mod_id>/` and use names based on file ID and filename
so equal filenames from different versions do not collide.
If the API filename is missing or unsafe, nmc generates a safe ID-based name using the mod ID, file ID,
and detected alphanumeric extension when available.

A `<archive-filename>.nmc.json` sidecar can bind an archive to its file ID.
The sidecar also records the cache filename and is accepted only when that name still matches exactly.
Renaming the archive invalidates the association, and copying the sidecar to a differently named archive does not work.
This lets `files config` identify downloaded content without guessing from its filename.
