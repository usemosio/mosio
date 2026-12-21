# Security policy

## Reporting a vulnerability

Please do not open a public issue, pull request or discussion for a security problem.

Report it privately through GitHub instead: open the repository's **Security** tab and choose
**Report a vulnerability** (GitHub private vulnerability reporting). The report creates a draft security
advisory that only the maintainers and you can see.

Include what you can:

- the affected component (the `mosio` CLI, the Studio, an npm package, a script or workflow) and version
  or commit;
- the steps to reproduce, or a proof of concept;
- the impact you expect (what an attacker can read, change or run);
- any fix or mitigation you suggest.

We confirm receipt, keep you updated in the advisory while we work on a fix, and credit you in the advisory
when it is published unless you ask us not to.

## Supported versions

Fixes go into the latest release and `main`. Older releases do not receive security fixes.

## Scope

In scope: code in this repository and the packages built from it. Out of scope: third-party services and
dependencies (report those to their maintainers), and findings that need an already compromised machine or account.
