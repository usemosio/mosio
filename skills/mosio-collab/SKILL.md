---
name: mosio-collab
description: Work with a Mosio project's history and with other people - revisions with the request that caused them, takes to try two directions and keep one, element-level merge and its conflicts, undo and rollback, remotes (push, pull, clone, lazy media), putting a render in the Mosio Cloud workspace with a Studio link and a review link (`render --share` / `--cloud`), pulling a client's frame comments back as review notes, the git bridge and the render action for pull requests. Use it when asked to save, compare or merge versions, share or send a video for review, push to or clone from a remote, share a render to the workspace, render in the cloud, act on review-link comments, or set up previews on GitHub.
---

# Mosio collaboration: history, takes, share, review

A Mosio project carries its own history (`.mosio/`): revisions (like commits), takes (like branches), tags, and a
reflog. Renders you want others to see go to the **Mosio Cloud workspace** (`mosio render --share` / `--cloud`, section 5): the
Video list, Studio and a review link. The Hub (a self-hosted remote that rendered and served review links) is retired. This
skill is the order of operations; the exact flags are in `mosio <command> --help` and `docs/CLI.md`.

Every command prints JSON with `ok`; a failure has a `code` (`E_...`) and usually a `fix`. Read the code before retrying.

## 1. Revisions: commit with the reason

- Commit before a large change and after each round the person accepts:
  `mosio commit P -m "<what changed>" --prompt "<the person's request, in their words>" --model <your model id>`.
  The prompt and model are recorded on the revision; text that looks like a secret is refused (`E_SECRET_IN_TEXT`).
- `mosio status P` (is the tree dirty, the head revision), `mosio take list P` (every take, which is current, how far
  ahead and behind), `mosio log P`, `mosio diff P [REV]`.
- Undo the last revision: `mosio undo P`. Go back to any revision: `mosio rollback P REV` (it snapshots a dirty tree
  first, so nothing is lost). `mosio reflog P` lists every move, including undone ones.
- A revision id is the hash of the tree and the parents: the same files give the same id on any machine.

## 2. Takes: try two directions, keep one

Use a take when the person wants to compare options ("try a faster cut", "a version with the price first").

```sh
mosio take new P faster --switch        # a new line of work from HEAD, now current
# ... edit, check, render stills ...
mosio commit P -m "faster pacing" --prompt "..."
mosio take switch P main                 # back to the other direction (refuses over uncommitted changes: commit first)
mosio take compare P main faster         # where they diverged and what differs between their tips
mosio take keep P faster                 # move main up to `faster` (fast-forward, or a merge when main moved on)
mosio take drop P faster                 # forget a direction (its revisions stay until gc)
```

Show the person stills or renders of both takes before keeping one; do not decide for them.

## 3. Merge and conflicts

`mosio merge P TARGET` merges a take, tag or revision into the current take **element by element**: one side changing a
title's text and the other its colour merge cleanly. Run `--dry-run` first. A conflict (both sides changed the same
field of the same element) is listed with a `key` and nothing is written; answer each one and run again:

```sh
mosio merge P faster --dry-run
mosio merge P faster --resolve 'scenes/01-hook.html#hook/title.text=theirs' -m "merge faster"
```

`CHOICE` is `ours`, `theirs` or a JSON value. Ask the person when the choice is a matter of taste.

## 4. Remotes

```sh
mosio remote hub-me https://HUB        # who the token is, and the OWNER you may write to
mosio remote add P origin https://HUB/sync/OWNER/PROJECT
mosio push P                 # the current take and its tags; only what the remote lacks (chunks for big media)
mosio pull P                 # fetch, then fast-forward; a diverged take is E_SYNC_DIVERGED: merge, then push
mosio clone https://HUB/sync/OWNER/PROJECT DIR [--lazy-media]   # lazy: big files download when a render reads them
mosio fetch P                # remote takes as remote-tracking refs, nothing of yours moves
```

- The token comes from `MOSIO_REMOTE_TOKEN` or `~/.config/mosio/credentials.json` (`{"HOST": "TOKEN"}`, mode 600).
  Never print a token, never put it in a URL, a commit message or a file in the project.
- `E_REMOTE_AUTH` (no or bad token), `E_HUB_NOT_FOUND` (no such project, or no read access: the Hub does not say
  which), `E_HUB_FORBIDDEN` (the token lacks the role: a forced push needs admin), `E_HUB_QUOTA` (storage full,
  `details` has used and limit), `E_SYNC_LIMIT` (a file over the server's limit, refused before upload).
- Never `push --force` unless the person asked for it by name; prefer merge.

## 5. Put a render in the workspace and share it

Needs `mosio login` (or `MOSIO_API_KEY`); checked before anything renders (`E_NOT_LOGGED_IN`). Both commands answer with
the links and end with `Studio: URL` and `Review link (for your client): URL` on stderr.

```sh
mosio render P --share                 # render here (any render flags, --draft, -o), then upload project + MP4; no credits
mosio render P --cloud --draft         # render in Mosio Cloud instead (credits), wait, print the links; -o f.mp4 downloads
```

- The project is remembered in `P/.mosio/cloud.json`, so the next `--share`/`--cloud` adds a version to the same cloud
  video; `--new` starts another one, `--title TEXT` names it.
- **Studio edits win unless told otherwise.** If the cloud video was edited in Studio since this project's last share or
  pull, `--share`/`--cloud` stop with `E_SHARE_STUDIO_NEWER` before rendering. Do not reach for `--force` on your own:
  run `mosio pull P --cloud` (keeps the local files as a revision, `mosio undo` goes back), redo your change on top, then
  share again. Use `--force` only when the person says to drop the Studio edits.
- `share_url`/`review_url` of the Hub are gone: the answer has `share.review_url` (or `cloud.review_url`): anyone with the
  link watches and comments on a frame, no account. Give the person both links.
- `E_SHARE_PATH` (a file name the cloud refuses: rename it), `E_SHARE_TOO_LARGE` (over 48 MiB of project files: put big
  footage in with `mosio media upload FILE`), a 402 for missing credits, `E_CLOUD_TIMEOUT` (the render keeps going).
- `mosio render P --hub ...` still runs for one release: it prints `W_HUB_RETIRED` and does `--cloud`.

## 6. Act on review comments

```sh
mosio notes pull-review P --hub https://HUB --render JOB   # Hub review links only (retired); workspace review links: read the notes in Studio / list_review_notes
```

The project must be clean (`mosio commit` first; a video rendered into the project outside `out/` counts as a change, `E_NOTES_DIRTY`). `JOB` is the `job` the render answered with; for a render you did not start, `GET /api/v1/renders` lists the ones
your token can read, newest first, with `comment_count` (`references/hub.md`). Each comment becomes a review note (human, the commenter's name, at its frame, on the rendered revision); re-running
adds nothing new. Then work the notes like any review (the `mosio-review` skill): fix, `mosio check`/`inspect`, commit
with the comment as the prompt, push, render again, and send the new review link.

## 7. Git and GitHub

- `mosio git export P DIR [--media lfs|exclude|inline]` writes the history as a normal git repository (one commit per
  revision, takes as branches, tags as tags); `mosio git import P REPO` reads one back. Re-running adds only new revisions.
- Previews on pull requests: the render action (`uses: usemosio/mosio/actions/render@main`). `mode: runner` renders on
  the job's runner; `mode: hub` pushes to the Hub (a `ci-<sha>` take, write role is enough) and comments a share link.
  The token goes in a repository secret. See `actions/render/README.md`.
