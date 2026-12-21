# Sound effects: `mosio media sfx`

A curated pack of 88 recorded sound effects (193 files, about 6 MB) for education and storytelling videos:
interface and text sounds, motion, everyday story foley, and endings. The sounds are real recordings or renders of
recordings, not synthesised in Mosio. The pack is an **optional download**, pinned by sha256 in `toolchain.lock.json`
(`sfx`) like the cutout models. It is not in Git.

```sh
mosio media sfx list [--role ui|motion|story|ending] [--tag T] [--json]   # works before the pack is fetched
mosio media sfx fetch [--offline] [--force]                                # download, verify, install; prints the paths
mosio media sfx add <id> [--take N] --to P [--as assets/media/x.flac]      # copy one sound into a project
mosio media sfx add <id> --to P --scene S --at SECONDS [--track sfx] [--gain DB]  # ... and place it on a scene time
```

## Roles

| Role | Sounds | Ids |
|---|---|---|
| `ui` | 31 | `click-soft`, `click-snap`, `click-thock`, `click-tink`, `click-plastic`, `tick-domino`, `tick-select`, `tick-ui`, `hover-air`, `hover-high`, `hover-ping`, `rollover`, `pop-round`, `pop-small`, `pop-soft`, `pop-boop`, `pop-lip`, `pop-plop`, `toggle-on`, `toggle-off`, `toggle-rocker`, `switch-flip`, `tap-finger`, `tap-soft`, `tap-glass`, `tap-table`, `key-thock`, `key-space`, `notify-ding`, `notify-tine`, `notify-wood` |
| `motion` | 23 | `swish-soft`, `swish-flick`, `swish-bright`, `swish-blade`, `swipe-paper`, `swipe-cloth`, `whoosh-short`, `whoosh-tight`, `whoosh-crisp`, `whoosh-heavy`, `whoosh-big-gust`, `whoosh-big-swell`, `whoosh-big-deep`, `whoosh-big-cape`, `whoosh-big-windy`, `land-wood`, `land-phone`, `land-book`, `knock-wood`, `impact-short`, `impact-deep`, `impact-air`, `impact-punch` |
| `story` | 27 | `door-open`, `door-close`, `door-creak`, `door-latch`, `cloth-rustle`, `cloth-leather`, `cloth-belt`, `book-open`, `book-close`, `book-flip`, `book-place`, `footstep-wood`, `footstep-concrete`, `footstep-grass`, `footstep-carpet`, `footstep-snow`, `drip-drop`, `drip-plink`, `drip-bloop`, `drip-tiny`, `glass-light`, `glass-medium`, `glass-heavy`, `coins-handful`, `bell-heavy`, `bell-medium`, `bell-short` |
| `ending` | 7 | `bell-small`, `ding-end`, `confirm-soft`, `confirm-long`, `confirm-question`, `confirm-pluck`, `chime-m3` |

Frequently used sounds (clicks, hovers, pops, toggles, taps, swishes, short whooshes, water drops, knocks) come in two or
three takes; alternate them in a run so it does not sound like one file looped. Recorded groups (doors, footsteps, book
and cloth handling, glass, bells) list their variants as takes as well.

## Catalogue

`mosio media sfx list --json` prints, for each sound: `id`, `role`, `category`, `tags`, `duration_s`, `lead_s`,
`align`, `source`, `licence` and `takes` (a count; the installed list adds `paths`). The catalogue is embedded in the
binary, so `list` needs no download. Once the pack is installed, the catalogue inside the pack is the one that is read
(its sha256 is pinned in the lock; a damaged install falls back to the embedded one).

- **`lead_s`** is the time from the start of the file to the moment the sound should land on: its attack (`align:
  "onset"`) or, for moves such as whooshes and swipes, its loudest moment (`align: "peak"`). To land a sound on frame
  `F`, start its clip at `F - round(lead_s * fps)`. `add` prints the clip length (`clip.frames`) and this offset for the
  project's frame rate. Each take has its own `seconds` and `lead` in the pack's `catalogue.json`.
- **`licence`** is `MIT` (earshot's own renders, including its fitted sounds) or `CC0-1.0` (Kenney recordings).

## Fetch

`mosio media sfx fetch` downloads the pack with `curl`, checks the archive against the pinned sha256, unpacks it into a
staging directory with `unzip`, checks every file against the catalogue (sha256 and size) and only then publishes the
install to `$MOSIO_HOME/sfx/<name>`. A wrong hash is `E_SFX_HASH` and a file that does not match its catalogue entry is
`E_SFX_PACK`; in both cases nothing is installed. The result lists the install root, `catalogue.json`, `CREDITS.md`,
`NOTICE` and the path of every take. `--offline` (or `MOSIO_OFFLINE=1`) never touches the network (`E_SFX_OFFLINE`);
`--force` reinstalls. `mosio doctor` reports the pack as `sfx.pack_sha256` (info when not installed, fail when a file
does not match).

## Add to a project

`mosio media sfx add click-soft --to myproject` copies the sound, unchanged, to `assets/media/click-soft.flac` (a later
take is `click-soft-t2.flac`; `--as` sets the path) through the ordinary media import: the copy is probed, fully decoded
and declared in the project's `assets`. If the pack is not installed it is fetched first (not with `--offline`:
`E_SFX_MISSING`). The result carries a ready clip for an audio track:

```json
{ "asset": "assets/media/click-soft.flac", "clip": { "src": "assets/media/click-soft.flac", "frames": 4 },
  "place": "to land the sound on frame F, start the clip at F - 0 (lead 0.001 s, onset)" }
```

```json
{ "id": "tick1", "src": "assets/media/click-soft.flac", "start": 58, "frames": 3 }
```

in `tracks[].clips` of an `audio` track. Sounds in a composition's HTML (`<audio>`) work the same way with the file as `src`.

### Place it on a scene time

`--scene S --at SECONDS` also places the clip: the sound's onset lands on `SECONDS` into scene `S` (the clip starts
`round(lead_s x fps)` frames earlier), on the audio track `--track` (default `sfx`, created when missing), with
`--gain` dB. The project is checked, written and recorded as a revision (`sfx: <id> at <scene> <s>s`); the result has
`placed` (`clip`, `start`, `frames`, `lands_on`). The clip starts inside its scene, so `mosio edit` moves it when the
scene is retimed or moved. `E_SFX_SCENE`: no such scene; `E_SFX_AT`: the time is outside the scene or the lead would
start the clip before frame 0; `E_SFX_TRACK`: the track is not an audio track.

## Format

Every file is FLAC, 16-bit, 48 kHz, stored as the sound bank rendered it (no re-encode). Two things from the bank are worth
knowing:

- **1152-sample frames.** The files are written in FLAC frames of 1152 samples. Some tools cut a clip with
  `ffmpeg -ss 0 -t <length>`: with AAC that garbles the first frame (its priming packet is skipped), and a FLAC file
  shorter than one 4096-sample frame (about 85 ms) can come out silent. Small frames and FLAC (not AAC) avoid both, so do
  not re-encode the files to AAC or MP3 for use as clips.
- **Short sounds.** Clicks, ticks, hovers and some Kenney interface sounds are 10 to 100 ms long. They are meant to be
  exact: give the clip `frames` of at least the file's length (`clip.frames`) and do not trim or fade them.

## Licences and credit

- earshot (https://github.com/Leonxlnx/earshot), MIT, Copyright (c) 2026 Leon Lin. Its sounds are generated by code; the
  fitted ones (`fit-...` files: `click-plastic`, `tick-domino`, `pop-lip`, `pop-plop`, `switch-flip`, `key-thock`,
  `key-space`, `whoosh-short`, `land-wood`, `land-phone`, `land-book`, `bell-small`) are recipes measured from CC0
  recordings on Freesound, credited in the pack's `CREDITS.md`.
- Kenney (https://kenney.nl) audio packs, CC0 1.0. Each pack's licence file is in the pack as `LICENSE-<pack>.txt`.

Neither licence requires credit; it is given with thanks. The pack contains `LICENSE` (earshot), the Kenney licence
files, `NOTICE` and `CREDITS.md`. They stay with the pack when you copy it. Repository notices:
[`../../THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md).

## Building the pack

`scripts/sfx-pack.py --platform <checkout of the platform repository> [--update-lock]` assembles the pack from the
bank at a pinned commit (`PLATFORM_COMMIT` in the script), reading files with `git cat-file` so the checkout's working
tree does not matter. The curated list is `CURATION` in the script. The script refuses a sound whose source is neither
earshot nor a Kenney CC0 pack, checks every file is 16-bit 48 kHz FLAC, and writes a zip with fixed timestamps, so the same
inputs give the same bytes. `--update-lock` writes the sha256 and size into `toolchain.lock.json` and the catalogue into
`crates/mosio/data/sfx-catalogue.json`. Upload the zip and put its URL in the lock.

**Hosting:** the zip is a release asset (tag `sfx-<sha8>`) in the public repository
[usemosio/mosio-packs](https://github.com/usemosio/mosio-packs). Assets are immutable per tag; new bytes get a new tag and a new
`sfx.url` and `archive_sha256` in `toolchain.lock.json`. `scripts/publish-pack.sh` documents the steps.

## Errors

| Code | Meaning |
|---|---|
| `E_SFX_ROLE` | `--role` is not `ui`, `motion`, `story` or `ending`. |
| `E_SFX_UNKNOWN`, `E_SFX_TAKE` | No such sound id, or the sound has fewer takes than asked for. |
| `E_SFX_MISSING` | The pack is not installed and downloads are off. Run `mosio media sfx fetch`. |
| `E_SFX_OFFLINE` | The download failed, or `fetch` was asked to run offline. |
| `E_SFX_HASH` | The downloaded archive, or an installed file, does not match the pinned sha256. Run `mosio media sfx fetch --force`. |
| `E_SFX_PACK` | The archive does not unpack, or its files do not match its catalogue. Nothing is installed. |
| `E_SFX_LOCK`, `E_SFX_CATALOGUE` | The `sfx` entry of the lock, or a catalogue, is malformed. |
