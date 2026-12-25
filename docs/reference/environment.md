---
icon: lucide/sliders-horizontal
---

# Environment & Output

nmc keeps interactive output readable and redirected output suitable for logs, scripts, and CI.

## Environment Variables

| Variable            | Effect                                                               |
| ------------------- | -------------------------------------------------------------------- |
| `NMC_API_KEY`       | API key; takes precedence over `NEXUS_API_KEY` and the stored key.   |
| `NEXUS_API_KEY`     | Alternative API key variable.                                        |
| `NEXUSMODS_COOKIES` | Session cookie; takes precedence over the stored cookie.             |
| `XDG_CONFIG_HOME`   | Linux base directory for the global config; defaults to `~/.config`. |
| `XDG_CACHE_HOME`    | Linux base directory for metadata cache; defaults to `~/.cache`.     |
| `PAGER`             | Pager for `show` and `files`; defaults to `less -R -F -X`.           |
| `NO_COLOR`          | Disables color and Unicode status indicators when present.           |
| `TERM`              | `TERM=dumb` disables terminal styling and hyperlinks.                |

Empty credential variables are ignored.
Stored values are trimmed before use.

Example for one command:

```sh
PAGER=cat nmc show
NO_COLOR=1 nmc lock
```

Avoid placing credentials directly in shared scripts or CI logs.
Use your CI provider's secret storage and mask the values in output.

## Streams and Exit Status

Successful command output goes to stdout.
Warnings and errors go to stderr.
Help and version requests return `0`, runtime failures return `1`, and command-line usage errors return `2`.
Nonzero statuses allow command chains to stop when needed:

```sh
nmc lock && nmc extract
```

Verbose diagnostics also go to stderr:

```sh
nmc --verbose download
```

## Plain Output for Automation

```sh
nmc --no-progress --no-pager --no-links show > modlist.txt
nmc --no-progress download 2> download-errors.log
```

Redirected stdout is not a terminal, so hyperlinks and Unicode status symbols are omitted automatically.
Explicit flags are useful when output is captured by a terminal multiplexer, CI wrapper, or pseudo-TTY.

## Status Messages

On a capable terminal:

```text
✓ Added mod 1234 (Example Mod)
⚠ keeping the manual placement of a mod
✗ archive checksum verification failed
```

In a pipe:

```text
Added mod 1234 (Example Mod)
warning: keeping the manual placement of a mod
error: archive checksum verification failed
```

`NO_COLOR` also selects the plain forms.
Errors returned by the top-level command include the full context chain to make the failing operation clear.

## Paths and Links

Paths inside the project are shown relative to its root.
External paths remain absolute.
Archive and mod names are sanitized to remove control characters before display.

On interactive terminals, mod and collection names may use OSC 8 hyperlinks.
Use `--no-links` to disable them independently of color settings.

## Paging

`show` and `files` page long output only when stdout is a terminal.
The default pager is:

```sh
less -R -F -X
```

Override it or disable paging:

```sh
PAGER="less -R -F -X" nmc files --all
nmc --no-pager files --all
```

An explicitly configured pager that cannot start reports an error,
and every pager that exits unsuccessfully reports its status.
If the default pager cannot start, nmc falls back to printing directly.
`PAGER` is split into an executable and arguments directly, not through a shell; single quotes, double quotes,
and backslash escapes are supported.
`--no-pager` bypasses pager handling entirely.

## Parallelism and Progress

### Progress Bars

Downloads show overall and current-file progress on interactive terminals.
Disable them for logs or to see per-file details:

```sh
nmc --no-progress download
```

Cached files are excluded from progress totals so percentages and speeds reflect actual download work.

### Worker Pool

Metadata resolution and archive downloads use a bounded worker pool sized to half the available CPU cores,
with a minimum of one worker.
The `download` command schedules smallest-first, and result processing preserves the planned order.
Lockfile hashing walks archives one at a time,
while BLAKE3 can hash each individual archive in parallel across the pool.
