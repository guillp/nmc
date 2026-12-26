---
icon: lucide/life-buoy
---

# Troubleshooting

Start with the exact error, then check the project files and the command's suggested next step.
Most resolution problems are repaired by refreshing credentials, selecting a file explicitly, or regenerating the lock.

## Credentials and Downloads

### The API Key Was Rejected

Run `nmc config set-key` and copy the key from your NexusMods account's API access settings.
Validate it with `nmc config check`.

`--no-check` only skips validation before saving; it does not bypass NexusMods authentication.

### The Config File Is Readable by Other Users

On Unix, restrict it with `chmod 600 /path/to/config.toml`.
Use `nmc config path` to print the exact location and [Configuration](../configuration.md#credentials)
for platform-specific paths.

### Downloads Require Premium or a Cookie

Use a Premium API key or configure a web session cookie:

```sh
nmc config set-cookie
nmc config check
```

If the cookie is rejected, sign in again and copy a fresh full cookie value.
Bot challenges and expired sessions cannot be repaired with `--no-check`.

### A Cached Download Requests Credentials

For lock-driven downloads, nmc needs credentials only when an archive must be fetched.
A fully cached project with a current lock needs no credentials or network access.
If a file is missing, restore it with `nmc download` after configuring access, or copy it from another cache.

### Some Mods Could Not Be Resolved

Without a lock, `nmc download` warns about and skips mods that fail resolution.
It processes resolvable files when available, then returns an incomplete-download error if any mod was skipped.
Review the warnings, repair or remove the affected entries, and rerun the command.

### A Download Redirect or Host Is Refused

nmc enforces HTTPS and approved NexusMods hosts to protect credentials.
Do not disable these checks.
Retry later or report the unexpected redirect with verbose output, removing any sensitive values first.

## Resolution and Lockfiles

### A Mod Has Several Mandatory Files

Choose explicitly:

```sh
nmc add 1234 --file 42
nmc add 1234 --file-ids 42,43
```

A single mandatory file needs no pin.
Multiple mandatory files require a choice.

### The Lock Does Not Match the Manifest

Regenerate it after intentional edits:

```sh
nmc lock
```

Or regenerate the lock while fetching archives:

```sh
nmc download --relock
```

`nmc add --download` also regenerates a stale lock before fetching.
If the change was accidental, restore the previous `nmc.toml` instead.
Formatting and comments alone do not make a lock stale.
When a lock exists, `update --check` requires it to match the manifest.
Without a lock, collection revisions are still reported, but mod file changes cannot be compared.

### An Archive or Checksum Is Missing

Download the recorded archives and rebuild the lock if needed:

```sh
nmc download
nmc lock
nmc extract
```

For a corrupted archive, force a fresh download:

```sh
nmc download --force
```

`extract --no-verify` bypasses checksums only when you explicitly accept the risk.

### Offline Conflict Information Is Incomplete

Run `nmc lock` without `--no-download`.
Offline locks reuse conflict data only for an identical resolution and always warn when information may be incomplete.

## Files and Extraction

### An Archive Format or Entry Size Is Unsupported

nmc uses the pure-Rust `unarc-rs` formats, including `.zip`, `.7z`, and `.rar`;
no external archive executable is needed.
Detection uses magic bytes before the filename extension.
Each decompressed entry is capped at 16 GiB.
Split larger entries into smaller files or use a supported format,
then run `nmc download --force` if the archive changed.
See [Supported Archives and Safety Limits](../guides/files.md#supported-archives-and-safety-limits).

### No Downloaded Archive Was Found

Run `nmc download` and, when required, `nmc lock`.
Lock-only checkouts can use `nmc download` without a manifest.

### The Archive's File Identity Is Ambiguous

Pass the file ID explicitly:

```sh
nmc files config 1234 --file 42 --strip-levels 1
```

Alternatively, create a fresh lock. nmc uses lock data
and `.nmc.json` sidecars rather than guessing from archive filenames.

### An Ignore Pattern Matches Nothing

Check the path after `strip_levels` is applied.
Use `nmc files 1234 --tree` to inspect the effective paths.
Remember that `info.json` matches only the root, while `*info.json` matches at any depth.

### Extraction Failed

The original target should remain untouched because extraction uses staging.
Read the error, repair the archive or options, and retry.
When merging a large existing target, also check that the target's parent has enough free space for the staging copy.
If a warning says old-target cleanup failed,
extraction itself succeeded and the warning includes the preserved backup path.
Verify the new target, then remove that backup manually.

### A Symlink or Unsafe Path Was Refused

Use the real directory path instead of a symlinked cache or final target.
Do not bypass archive path validation; repack archives containing absolute or `..` paths before using them.

## Collections and Ordering

### Re-Adding a Mod Did Not Replace Its File Pins

`nmc add` adds new unique file IDs to existing direct pins.
Edit `file_ids` in `nmc.toml`, or remove and re-add the mod with the desired selection, then run `nmc lock`.
Review per-file options before removal because unused options can be pruned.

### A Removed Collection Mod Returned

Remove it with `nmc remove <id>` so nmc records `project.excluded_mods`.
Manually deleting a `[[mods]]` entry does not create that exclusion.
Check the manifest if the mod still returns.

### A Manual Order Produced a Warning

The warning means your position disagrees with a collection's intended order. nmc preserves your choice.
Review `nmc show` and `nmc files --conflicts`, then either keep the override or clear it:

```sh
nmc order 1234 --clear
```

### A Conflict Has the Wrong Winner

Move the winning mod later in load order:

```sh
nmc order 1234 after 5678
nmc lock
nmc files --conflicts
```

## Cache and Completions

### Resolution Is Slow or Repeats Requests

Avoid `--refresh` for normal commands; metadata is cached for one hour.
Remember that `nmc update` always refreshes by design.

### Completions Are Empty

Check project discovery with `-C/--project`, confirm the manifest or lock contains candidates,
and regenerate the script after moving the executable.
Online game domains additionally require a valid API key; current-project and cached values remain available offline.

## Get Help

Search or open an issue on [GitHub](https://github.com/guillp/nmc/issues).
Include:

- `nmc --version` and your operating system.
- The complete command and error output.
- Relevant `nmc.toml` and `nmc.lock` excerpts.
- Verbose diagnostics when network behavior is involved.

Remove API keys, cookies, personal paths, and other sensitive values before posting.
