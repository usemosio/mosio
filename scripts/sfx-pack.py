#!/usr/bin/env python3
"""Assemble the curated SFX pack from the platform repository at a pinned commit.

    python3 -I scripts/sfx-pack.py --platform <platform checkout> [--out DIR] [--update-lock]

Reads the recorded sounds (16-bit 48 kHz FLAC in 1152-sample frames) and their catalogue entries
(packages/shared/src/sfx-bank.ts) from PLATFORM_COMMIT with `git cat-file`, so the working tree of the checkout does not
matter. Only sounds whose source licence is MIT (earshot) or CC0 (Kenney, and the CC0 recordings behind earshot's
fitted sounds) can be selected; the script refuses anything else. The FLAC bytes are copied as they are.

Writes, under --out (default out/sfx-pack):
    mosio-sfx-<version>.zip      the pack (stored, not compressed: FLAC does not shrink; fixed timestamps, so the
                                 same inputs give the same bytes)
    catalogue.json               the same catalogue that is inside the pack
and copies the catalogue to crates/mosio/data/sfx-catalogue.json (embedded in the binary, so `mosio media sfx list`
works before the pack is fetched). With --update-lock the sha256 and size of both go into toolchain.lock.json (`sfx`).
Upload the zip somewhere public and put its URL in the lock; the zip is never committed to Git.
"""
import argparse
import hashlib
import json
import os
import re
import struct
import subprocess
import sys
import zipfile

PLATFORM_COMMIT = "e40df0db205cb3433b518dd051914aa45214b326"
PACK_VERSION = "1"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SFX_DIR = "templates/_shared/sfx"
BANK_TS = "packages/shared/src/sfx-bank.ts"
EARSHOT_LICENCE = "MIT"
EARSHOT_CREDIT = "earshot (Leon Lin), MIT"

# role: ui (interface and text), motion, story, ending.
# Each entry: id, role, tags, files. `auto(base)` collects earshot's takes (base, base.v2, base.v3);
# `grp(...)` lists recorded variants explicitly; the first file is take 1.
def auto(base):
    return ("auto", base)


def grp(*files):
    return ("grp", list(files))


CURATION = [
    # ---- ui: click, tick, pop, toggle, tap, hover, notify
    ("click-soft", "ui", ["click", "button", "soft"], auto("click-soft")),
    ("click-snap", "ui", ["click", "button", "crisp"], auto("click-snap")),
    ("click-thock", "ui", ["click", "button", "deep"], auto("click-thock")),
    ("click-tink", "ui", ["click", "button", "light"], auto("click-tink")),
    ("click-plastic", "ui", ["click", "button", "text"], grp("fit-click-floss_lid")),
    ("tick-domino", "ui", ["tick", "counter", "text"], grp("fit-tick-domino")),
    ("tick-select", "ui", ["tick", "list", "select"], grp("ui_select-tick_001", "ui_select-tick_004")),
    ("tick-ui", "ui", ["tick", "select", "kenney"], grp("ui_select-01", "ui_select-02")),
    ("hover-air", "ui", ["hover", "tick", "soft"], auto("hover_tick-air")),
    ("hover-high", "ui", ["hover", "tick", "light"], auto("hover_tick-high")),
    ("hover-ping", "ui", ["hover", "tick", "ping"], auto("hover_tick-ping")),
    ("rollover", "ui", ["hover", "cursor"], grp("rollover-01", "rollover-02", "rollover-03")),
    ("pop-round", "ui", ["pop", "bubble", "arrive"], auto("pop-0")),
    ("pop-small", "ui", ["pop", "bubble", "light"], auto("pop-1")),
    ("pop-soft", "ui", ["pop", "arrive", "soft"], auto("ui_pop-soft")),
    ("pop-boop", "ui", ["pop", "arrive", "playful"], auto("ui_pop-boop")),
    ("pop-lip", "ui", ["pop", "organic"], grp("fit-pop-lip_pop")),
    ("pop-plop", "ui", ["pop", "organic", "soft"], grp("fit-pop-mouth_plop")),
    ("toggle-on", "ui", ["toggle", "switch", "on"], auto("toggle-on")),
    ("toggle-off", "ui", ["toggle", "switch", "off"], auto("toggle-off")),
    ("toggle-rocker", "ui", ["toggle", "switch", "latch"], auto("toggle-rocker")),
    ("switch-flip", "ui", ["toggle", "switch", "snap"], grp("fit-snap-switch_flip")),
    ("tap-finger", "ui", ["tap", "touch"], auto("tap-finger")),
    ("tap-soft", "ui", ["tap", "touch", "soft"], auto("tap-soft")),
    ("tap-glass", "ui", ["tap", "touch", "glass"], auto("tap-glass")),
    ("tap-table", "ui", ["tap", "touch", "wood"], auto("tap-table")),
    ("key-thock", "ui", ["key", "typing", "text"], grp("fit-key-thock")),
    ("key-space", "ui", ["key", "typing", "text"], grp("fit-key.space-thock_space")),
    ("notify-ding", "ui", ["notify", "ding", "alert"], grp("pro_notify-ding_1822", "pro_notify-ding_2045", "pro_notify-ding_2296")),
    ("notify-tine", "ui", ["notify", "ding", "soft"], grp("notify-mid_tine")),
    ("notify-wood", "ui", ["notify", "soft", "wood"], grp("notify-mid_wood")),
    # ---- motion: swish, whoosh, land, impact
    ("swish-soft", "motion", ["swish", "text-slide", "soft"], auto("swish-soft")),
    ("swish-flick", "motion", ["swish", "flick", "small"], auto("swish-flick")),
    ("swish-bright", "motion", ["swish", "ui-move", "bright"], auto("swish-bright")),
    ("swish-blade", "motion", ["swish", "quick", "thin"], auto("swish-blade")),
    ("swipe-paper", "motion", ["swipe", "page", "paper"], auto("swipe-paper")),
    ("swipe-cloth", "motion", ["swipe", "panel", "cloth"], auto("swipe-cloth")),
    ("whoosh-short", "motion", ["whoosh", "short", "element"], grp("fit-whoosh.short-bamboo_swish")),
    ("whoosh-tight", "motion", ["whoosh", "short", "fast"], auto("whoosh_fast-tight")),
    ("whoosh-crisp", "motion", ["whoosh", "short", "whip-pan"], auto("whoosh_fast-crisp")),
    ("whoosh-heavy", "motion", ["whoosh", "short", "weight"], auto("whoosh_fast-heavy")),
    ("whoosh-big-gust", "motion", ["whoosh", "big", "transition", "air"], grp("whoosh_big-gust")),
    ("whoosh-big-swell", "motion", ["whoosh", "big", "transition", "swell"], grp("whoosh_big-swell")),
    ("whoosh-big-deep", "motion", ["whoosh", "big", "transition", "deep"], grp("whoosh_big-deep")),
    ("whoosh-big-cape", "motion", ["whoosh", "big", "transition", "cloth"], grp("whoosh_big-cape")),
    ("whoosh-big-windy", "motion", ["whoosh", "big", "transition", "wind"], grp("pro_whoosh_big-windy")),
    ("land-wood", "motion", ["land", "light", "soft"], grp("fit-land.light-finger_wood")),
    ("land-phone", "motion", ["land", "light", "tap"], grp("fit-land.light-finger_phone")),
    ("land-book", "motion", ["land", "light", "paper"], grp("fit-land.light-fingertip_book")),
    ("knock-wood", "motion", ["land", "knock", "wood"], auto("knock-wood")),
    ("impact-short", "motion", ["impact", "hit", "short"], grp("pro_impact-short")),
    ("impact-deep", "motion", ["impact", "hit", "deep"], grp("pro_impact-deep")),
    ("impact-air", "motion", ["impact", "hit", "air"], grp("pro_impact-air")),
    ("impact-punch", "motion", ["impact", "hit", "punch"], grp("impact-punch")),
    # ---- story: door, cloth, book/paper, footstep, water, glass, coins, bell
    ("door-open", "story", ["door", "open"], grp("door-open_1", "door-open_2")),
    ("door-close", "story", ["door", "close"], grp("door-close_1", "door-close_2", "door-close_3")),
    ("door-creak", "story", ["door", "creak"], grp("door-creak_1", "door-creak_2", "door-creak_3")),
    ("door-latch", "story", ["door", "latch", "metal"], grp("door-metal_latch")),
    ("cloth-rustle", "story", ["cloth", "rustle"], grp("cloth-01", "cloth-02", "cloth-03")),
    ("cloth-leather", "story", ["cloth", "leather", "bag"], grp("cloth-handle_small_leather", "cloth-handle_small_leather_2", "cloth-drop_leather")),
    ("cloth-belt", "story", ["cloth", "belt", "handle"], grp("cloth-belt_handle_1", "cloth-belt_handle_2")),
    ("book-open", "story", ["book", "paper", "open"], grp("book-open")),
    ("book-close", "story", ["book", "paper", "close"], grp("book-close")),
    ("book-flip", "story", ["book", "paper", "page-turn"], grp("book-flip_1", "book-flip_2", "book-flip_3")),
    ("book-place", "story", ["book", "paper", "set-down"], grp("book-place_1", "book-place_2", "book-place_3")),
    ("footstep-wood", "story", ["footstep", "wood", "indoor"], grp("footstep-wood_000", "footstep-wood_001", "footstep-wood_002")),
    ("footstep-concrete", "story", ["footstep", "concrete", "street"], grp("footstep-concrete_000", "footstep-concrete_002", "footstep-concrete_003")),
    ("footstep-grass", "story", ["footstep", "grass", "outdoor"], grp("footstep-grass_000", "footstep-grass_001", "footstep-grass_002")),
    ("footstep-carpet", "story", ["footstep", "carpet", "indoor"], grp("footstep-carpet_000", "footstep-carpet_001", "footstep-carpet_003")),
    ("footstep-snow", "story", ["footstep", "snow", "outdoor"], grp("footstep-snow_000", "footstep-snow_001")),
    ("drip-drop", "story", ["drip", "water", "drop"], auto("drip-drop")),
    ("drip-plink", "story", ["drip", "water", "bright"], auto("drip-plink")),
    ("drip-bloop", "story", ["drip", "water", "bubble"], auto("drip-bloop")),
    ("drip-tiny", "story", ["drip", "water", "small"], auto("drip-tiny")),
    ("glass-light", "story", ["glass", "tap", "light"], grp("hit_glass-light_000", "hit_glass-light_001", "hit_glass-light_002")),
    ("glass-medium", "story", ["glass", "clink"], grp("hit_glass-medium_000", "hit_glass-medium_001", "hit_glass-medium_002")),
    ("glass-heavy", "story", ["glass", "hit", "heavy"], grp("hit_glass-heavy_000", "hit_glass-heavy_001")),
    ("coins-handful", "story", ["coins", "money", "price"], grp("coins-handle_coins", "coins-handle_coins_2")),
    ("bell-heavy", "story", ["bell", "struck", "long"], grp("bell_hit-heavy_000", "bell_hit-heavy_001")),
    ("bell-medium", "story", ["bell", "struck"], grp("bell_hit-heavy_002", "bell_hit-heavy_003")),
    ("bell-short", "story", ["bell", "struck", "short"], grp("bell_hit-heavy_004")),
    # ---- ending: small bell, ding, confirm
    ("bell-small", "ending", ["bell", "small", "end-card"], grp("fit-bell-small_bell")),
    ("ding-end", "ending", ["ding", "end-card"], grp("pro_notify-ding_2167")),
    ("confirm-soft", "ending", ["confirm", "success", "soft"], grp("ui_confirm-confirmation_001", "ui_confirm-confirmation_003")),
    ("confirm-long", "ending", ["confirm", "success", "ring"], grp("ui_confirm-confirmation_002", "ui_confirm-confirmation_004")),
    ("confirm-question", "ending", ["confirm", "question", "prompt"], grp("ui_confirm-question_002", "ui_confirm-question_003")),
    ("confirm-pluck", "ending", ["confirm", "pluck", "short"], grp("ui_confirm-pluck_001", "ui_confirm-pluck_002")),
    ("chime-m3", "ending", ["chime", "shimmer", "end-card"], grp("shimmer-m3")),
]

KENNEY = {
    "casino-audio": "Casino Audio", "digital-audio": "Digital Audio", "impact-sounds": "Impact Sounds",
    "interface-sounds": "Interface Sounds", "music-jingles": "Music Jingles", "rpg-audio": "RPG Audio",
    "sci-fi-sounds": "Sci-fi Sounds", "ui-audio": "UI Audio",
}


def git_blob(repo, path):
    return subprocess.run(["git", "-C", repo, "cat-file", "blob", f"{PLATFORM_COMMIT}:{path}"], check=True, capture_output=True).stdout


def parse_bank(ts):
    body = ts[ts.index("export const SFX_SOUNDS"):ts.index("export const SFX_KITS")].split("=", 1)[1]
    rows = {}
    for o in re.findall(r"\{([^{}]*?)\}", body):
        d = {k: json.loads(v) for k, v in re.findall(r'(\w+):\s*("[^"]*"|[\d.]+)', o)}
        if "file" in d:
            rows[d["file"]] = d
    return rows


def flac_check(b, name):
    assert b[:4] == b"fLaC", name
    # STREAMINFO: 4-byte block header, then min/max block (2+2), frame sizes (3+3), 20-bit rate, 3-bit ch-1, 5-bit bps-1
    w = struct.unpack(">Q", b[18:26])[0]
    rate, bps = (w >> 44) & 0xFFFFF, ((w >> 36) & 0x1F) + 1
    assert (rate, bps) == (48000, 16), f"{name}: {rate} Hz {bps}-bit, expected 48000 Hz 16-bit"


def sha(b):
    return hashlib.sha256(b).hexdigest()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--platform", required=True, help="platform repository checkout (any state; files are read at the pinned commit)")
    ap.add_argument("--out", default=os.path.join(ROOT, "out", "sfx-pack"))
    ap.add_argument("--update-lock", action="store_true")
    a = ap.parse_args()
    repo = a.platform
    bank = parse_bank(git_blob(repo, BANK_TS).decode())
    credits = git_blob(repo, f"{SFX_DIR}/CREDITS.md").decode()
    fit_rows = {m[0]: m[1:] for m in re.findall(r"\| `(fit-[^`]+)\.flac` \| \[([^\]]+)\]\(([^)]+)\) \| ([^|]+) \|", credits)}

    sounds, files, used_packs, ids = [], {}, set(), set()
    for sid, role, tags, spec in CURATION:
        assert sid not in ids, f"duplicate id {sid}"
        ids.add(sid)
        if spec[0] == "auto":
            base = spec[1]
            names = [base] + [n for n in (f"{base}.v2", f"{base}.v3") if n in bank]
        else:
            names = spec[1]
        takes = []
        for n, f in enumerate(names, 1):
            assert f in bank, f"{sid}: {f} is not in the bank catalogue"
            row = bank[f]
            data = git_blob(repo, f"{SFX_DIR}/{f}.flac")
            flac_check(data, f)
            files[f"flac/{f}.flac"] = data
            takes.append({"take": n, "file": f"flac/{f}.flac", "sha256": sha(data), "bytes": len(data),
                          "seconds": row["seconds"], "lead": row["lead"], "align": row["align"]})
        row = bank[names[0]]
        pack = row.get("pack")
        if pack:
            assert pack in KENNEY, f"{sid}: pack {pack} is not a Kenney CC0 pack"
            used_packs.add(pack)
            source, licence = f"Kenney {KENNEY[pack]} (kenney.nl)", "CC0-1.0"
        else:
            licence = EARSHOT_LICENCE
            source = EARSHOT_CREDIT
            if names[0].startswith("fit-"):
                rec = fit_rows.get(names[0])
                assert rec, f"{names[0]}: no CC0 recording credit in CREDITS.md"
                source = f"{EARSHOT_CREDIT}; fitted to a CC0 recording: {rec[0]} by {rec[2].strip()} ({rec[1]})"
        sounds.append({
            "id": sid, "role": role, "category": row["category"], "tags": tags,
            "duration_s": max(t["seconds"] for t in takes), "lead_s": row["lead"], "align": row["align"],
            "source": source, "licence": licence, "takes": takes,
        })

    cat = {"schema": "mosio.sfx/1", "pack": f"mosio-sfx-{PACK_VERSION}", "format": "flac 16-bit 48000 Hz, 1152-sample frames, as rendered by the sound bank",
           "platform_commit": PLATFORM_COMMIT, "sounds": sounds}
    cat_bytes = (json.dumps(cat, indent=1, ensure_ascii=False) + "\n").encode()

    notice = ["Mosio SFX pack: notices", "",
              "Sounds in this pack are rendered by or taken from:", "",
              "1. earshot (https://github.com/Leonxlnx/earshot), MIT licence, (c) 2026 Leon Lin. Full text: LICENSE.",
              "   Fitted sounds (fit-...) are recipes earshot measured from CC0 1.0 Freesound recordings, credited in CREDITS.md.",
              "2. Kenney (https://kenney.nl) audio packs, CC0 1.0 (public domain dedication). Each pack's licence file is LICENSE-<pack>.txt.",
              "   Packs used: " + ", ".join(KENNEY[p] for p in sorted(used_packs)) + ".", "",
              "Credit is not required by either licence; it is given with thanks. The files are unmodified FLAC copies.", ""]
    credit_md = ["# Sound effects: credits", "",
                 "Curated from the platform sound bank at commit " + PLATFORM_COMMIT[:12] + ". Bank provenance:", ""]
    credit_md += [l for l in credits.split("## Recordings")[0].splitlines()[1:] if not l.startswith("| `fit-") or any(
        l.startswith(f"| `{n}.flac`") for n in {t["file"].split("/")[1][:-5] for s in sounds for t in s["takes"]})]
    credit_md += ["", "## Recordings", "",
                  "Kenney packs used (CC0 1.0): " + ", ".join(f"[{KENNEY[p]}](https://kenney.nl/assets/{p})" for p in sorted(used_packs)) + ".", ""]
    members = {"catalogue.json": cat_bytes, "NOTICE": "\n".join(notice).encode(), "CREDITS.md": "\n".join(credit_md).encode(),
               "LICENSE": git_blob(repo, f"{SFX_DIR}/LICENSE")}
    for p in sorted(used_packs):
        members[f"LICENSE-{p}.txt"] = git_blob(repo, f"{SFX_DIR}/LICENSE-{p}.txt")
    members.update(files)

    os.makedirs(a.out, exist_ok=True)
    zpath = os.path.join(a.out, f"mosio-sfx-{PACK_VERSION}.zip")
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_STORED) as z:
        for name in sorted(members):
            zi = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            zi.compress_type = zipfile.ZIP_STORED
            zi.external_attr = 0o644 << 16
            z.writestr(zi, members[name])
    open(os.path.join(a.out, "catalogue.json"), "wb").write(cat_bytes)
    open(os.path.join(ROOT, "crates", "mosio", "data", "sfx-catalogue.json"), "wb").write(cat_bytes)
    zb = open(zpath, "rb").read()
    info = {"archive_sha256": sha(zb), "size_bytes": len(zb), "catalogue_sha256": sha(cat_bytes),
            "sounds": len(sounds), "files": len(files)}
    if a.update_lock:
        lp = os.path.join(ROOT, "toolchain.lock.json")
        lock = json.load(open(lp))
        s = lock["sfx"]
        s.update({k: info[k] for k in ("archive_sha256", "size_bytes", "catalogue_sha256")})
        s["platform_commit"] = PLATFORM_COMMIT
        json.dump(lock, open(lp, "w"), indent=2)
        open(lp, "a").write("\n")
    print(json.dumps(info, indent=2))


if __name__ == "__main__":
    sys.exit(main())
