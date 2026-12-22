# Contributing

Thank you for helping with Mosio. Bug reports, fixes, docs, new motion primitives and ideas are welcome. By taking part
you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md). Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and
[`docs/CAPABILITIES.md`](docs/CAPABILITIES.md) first; they explain what the engine guarantees.

## Ways to contribute

- **Report a bug or ask for a feature** with an [issue](https://github.com/usemosio/mosio/issues/new/choose). For a
  bug, include `mosio --version`, the output of `mosio doctor`, and the smallest project that shows it. Security
  problems go through [`SECURITY.md`](SECURITY.md), not a public issue.
- **For a large change, open an issue first** so we can agree on the direction before you spend time on it. Small fixes
  and doc changes can go straight to a pull request.
- **Send a pull request** against `main`. Keep it to one logical change, with a test that fails without it, and fill in
  the pull request template. CI must pass; maintainers review as time allows. A pull request runs the core CI shards;
  the 3D, NM, studio end-to-end, Windows and macOS suites run after merge to `main`, or on a pull request a maintainer
  labels `ci:full`.

## License of contributions

Mosio is licensed under `MIT OR Apache-2.0`. Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in Mosio by you, as defined in the Apache-2.0 license, is dual licensed under the MIT license
and the Apache License 2.0, without any additional terms or conditions (inbound = outbound). There is no CLA and no
DCO sign-off to add.

## Build and test

You need the pinned Rust toolchain (`rust-toolchain.toml`) and Node 22.12 or newer. `scripts/bootstrap.sh` installs the
pinned Chromium and FFmpeg; [`docs/INSTALL.md`](docs/INSTALL.md) has the details and `mosio doctor` says what is missing.

```sh
cargo build --release --locked
npm ci
```

The workspace is large: a first release build takes several minutes and links big binaries. Cargo starts one job per
CPU core by default; if the build runs out of memory (the linker is killed, or the machine starts swapping), run fewer
jobs than you have cores: `cargo build --release --locked -j 2`, or `-j 1` on a very small machine, or
`export CARGO_BUILD_JOBS=2` for every command (`cargo test -- --test-threads=2` caps the tests themselves). Later builds are incremental and much faster.

The test suites build and run third-party code, start browsers and render untrusted fixture compositions. If you prefer
not to run them on your own machine, use a disposable container or VM. `scripts/ci.sh` runs the same stages as CI, and
`scripts/e2b.sh run --timeout 1h --pull out/ci -- scripts/ci.sh` runs them in an E2B sandbox if you have an account
(it uploads the committed tree and refuses a dirty one). Say which commit your results are from when you report them.

## Before you commit

All of these must pass:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo test --workspace --locked
```

- **Formatting:** `rustfmt.toml` sets a maximum width of 140. Do not reformat unrelated code.
- **Lints:** clippy runs with `-D warnings` over the whole workspace, tests included. Do not add `#[allow]` (the
  workspace warns on `allow_attributes`). Use `#[expect(..., reason = "...")]` with a real reason.
- **`mosio-agent` file access:** the crate disallows path-based `std::fs` calls (see its `clippy.toml`). Use the
  directory-fd helpers for agent-controlled trees. A remaining use needs an `#[expect]` that says why the path is
  trusted.
- **Locked dependencies:** build and test with `--locked`. If you change `Cargo.toml` or `package.json`, commit the
  updated `Cargo.lock` or `package-lock.json` in the same change, and update `docs/DEPENDENCIES.md` if a pinned
  component or licence changes.
- **TypeScript:** `npm run typecheck`, `npm test`, and for the agent packages `npm run typecheck:agent` and
  `npm run test:agent`. Browser suites are `npm run test:browser`, and `test:agent-browser`.
  Run `npm run schema:check` after changing protocol types.
- **Rust code style:** no panics on user input in non-test code (return an error instead), typed errors with a stable `E_*` code
  (the code is the text before the first `:` of the error message), no shell (argument lists only), and a one-line
  reason on every `unsafe` block.

## Tests that guard Mosio's guarantees

- **Determinism.** A change to the page runtime, the Chromium flags, the capture path or the encoder settings changes
  the renderer fingerprint. Run the `frames`, `export`, `incremental` and `inspect` suites, and
  `scripts/stress-frames.sh`.
- **Fixtures.** Generated assets are pinned by hash (`fixtures/assets.lock`, `fixtures/media/assets.lock`). Do not
  regenerate a lock to make a failure go away. Find out why the bytes changed.
- **Revisions, cancellation, crashes.** `scripts/acceptance/revisions.sh` and `hardening.sh` cover them. Add a case when
  you fix a bug in these areas.
- **Every fix gets a test** that fails without it.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/), imperative, lower case after the colon, no trailing
period:

```text
<type>(<scope>): <summary>

<body: why, and what you measured>
```

Types in use: `feat`, `fix`, `test`, `docs`, `chore`, `build`, `ci`, `style`, `refactor`, `perf`. Scope is the area, for
example `core`, `media`, `3d`, `agent`, `sdk`, `player`, `runtime`, `revision`, `scripts`. Keep one logical change per
commit. Put what you ran and what you saw in the body, not a bare "fixes tests".

Rules:

- Never commit secrets, tokens, `.env` files, or credentials.
- Do not commit generated outputs (`out/`, `target/`, `.mosio-home/`, fixture `assets/`). They are git-ignored.
- Do not commit logs, run evidence or measurement dumps. Summarise numbers in the docs and say how to reproduce them.
- Do not rewrite published history.

## Pull requests

Every change, maintainers' included, goes through a pull request to `main`; nobody pushes to `main` directly.

1. Branch from `main`: `feat/…`, `fix/…`, `docs/…`, `ci/…`.
2. Give the pull request a Conventional Commits title (`fix(studio): keep the playhead on undo`): it becomes the one
   squashed commit on `main`.
3. Fill in the template: what changed, why, and what you ran. Add a `CHANGELOG.md` line under `[Unreleased]` when users
   will notice the change.
4. CI must pass. [CodeRabbit](https://coderabbit.ai) reviews first (it skips pull requests that only touch lock files
   or generated goldens) and a maintainer (see `.github/CODEOWNERS`) reviews
   before merging. Answer or resolve every review thread; ask `@coderabbitai` in a comment if a suggestion is unclear.
5. Pull requests are squash-merged and the branch is deleted.

Dependency updates come from Dependabot every Monday, grouped by ecosystem (`.github/dependabot.yml`).

## Documentation

- State only what is true of the code in the tree. When unsure, read the code or run the check in a sandbox.
- Give a number only when it exists in the repository's docs or comes from a run you can name. Say "not measured"
  otherwise.
- Update [`docs/CAPABILITIES.md`](docs/CAPABILITIES.md) when a status changes, and
  [`docs/TROUBLESHOOTING.md`](docs/TROUBLESHOOTING.md) when you add an error code.
- Do not describe unreleased or planned work as a feature.

## Changelog

Every release gets a `## [VERSION] - YYYY-MM-DD` section at the top of [`CHANGELOG.md`](CHANGELOG.md), written in plain
words for the people who use the CLI: what they will notice, the command or flag, and how to turn a new behaviour off.
Keep internal work (CI, refactors, tests) out. Work in progress waits under `## [Unreleased]`.

mosio.me/changelog shows every dated section (not `Unreleased`), linked to npm. `CHANGELOG.md` ships inside the
`@usemosio/cli` npm package, and usemosio/web checks npm every hour: a new version there updates the page by itself
(that repo's README, "Changelog"). So write the entry before you publish.

## Release assets and Homebrew

To cut a release, see [`docs/RELEASING.md`](docs/RELEASING.md) (`scripts/release.sh VERSION`).

`install.sh`, `install.ps1` and the Homebrew formula download `mosio-linux-x64.tar.gz`, `mosio-darwin-arm64.tar.gz`,
`mosio-darwin-x64.tar.gz`, `mosio-win32-x64.zip` and `SHA256SUMS` from the GitHub release `v<version>`. These are the
`@usemosio/cli-<platform>` npm tarballs repacked without npm's `package/` prefix (`scripts/release-assets.sh`).

- A real publish (npm-package workflow, `publish=true`, `dry_run=false`) ends with the `release` job: it creates or updates the
  release `v<version>` (prerelease when the version has a `-`; notes are the version's CHANGELOG section plus an install
  footer) and attaches the assets from the staging tarballs. It then updates the Homebrew formula (stable versions only).
- Releases that have no assets (v0.1.0-next.1 to next.16) are filled in by hand from the packages already on npm; no token
  is needed to read npm, and `gh` needs write access to the repository:

  ```sh
  scripts/release-attach.sh 0.1.0-next.16 --dry-run     # builds the archives, prints names and checksums, uploads nothing
  scripts/release-attach.sh 0.1.0-next.16               # uploads them with --clobber (creates the release if it is missing)
  ```

- Homebrew: `packaging/homebrew/mosio.rb.tmpl` is rendered by `scripts/homebrew-formula.sh VERSION SHA256SUMS` and pushed to
  `usemosio/homebrew-tap` (`Formula/mosio.rb`) when the repository secret `HOMEBREW_TAP_DEPLOY_KEY` (a write deploy key on that repo)
  exists; without it the step is skipped. Prereleases never touch the formula. To render by hand:
  `scripts/homebrew-formula.sh 0.1.0 SHA256SUMS --out mosio.rb`.

## Credits

Part of the motion primitives were converted from permissively licensed projects. See [`CREDITS.md`](CREDITS.md) and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). If you convert code from another project, add it to both.
