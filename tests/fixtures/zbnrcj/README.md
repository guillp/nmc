# Debug Tools Collection Fixture

- Source:
  [Nexus Mods collection `zbnrcj`](https://www.nexusmods.com/games/stardewvalley/collections/zbnrcj)
- Game: Stardew Valley (`stardewvalley`)
- Recorded revision: 5; pinned file uploads range from 10 January 2021 through 9 June 2024
- Size: 17 mandatory mods and 17 files, totaling 42,867,680 bytes
- Largest file: SMAPI 4.0.8 at 41,258,412 bytes; the other 16 files total 1,609,268 bytes

This multi-mod collection has old pinned files and enough archives to exercise load order,
checksums, conflicts, cached downloads, and extraction in one workflow.

## Recording

`nmc.toml` and `nmc.lock` are the outputs of:

```sh
nmc init --game stardewvalley --name assessment --target mods
nmc add zbnrcj
nmc lock --no-download
```

The recording used isolated configuration and cache directories with no Nexus credentials.
The lockfile preserves the collection's real mod IDs, pinned file IDs, names, versions, sizes,
and archive paths.
It intentionally has no archive checksums because `--no-download` was used.

## Synthetic Archives

The tests do not download or redistribute mod archives.
At runtime they create deterministic ZIP files at the recorded paths.
Payload sizes are guided by the recorded sizes and capped at 1 MiB per archive,
keeping the generated fixture small even though the real collection is larger.
They inject BLAKE3 checksums and a shared `Data/Shared/load-order.txt` path to exercise conflict
detection and load-order extraction.
Only the collection metadata is real; archive bytes and the intentional conflict are synthetic.

The normal test runs `show`, cached `download`, `files --conflicts`,
and checksum-verified `extract` without network access.
The ignored benchmark times the last three commands over five fresh projects;
fixture creation is outside the timed region.

## Refreshing

Rerun the recording commands, then replace `nmc.toml` and `nmc.lock` with the new outputs.
Update the revision assertion in [`tests/nexus_collection.rs`](../../nexus_collection.rs)
and the metadata above when the collection changes.
Keep the fixture small enough for the test's 50,000,000-byte recorded-size guard.
