# Mosio render preview (GitHub Action)

Render a Mosio project on every push or pull request, like a preview deploy for video. The render cache is kept
between runs, so a push that edits one scene renders that scene (and the transitions next to it) and takes the rest
from the cache; the output is byte-identical to a full render. The video is uploaded as an artifact, and the pull
request gets one comment with the link and what was rendered, updated on every push.

```yaml
name: video preview
on: pull_request
permissions:
  contents: read
  pull-requests: write
jobs:
  preview:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v4
      - uses: usemosio/mosio/actions/render@v0.1.0
        with:
          project: my-video          # the directory with mosio.json
```

Use the action at a release tag, as above, or at that tag's full commit SHA (`@<sha> # v0.1.0`) for a pin nobody can
move; Dependabot's `github-actions` updates keep either one current. `@main` follows development and can change under
you.

| Input | Default | |
|---|---|---|
| `project` | `.` | The project directory. |
| `output` | `mosio-preview.mp4` | Where the video is written. |
| `video` | (active video) | For a project with several videos, the one to render. |
| `mosio-path` | (empty) | A `mosio` binary to use; empty installs `@usemosio/cli@<version>` from npm, whose first run downloads the pinned toolchain. |
| `version` | `latest` | npm version when `mosio-path` is empty. |
| `cache` | `true` | Keep `.mosio/cache` between runs (actions/cache). |
| `comment` | `true` | Post and update one comment on the pull request. |
| `retention-days` | `7` | How long the video artifact is kept. |

## Render on a Mosio Hub (`mode: hub`)

The project is committed, pushed to the Hub on a take of its own (`ci-<sha>`, so a token with `write` is enough), and
rendered there: one cache for every run, and the comment links a video anyone with the link can watch (no GitHub
login, no artifact to download).

```yaml
      - uses: usemosio/mosio/actions/render@v0.1.0
        with:
          project: my-video
          mode: hub
          hub-url: https://hub.example.com
          hub-project: acme/my-video
          hub-token: ${{ secrets.MOSIO_HUB_TOKEN }}
```

| Input | Default | |
|---|---|---|
| `mode` | `runner` | `runner` renders on the job's runner; `hub` renders on the Hub. |
| `hub-url`, `hub-project`, `hub-token` | | The Hub, `OWNER/PROJECT`, and a token with write on it (from a secret). |
| `priority` | `preview` | `preview` jobs go before `final` ones in the Hub's queue. |
| `timeout-minutes` | `20` | How long to wait for the Hub. |

A self-hosted Hub is `mosio remote serve ROOT --hub` (see `docs/CLI.md`); tokens come from `mosio remote hub-token`.

Outputs: `video`, `artifact-url`, `segments-rendered`, `segments-total`. The comment and the job summary show the
length, how many segments were rendered in this run and how many came from the cache, which ones changed, the render
time and the warnings.

Notes:

- `mosio` refuses to run as root (Chromium keeps its sandbox on). Use a normal runner, not a root container.
- Several projects in one repository: one step per project; each keeps its own cache and its own comment.
- The comment needs `pull-requests: write`. On pull requests from forks GitHub gives a read-only token, so the comment
  is skipped by GitHub's rules; the video and the job summary are still there.
