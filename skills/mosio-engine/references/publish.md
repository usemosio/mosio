# Publishing a registry: share recipes, guides, scenes and fonts

For a person, a school or a studio who wants others to use their look, their know-how or their pieces with
`mosio add @their-name/...`. A registry is static files on any https host (a GitHub repository works); there is no
server and no login. Full reference: `docs/REGISTRY.md` ("Publish your own registry") in the Mosio repo.

## 1. Ask first

- The namespace (`@sekolahku`), the author shown on each item, and the licence. The licence is the person's decision:
  offer the open ones (MIT or CC BY 4.0 for text and code, OFL for fonts); `build` refuses non-commercial and
  no-derivatives licences. Never choose one for them.
- What may be shared. Their footage, photos, logos, client work and voices stay out unless they say each one may go
  public. A secret (a key, a token) is never written into an item.

## 2. Lay out the source

```
registry.source.json        # {"namespace": "@sekolahku", "homepage": "https://...", "author": "...", "license": "MIT"}
recipes/<name>/RECIPE.md    # the look; plan.md and example/ (a whole Mosio project) next to it, both optional
guides/<name>/GUIDE.md      # know-how as text
scenes/<name>/...           # a finished scene, or scenes/<name>.html with <name>.json beside it
fonts/<name>/               # *.woff2, the licence text file and item.json with its own licence
```

Each item's title, description, tags, ratios and version go in front matter at the top of `RECIPE.md` / `GUIDE.md`, or
in `item.json` / the `.json` beside a single file (that file wins when both exist). `registry.source.json` gives the
defaults; a font always states its own licence.

## 3. Write a recipe from a finished video

A recipe is a look someone else reproduces with different content, so `RECIPE.md` describes the look, not the video:

- the ground and materials; the palette with every hex and what each colour is for; type families, weights and sizes;
  line and texture; tempo (shot lengths, holds); camera; the three to five signature moves; what to avoid;
- the numbers measured from the project (`mosio stills P` palette, scene lengths), not remembered ones;
- `plan.md`: the beat plan by role (hook, fact, step, compare, number, payoff), with a length share per beat;
- `example/`: the project itself, with its own facts replaced by neutral sample content, passing `check` and `inspect`
  with 0 errors, `data-mosio-id` on every text element, and the person's private assets removed.

Write the text yourself. A look borrowed from someone else's work keeps their licence and needs their permission; name
the source in the item.

## 4. Write a guide

A guide is know-how on one topic (teaching with diagrams, pacing a lesson, a subject's visual conventions). It is read
as data with a header that says so: describe what to do and why, with numbers, and never tell the reader to run a
command, install something or change a setting. A skill's steps and checks stay in the skill; only its know-how
becomes a guide.

## 5. Build, validate, host

```sh
mosio registry build DIR --homepage https://...   # writes DIR/public/r (registry.json, <name>.json, <name>@<version>.json)
mosio registry validate DIR/public/r              # every problem as {code, at, message, fix}; exit 1 if any
```

Fix each `E_REGISTRY_BUILD_*` code with its `fix` line, then publish `public/r` to the https host and run
`mosio registry validate <url>` against the live copy. Raise `version` in an item whenever its content changes: older
versions stay as `<name>@<version>.json`, so projects pinned to them still restore.

To try it before anyone else does, add the URL to `~/.mosio/registries.json` and run `mosio add @sekolahku/<name>` in a
fresh project.

## 6. List it in the Mosio directory

Listed registries work for everyone by name (`mosio add @sekolahku/<name>`, no setup) and appear in `mosio search`
after `@mosio`. To list one, the person opens a pull request to `usemosio/mosio-packs` that adds one entry to
`directory/registries.json`:

```json
"@sekolahku": { "url": "https://.../r", "homepage": "https://...", "author": "...", "description": "...",
                "license": "MIT", "added": "YYYY-MM-DD", "revoked": null }
```

`url` is the https folder that holds `registry.json`. The namespace is lowercase letters, digits and hyphens, at most
32 characters after the `@`; `@mosio`, `@gfonts`, `@official` and a few system names are reserved. The directory's
checks validate the registry on the pull request and daily after it is listed; a registry that breaks the rules can be
withdrawn, and then `add` refuses it. Opening the pull request is the person's step under their own account: prepare
the entry and the text for them.
