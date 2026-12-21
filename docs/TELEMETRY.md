# Error reporting

`mosio` and `mosio-agent` can report their own internal failures to Sentry so that crashes are visible. **Released
binaries (npm `@usemosio/cli`) have it on**, with the project's DSN built in; a build from source has it off, because
without a DSN nothing is sent. Turn it off with `MOSIO_TELEMETRY=off` or `DO_NOT_TRACK=1`. There is no Sentry client: nothing is initialised at start and no background
thread runs. Only when a reportable error or a panic happens, one event is built, scrubbed and POSTed once, synchronously,
to the DSN's envelope endpoint (timeout 2 seconds), and the command carries on or exits. The DSN is not even parsed
until then, so a run that does not fail costs the same with reporting on as off (measured on a release build:
`mosio --version`, `--help` and `check` have the same start time and peak memory with and without the built-in DSN). The Studio has its own reporting;
this page covers the Rust binaries only.

## Turn it on

| Variable | Meaning |
|---|---|
| `MOSIO_SENTRY_DSN` | The Sentry DSN. Enables reporting and overrides any DSN built into the binary. An empty or invalid value leaves it off (an invalid one prints a one-line note on stderr). |
| `MOSIO_TELEMETRY` | `off` (also `0`, `false`, `no`) disables reporting whatever DSN is set or built in. |
| `DO_NOT_TRACK` | The cross-tool opt-out: any value except empty, `0` or `false` (so `1`, `true`) disables reporting, like `MOSIO_TELEMETRY=off`. |
| `MOSIO_SENTRY_ENV` | Optional environment name (`production`, `staging`, ...). Default `production` for release builds, `development` for debug builds. |
| `MOSIO_SENTRY_SAMPLE_RATE` | Optional fraction of events to keep, `0.0` to `1.0`. Default `1.0`. An invalid value is ignored. |

```
MOSIO_SENTRY_DSN=https://<key>@<host>/<project> mosio render ./my-video
```

A build can carry a default DSN: if `MOSIO_SENTRY_DSN_BUILD` is set when the binary is compiled, that DSN is used when
`MOSIO_SENTRY_DSN` is not set. The release workflow (`.github/workflows/npm-package.yml`) sets it from the repository
secret `MOSIO_CLI_SENTRY_DSN` (the maintainers' Sentry project) for every build except pull requests, so the binaries
on npm report by default; the DSN is never committed. The proof jobs of that workflow run with `MOSIO_SENTRY_ENV=ci`.
To change the project, replace the secret (`sentry dsn list ORG/<project> --json` gives the DSN; pipe it into
`gh secret set MOSIO_CLI_SENTRY_DSN -R usemosio/mosio` without printing it).

The release matches the Studio host and page. If `MOSIO_CORE_COMMIT` is set at run time (non-empty, hex), the release is
`mosio@<that value>` for both binaries. Otherwise it is `mosio@<version>+<git sha>` (or `mosio-agent@...`); the sha is the
short HEAD of the build, taken from `MOSIO_GIT_SHA` at build time or from `git`, and is left out when the build had neither.
Which binary sent an event is always in the `component` tag, and the crate version in `mosio_version`.

## What is reported

* **Panics**, in any thread (the panic message, scrubbed; no backtrace).
* **Top-level command failures** that end in an internal or infrastructure code. The event carries the error code
  (tag `error_code`), the command (tag `command`: `render`, `export`, `stills`, `preview`, `check`, `inspect`, `mcp`,
  `media cutout`, ...), `component` (`mosio` or `mosio-agent`), the Mosio version, the OS and the CPU architecture. It does
  **not** carry the error text.
* In `mosio-agent`, the same for its top-level errors (`serve`, `mcp-stdio`, `probe`, ...).

Which codes count is a short allow-list in `crates/mosio-telemetry/src/allow.rs` (one line per entry, with a comment):
`E_INTERNAL`, `E_IO`, `E_RENDER`, `E_CDP_TIMEOUT`, `E_MEDIA_TIMEOUT`, `E_TIMEOUT`, `E_PROVIDER_SPAWN`, `E_STUDIO_START`,
`E_MCP_AGENT_START`, plus the browser codes (`E_BROWSER_CRASHED`, `E_BROWSER_MISSING`, ...), the renderer codes
(`E_RENDERER_CRASHED`), the FFmpeg codes (`E_FFMPEG_MISSING`, ...), `E_ENCODE` and the Blender codes (`E_BLENDER_CRASHED`,
...). Never sent, even inside those families: `E_BLENDER_MISSING`, `E_BLENDER_VERSION`, `E_RENDERER_PROFILE`, `E_CANCELLED`
and `E_PANIC` (a panic is already reported at the panic site). Warnings (`W_*`) and verdicts on your own project or
arguments are never sent: findings of `mosio check`, `E_NOT_A_PROJECT`, `E_USAGE`, `E_FRAME_RANGE`, `E_MANIFEST` and the like.

## What is never sent

Every event passes a scrubber (`crates/mosio-telemetry/src/scrub.rs`, unit-tested) before it leaves the process:

* No hostname (`server_name`), user, IP address, request, headers, cookies or body (`send_default_pii` is off).
* No breadcrumbs, no extra data, no module list, no debug images, no thread names. Only the tags listed above and the OS
  and runtime contexts are kept.
* **Paths:** the working directory becomes `<project>`, the home directory and `MOSIO_HOME` become `<home>`, and every other
  path (absolute, `~/`, Windows, or relative with a directory) becomes `<path>`; a bare file name with a source or media
  extension becomes `<file>`. Stack frames keep only the source location of Mosio and its crates.
* **Secrets:** the values of environment variables whose name contains KEY, TOKEN, SECRET, PASSWORD, AUTH, DSN, COOKIE or
  SESSION (the Studio and MCP tokens among them), `Authorization`/`Bearer`/`Basic` values, `token=...` pairs, `NAME=value`
  environment assignments, API-key/JWT/GitHub/Slack/AWS-shaped strings, any 24+ character mixed letter-digit string, URL
  user-info and query strings (a URL keeps scheme and host), and e-mail addresses.
* **Project content:** no scene HTML, file contents or text from your project. A panic message loses everything inside
  quotes, is cut to one line of at most 240 characters, and is otherwise scrubbed as above.

## First-run notice

When reporting is on, the first interactive run prints one line on stderr: "Mosio sends crash/error reports only when
something fails; no personal data. Turn off with DO_NOT_TRACK=1 or MOSIO_TELEMETRY=off. See docs/TELEMETRY.md". It is shown
once: `telemetry-notice` (a Unix timestamp) is written to the cache directory (`$MOSIO_HOME`, else `$XDG_CACHE_HOME/mosio`,
else `~/.cache/mosio`, next to `telemetry-backoff`); delete it to see the notice again. It is not shown when stderr is not a
terminal, when `CI` (or `GITHUB_ACTIONS`, `GITLAB_CI`, ...) is set, when reporting is off (opt-out, or no DSN as in a source
build), or for `--help`, `--version`, `mcp` and `--json`. It never touches stdout, and if the marker cannot be written the
notice is skipped, never repeated. The only cost is one `stat` of the marker.

## Exit behaviour

The report is sent synchronously and cut off after 2 seconds, so an offline machine delays a failing command by at most
that long. A successful command never touches the network for reporting.

If the endpoint answers `429` (or sends `Retry-After` / `X-Sentry-Rate-Limits` covering errors), the reporter stays quiet for
the time it asks (60 seconds when none is given, at most 24 hours) by writing a small `telemetry-backoff` file with a
timestamp in the CLI's cache directory (`$MOSIO_HOME`, else `$XDG_CACHE_HOME/mosio`, else `~/.cache/mosio`); until then no
request is made. A `413` is dropped, never retried.

## Building

The reporter is the `sentry-types` crate (data types only) plus the HTTP client the CLI already uses (`ureq` over rustls:
no OpenSSL, no async runtime). It stays inert unless a DSN is set.
