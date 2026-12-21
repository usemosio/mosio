# Kit format (`mosio.kit@1`)

A Kit is what a video is made *as*: a brand, a creator or a person. It is one Markdown document, `kit.md`: a YAML front
matter with the typed core (what tools must read exactly) and a free Markdown body whose `##` sections are recognised by
name when present. Only `name` is required. Mosio Cloud stores, versions and approves Kits; a project holds a frozen copy
that renders read offline. The reader is `crates/mosio-tools/src/kit.rs`; the engine and the cloud read a Kit with the
same code.

## The document

```markdown
---
mosio_kit: 1
name: Kopi Senja
kind: brand
colors: { background: "#1a1410", primary: "#e8a33d", accent: "#2bb673" }
fonts: { heading: Space Grotesk, body: Noto Sans }
motion: tenang
shape: { radius: round, density: airy }
---

# Kopi Senja

## Tentang
Kopi susu gula aren dari Bandung.

## Do & don't
- Don't: janji diskon yang tidak ada.
```

- At most 64 KiB (`kit::MAX_BYTES`); a larger document is `kit_too_large`.
- The front matter is the block between a first line `---` and the next `---`. It is read as YAML 1.2 into JSON values;
  anchors and aliases are refused. A document without front matter is all body (and fails validation: no `name`).
- When written back (`kit::write`), front matter values are written in flow style (JSON), which reads back unchanged.

### Front matter keys

| Key | Type | Rule (issue code when broken) |
|---|---|---|
| `name` | string | required, 1 to 80 characters (`kit_name`) |
| `mosio_kit` | integer | when present, `1` (`kit_format`) |
| `kind` | string | `creator`, `brand` or `personal` (`kit_kind`); the typed core reads a missing one as `brand` |
| `handle`, `language`, `category`, `tagline`, `logo` | string | free text; `logo` is a path of a Kit file |
| `colors` | map | roles `background`, `primary`, `accent`, `surface`, `text`, `muted` (`kit_color_role`); each `#RRGGBB` (`kit_color`) |
| `fonts` | map | roles `heading`, `body`, `mono` (`kit_font_role`); each a Google Fonts style name: letters and digits, up to six words, single spaces, at most 60 characters (`kit_font`) |
| `motion` | string | `tenang`, `enerjik`, `playful` or `elegan` (`kit_motion`) |
| `shape` | map | `radius`: `none`, `round`, `pill` (else the default); `density`: `tight`, `airy` (else the default) |
| `voices` | list of maps | each has `voice_id` (ElevenLabs) or `voice` (Gemini) (`kit_voice`); at most one `default: true` (`kit_voice_default`) |
| `speaking` | map | free (for example `tone`, `address`) |
| `characters` | list of maps | each a map (`kit_list`) |
| `rules.strict` | list of maps | each has a non-empty `text` (`kit_rule`); optional `words` |
| `variants` | list of maps | each a map; `from` and `to` are `YYYY-MM-DD` (`kit_variant_date`); `enabled: false` turns one off |

Other keys are kept as written. The typed core (`KitDoc::core`) drops invalid values instead of guessing them.

### Sections

The body is split at `##` headings outside fenced code (```` ``` ```` and `~~~`). Text before the first `##` is the
preamble (key `_preamble`). A heading is matched case-insensitively to a known section; any other heading gets a slug
as its key (`Behind the scenes!` → `behind-the-scenes`), and `Variant: X` or `Varian: X` gets `variant:<slug>`. A second
section with the same key is keyed `key#2`, `key#3`.

| Key | Headings that name it |
|---|---|
| `about` | Tentang, About, Tentang kami, Profil |
| `audience` | Audiens, Audience, Penonton, Target |
| `style` | Gaya, Style, Tampilan, Gaya visual |
| `characters` | Karakter, Characters, Character, Tokoh |
| `signature` | Ciri khas, Signature, Ciri-ciri khas |
| `voice` | Suara, Voice, Voices |
| `speaking` | Gaya bicara, Speaking style, Speaking, Cara bicara, Tone |
| `rules` | Do & don't, Do and don't, Do dan don't, Do & dont, Aturan, Rules, Boleh & jangan |
| `assets` | Aset, Assets |
| `business` | Produk & kontak, Produk dan kontak, Produk, Products, Kontak, Contact, Bisnis, Business |
| `examples` | Contoh, Examples, Contoh yang disukai |
| `notes` | Catatan, Notes, Lain-lain |

Diffs (`kit::diff`) and three-way merges (`kit::merge3`) work per front matter key and per section: a merge takes a key
or section only one side changed and refuses one both sides changed differently.

## The theme block

`kit::theme_css` turns the typed core into a block of `shared/base.css`, between `/* mosio-kit:start <name> r<N> */` and
`/* mosio-kit:end */`. It needs `colors.primary`; without it there is no block. A Kit with no `colors.background` (one made in the dashboard with
only a primary colour) gets the background Mosio Cloud gives such a Kit (`#15212e`), so it looks the same here as in the cloud;
`kit.md` itself is not changed. Inside:

- the brand token contract (`--latar`, `--latar-2`, `--utama`, `--aksen`, `--teks`, `--teks-redup`, `--teks-di-utama`,
  `--teks-di-aksen`, `--utama-di-latar`, `--aksen-di-latar`, `--font-judul`, `--font-isi`), computed from `background`,
  `primary`, `accent` and the `heading` and `body` fonts as `mosio_tools::tokens::brand_tokens` computes them for a
  brand (the text colours are derived for contrast; the `surface`, `text` and `muted` roles are not used yet);
- `--sudut` (corner radius: `none` 0px, default 8px, `round` 18px, `pill` 999px), `--jarak` (spacing: `tight` 12px,
  default 16px, `airy` 24px), `--tempo` (a duration factor: `tenang` and `elegan` 1.25, `enerjik` 0.8, `playful` 0.9,
  default 1) and `--font-mono` (the `mono` font, else `ui-monospace, monospace`);
- an `@import` for each Kit font: of the project's own copy (`/assets/kit/fonts/<slug>.css`) when it holds one, else
  of the Google Fonts stylesheet; a family the cloud bundles (Bebas Neue, Archivo Black, Poppins, Playfair Display,
  Space Grotesk, Caveat, Noto Sans) gets no Google import (the cloud adds its own copy). `kit::theme_css` writes no
  local import;
  `kit::theme_css_with(core, revision, local_fonts)` takes the families (to their root-relative stylesheet) the project holds.

`kit::apply_css` replaces the marked block, or puts it first (after any `@charset` and `@import` lines) when there is
none. `kit::remove_css` takes the block out again (what `mosio kit use --none` does). Rules outside the block are the project's own and are never touched. Scenes get the theme only when they link
`/shared/base.css`.

Fonts and offline renders: the bundled families above are the faces Mosio Cloud puts under `vendor/`
(`tokens::vendor_faces`); the local engine's toolchain pins only Inter, DejaVu Sans and Noto Color Emoji, so a local
project needs its own copy of every Kit font, bundled or not.

The Kit commands bring every Kit font into the project: `mosio kit pull` (and `mosio kit apply`, when it can reach the
network) downloads each family's Google Fonts stylesheet and its latin-subset woff2 files (weights 400 to
900 the family has) through the same guarded download as `mosio fix`, into `assets/kit/fonts/<slug>.css` (its
`@font-face` rules, with root-relative URLs) and `assets/kit/fonts/<slug>/<weight>.woff2`. `apply` then imports the local
stylesheet and declares those files in `mosio.json` `"assets"`; the theme no longer needs the network. A second pull or
apply downloads nothing while the files match the lock. When the download fails (offline), the theme keeps the Google
`@import` and `apply` warns `W_KIT_FONT_IMPORT`; run `mosio kit pull` or `mosio kit apply` once while online.

## The Kit library

A library Kit is a folder laid out like the Kit part of a project, so every command works on it the same way:

```text
~/.mosio/kits/<slug>/kit/kit.md          the document (the slug is the name in lower case letters, digits and -)
~/.mosio/kits/<slug>/kit/kit.base.md     optional: the base once the Kit was pushed or pulled
~/.mosio/kits/<slug>/kit/kit.lock.json   optional: the cloud link once it was pushed or pulled
~/.mosio/kits/<slug>/assets/kit/...      optional: the Kit's files (logo, fonts)
```

`$MOSIO_KITS_DIR` replaces `~/.mosio/kits` (`%USERPROFILE%\.mosio\kits` on Windows). A Kit can also live in any folder
(`mosio kit init NAME --dir ./brand` writes `./brand/kit/kit.md`) and be picked by that path. `mosio kit init` ships four
embedded templates, all valid with no issues: `plain` (default), `bold`, `soft` and `elegant`; each uses colours, fonts
(from the seven Mosio fonts), motion and shape, and the standard sections with short placeholder guidance.

## The frozen copy in a project

```text
kit/kit.md           the working document (edit it, then `mosio kit apply`; `mosio kit push` sends it to the cloud)
kit/kit.base.md      the document as last copied, pulled or pushed: the base of `status`, `diff` and `pull --merge`
kit/kit.lock.json    where the copy came from: a local Kit, the cloud, or both (below)
assets/kit/<path>    the Kit's files (logo, uploaded fonts), checked by SHA-256 when pulled
assets/kit/fonts/    the Google fonts the theme uses that Mosio does not bundle (see "Fonts and offline renders")
shared/base.css      holds the theme block; declared in mosio.json "shared"
```

`mosio kit use NAME|PATH` makes this copy from a library Kit or a path and applies it; `mosio kit use --none` removes it
again (the theme block leaves `shared/base.css`, `kit/` and `assets/kit/` go, the Kit's files are no longer declared in
`mosio.json`), and the scenes fall back to the recipes' own defaults.

`kit/kit.lock.json` for a Kit used from the library (no cloud fields):

```json
{
  "format": "mosio.kit@1",
  "name": "Kopi Senja",
  "pulled_at": "2026-12-16T09:00:00.000Z",
  "document_sha256": "6f39…",
  "source": { "kind": "local", "name": "kopi-senja", "path": "/home/me/.mosio/kits/kopi-senja/kit/kit.md", "sha256": "6f39…" },
  "files": [{ "path": "logo.png", "sha256": "5a08…", "bytes": 22 }]
}
```

and for a Kit linked to Mosio Cloud (pulled, or pushed once):

```json
{
  "format": "mosio.kit@1",
  "kit_id": "kit_00aa11bb22cc33dd",
  "name": "Kopi Senja",
  "revision": 3,
  "issuer": "https://app.mosio.me/api/auth",
  "pulled_at": "2026-12-15T17:03:33.173Z",
  "document_sha256": "6f39…",
  "proposed_sha256": "b2c1…",
  "files": [{ "path": "logo.png", "sha256": "5a08…", "bytes": 22 }],
  "fonts": [{ "path": "fonts/lora.css", "sha256": "c41d…", "bytes": 310 }]
}
```

`proposed_sha256` (left out when none) is the hash of the document last pushed as a suggestion that nobody has approved yet. `kit_id`, `revision` and `issuer` are the cloud link; they are left out of a Kit that was never pulled or pushed (older
locks, which always have them, still read). `source` (`kind` `local`, the library `name`, the absolute `path` of the
`kit.md` and its `sha256` when copied) says which local Kit the copy was made from; a Kit can have both, a library Kit
that was pushed. `fonts` (left out when empty, and optional when read) lists the downloaded font files, with paths
relative to `assets/kit`; a family whose files match it is not downloaded again.

`document_sha256` is the SHA-256 of `kit/kit.base.md`: the working document is *clean* (`local` when not linked to the
cloud) when its hash is the same, and *modified* otherwise. A base whose hash does not match is ignored (status still
says modified, without the sections). Renders never read `kit/`; revisions track it like any other project file, so a
revision records which Kit a video was made with. The files under `assets/kit/` are declared in `"assets"` by `mosio
fix` like every file under `assets/`.

## CLI

Every command takes `-p, --project DIR` (default: the current directory, which must hold a `mosio.json` where a
project is needed) and `--json` (print the JSON document instead of a short report). The commands marked *offline* need
no account and no network (`use` and `apply` fetch Google Fonts while online, and work without). The commands marked
*cloud* sync with Mosio Cloud: they use the login of `mosio login`, or a workspace API key in `MOSIO_API_KEY`, and
`--issuer URL`; without one they fail with `E_KIT_LOGIN` before any network call. The cloud commands take `--kit NAME`
(a library Kit) or `--dir DIR` (a Kit folder) to work on a Kit that is not in a project.

| Command | What it does |
|---|---|
| `mosio kit init [NAME] [--template plain\|bold\|soft\|elegant] [--from FILE] [--dir DIR] [--here] [--force]` | *Offline.* Writes a valid `kit.md`: into the library as `<slug>/kit/kit.md` (default), into `DIR/kit/kit.md`, or with `--here` into the project's own `kit/kit.md` and applies it. `--from FILE` starts from a document you have (it must be valid). Refuses to overwrite (`E_KIT_EXISTS`) unless `--force`. Prints where it wrote and the next steps. |
| `mosio kit list [--cloud]` | *Offline:* the Kits of the library (name, slug, path, whether linked to the cloud and at which revision). *Cloud* with `--cloud`: `GET /v1/kits`: id, head revision, kind, name, "suggested" (the workspace's default Kit), suggestions waiting. |
| `mosio kit path NAME` | *Offline.* Prints the path of the library Kit's `kit.md`, to edit by hand. |
| `mosio kit check [NAME\|FILE\|DIR]` | *Offline.* Reads and validates a document: a library name, a file, a folder with `kit/kit.md` or `kit.md`, or by default the project's `kit/kit.md`; prints each issue (`path code message`); exit 1 when there is one. |
| `mosio kit use [NAME\|PATH] [--force]` | *Offline.* This project uses a Kit: copies the Kit's `kit.md` (and its `assets/kit/` files) into `kit/` and `assets/kit/`, writes the base and a lock with a local `source`, then applies (theme block, `mosio.json`, fonts while online). Without a name it refreshes from the Kit the project was copied from, so re-running it picks up edits of the library Kit. Refuses (`E_KIT_LOCAL_CHANGES`) when the project's `kit/kit.md` has edits that differ from its base, unless `--force`. A library Kit that is linked to the cloud keeps its link (`kit_id`, `revision`) in the project's lock. |
| `mosio kit use --none [--force]`, `mosio kit drop` | *Offline.* The project stops using a Kit: removes the theme block from `shared/base.css` (the rest of the file is untouched), `kit/` and `assets/kit/`, and undeclares the Kit's files in `mosio.json`. Scenes use the recipes' own defaults again. Refuses when `kit/kit.md` has unsaved edits, unless `--force`. |
| `mosio kit apply` | *Offline.* Writes the theme block of `kit/kit.md` into `shared/base.css` (created if missing) and declares it in `mosio.json` `"shared"`; the revision in the marker comes from the lock. Writes nothing when both are already right. Warns `W_KIT_NOT_LINKED` when a scene does not link `/shared/base.css`, `W_KIT_FONT_IMPORT` when the block still imports a Google font, `W_KIT_FONT_MISSING` when a font the cloud bundles is not in the project. Brings every Kit font into `assets/kit/fonts/` first when it can reach the network, and works offline without it. |
| `mosio kit status [--offline]` | *Offline* for the local state: `none` (no Kit: recipe defaults), `unlinked` (a hand-written `kit.md` with no lock), `local` (copied from a local Kit, no edits; with the source name), `clean` (linked to the cloud, no edits), `modified` (with the changed keys and sections) or `missing`. When the lock is linked to the cloud (`kit_id`), unless `--offline`, also the cloud's head revision (`GET /v1/kits/{id}`), how many revisions this copy is behind and the suggestions waiting; with no login that part says it was not checked. A Kit that is not linked says "not linked to Mosio Cloud". |
| `mosio kit diff [--rev A] [--to B]` | Per key and per section, with two lines of context (coloured at a terminal unless `NO_COLOR`): by default the base (the copied or pulled document) against `kit/kit.md` (*offline*); with `--rev A` / `--to B` *cloud* revisions: `--rev A` revision A against `kit/kit.md`, `--rev A --to B` two revisions, `--to B` the pulled revision against B. |
| `mosio kit pull [ID] [--rev N] [--force \| --merge] [--kit NAME \| --dir DIR]` | *Cloud.* `GET /v1/kits/{ID}?rev=N`. `ID` is a cloud Kit id, or `default` for the workspace's suggested Kit; with none, the one the lock is linked to. **No Kit is pulled implicitly**: with none named and no cloud link it fails `E_KIT_NONE_NAMED` (before any login or network call). Downloads each file to `assets/kit/<path>` and checks its size and SHA-256 (no token is sent to the signed URL; a file already there with the same hash is not downloaded again; files of the old lock that are gone are removed); writes `kit/kit.md`, `kit/kit.base.md` and the lock; then applies (not for a library Kit). Refuses (`E_KIT_LOCAL_CHANGES`) when `kit/kit.md` has edits that were never pushed, unless the pulled revision is exactly the document you hold (a push a person has approved in the dashboard: the pull then just moves the base and lock to it), or unless `--force` (drop them) or `--merge` (merge them onto the pulled revision with `kit::merge3`; `E_KIT_MERGE_CONFLICT` names what both sides changed). |
| `mosio kit log [--kit ID\|NAME \| --dir DIR]` | *Cloud.* `GET /v1/kits/{id}/revisions`: number, time, author, via, reason and the change summary. `--kit` takes a cloud Kit id (`brd_…`, or `default`) or a library name; without it, the Kit the project is linked to. |
| `mosio kit push [-m REASON] [--yes] [--kit NAME \| --dir DIR]` | *Cloud.* Validates `kit/kit.md` (`E_KIT_INVALID`), then `POST /v1/kits/{id}/revisions` `{base_rev, document, reason, apply}`; when the Kit is not linked yet (no `kit_id`, a Kit made locally) `POST /v1/kits` `{document, reason, apply}` creates it, and on 201 the lock gets `kit_id`, `revision` and `issuer`. `apply` is true only when stdin and stdout are both a terminal and the person answers `y` after seeing the diff (the diff and the question go to stderr), or gives `--yes` at a terminal. Anywhere else (an agent, a script, CI) `apply` is false: the cloud keeps a suggestion that changes nothing until a person approves it in the dashboard, and the answer gives its link (a new Kit stays local). A 202 with `approval_required: true` to an `apply: true` push means the workspace requires approval: the CLI prints "Waiting for approval in the dashboard" with the link and leaves the lock's revision and base alone; the lock records the hash of the proposed document as `proposed_sha256`, so `status` says "pushed, waiting for approval" (JSON `pending_approval: true`) instead of "edited, not pushed" until the document changes again or a pull or push replaces the lock. On a new revision the lock and base move to it and the theme is applied again. A stale base is `E_KIT_CONFLICT` (pull with `--merge`, then push again). |
| `mosio kit restore REV [-m REASON] [--yes] [--force] [--kit NAME \| --dir DIR]` | *Cloud.* Fetches revision REV's document and pushes it as the next revision (reason `Restore rREV` by default), confirmed like `push`. Only the document is restored; the Kit's files stay as they are at the head. |
| `mosio kit duplicate NAME [--rev N]` | Duplicating is a person's action: answers `E_KIT_DASHBOARD_ONLY` with the Kit's dashboard page. |

Errors: `E_KIT_NOT_A_PROJECT`, `E_KIT_NOT_FOUND`, `E_KIT_INVALID`, `E_KIT_NO_COLORS`, `E_KIT_LOCK`, `E_KIT_NOT_PULLED`,
`E_KIT_NO_BASE`, `E_KIT_LOCAL_CHANGES`, `E_KIT_MERGE_CONFLICT`, `E_KIT_CONFLICT`, `E_KIT_FILE`, `E_KIT_FILE_HASH`,
`E_KIT_DASHBOARD_ONLY`, `E_KIT_LOGIN` (a cloud command with no login), `E_KIT_NONE_NAMED` (no Kit named to pull or
use), `E_KIT_EXISTS`, `E_KIT_TEMPLATE`, `E_KIT_NAME`, `E_KIT_LIBRARY`; the cloud's other refusals as `E_CLOUD_*` (see
[TROUBLESHOOTING.md](TROUBLESHOOTING.md#kits)).
Validation issue codes (`kit_name`, `kit_color`, …) are the reader's; their messages are in Indonesian, as the
dashboard shows them.
