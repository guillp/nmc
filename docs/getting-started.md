---
icon: lucide/rocket
---

# Getting Started

Go from an empty folder to a verified, reproducible modpack.
The whole workflow uses four core commands: `init`, `add`, `lock`, and `extract`.

## Install nmc

=== "Prebuilt binary"

    Download the archive for your platform from the
    [GitHub releases](https://github.com/guillp/nmc/releases), extract it, and place the `nmc`
    executable on your `PATH`.
    Every release includes SHA-256 checksums for verifying the download.

=== "From a checkout"

    ```sh
    cargo install --path .
    ```

    Run this command from the root of the nmc repository.
    Once the crate is published, `cargo install nmc` will install the released version directly.

Confirm the installation:

```sh
nmc --version
nmc --help
```

## Configure Access

Public metadata can be read without credentials.
Downloading requires either a NexusMods API key with Premium access or a web session cookie
for standard downloads.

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

    Copy the full cookie from an authenticated browser session on
    [NexusMods](https://www.nexusmods.com).
    The cookie is verified before it is saved and is only sent to approved NexusMods hosts.

!!! note "Credentials are optional until you download"

    You can initialize a project, inspect its manifest,
    and prepare completions before configuring credentials.
    See [Configuration](configuration.md) for environment variables, storage locations,
    and validation options.

## Create Your First Project

Create a dedicated directory, then initialize it with your NexusMods game domain
and extraction target:

```sh
mkdir my-modpack
cd my-modpack
nmc init --game baldursgate3 --target "~/Games/BG3/Mods"
```

This creates `nmc.toml` and a local `.nmc/` cache.
The target defaults to `mods` inside the project when you omit `--target`.

## Add Mods and Collections

Use a numeric mod ID, a NexusMods URL, or a public collection slug or URL:

```sh
nmc add 1234
nmc add https://www.nexusmods.com/baldursgate3/mods/5678
nmc add https://www.nexusmods.com/games/baldursgate3/collections/abc123
```

Collections include mandatory mods by default.
Add `--optional` to include optional mods too.
To pin specific archives for a direct mod,
repeat `--file` or pass a comma-separated list to `--file-ids`:

```sh
nmc add 1234 --file 42
nmc add 5678 --file-ids 99,100
```

Inspect the current load order at any time:

```sh
nmc show
```

## Resolve and Extract

```sh
nmc lock
nmc extract
```

`nmc lock` resolves the manifest, downloads missing archives, records BLAKE3 checksums,
and detects file conflicts.
`nmc extract` verifies those inputs and extracts in load order, so later mods win conflicts.

If you want to download without writing the lock yet, use `nmc download` first.
The command prints a contextual next step to keep the workflow moving.

!!! tip "Review conflicts before extracting"

    Run `nmc files --conflicts` after locking.
    Each conflict lists the providers and the winning mod.
    Use `nmc order` to change the result deliberately.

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
