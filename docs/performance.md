---
icon: lucide/gauge
---

# Performance & Release History

The benchmark measures the locked, fully cached CLI workflow rather than live Nexus downloads.
It uses real collection metadata with deterministic synthetic archives, so it needs no credentials or network access.

## Scenario

The scenario is based on [Debug Tools](https://www.nexusmods.com/games/stardewvalley/collections/zbnrcj),
revision 5 for Stardew Valley.
It includes 17 mods and 17 pinned files uploaded between January 2021 and June 2024.
Real mod IDs, file IDs, names, sizes, and archive paths are preserved.
Synthetic ZIP payloads are capped at 1 MiB per archive, and no mod content is redistributed.
An intentional shared path exercises conflict reporting and load-order winners.

Each of five iterations creates a fresh project before timing starts.
The timed workflow is:

1. `nmc download` reuses cached archives and verifies BLAKE3 checksums.
2. `nmc files --conflicts` reports the intentional conflict and winner.
3. `nmc extract` verifies checksums and extracts in load order.

Every measurement includes CLI process startup.
Fixture creation is excluded.
The benchmark prints per-iteration totals and min/median/max for each phase and the complete workflow.
Results are informational and are not a CI performance gate.

## Run the Benchmark

Run the correctness test and the ignored performance benchmark with:

```sh
cargo test --locked --test nexus_collection
cargo test --locked --release --test nexus_collection benchmark_locked_collection_workflow -- --ignored --nocapture
```

The second command runs five release-profile iterations and labels the output with the collection size and profile.

## Example Local Result

A local release-profile run on 25 December 2026 produced:

| Phase            | Min (ms) | Median (ms) | Max (ms) |
| ---------------- | -------- | ----------- | -------- |
| Cached download  | 100.565  | 104.056     | 123.516  |
| Conflict listing | 11.562   | 12.614      | 13.769   |
| Extraction       | 48.780   | 52.505      | 64.173   |
| Total            | 164.634  | 172.855     | 199.110  |

This is an example local measurement, not a release threshold.
See [PERFORMANCE.md](https://github.com/guillp/nmc/blob/main/PERFORMANCE.md) for the recorded result
and accumulated history.

## Release History

For each tag, the [release workflow](https://github.com/guillp/nmc/blob/main/.github/workflows/release.yml):

1. Downloads the latest other release's report when one is available.
2. Appends a version-headed section with the commit link and complete benchmark output.
3. Uploads the accumulated document as an artifact and attaches a checksummed copy to the GitHub release.

The current tag is excluded, so rerunning a workflow does not duplicate its section.
History is carried by release assets; the workflow does not commit to `main`.
Browse [GitHub releases](https://github.com/guillp/nmc/releases) for the report attached to each version.
