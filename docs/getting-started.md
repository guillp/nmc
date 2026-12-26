---
icon: lucide/rocket
---

# Getting Started

Go from an empty folder to a verified, reproducible modpack.
The whole workflow uses four core commands: `init`, `add`, `lock`, and `extract`.

## Workflow

```mermaid
flowchart LR
    INIT["Init<br/>nmc init"] --> MANAGE["Modpack management<br/>add / remove / reset / order"]

    MANAGE -->|"nmc download<br/>or add --download"| DOWNLOAD["Download<br/>missing archives"]
    DOWNLOAD -->|"archives ready"| INSPECT["Inspection<br/>show / files / conflicts"]

    INSPECT -->|"adjust mods or options"| MANAGE
    INSPECT -->|"show unless --offline"| DOWNLOAD
    INSPECT -->|"ready"| LOCK["Lock<br/>resolve / checksums / conflicts"]
    LOCK -->|"verified"| EXTRACT["Extract<br/>nmc extract"]

    LOCK -. "changes needed" .-> MANAGE
    LOCK -. "review again" .-> INSPECT
    EXTRACT -. "changes needed" .-> MANAGE
    EXTRACT -. "review again" .-> INSPECT
```

Solid arrows show the standard path; dashed arrows allow returning to management or inspection.
After management adjustments, the cycle passes through **Download** again before **Inspection**.
`show --json` bypasses Download and remains read-only.
`download --relock` regenerates a stale lock before fetching; `add --download` enables this automatically,
while implicit `show` downloads do not.

## Install nmc

=== "Prebuilt binary"

    Download the archive for your platform from the [GitHub releases](https://github.com/guillp/nmc/releases),
    extract it, and place the `nmc` executable on your `PATH`.

    | Platform             | Target triple               | Archive extension |
    | -------------------- | --------------------------- | ----------------- |
    | Linux x86_64 (glibc) | `x86_64-unknown-linux-gnu`  | `.tar.gz`         |
    | Linux x86_64 (musl)  | `x86_64-unknown-linux-musl` | `.tar.gz`         |
    | Linux arm64          | `aarch64-unknown-linux-gnu` | `.tar.gz`         |
    | macOS x86_64         | `x86_64-apple-darwin`       | `.tar.gz`         |
    | macOS arm64          | `aarch64-apple-darwin`      | `.tar.gz`         |
    | Windows x86_64       | `x86_64-pc-windows-msvc`    | `.zip`            |

    Every release includes `checksums.txt` with SHA-256 hashes and an accumulated `PERFORMANCE.md` report.
    See [Performance & Release History](performance.md) for the benchmark methodology and version history.
    For example, on Linux:

    ```sh
    curl -LO https://github.com/guillp/nmc/releases/latest/download/nmc-<version>-x86_64-unknown-linux-musl.tar.gz
    curl -LO https://github.com/guillp/nmc/releases/latest/download/checksums.txt
    sha256sum -c checksums.txt --ignore-missing
    tar -xzf nmc-<version>-x86_64-unknown-linux-musl.tar.gz
    ```

=== "From a checkout"

    ```sh
    cargo install --path .
    ```

    Run this command from the root of the nmc repository.
    Once the crate is published, `cargo install nmc` will install the released version directly.

Non-prerelease tag pushes publish both GitHub releases and the crate.
Tags containing `-`, such as `v0.2.0-rc.1`, create prerelease GitHub releases and skip crates.io.

Confirm the installation:

```sh
nmc --version
nmc --help
```

## Allow Access to NexusMods Downloads

Public metadata can be read without credentials.
Downloading requires either a NexusMods API key with Premium access or a web session cookie for standard downloads.

=== "API key"

    ```sh
    nmc config set-key
    nmc config check
    ```

    Omitting the key opens a hidden prompt, keeping it out of shell history.
    The key is validated before it is saved.

=== "Session cookie"

    ```sh
    nmc config set-cookie
    nmc config check
    ```

    Copy the full cookie from an authenticated browser session on [NexusMods](https://www.nexusmods.com).
    The cookie is verified before it is saved and is only sent to approved NexusMods hosts.

!!! note "Credentials are optional until you download"

    You can initialize a project, inspect its manifest, and prepare completions before configuring credentials.
    See [Configuration](configuration.md) for environment variables, storage locations, and validation options.

A fully cached project with a current lock can run `nmc download` without credentials or network access.
For lock-driven downloads, credentials are required only when archives must be fetched;
public metadata reads remain available without them.

## Create Your First Project

Create a dedicated directory, then initialize it with your NexusMods game domain:

```sh
mkdir my-modpack
cd my-modpack
nmc init --game baldursgate3
```

This creates `nmc.toml` and a local `.nmc/` cache.
Omit `--game` to answer an interactive prompt instead.
The project name defaults to the directory name.
By default, `nmc extract` writes to `mods/` inside the project
so you can copy the extracted files to your game-specific mod folder yourself.
Set `--target` during `init` or `extract` only when you want nmc to write directly to that game-specific folder.
Use `--name` to override the project name.
Re-running with `--force` replaces the manifest and stale lock but keeps downloaded archives. nmc keeps backups
so a failed overwrite can restore the previous manifest and lock.

## Add Mods and Collections

Use a NexusMods mod or collection URL, a numeric mod ID, a collection slug, or an NXM link:

```sh
nmc add https://www.nexusmods.com/baldursgate3/mods/5678
nmc add https://www.nexusmods.com/games/baldursgate3/collections/abc123
nmc add 5678
nmc add abc123
nmc add 'nxm://baldursgate3/mods/1234/files/42'
```

Numeric mod IDs are the IDs shown in NexusMods mod URLs.
For example, the ID in `https://www.nexusmods.com/baldursgate3/mods/5678` is `5678`.
See [Accepted Mod and Collection Targets](commands.md#accepted-mod-and-collection-targets) for every supported URL form.
Web URLs must use HTTPS on NexusMods, and a URL or NXM link's game must match the project.
A `file_id` URL parameter or NXM `/files/ID` component pins that archive; `--file` and `--file-ids` apply only to mods.

Collections include mandatory mods by default.
Add `--optional` to include optional mods too.
You can remove any contributed mod, including a mandatory one, with `nmc remove <mod-id>`.
Later collection syncs will not re-add it.
Pass `--download` to any `nmc add` command to fetch required archives immediately after updating the manifest.
To pin specific archives for a direct mod, repeat `--file` or pass a comma-separated list to `--file-ids`:

```sh
nmc add 1234 --file 42
nmc add 5678 --file-ids 99,100
```

Inspect the current load order at any time:

```sh
nmc show           # downloads missing archives first
nmc show --offline # displays without automatic downloads
```

Human-readable `show` output downloads missing archives by default.
`show --json` always remains read-only so its output stays valid JSON.

## Resolve and Extract

```sh
nmc lock
nmc extract
```

`nmc lock` resolves the manifest, downloads missing archives, records BLAKE3 checksums, and detects file conflicts.
`nmc extract` verifies those inputs and extracts in load order, so later mods win conflicts.

Without a lock, `nmc download` resolves and downloads the manifest without writing one.
With a lock, it also records available archive paths and checksums back into the lock.
The command prints a contextual next step to keep the workflow moving.

!!! tip "Review conflicts before extracting"

    Run `nmc files --conflicts` after locking.
    Each conflict lists the providers and the winning mod.
    Use `nmc order` to change the result deliberately.

!!! warning "Baldur's Gate 3 load order"

    BG3-specific mod load order management is not currently supported.
    `nmc order` controls extraction order and file-conflict winners only;
    nmc does not read or write `modsettings.lsx` or configure the game's own load order.
    Use the game or a BG3-specific tool for that.

## Work from Another Directory

Every command accepts `-C` or `--project`.
Discovery walks upward to the nearest directory containing `nmc.toml` or `nmc.lock`:

```sh
nmc -C ~/modpacks/my-modpack show
nmc -C ~/modpacks/my-modpack download
```

A nearer manifest or lock is never skipped in favor of an ancestor's file.

## Where to Next

- [Commands](commands.md) maps every command to its purpose.
- [Collections & load order](guides/collections.md) explains ordering and conflicts.
- [Files & extraction](guides/files.md) covers archive inspection and per-file options.
- [Manifest & lockfile](reference/manifest.md) documents the files behind the workflow.
