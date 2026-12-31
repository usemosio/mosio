#!/usr/bin/env python3
"""results.json -> REPORT.md and src/numbers.measured.json. No time, size or score is typed in here: each one is looked up in results.json.

   python3 tools/report.py            the report, and the film's figures from the first machine in results.json
   python3 tools/report.py MACHINE    the film's figures from another machine
"""
import json, os, re, statistics, sys
from decimal import Decimal, ROUND_HALF_UP

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ALL = json.load(open(os.path.join(HERE, "results.json")))["machines"]
NAMES = {"hook": "Title", "speed": "Speed", "edit": "Edit", "agents": "Agents", "engine": "Engine", "outro": "Outro"}
one = lambda v: str(Decimal(str(v)).quantize(Decimal("0.1"), ROUND_HALF_UP))
L = []


def w(*lines):
    L.extend(lines)


def table(head, rows):
    w("| " + " | ".join(head) + " |", "|" + "|".join(["---"] + ["---:"] * (len(head) - 1)) + "|")
    for r in rows:
        w("| " + " | ".join(str(x) for x in r) + " |")
    w("")


def span(s):
    return f"{s['min_s']:.2f} to {s['max_s']:.2f}"


def versus(a, b):
    """How the two medians compare, in words, whoever is ahead."""
    x, y = a["median_s"], b["median_s"]
    if max(x, y) / min(x, y) < 1.03:
        return "The two are level (under 3% apart)."
    fast, slow = ("Mosio", "Hyperframes") if x < y else ("Hyperframes", "Mosio")
    return f"{fast} is faster: {min(x, y):.2f} s against {max(x, y):.2f} s, {max(x, y) / min(x, y):.2f} times the speed of {slow}."


def parts(runs, key, kind="warm"):
    v = [r["parts_s"][key] for r in runs if r["kind"] == kind and key in r.get("parts_s", {})]
    return statistics.median(v) if v else None


def pair_rows(s):
    return [(n, f"{x['cold_s']:.2f}" if x["cold_s"] else "not run", f"**{x['median_s']:.2f}**", span(x), one(x["fps"]), f"{x['output_mib']:.2f}") for n, x in (("Mosio", s["mosio"]), ("Hyperframes", s["hyperframes"]))]


HEAD = ["", "Cold run (s)", "Median of 5 (s)", "Lowest to highest (s)", "Frames per second", "File (MiB)"]


def machine(key, d):
    s, m, v, runs = d["summary"], d["machine"], d["versions"], d["runs"]
    full, video, edit, chrom, tune = s["full"], s["video"], s["edit"], s["chromium"], s["tune"]
    w(f"## {m['cpu']}, {m['cores']} cores", "")
    w(f"{m['os']}, kernel {m['kernel']}, {m['ram_gib']} GiB of memory, graphics card: {m['gpu']}" + (f", a rented server ({m['virtual']}) that shares its processor with others" if m.get("virtual") else "") + ".", "")
    table(["Program", "Version"], [("Mosio", v["mosio"]), ("Hyperframes", v["hyperframes"]), ("Chrome of Hyperframes", f"{v['hyperframes_browser']} ({v['hyperframes_browser_kind']})"), ("Chromium of Mosio (third column only)", v["mosio_chromium"]),
                                  ("ffmpeg of Mosio", v["mosio_ffmpeg"]), ("ffmpeg of Hyperframes", v["hyperframes_ffmpeg"]), ("Node", v["node"]), ("GSAP", v["gsap"])])

    w("### 1. The whole film", "", f"{full['frames']:,} frames, 1920 x 1080, 30 fps, with music and effects. {versus(full['mosio'], full['hyperframes'])}", "")
    table(HEAD, pair_rows(full))
    ma, ha = parts(runs["full.mosio"], "audio"), parts(runs["full.hyperframes"], "audio")
    w(f"The sound is {d['film']['audio_clips']} clips. Mixing it takes Mosio {ma:.1f} s and Hyperframes {ha:.1f} s (medians of their own reports). Mosio also measures and normalises the loudness; Hyperframes does not have that step. "
      "So the film was timed without sound too:", "")
    table(HEAD, pair_rows(video))
    w(versus(video["mosio"], video["hyperframes"]), "")
    lost = lambda k: statistics.median(r.get("steal_pct") or 0 for r in runs[k])
    fastest = full["hyperframes"]["min_s"] / full["mosio"]["min_s"]
    w(f"**How steady the machine was.** Other users of the server took part of the processor while the film rendered: {lost('full.mosio'):.1f}% during a typical run of Mosio, {lost('full.hyperframes'):.1f}% during one of Hyperframes. "
      f"Hyperframes varied more. By the fastest run of each, the least disturbed one, the difference is {fastest:.2f} times in place of {full['hyperframes']['median_s'] / full['mosio']['median_s']:.2f}.", "")
    w(f"**Mosio with a browser.** The same Mosio project, one run, drawn by Chromium in place of Mosio's own engine: {chrom['wall_s']:.2f} s, {chrom['fps']:.1f} frames per second.", "")
    mem = s["memory"]
    table(["Peak memory (MiB)", "Largest process, Mosio", "Largest process, Hyperframes", "All processes, Mosio", "All processes, Hyperframes"],
          [(n, *(mem[k][t][q] for q in ("largest_process_mib", "all_processes_mib") for t in ("mosio", "hyperframes"))) for n, k in (("Whole film", "full"), ("Hard case", "hard"), ("Converted example", "example"))])

    inc, mf, hf = edit["mosio_incremental"], edit["mosio_full"], edit["hyperframes"]
    again = [u for u, st in (inc.get("units") or {}).items() if st != "hit"]
    w("### 2. One word changes", "", "One word of one line in the third scene is changed and the film is rendered again. Five different words, so no run finds its own result.", "")
    table(["", "Median of 5 (s)", "Lowest to highest (s)", "Frames drawn", "Frames reused"],
          [("Mosio, scene cache (`--engine chromium`)", f"**{inc['median_s']:.2f}**", span(inc), inc["frames_rendered"], inc["frames_reused"]),
           ("Mosio, own engine (the default)", f"**{mf['median_s']:.2f}**", span(mf), edit["frames"], 0), ("Hyperframes", f"**{hf['median_s']:.2f}**", span(hf), edit["frames"], 0)])
    w(f"- **Mosio keeps finished scenes.** A film is a list of scenes and transitions, and each one is stored under a hash of everything it was made from. After the edit it drew {', '.join('`' + u + '`' for u in again)} again and took the rest from the store. "
      f"The first render with this engine, which fills the store, took {d['edit_base']['mosio_chromium_first_s']:.2f} s.",
      f"- **This store works with Mosio's Chromium engine only.** Mosio's own engine, the one that is measured everywhere else in this report, does not read or write it in version {v['mosio']}: after an edit it draws the whole film again. No single run was both without a browser and incremental. The film shows the command as `mosio render`, which does the same once `MOSIO_ENGINE=chromium` is set; without it, expect the time in the second row.")
    return edit


def rest(key, d, seg_text):
    s = d["summary"]
    w(seg_text, "")
    w("### 3. Each scene by itself", "", "Every scene as a project of its own, without sound, five runs each.", "")
    rows = []
    for sid, n in NAMES.items():
        x = s["scene." + sid]
        rows.append((n, x["frames"], f"**{x['mosio']['median_s']:.2f}**", span(x["mosio"]), one(x["mosio"]["fps"]), f"**{x['hyperframes']['median_s']:.2f}**", span(x["hyperframes"]), one(x["hyperframes"]["fps"])))
    table(["Scene", "Frames", "Mosio (s)", "Lowest to highest", "fps", "Hyperframes (s)", "Lowest to highest", "fps"], rows)
    slower = [NAMES[i] for i in NAMES if s["scene." + i]["mosio"]["median_s"] > s["scene." + i]["hyperframes"]["median_s"]]
    w(("Mosio is slower in: " + ", ".join(slower) + "." if slower else "Mosio is faster in every scene.") + " Short projects include the start of each tool, which weighs less in the whole film.", "")
    scene_noise(d)

    ex, raw, si = s["example"], d["runs"]["example.imported"][0], s["ssim"]
    w("### 4. A Hyperframes project, converted", "",
      "`product-promo` from the Hyperframes registry (20 seconds, 600 frames), chosen before anything was timed. The Hyperframes side is the original, changed only to work offline: GSAP and the Inter font are local files.", "",
      f"**Straight out of `mosio import-hyperframes` it does not work.** The command reports success and the project renders in {raw['wall_s']:.2f} s, but the picture is empty except for the captions "
      f"(SSIM {si['example as imported']['mean']:.3f} against the original). That time means nothing and is not used. Two faults of the converter cause it:", "",
      "1. Parts that the page loads from separate files (`data-composition-src`) stay empty. Mosio's own import guide lists this as a step to do by hand.",
      "2. Every timeline is moved by the start of its scene, also those that already count from there. The captions came 1.5 s early.", "",
      "`tools/example.mjs` repairs both: it puts the three separate files into their places and moves only the timeline that needs it. With these changes by hand:", "")
    old = re.search(r"GSAP ([\d.]+)", open(os.path.join(HERE, "projects/example/hyperframes/assets/js/gsap.min.js")).read(400)).group(1)
    table(HEAD, pair_rows(ex))
    w(versus(ex["mosio"], ex["hyperframes"]) + f" SSIM {si['example']['mean']:.4f}, lowest frame {si['example']['min']:.4f}. "
      f"The two sides do not run the same GSAP: before it renders, Mosio replaces the project's own copy ({old}) by the version it ships ({d['versions']['gsap']}) and writes that into the project files, so `git` shows them as changed after a run. Hyperframes keeps {old}. "
      "One fault is left, and it is in Mosio's own engine: for a few frames a ring in an SVG that grows around its own centre is drawn in the wrong place. Mosio with Chromium draws it where Hyperframes does.", "",
      "Of nine projects of the registry that were tried, five were converted without an error message. Four stopped with `E_IMPORT`, because they hold a placeholder (`__VIDEO_DURATION__`) in place of a length: play-mode, swiss-grid, vignelli and warm-grain.", "")

    hard = s["hard"]
    w("### 5. The hard case", "", "Five seconds of what the film leaves out: a large moving element under `filter: blur()` and a panel with `backdrop-filter`, over the full screen. We expected Mosio to do worse here than in the film.", "")
    table(HEAD, pair_rows(hard))
    adv = lambda x: x["hyperframes"]["median_s"] / x["mosio"]["median_s"]
    w(versus(hard["mosio"], hard["hyperframes"]) + f" In the film the same comparison gives {adv(s['full']):.2f}, here {adv(hard):.2f}"
      + (", so the lead is smaller, as expected." if adv(hard) < adv(s["full"]) * 0.97 else ", so our expectation was wrong on this machine." if adv(hard) > adv(s["full"]) * 1.03 else ", about the same.")
      + f" SSIM {si['hard case']['mean']:.4f}, lowest frame {si['hard case']['min']:.4f}.", "")

    w("### 6. Is it the same video?", "", "SSIM of every frame, Mosio against Hyperframes, 1 is identical. Three moments of every scene are side by side in [`report/side-by-side`](report/side-by-side).", "")
    f, c = si["film"], si["film, Mosio with Chromium"]
    cp = {p["part"]: p for p in c["parts"]}
    label = lambda p: " to ".join(NAMES.get(x, x) for x in p.split(" to "))
    table(["Part of the film", "Mean", "Lowest frame", "Mean, Mosio with Chromium"], [(label(p["part"]), f"{p['mean']:.4f}", f"{p['min']:.4f} (frame {p['min_at']})", f"{cp[p['part']]['mean']:.4f}") for p in f["parts"]]
          + [("**Whole film**", f"**{f['mean']:.4f}**", f"{f['min']:.4f} (frame {f['min_at']})", f"{c['mean']:.4f}")])
    w("What is left are soft edges of letters and shapes, and flat colours that differ by about 2 of 255 because the two tools hand their pictures to the encoder differently (Hyperframes takes them from the browser as JPEG). In the side by side frames nothing sits in another place.", "")
    st = s["still_frames"]
    w(f"**Still frames.** {st['film']} of the {st['of']:,} frames ({100 * st['film'] / st['of']:.0f}%) show the same picture as the frame before. Both tools save work on such frames. We made the pauses in the film truly still on purpose, for both. A film that never rests will show other numbers.", "")

    t = s["tune"]
    w("### 7. How many workers", "", "Both tools were tried with different numbers of parallel workers on the film without sound, two runs each, and then ran with their own best one everywhere above.", "")
    keys = []
    for tool in ("mosio", "hyperframes"):
        for r in t[tool]["tried"]:
            k = (r["workers"], r["browser"])
            if k not in keys:
                keys.append(k)
    get = lambda tool, k: next((f"{'**' if t[tool]['workers'] == (None if k[0] == 'auto' else k[0]) and bool(t[tool]['env']) == bool(k[1]) else ''}{r['best_of_2_s']:.2f}{'**' if t[tool]['workers'] == (None if k[0] == 'auto' else k[0]) and bool(t[tool]['env']) == bool(k[1]) else ''}" for r in t[tool]["tried"] if (r["workers"], r["browser"]) == k), "")
    table(["Workers", "Mosio (s)", "Hyperframes (s)"], [(("tool decides" if k[0] == "auto" else k[0]) if not k[1] else "tool decides, Chrome of the system", get("mosio", k), get("hyperframes", k)) for k in keys])


def segments_text(d):
    s = {r["step"]: r for r in d["runs"].get("edit.hyperframes_segments") or []}
    if len(s) < 3:
        return ""
    a, b, c = (s[k] for k in ("first", "same film again", "one word changed"))
    n = a.get("segments")
    drawn = len(c.get("segments_drawn") or [])
    return (f"- **Hyperframes draws the whole film again**, too. It can store finished segments (`HF_SEGMENTED_CAPTURE=true` with `--keep-segments` and `--resume`), made to continue a render that was stopped. We tried whether that helps after an edit, with {n} segments of 300 frames, one run each: "
            f"first render {a['wall_s']:.2f} s, the unchanged film again {b['wall_s']:.2f} s, the film with one word changed {c['wall_s']:.2f} s, for which it drew {drawn} of {n} segments. "
            + ("All stored segments belong to one exact version of the whole composition, so an edit anywhere makes every one of them useless." if drawn == n else ""))


def scene_noise(d):
    """The per-scene test ran twice when the server was busy; the pass with less of the processor lost counts, whoever gains by it."""
    old = next((e["runs"] for e in d.get("earlier") or [] if any(k.startswith("scene.") for k in e["runs"])), None)
    if not old:
        return
    med = lambda runs, tool: statistics.median(r.get("steal_pct") or 0 for k, v in runs.items() if k.startswith("scene.") and k.endswith("." + tool) for r in v)
    w("This test was run twice. The first time, other users of the server took "
      f"{med(old, 'hyperframes'):.1f}% of the processor during a typical run of Hyperframes and {med(old, 'mosio'):.1f}% during one of Mosio, which is unfair to Hyperframes. The second time it was {med(d['runs'], 'hyperframes'):.1f}% and {med(d['runs'], 'mosio'):.1f}%. "
      "The table shows the second pass. The first one is in `results.json` under `earlier`:", "")
    p = next(e["summary"] for e in d["earlier"] if any(k.startswith("scene.") for k in e["runs"]))
    table(["First pass, median (s)", *NAMES.values()], [(t, *(f"{p['scene.' + i][k]['median_s']:.2f}" for i in NAMES)) for t, k in (("Mosio", "mosio"), ("Hyperframes", "hyperframes"))])


def main():
    keys = list(ALL)
    w("# Mosio and Hyperframes, the same film", "",
      "Mosio's launch film, made once and rendered by both tools. This file is written by `tools/report.py` from [`results.json`](results.json); how to repeat it is in the [README](README.md).", "",
      "Mosio is in preview, and this benchmark was made by the people who make Mosio.", "", "## In short", "")
    for k in keys:
        d, s = ALL[k], ALL[k]["summary"]
        e = s["edit"]
        w(f"On {d['machine']['cpu']} with {d['machine']['cores']} cores, medians of 5 runs:", "")
        table(["", "Mosio (s)", "Hyperframes (s)"], [("Whole film with sound", *(f"**{s['full'][t]['median_s']:.2f}**" for t in ("mosio", "hyperframes"))), ("Whole film without sound", *(f"{s['video'][t]['median_s']:.2f}" for t in ("mosio", "hyperframes"))),
              ("After one word changed", f"**{e['mosio_incremental']['median_s']:.2f}** (scene cache, Chromium engine), {e['mosio_full']['median_s']:.2f} (own engine)", f"**{e['hyperframes']['median_s']:.2f}**"),
              ("Converted Hyperframes project, after changes by hand", *(f"{s['example'][t]['median_s']:.2f}" for t in ("mosio", "hyperframes"))), ("Hard case, full-screen blur", *(f"{s['hard'][t]['median_s']:.2f}" for t in ("mosio", "hyperframes")))])
        w(f"The two videos match: SSIM {s['ssim']['film']['mean']:.4f} on average, {s['ssim']['film']['min']:.4f} in the lowest frame.", "")
    w("## How it was measured", "",
      "- A run is one process from start to exit, by the wall clock. One cold run first, with the caches of both tools and the file cache of the system emptied, then five warm runs. The tools take turns, and nothing else runs.",
      "- Same output: H.264, yuv420p, x264 preset `fast`, CRF 18, 30 fps, AAC sound. Each tool brings its own remaining x264 settings, which we did not change: Mosio writes B-frames and a keyframe every 60 frames, Hyperframes no B-frames, a keyframe every 250 frames and another adaptive quantisation.",
      "- Every Mosio run had to report its own engine, `mnext`, and no fallback to a browser. The script stops otherwise. The runs that use Chromium on purpose are marked.",
      "- The film was timed with placeholder figures in its Speed and Edit scenes, because the real ones did not exist yet. The final cut differs from the timed film in those figures, in the counters and bars that follow them, and in when two sounds play.",
      "- After the timing, one command and one note in the Edit scene were given shorter words. The pictures were compared again (section 6); the times are those of the film as it stands in commit `70d3efc`.",
      "- Particles are part of Mosio. Hyperframes has nothing like them, so its project loads the same particle script and draws on a plain canvas.", "")
    for k in keys:
        machine(k, ALL[k]); rest(k, ALL[k], segments_text(ALL[k]))
    w("## What this does not show", "",
      f"- **{'One machine' if len(keys) == 1 else 'A few machines'}.** " + ("The script is written for macOS as well, but was not run there: we had no Mac at hand. Nothing here says how the two compare on a Mac or with a graphics card." if not any("mac" in k for k in keys) else "Other machines will give other numbers."),
      "- **One design.** Flat shapes, large type, short pauses. Another film can come out differently, in both directions; the scenes above already differ.",
      "- **No video footage.** Decoding clips is not measured.", "- **2D only.** 3D is not measured.",
      "- **Two tools.** It says nothing about other renderers.",
      "- **Time, not quality of life.** Writing, previewing and fixing a film take longer than rendering it, and are not measured.", "")
    open(os.path.join(HERE, "REPORT.md"), "w").write("\n".join(L).rstrip() + "\n")

    key = sys.argv[1] if len(sys.argv) > 1 else keys[0]
    d, s = ALL[key], ALL[key]["summary"]
    cpu = d["machine"]["cpu"].replace("(R)", "").replace(" Processor", "").split(" @")[0].split(" CPU")[0].strip()
    med = lambda x, t: one(x[t]["median_s"])
    json.dump({"placeholder": False, "machine": key, "verA": d["versions"]["mosio"], "verB": d["versions"]["hyperframes"], "a": med(s["full"], "mosio"), "b": med(s["full"], "hyperframes"),
               "scenes": [{"cat": n, "a": med(s["scene." + i], "mosio"), "b": med(s["scene." + i], "hyperframes")} for i, n in NAMES.items()],
               "edit": {"a": one(s["edit"]["mosio_incremental"]["median_s"]), "b": one(s["edit"]["hyperframes"]["median_s"])},
               "sub": f"Full render: {s['full']['frames']:,} frames, 1920 × 1080", "foot": f"Medians of 5 runs on a {d['machine']['cores']}-core {cpu} server without a graphics card, both tools at H.264, CRF 18."},
              open(os.path.join(HERE, "src/numbers.measured.json"), "w"), indent=2, ensure_ascii=False)
    print("REPORT.md and src/numbers.measured.json from", key)


if __name__ == "__main__":
    main()
