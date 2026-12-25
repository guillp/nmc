---
icon: lucide/refresh-cw
---

# Updates & Maintenance

Keep a modpack current without losing track of what changed.
Preview updates, review conflicts, and clean the cache only after checking what will be removed.

## Check for Updates

```sh
nmc update --check
```

The check compares collection revisions and locked file IDs with current online metadata.
Any existing lock must match the manifest.
Run `nmc lock` first for a complete mod-file comparison.
Without a lock, collection revisions are still reported, but mod file changes cannot be compared.
The check never rewrites the manifest or lock.
File ID summaries show at most six IDs, followed by an ellipsis and the total when the list is longer.

Apply them when ready:

```sh
nmc update
nmc files --conflicts
nmc extract
```

`update` always bypasses the metadata cache.
Collection syncs preserve manual order choices and report mods removed from a collection.
The lock is rebuilt after resolution.

### Default File Selection

When a mod has no pinned file IDs, nmc chooses:

1. A file marked as primary.
2. Otherwise, the newest `MAIN` file by upload timestamp.
3. Otherwise, the newest file not marked as historical (`OLD_VERSION` or `ARCHIVED`).
4. Otherwise, the newest available file.

During `nmc add`, multiple mandatory primary or `MAIN` files are considered ambiguous.
Choose explicitly with `--file` or `--file-ids` instead of relying on the default.

### Pinned and Unpinned Mods

- A direct mod added without `--file` or `--file-ids` remains unpinned
    and follows the default selection on later updates.
- Explicit file selections stay pinned.
- Collections pin the exact files recorded for each contributing collection.
- Collection updates replace only that collection's pins, leaving direct pins and other collections intact.

### Change Direct File Pins

Re-adding a direct mod **adds** new unique file IDs to its existing pins; it does not replace them:

```sh
nmc add 1234 --file 42
```

To replace a direct selection, edit the mod's `file_ids` in `nmc.toml`,
or remove and re-add the mod with the desired IDs.
Then run `nmc lock` to resolve the new selection.
Removing a mod can also prune per-file extraction options that are no longer used,
so review those options before removing it.

## Download and Complete a Lock

An offline lock can be completed after the archives arrive:

```sh
nmc lock --no-download
nmc download
nmc extract
```

When a lock exists, `nmc download` records available archive paths and BLAKE3 checksums back into it.
A fully cached project with a current lock needs no credentials or network access.
Without a lock, `nmc download` resolves the manifest but does not write one.
Downloads are scheduled smallest first
and use the bounded worker pool described in
[Environment & output](../reference/environment.md#parallelism-and-progress).

## Clean the Download Cache

Preview stale archives first:

```sh
nmc clean --dry-run
```

The dry run lists each path and the total space that would be freed.
Apply the cleanup with:

```sh
nmc clean
```

When a current lock exists, its exact archive list is authoritative.
Without a lock, or when the lock records no archive paths,
nmc keeps everything under mods still present in the manifest and prints a note explaining the less precise behavior.
Associated `.nmc.json` sidecars are kept or removed with their archives, and empty directories are pruned.
Symlinks encountered during cleaning are never followed or removed.

`remove` and `reset` do not delete downloaded archives.
Use `clean` when you want to reclaim their space.

## Reset a Project

```sh
nmc reset
```

Reset removes mods, collections, per-file options, exclusions, global ignores, and the configured target.
It keeps downloaded archives and invalidates the lock so stale resolution data is not reused.

!!! warning "Reset changes project behavior"

    The next extraction target returns to the default `mods` directory unless you configure a new target.
    Commit or back up `nmc.toml` first if you need the previous declaration.

## Share and Restore a Modpack

Commit these files:

```text
nmc.toml
nmc.lock
```

Keep `.nmc/` out of version control.
On another machine:

```sh
nmc download
nmc extract
```

A lock-only checkout is sufficient for `download` and `extract`.
`download` can add newly available archive paths and checksums to the lock;
commit the updated lock if you want to preserve that completion.
When both project files are present, lock-driven commands verify that the lock matches the manifest's semantic digest.

After intentional manifest edits, regenerate the lock:

```sh
nmc lock
```

Formatting and comments do not affect the digest; semantic changes do.

## Recommended Routine

1. Run `nmc update --check`.
2. Back up or commit the current manifest and lock.
3. Run `nmc update` and review `nmc files --conflicts`.
4. Extract to a staging target with `nmc extract --target /path/to/staging`.
5. Test the modpack before replacing the normal game target.
6. Run `nmc clean --dry-run`, then `nmc clean` if the preview is correct.
