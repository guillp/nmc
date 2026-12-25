---
icon: lucide/settings
---

# Configuration

nmc separates global credentials, project declarations, generated resolution data, and downloaded archives.
This keeps secrets out of the modpack and makes the project easy to share.

## Credentials

```sh
nmc config set-key
nmc config set-cookie
nmc config show
nmc config check
nmc config path
```

| Command      | Behavior                                                     |
| ------------ | ------------------------------------------------------------ |
| `set-key`    | Validate and store a NexusMods API key.                      |
| `set-cookie` | Verify and store a NexusMods web session cookie.             |
| `show`       | Display masked credential summaries, never the full secrets. |
| `check`      | Validate the configured key and cookie.                      |
| `path`       | Print the global configuration file location.                |

Omit the value to use a hidden prompt or stdin.
This avoids exposing secrets in shell history and the process list.
`--no-check` saves without validation, which is useful offline but does not make rejected credentials work.
Validation reports the account name and Premium status when available,
and rejected credentials leave the existing file unchanged.
With neither credential set, `config check` prints not-set messages and returns success;
validation failures return a nonzero status.
`config show` fully masks secrets of eight characters or fewer and otherwise shows only the first
and last four characters.
Cookie summaries also include the byte length.

Environment variables take precedence over stored values:

| Variable            | Purpose                                            |
| ------------------- | -------------------------------------------------- |
| `NMC_API_KEY`       | NexusMods API key; checked before `NEXUS_API_KEY`. |
| `NEXUS_API_KEY`     | Alternative API key variable.                      |
| `NEXUSMODS_COOKIES` | Full NexusMods session cookie string.              |

The global file has two optional fields:

```toml
api_key = "<your-api-key>"
cookies = "<your-full-cookie-string>"
```

Keep this file private and do not commit it.
Saving credentials rewrites normalized TOML, so manual comments and formatting are not preserved.
Environment variables override these stored values.

| Platform | Global config file                              | Metadata cache              |
| -------- | ----------------------------------------------- | --------------------------- |
| Linux    | `~/.config/nmc/config.toml`                     | `~/.cache/nmc/mods`         |
| macOS    | `~/Library/Application Support/nmc/config.toml` | `~/Library/Caches/nmc/mods` |
| Windows  | `%APPDATA%\nmc\config.toml`                     | `%LOCALAPPDATA%\nmc\mods`   |

On Linux, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` replace the default config and cache base directories when set.
On Unix, nmc creates the global config with owner-only permissions and warns if other local users can read it.
Repair permissive settings with `chmod 600 /path/to/config.toml`.

!!! warning "Cookie scope"

    Cookies are sent only to `https://www.nexusmods.com` for session verification and applicable web downloads.
    HTTPS and approved hosts are enforced, and cross-origin redirects strip the cookie.

A fully cached project with a current lock can run `nmc download` without credentials or network access.
Public metadata reads also work without credentials;
lock-driven downloads need credentials only when archives must be fetched.

## Project Files

| Path              | Role                                                            | Edit directly?                     |
| ----------------- | --------------------------------------------------------------- | ---------------------------------- |
| `nmc.toml`        | Game, target, mods, collections, order, and extraction options. | Yes, preferably with nmc commands. |
| `nmc.lock`        | Exact resolution, archive paths, checksums, and conflicts.      | No; regenerate with `nmc lock`.    |
| `.nmc/downloads/` | Downloaded archives and file-identity sidecars.                 | No; manage with nmc.               |
| `.nmc/.gitignore` | Keeps the local cache out of version control.                   | Normally no.                       |

Commit `nmc.toml` and `nmc.lock` to share a reproducible modpack.
The `.nmc/` cache is local and can be recreated with `nmc download`.

A minimal manifest looks like this:

```toml
[project]
name = "my-modpack"
game = "baldursgate3"
target = "~/Games/BG3/Mods"
ignore_files = ["*info.json"]

[[mods]]
id = 1234
direct = true
file_ids = [42]
```

See [Manifest & lockfile](reference/manifest.md) for every field and the freshness rules
that connect the two project files.

## Metadata Cache

Mod metadata, file lists, game IDs, and collections are cached on disk for one hour in the platform locations above.
Cache writes are best-effort; unreadable, malformed, or expired entries are ignored and fetched again when needed.

- Repeated resolution is faster and makes fewer API requests.
- `--refresh` bypasses the cache for the current command.
- `nmc update` always refreshes because its purpose is to find new versions.
- Game-domain completion uses the same disk cache and remains available offline after one successful online result.

## Output and Terminal Behavior

Successful status lines use `✓`, warnings use `⚠`, and errors use `✗` on capable terminals.
Piped output keeps plain text and `warning:` or `error:` prefixes.

Paths inside the project are relative to its root; external paths remain absolute.
Mod and collection names can be clickable OSC 8 hyperlinks when stdout is a terminal.

| Option or variable | Effect                                                   |
| ------------------ | -------------------------------------------------------- |
| `--no-links`       | Disable hyperlinks.                                      |
| `--no-pager`       | Print `show` and `files` output directly.                |
| `--no-progress`    | Disable progress bars.                                   |
| `NO_COLOR`         | Disable color and terminal status symbols.               |
| `TERM=dumb`        | Disable terminal styling and hyperlinks.                 |
| `PAGER`            | Override the pager command; defaults to `less -R -F -X`. |

See [Environment & output](reference/environment.md) for scripting examples.
