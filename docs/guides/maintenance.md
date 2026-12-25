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
It reports available changes without rewriting the manifest or lock.

Apply them when ready:

```sh
nmc update
nmc files --conflicts
nmc extract
```

`update` always bypasses the metadata cache.
Collection syncs preserve manual order choices and report mods removed from a collection.
The lock is rebuilt after resolution.

### Pinned and Unpinned Mods

- A direct mod added without `--file` or `--file-ids` remains unpinned
  and can advance to a newer default file.
- Explicit file selections stay pinned.
- Collections pin the exact files recorded for each contributing collection.
- Collection updates replace only that collection's pins,
  leaving direct pins and other collections intact.

To change a direct mod's selection, add it again with the desired file IDs:

```sh
nmc add 1234 --file 42
```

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
Without a lock, nmc keeps everything under mods still present in the manifest
and prints a note explaining the less precise behavior.

`remove` and `reset` do not delete downloaded archives.
Use `clean` when you want to reclaim their space.

## Reset a Project

```sh
nmc reset
```

Reset removes mods, collections, per-file options, exclusions, global ignores,
and the configured target.
It keeps downloaded archives and invalidates the lock so stale resolution data is not reused.

!!! warning "Reset changes project behavior"

    The next extraction target returns to the default `mods` directory
    unless you configure a new target.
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
When both project files are present,
lock-driven commands verify that the lock matches the manifest's semantic digest.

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
