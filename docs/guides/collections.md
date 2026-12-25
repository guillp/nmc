---
icon: lucide/layers
---

# Collections & Load Order

Collections provide a curated set of mods and their intended order. nmc keeps
that order reproducible while still allowing deliberate manual overrides.

## Add a Collection

```sh
nmc add abc123
nmc add https://www.nexusmods.com/games/baldursgate3/collections/abc123
```

Mandatory mods are included by default.
Include optional mods with:

```sh
nmc add abc123 --optional
```

Re-adding an existing collection without `--optional` preserves the optional mods you already
selected.
The command reports the collection revision, total mods, new mods, and removed mods.

Each collection records its revision, included mod order, and exact file pins.
Updating a collection can therefore add or remove mods and change only the pins
that collection contributed.

## Understand Load Order

The `[[mods]]` entries in `nmc.toml` are stored in extraction order.
When two mods provide the same path, the later mod wins.

Collection syncs reproduce the collection author's order without displacing unrelated direct mods.
A mod positioned with `nmc order` keeps its manual position during later collection syncs.

```sh
nmc show
nmc files --conflicts
```

`show` displays the current order.
`files --conflicts` reads the lockfile and lists each shared path, its providers,
and the winner without reading archives.

## Override the Order

Move a mod relative to another mod:

```sh
nmc order 1234 before 5678
nmc order 1234 after 5678
```

The command reports the new position and warns
when the placement disagrees with a collection's intended order.
This warning is intentional: nmc preserves your choice instead of silently reverting it.

Return the mod to collection-managed ordering:

```sh
nmc order 1234 --clear
```

Clearing reapplies the recorded order of every collection that includes the mod.
If the mod is not manually ordered, the command reports that there is nothing to clear.

## Remove Mods Without Resurrecting Them

Use nmc to remove a mod that belongs to a collection:

```sh
nmc remove 1234
```

nmc records the ID in `project.excluded_mods`,
preventing later collection syncs from adding it again.
Removing the entire collection also removes mods found only in that collection
and reports how many were removed.

Directly deleting a `[[mods]]` entry does not create this exclusion.
Prefer `nmc remove` over manual editing for collection-owned mods.

## Update a Collection Safely

```sh
nmc update --check
nmc update
nmc files --conflicts
nmc extract
```

The check reports available collection revisions
and mod file changes without rewriting project files.
Applying the update synchronizes collections, rebuilds the lock,
and preserves manual ordering choices.

!!! warning "Review after major collection updates"

    A new revision can change file pins, optional content, and load order.
    Review the update summary and conflicts before replacing your game target.
