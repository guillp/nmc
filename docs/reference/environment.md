---
icon: lucide/sliders-horizontal
---

# Environment & Output

nmc keeps interactive output readable and redirected output suitable for logs, scripts, and CI.

## Environment Variables

| Variable            | Effect                                                             |
| ------------------- | ------------------------------------------------------------------ |
| `NMC_API_KEY`       | API key; takes precedence over `NEXUS_API_KEY` and the stored key. |
| `NEXUS_API_KEY`     | Alternative API key variable.                                      |
| `NEXUSMODS_COOKIES` | Session cookie; takes precedence over the stored cookie.           |
| `PAGER`             | Pager for `show` and `files`; defaults to `less -R -F -X`.         |
| `NO_COLOR`          | Disables color and Unicode status indicators when present.         |
| `TERM`              | `TERM=dumb` disables terminal styling and hyperlinks.              |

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
Failures return a nonzero exit status, so command chains stop when needed:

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

Redirected stdout is not a terminal,
so hyperlinks and Unicode status symbols are omitted automatically.
Explicit flags are useful when output is captured by a terminal multiplexer, CI wrapper,
or pseudo-TTY.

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
Errors returned by the top-level command include the full context chain to make the failing
operation clear.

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

If a configured pager cannot start or exits unsuccessfully, nmc reports the error.
`--no-pager` bypasses pager handling entirely.

## Progress Bars

Downloads show overall and current-file progress on interactive terminals.
Disable them for logs or to see per-file details:

```sh
nmc --no-progress download
```

Cached files are excluded from progress totals so percentages
and speeds reflect actual download work.
