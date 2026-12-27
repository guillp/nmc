# Contributing to nmc

Thank you for contributing to `nmc`.
User installation and command documentation lives in [README](README.md) and the [Zensical docs](docs/).

## Development Setup

Install Rust 1.95 or newer, then build and install from a checkout:

```sh
cargo install --path . --locked
```

## Documentation Site

The [Zensical docs](docs/) include task-focused guides and a full command reference.
The site uses a customizable light/dark theme configured in [zensical.toml](zensical.toml).
It includes responsive layouts, search, instant navigation, content tabs, copyable code blocks, and a 404 page.

Preview it locally with Python 3.12 or newer:

```sh
python3 -m venv target/docs-venv
target/docs-venv/bin/pip install -r docs-requirements.txt
target/docs-venv/bin/zensical serve
```

Create a strict production build and run the Markdown checks:

```sh
target/docs-venv/bin/zensical build --clean --strict
uvx rumdl check
uvx rumdl fmt --check
```

Generated files are written to the ignored `target/docs-site/` directory.
The documentation workflow builds and uploads the site as an artifact.
Pushes to `main` that change the documentation also deploy the site to [GitHub Pages](https://guillp.github.io/nmc/).

## Development Checks

Run the local Rust checks with:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
```

[`Cargo.toml`](Cargo.toml) forbids unsafe code and denies Rust warnings, standard and pedantic Clippy lints,
and Cargo lints.
Targeted allowances cover intentional design and framework requirements.
Duplicate transitive crate versions are allowed.

## Nexus Collection Integration Test and Benchmark

The `nexus_collection` integration test replays a recorded snapshot of
[Debug Tools](https://www.nexusmods.com/games/stardewvalley/collections/zbnrcj), a 17-mod Stardew Valley collection with
pinned files from 2021 through June 2024.
It uses synthetic archives capped at 1 MiB each, so it needs no Nexus credentials, network access, or mod content.

```sh
cargo test --locked --test nexus_collection
cargo test --locked --release --test nexus_collection benchmark_locked_collection_workflow -- --ignored --nocapture
```

The second command runs five local benchmark iterations and reports cached-download, conflict-listing, extraction,
and total times.
Fixture creation is excluded from timings; results are informational and are not a CI performance gate.
See the [fixture notes](tests/fixtures/zbnrcj/README.md) for recording and refresh details
and the [performance guide](docs/performance.md) for the release-history process.
The release workflow appends each version to [PERFORMANCE.md](PERFORMANCE.md)
and attaches the accumulated history to each release.

## Releasing

Stable releases require the `CARGO_REGISTRY_TOKEN` Actions secret for crates.io.
After verifying the intended `main` commit, push an annotated tag:

```sh
git fetch origin main
git tag -a v0.2.0 origin/main -m "Release v0.2.0"
git push origin refs/tags/v0.2.0
```

The workflow builds binaries for all targets, runs the benchmark, publishes a GitHub release with checksums,
and publishes the crate to crates.io.
Manual workflow runs require an existing tag and check out that tag before packaging.
Tags containing `-` (e.g. `v0.2.0-rc.1`) produce prereleases and skip crates.io.
Release archives are smoke-tested before publication, and accumulated performance history is attached to each release.
