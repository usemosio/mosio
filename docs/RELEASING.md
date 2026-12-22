# Releasing the CLI

One command, run by a maintainer from a clean checkout of `usemosio/mosio` `main`:

```sh
scripts/release.sh 0.1.0             # add --dry-run first to pack and run `npm publish --dry-run` only
scripts/release.sh 0.1.0 --no-npm    # only the GitHub release (archives, SHA256SUMS, attestation): no npm, no Homebrew
```

It dates the `## [Unreleased]` section of `CHANGELOG.md` as `## [0.1.0] - <today>`, pushes that commit to `main` and
starts `.github/workflows/npm-package.yml` (`publish=true`, `version=0.1.0`, dist-tag `latest`; `next` for a version with
a `-`). That one run:

1. builds the CLI for Linux x64, macOS arm64 and x64, and Windows x64, each on its own OS, and runs the clean-install
   proofs;
2. publishes `@usemosio/cli-linux-x64`, `-darwin-arm64`, `-darwin-x64` and `-win32-x64`, then the `@usemosio/cli` launcher,
   and moves `latest` and `next` together (npm trusted publishing; `NPM_TOKEN` is the fallback);
3. creates the GitHub release `v0.1.0` with `mosio-<platform>.tar.gz` / `.zip`, `SHA256SUMS` and a build-provenance
   attestation (`mosio.sigstore.json`): what `install.sh` and `install.ps1` download and check;
4. updates `Formula/mosio.rb` in `usemosio/homebrew-tap` (skipped without `HOMEBREW_TAP_DEPLOY_KEY`, and for prereleases).

Then prove the one-line installers against it: `gh workflow run installers.yml -R usemosio/mosio` runs `install.ps1` as a
new Windows user (Windows PowerShell and PowerShell 7) and `install.sh` as a new user on a bare Debian, each requiring the
signature check (it also runs weekly; a release made by the workflow does not start it).

## Repository secrets

| Secret | Used by | Without it |
|---|---|---|
| `NPM_TOKEN` | npm-package.yml `publish` (fallback to trusted publishing) | trusted publishing only; a package npm does not know yet cannot be published |
| `MOSIO_CLI_SENTRY_DSN` | npm-package.yml builds (crash reports of release binaries) | binaries carry no DSN, so no crash reports |
| `HOMEBREW_TAP_DEPLOY_KEY` | npm-package.yml `release` (a write deploy key on `usemosio/homebrew-tap`) | the Homebrew step skips |
| `REGISTRY_MIRROR_TOKEN` | registry-mirror.yml (write access to `usemosio/registry`) | scheduled runs skip with a notice |

Pull requests from forks never see these secrets; every job they run works without them.
