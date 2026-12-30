# Install and run from source

See the [Mosio user guide](guide/README.md) for a first-time setup.

Mosio is installed from npm (section 0) or built from source. It targets **Linux x86-64, Debian 13** (a host, a
container or a sandbox). The npm packages also install on macOS 13.3+ (Apple silicon or Intel) and Windows x64; each
has a clean-install proof in CI, and frames can differ from Linux by a few pixels (font rasterizers), so determinism
holds per operating system.

`mosio` also runs as root (agent sandboxes, Docker): Chromium cannot run its sandbox as root, so by default it falls back
to `--no-sandbox` and says so (`W_NO_SANDBOX`). For the sandbox run as a normal user; `scripts/as-user.sh '<command>'`
runs a command as an unprivileged `mosio` user when you are root. See "Chromium sandbox" below.

## 0. Install (Linux x86-64, macOS, Windows x64)

```sh
curl -fsSL https://mosio.me/install | sh      # Linux x86-64, macOS 13.3+: the native binary, no Node (see below)
irm https://mosio.me/install.ps1 | iex        # Windows x64, PowerShell: the same
npm i -g @usemosio/cli                        # any of them, Node 22.12+; or, without installing: npx -p @usemosio/cli mosio init ./my-video
```

The rest of this section is about the npm package; the scripts are under "Install without Node" below. Then:

```sh
mosio doctor                    # what is missing and how to fix it
mosio init ./my-video && mosio check ./my-video
mosio render ./my-video -o my-video.mp4     # the first run downloads the toolchain (about 200 MB, once)
mosio studio ./my-video
mosio mcp install               # Claude Code, Codex, Cursor
```

Needs Node 22.12+, on glibc Linux x86-64 (Debian 13 or similar),
macOS 13.3+ (Apple silicon or Intel) or Windows x64 (PowerShell or Git Bash; the toolchain goes to
`%LOCALAPPDATA%\mosio\home`). On Windows the package is built without `mosio media transcribe` for now, and the
Visual C++ redistributable is not needed: `mosio` has the C runtime built in and `mnext` has its runtime DLLs beside it.
`@usemosio/cli` is a small launcher (bins `mosio` and `mosio-agent`); the binaries, the kit and the built Studio come from the platform package
`@usemosio/cli-linux-x64`, `-darwin-arm64`, `-darwin-x64` or `-win32-x64` (optional dependencies; npm installs the one for your machine). The pinned toolchain is **not** in the
packages. `mosio setup` (also run by the first command that renders or inspects, e.g. `render`, `stills`, `preview`, `inspect`, `media`; `search`, `registry`, `add`, `doctor`, `log` never download it; `MOSIO_NO_FETCH=1` turns that off) downloads (a cut-off download resumes with an HTTP Range request from `<file>.part`; `mosio mcp install` runs it too)
into `$MOSIO_HOME` (default `~/.local/share/mosio/home`), checking every file against `toolchain.lock.json`:

| What | Source | Size |
|---|---|---|
| Chromium (chrome-headless-shell) | Chrome for Testing (linux64, mac-arm64 or mac-x64; one version), SHA-256 of zip and binary | 105-126 MB |
| FFmpeg and ffprobe | pinned static build 7.0.2 for the platform (GPL, downloaded, never bundled), SHA-256 each | 52-62 MB |
| Inter font | rsms/inter v4.1, SHA-256 | 0.9 MB |
| Noto Color Emoji font (Linux; skipped when fontconfig already has it) | googlefonts/noto-emoji v2.051, SHA-256 | 10.7 MB |
| Scene libraries: GSAP, three.js, lottie-web, d3 (registry scenes and recipes declare them) | npm registry tarballs, SHA-256 of tarball and file, into `$MOSIO_HOME/lib` | 11 MB |

The static FFmpeg is used instead of the Debian package; `mosio doctor` accepts either pinned build. If the machine
already has the pinned Debian FFmpeg, nothing is downloaded for it. Chromium also needs a few system libraries (a plain
Debian image lacks them): `mosio setup` and `mosio doctor` print the missing ones and the one `apt-get install` line. Before the browser is installed
`mosio doctor` cannot ask `ldd`, so its first report already says both steps: `mosio setup`, then the install line for this host
(the whole package list; the package manager skips what is installed). The table above sums to about 200 MB.
No root, curl, unzip or xz is needed for the downloads. `mosio setup --check` reports the state without downloading.

`mosio mcp install` run from `npx` first copies the install to `~/.local/share/mosio/npm/<version>` so the agent
configs never point into the npx cache. Not supported yet: Linux arm64, Windows arm64. The clean-install proofs are
`scripts/npm-clean-install-proof.sh` and `scripts/npm-clean-install-proof-win.sh`; the CI workflow is `.github/workflows/npm-package.yml`.

### Install without Node (native binary)

```sh
curl -fsSL https://mosio.me/install | sh        # Linux x86-64, macOS 13.3+
irm https://mosio.me/install.ps1 | iex          # Windows x64 (PowerShell)
```

`https://mosio.me/install` (also `/install.sh`) and `/install.ps1` serve `install.sh` and `install.ps1` from this
repository's `main` branch as plain text (`/install` gives `install.ps1` to PowerShell). `install.sh` stops with a
message on any other system or architecture (Linux arm64 too); it does not check the macOS version, so on macOS older
than 13.3 the install finishes but `mosio` does not run. `install.ps1` always installs the x64 build. The script downloads the platform archive from the GitHub release (`mosio-linux-x64.tar.gz`, `mosio-darwin-arm64.tar.gz`,
`mosio-darwin-x64.tar.gz` or `mosio-win32-x64.zip`; `MOSIO_VERSION=v0.1.0` for a tag, default the version npm calls
`latest`, because GitHub's "latest release" skips prereleases), checks it against the release's `SHA256SUMS`, unpacks it
and runs `mosio setup`. Releases are signed without a key: the release workflow attaches `mosio.sigstore.json`, a Sigstore
build-provenance attestation of the archives tied to `usemosio/mosio`'s own workflow. When `gh` (signed in) or `cosign`
is installed the script checks the archive against it and stops on a mismatch; without either it says it checked the
SHA-256 only (`MOSIO_REQUIRE_SIGNATURE=1` makes the signature required). By hand:
`gh attestation verify mosio-linux-x64.tar.gz --repo usemosio/mosio`. The archive holds the same files as the `@usemosio/cli-<platform>` package (`bin/mosio`,
`bin/mosio-agent`, `toolchain.lock.json`, the kit and the built Studio), which `mosio` finds next to its executable, so it is
unpacked as a whole to `~/.local/share/mosio/kit` (`MOSIO_KIT_DIR`) and `mosio` / `mosio-agent` are linked into
`~/.local/bin` (`MOSIO_INSTALL_DIR`). On Windows it goes to `%LOCALAPPDATA%\mosio\kit` (`MOSIO_INSTALL_DIR` sets the parent; only its `kit` subdirectory is replaced), `kit\bin` is put first on your user
PATH, and the old `%LOCALAPPDATA%\mosio\bin\mosio.exe` is retired. `mosio setup` is native Rust: it downloads the table's toolchain
into `$MOSIO_HOME` and checks every file against `toolchain.lock.json` (built into the binary), writes the fontconfig file, and
can be run again any time (`--check` only reports, `--force` downloads again). Later commands find the default home on
their own. The npm package is the same binary behind a small Node shim.

For stable releases on macOS or Linux x86-64, use Homebrew.

```sh
brew install usemosio/tap/mosio
mosio setup
```

The release assets are built from the npm tarballs by `scripts/release-assets.sh`; the release workflow attaches them after
every real publish (see "Releases" in [CONTRIBUTING.md](../CONTRIBUTING.md)).

## 1. Toolchain

```sh
scripts/bootstrap.sh            # pinned apt packages, Chromium, optional GSAP, Rust toolchain
scripts/gen-assets.sh           # deterministic fixture assets, verified against fixtures/assets.lock
cargo build --release --locked
```

`scripts/bootstrap.sh` reads `toolchain.lock.json` and installs:

- the exact FFmpeg, x264, Inter and Noto Color Emoji font packages (Debian versions pinned in the lock file);
- `chrome-headless-shell` (Chrome for Testing), checked against a SHA-256 for both the zip and the binary; every platform's zip is also mirrored at github.com/usemosio/toolchain (the lock's `mirrors`), tried when `storage.googleapis.com` is unreachable, e.g. in sandboxed agent environments, with the same SHA-256 checks;
- the optional GSAP and Three.js libraries, each checked against a SHA-256;
- the Rust toolchain from `rust-toolchain.toml`.

It installs into `$MOSIO_HOME` (default `<repo>/.mosio-home`, git-ignored). It needs root or `sudo` only for apt; run it as your normal user (it calls `sudo` for that step) so the checkout and `$MOSIO_HOME` stay yours. `scripts/install.sh` run as root does the apt step as root, then hands the checkout to a normal user (`$SUDO_USER`, else `mosio`) and continues as that user. With
`SKIP_APT=1` it installs only the browser and libraries and leaves the system packages to you. If the pinned package
versions are no longer available, it stops and names a snapshot mirror from the lock file.

On another distribution (Ubuntu 24.04, for example) the pinned Debian packages are not available. Run
`STATIC_FALLBACK=1 scripts/install.sh` (or `STATIC_FALLBACK=1 scripts/bootstrap.sh`): it installs the unversioned
packages from your apt and downloads the pinned static FFmpeg and Inter (the same files `mosio setup` uses, SHA-256
checked) into `$MOSIO_HOME`. Then `export MOSIO_HOME=<repo>/.mosio-home` so `mosio` picks them up. `mosio doctor`
accepts that build, but renders are not byte-comparable with a Debian 13 host; compare frames on Debian (CI, E2B).

Docker is the alternative: `docker build -t mosio .`.

### Verify with `mosio doctor`

```sh
target/release/mosio doctor
```

`doctor` prints one JSON document that checks the Chromium version and binary hash, a launch of Chromium (with its sandbox
where it can run), the FFmpeg version and build configuration, the encoders, the optional libraries and the fonts. It also prints
the renderer fingerprint. Every check has a status of `ok`, `fail`, `blocked` or `info`; a check that found a known
problem also carries a `code` and a `fix`. Fix anything that is not
`ok` before rendering. A hash or version mismatch means the machine does not match `toolchain.lock.json`, and
renders are then not comparable with other machines.

`mosio` finds `toolchain.lock.json` by walking up from the current directory. Use `--lock FILE` or `MOSIO_LOCK` to
point at one, and `MOSIO_HOME` for a different install directory.

### Chromium sandbox (auto by default) and Ubuntu 23.10+ AppArmor

`MOSIO_SANDBOX` has three settings (the global flags `--sandbox` and `--no-sandbox` do the same for one command):

| Setting | Behaviour |
|---|---|
| unset (auto) | Chromium starts with its sandbox. If that cannot work because you are root, AppArmor restricts user namespaces (Ubuntu 23.10+) or the environment has no user namespaces, mosio starts it with `--no-sandbox`, prints the warning `W_NO_SANDBOX` with the reason (`root`, `apparmor` or `userns`) and reports `execution.browser.sandbox` as `"off (reason)"` (`"on"` otherwise). As root the first try is skipped. The outcome is cached in `$MOSIO_HOME/state/sandbox.json` (per user, browser binary and kernel), so a render does not pay for a failed launch; `mosio doctor` refreshes it. |
| `1` / `--sandbox` | Required: the sandbox must start, else the command stops with the fix (as root: `E_ROOT_SANDBOX` with a `useradd -m mosio && su mosio -c '...'` line; with AppArmor: `E_BROWSER_SANDBOX_USERNS` and the profile). The server images under `deploy/` (Cloud Run, GPU, Hub) set it because they render other people's HTML. |
| `0` / `--no-sandbox` | Off on purpose, no warning. A malicious page that exploits a Chromium bug then runs as your user. |

This is what makes mosio work in agent sandboxes (root, no `sudo`, no user namespaces). Without the sandbox, a malicious page that exploits a Chromium bug runs as your user; for HTML you did not write run as a normal user or set `MOSIO_SANDBOX=1`.

With the sandbox required (or in auto mode, to keep the sandbox), stock Ubuntu 23.10+ (24.04 included) needs an AppArmor profile: it restricts unprivileged user
namespaces (`kernel.apparmor_restrict_unprivileged_userns=1`), so without a profile for the pinned browser
`chrome-headless-shell` dies at launch with "No usable sandbox" and mosio reports `E_BROWSER_SANDBOX_USERNS`.

- `scripts/install.sh` skips the AppArmor step (one line says the sandbox is off by default) unless you set
  `MOSIO_SANDBOX=1` or pass `--apparmor yes|ask`. Then it detects the restriction after installing the browser (a trial
  launch fails with the sandbox error) and asks before using `sudo` to write `/etc/apparmor.d/mosio-chrome` and load it
  with `apparmor_parser -r`. It only writes that file, only when it is absent, identical, or carries mosio's marker
  line, and it is safe to run again. `--apparmor yes` or `MOSIO_INSTALL_APPARMOR=yes` installs without asking;
  `--apparmor no` or `MOSIO_INSTALL_APPARMOR=no` only prints the commands (also when there is no terminal to ask on).
- `scripts/bootstrap.sh` run on its own does the same check: skipped unless the sandbox is wanted, then it prints the
  commands and changes nothing, unless `MOSIO_INSTALL_APPARMOR=yes`.
- `mosio doctor` reports `chrome.sandbox` (the mode and the outcome: `sandbox: on`, or `sandbox: off (reason)`) and
  refreshes the cached probe. As root it adds the info check `chrome.sandbox_root` (what auto mode will do). The check
  `chrome.sandbox_userns` is `info` where the sysctl is not 1 or the sandbox is off on purpose, `ok` when the browser
  launches with it, and with `MOSIO_SANDBOX=1` a `fail` with code `E_BROWSER_SANDBOX_USERNS` and the exact profile and
  commands otherwise. The `sources.*` checks say whether `storage.googleapis.com` (Chromium), `github.com` (the
  toolchain mirror) and `registry.npmjs.org` answer within 5 s; they only report, an unreachable host never fails doctor.
- In a container the profile has to be loaded on the host and the container started with
  `--security-opt apparmor=<profile>`; the installer prints those commands instead of using `sudo`.

The profile text, the manual commands and the container variant are in
[TROUBLESHOOTING.md](TROUBLESHOOTING.md#chromium-sandbox-blocked-by-apparmor-e_browser_sandbox_userns).

### Optional toolchains

| Need | Command | Notes |
|---|---|---|
| Native-media fixtures | `scripts/gen-media-fixtures.sh` | Needs a built `mosio` and `espeak-ng`. Verified against `fixtures/media/assets.lock`. |
| Blender and the 3D system packages | `scripts/bootstrap-3d.sh`, then `scripts/gen-3d-assets.sh` | Mesa software GL/Vulkan, Xvfb, bubblewrap and the pinned Blender (into `$MOSIO_HOME/blender`). Run after `bootstrap.sh`, which already installs the Three.js library. `mosio caps` reports what the machine can render. |
| Node packages (SDK, Player, UIs) | `scripts/bootstrap-node.sh`, then `npm ci` | Node 22.12 or newer (`engines` in `package.json`). The script installs the pinned Node 24.22.3 into `$MOSIO_HOME/node`; add its `bin` directory to `PATH`. |

### Registry mirror (sandboxes that block mosio.me)

`@mosio`, `@gfonts` and the community directory are read from `https://mosio.me/r/`. Where that host is blocked but GitHub is
not (agent sandboxes such as Claude.ai chat), the CLI switches to a GitHub mirror with the same paths,
`https://raw.githubusercontent.com/usemosio/registry/main/r/`, after a DNS or connection failure, a 403/407 or another 4xx
(not 408/429) from mosio.me. 5xx and timeouts are retried once first. The choice is kept for the rest of the process and
stderr says `W_REGISTRY_MIRROR: mosio.me unreachable (...), using GitHub mirror` once. The mirror is plain bytes: every item is
still checked against the sha256 its index gives, but in fallback mode the index also comes from the mirror, so trust is then
trust in the `usemosio/registry` repository (the same as for the npm package). Setting `MOSIO_REGISTRY_URL` (or
`MOSIO_GFONTS_URL` for `@gfonts`) turns the fallback off for that namespace. Hosted `@handle` namespaces are not mirrored.
The scene pack of `mosio registry fetch` already comes from GitHub (`usemosio/mosio-packs` releases). The mirror is kept by
`scripts/sync-registry-mirror.sh` and the `registry-mirror` workflow, which needs the repository secret
`REGISTRY_MIRROR_TOKEN` (write access to `usemosio/registry`).

## 2. Run a first project

With `scripts/install.sh` (toolchain, release build, the Studio build, links in `~/.local/bin`; `--no-mcp` skips the
agent configs, `--no-studio` the Studio):

```sh
mosio init ./my-video --width 1080 --height 1920
mosio check ./my-video
mosio studio ./my-video                  # prints the URL (127.0.0.1, ?project=...) and runs until Ctrl-C
mosio render ./my-video -o my-video.mp4
```

Without the installer, from a checkout: `scripts/demo.sh` (check, preview, inspect, edit, incremental render, verify,
rollback, MP4), or `target/release/mosio check fixtures/w3-promo` and `target/release/mosio render fixtures/w3-promo`.

Every command except `mosio studio` and `mosio mcp` prints one JSON document on stdout. See [`CLI.md`](CLI.md). The
project layout is in [`PROJECT-FORMAT.md`](PROJECT-FORMAT.md). `scripts/acceptance/local-flow.sh` checks this whole
flow (install, init, check, studio, edit, render) as an unprivileged user in a fresh sandbox.

### Use it from an agent CLI

`scripts/install.sh` does steps 1 and the build above, then wires Claude Code, Codex and Cursor to Mosio over MCP and
asks before changing any config (`--yes` to skip the question). For Claude Code it also installs every skill in the
kit's `skills/` (`mosio-engine` and its companions; `--no-recipes` is a deprecated no-op). See [`MCP.md`](MCP.md).

## 3. User interfaces

Studio, the integrated application, is in `apps/studio` (user guide: [`STUDIO.md`](STUDIO.md); status: [`CAPABILITIES.md`](CAPABILITIES.md)). These
runnable UIs are available. They all run on loopback only and load third-party npm packages, so run them in a
container or sandbox rather than on a machine with sensitive data.

| UI | Start | Notes |
|---|---|---|
| Studio | `mosio studio <project-dir>` (installed; from a checkout, `npm run build:studio` first, then `mosio studio -- --workspace <dir>`) | Prints a local URL and token as JSON. Open it in full Chromium. The Agent panel also needs a running `mosio-agent serve` (next rows). Details in `STUDIO.md`. |
| Player playground | `npm run playground` (http://127.0.0.1:5173) | Mock runtime by default. For the real Core, start the bridge and open `?runtime=local&ws=<ws>&token=<token>`. |
| Agent host | `cargo build --release --locked -p mosio-agent`, then `target/release/mosio-agent serve <project> --token-file .agent-token` | Needs bubblewrap (`apt install bubblewrap`). For Studio, write the token to `<state>/agent-token` (default `~/.config/mosio-studio/agent-token`). See `docs/agent/STUDIO-INTEGRATION.md`. |
| Agent playground, showcase | `npm run agent:playground`, `npm run agent:showcase` | Ports 5180 and 5181. |

When you open any UI that shows compositions, use **full Chromium with site isolation** (Chrome, Chromium, Edge).
`chrome-headless-shell` has no site isolation. See [`SECURITY.md`](SECURITY.md).

## 4. Run the tests in a disposable sandbox

Builds and tests run in a disposable sandbox, not on your own machine. They build third-party code, start browsers,
and use a lot of CPU. `scripts/e2b.sh` is the helper. It needs Node on the host, the sandbox provider's SDK and an
API key in the environment (the header of the script lists the variables).

```sh
scripts/e2b.sh run --timeout 1h --pull out/ci -- scripts/ci.sh        # build, tests, fixtures, frames and export suites
scripts/e2b.sh run --timeout 1h --pull out/ci -- scripts/ci.sh all    # every acceptance suite (about 41 minutes)
scripts/e2b.sh --help                                                 # step-by-step subcommands
```

`run` creates a sandbox, uploads the committed tree (`git archive HEAD`, and it refuses a dirty tree unless you pass
`--dirty`), runs the command detached with polled logs, pulls the evidence and deletes the sandbox, also on failure
or Ctrl-C. Sandboxes have a maximum lifetime, so split longer suites across runs.

Inside any sandbox or container, as root from the repository root:

| Goal | Command |
|---|---|
| Rust unit and CLI tests | `cargo test --workspace --locked` |
| Format and lint | `cargo fmt --all --check && cargo clippy --workspace --all-targets --release --locked -- -D warnings` |
| Core acceptance suites | `scripts/acceptance/{toolchain,frames,export,project,incremental,inspect,hardening,revisions,contracts}.sh` |
| Native media | `scripts/nm-acceptance.sh` |
| 3D | `scripts/3d-acceptance.sh` |
| SDK and Player | `scripts/sdk-test.sh [unit\|browser\|bench\|all]` |
| Agent host | `scripts/agent-ci.sh` |
| Determinism under load | `scripts/stress-frames.sh <project> <scene> <frames> 4 <outdir>` |

`scripts/ci.sh` runs several of these as stages and writes timings and logs to `out/ci/`.
