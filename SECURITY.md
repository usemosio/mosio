# Security policy

## Reporting a vulnerability

Please do not open a public issue, pull request or discussion for a security problem.

Report it privately through GitHub instead: open the repository's **Security** tab and choose
**Report a vulnerability** (GitHub private vulnerability reporting), or go straight to
<https://github.com/usemosio/mosio/security/advisories/new>. The report creates a draft security advisory that only
the maintainers and you can see.

Include what you can:

- the affected component (the `mosio` CLI, the Studio, an npm package, a script or workflow) and version
  or commit;
- the steps to reproduce, or a proof of concept;
- the impact you expect (what an attacker can read, change or run);
- any fix or mitigation you suggest.

We confirm receipt, keep you updated in the advisory while we work on a fix, and credit you in the advisory
when it is published unless you ask us not to.

Published advisories: <https://github.com/usemosio/mosio/security/advisories>. What Mosio trusts and what it treats
as hostile (project files, agents, media) is in [`docs/SECURITY.md`](docs/SECURITY.md).

## Supported versions

Fixes go into the latest release and `main`. Older releases do not receive security fixes.

## Scope

In scope: code in this repository and the packages built from it. Out of scope: third-party services and
dependencies (report those to their maintainers), and findings that need an already compromised machine or account.

## Verifying a release

Releases from v0.1.0 on carry `SHA256SUMS` and `mosio.sigstore.json`, a Sigstore build-provenance attestation that ties
the archives to the release workflow of `usemosio/mosio` (`.github/workflows/npm-package.yml`). `install.sh` and
`install.ps1` always check the SHA-256. They check the signature only when `gh` is installed and signed in, or `cosign`
is installed, and the release has `mosio.sigstore.json`; otherwise they say so and install after the checksum alone.
Set `MOSIO_REQUIRE_SIGNATURE=1` to make them stop instead. To check an archive by hand:

```sh
gh release download v0.1.0 --repo usemosio/mosio --pattern 'mosio-linux-x64.tar.gz' --pattern SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify mosio-linux-x64.tar.gz --repo usemosio/mosio \
  --signer-workflow usemosio/mosio/.github/workflows/npm-package.yml
```
