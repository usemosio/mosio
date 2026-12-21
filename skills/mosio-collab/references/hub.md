# Hub: render, share, review (reference, retired)

**The Hub path is retired.** To put a render in your workspace use `mosio render P --share` (render here) or
`mosio render P --cloud` (render in Mosio Cloud): the video lands in the Video list and Studio, with a review link.
`mosio render P --hub REMOTE` now prints `W_HUB_RETIRED` and runs `--cloud`. What follows is the old Hub API, for a
self-hosted Hub you still run; it goes away in the next release.

Base URL `HUB` (for example `https://hub.example`). Auth: `Authorization: Bearer <token>` (the same token as push and
pull). JSON in and out; every answer has `ok`, a failure `code` and `error`.

## Render

| Call | Role | Answer |
|---|---|---|
| `POST /api/v1/projects/{owner}/{project}/renders` `{revision, priority, quality}` | write | `202 {job}`; `E_RENDER_REVISION` when the revision is not on the Hub (push first); `E_RENDER_LIMIT` when the owner has 20 open |
| `GET /api/v1/renders/{id}` | read | `{job}` with `state` (`queued`, `running`, `done`, `failed`), `segments_total`, `segments_cached`, `frames`, `bytes`, `sha256`, `error_code`, `error`; when done `video_url`, `share_url`, `review_url` |
| `GET /api/v1/renders?limit=&cursor=` | any valid token | `{items, next_cursor}`: the renders of every project the token can read, newest first; each item is the job above plus `comment_count`. `limit` 1 to 100 (default 20); pass `next_cursor` back for the next page (`null` on the last); expired renders are not listed |
| `GET /api/v1/renders/{id}/video` | read | the MP4 (`E_RENDER_STATE` before it is done) |
| `GET /v/{share}.mp4` | none | the MP4, for anyone with the link |

`priority`: `preview` (default, runs first) or `final`; it only orders the queue. `quality`: `final` (default) or
`draft` (the `draft` output preset: half size, quick encode). Poll every 2 to 5 seconds; a short video renders in seconds to
a minute, a revision already rendered comes back from the cache. The revision id is `new` in the `mosio push --json`
result, or `head` in `mosio status P` after the push.

To find a render you did not start (a teammate's, an earlier session's, the ones with new comments), list them and
pick by project, `state` and `comment_count`; then read its comments or `pull-review` it by `id`.

Finished renders and their links expire after the Hub's retention (14 days by default). Render again for a fresh link.

## Review links

`GET /review/{share}`: a page with the video, frame stepping and a comment form; no account. Comments: name up to 60
characters, text up to 2000, pinned to a frame; text that looks like a credential is refused; a visitor is rate
limited. The owner reads them with `GET /api/v1/renders/{id}/comments` (read) or imports them:

```sh
mosio notes pull-review P --hub HUB --render ID
```

One revision with one human note per new comment (author: the commenter's name; frame: the comment's frame). The
comment id is kept on the note, so a second run adds nothing.

## A full round

```sh
mosio commit P -m "..." --prompt "..."
mosio render P --cloud                  # (was --hub origin) render in Mosio Cloud; prints the Studio and review links
# send share_url and review_url to the person
mosio notes pull-review P --hub HUB --render ID
# fix the notes, check, commit with the comment as the prompt, push, render again
```

## Errors

| Code | Meaning | Do |
|---|---|---|
| `E_REMOTE_AUTH` | no token, or the Hub does not know it | ask the person for a token; never invent one |
| `E_HUB_NOT_FOUND` | no project you can read (or it does not exist) | check OWNER/PROJECT; the Hub does not say which |
| `E_HUB_FORBIDDEN` | the token lacks the role | ask for write (render, push) or admin (forced push) |
| `E_HUB_QUOTA` | the owner's storage is full | report `details.used` and `details.limit` |
| `E_HUB_RATE` | too many requests | wait `Retry-After` seconds |
| `E_RENDER_REVISION` | the revision is not on the Hub | push, then render the pushed revision |
| `E_RENDER_FAILED` | the render failed | read `error`; reproduce with a local `mosio render` |
