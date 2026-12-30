"""mnext against bloodmotion on one machine. Run from experiments/mnext, after the build:
python bench/bench.py <work dir> <mnext> <bloodmotion> <lib dir>"""
import json, os, re, shutil, statistics, subprocess, sys, time
from pathlib import Path

WORK, MNEXT, BM, LIB = (Path(a).resolve() for a in sys.argv[1:5])
HERE = Path(__file__).resolve().parent
OUT = WORK / "out"
FPS, RUNS = 30, 3
PAGES = {"motion": (1280, 720, 300), "still": (1280, 720, 300), "heavy": (1920, 1080, 900), "webgl": (1280, 720, 120)}
# what bloodmotion 0.5.0 gives x264 at its default quality ("looks": -preset faster -crf 16, app/args.blood and
# app/codec.blood). A later option wins in ffmpeg, so these take the place of mnext's own -crf 18 and -g 60.
EQUAL = "-crf 16 -g 250 -bf 0 -x264-params aq-mode=3:aq-strength=0.8:deblock=1,1"
TOOLS = {"bm": "bloodmotion", "mn": "mnext as shipped", "mneq": "mnext, bloodmotion's x264 options"}
CORES = os.cpu_count()


def projects():
    font = HERE.parent / "tests/blobs/d8e621fcec77289903888c502bc34716.otf"
    css = (HERE / "pages/common.css").read_text()
    for name, (w, h, frames) in PAGES.items():
        page = (HERE / f"pages/{name}.html").read_text().replace("{{CSS}}", css)
        mn, bm = WORK / "mn" / name, WORK / "bm" / name
        for d in (mn / "scenes", mn / "assets", bm / "lib"):
            d.mkdir(parents=True, exist_ok=True)
        shutil.copy(font, mn / "assets/Inter-Bold.otf")
        shutil.copy(font, bm / "Inter-Bold.otf")
        (mn / "scenes/s.html").write_text(page.replace("{{FONT}}", "/assets/Inter-Bold.otf")
            .replace("{{LIB3}}", "/_lib/three@0.187.0/build").replace("{{LIB}}", "/_lib/gsap@3.15.1"))
        (bm / "index.html").write_text(page.replace("{{FONT}}", "Inter-Bold.otf")
            .replace("{{LIB3}}", "./lib").replace("{{LIB}}", "lib"))
        shutil.copy(LIB / "gsap@3.15.1/gsap.min.js", bm / "lib")
        if name == "webgl":
            for f in ("three.module.js", "three.core.js"):
                shutil.copy(LIB / "three@0.187.0/build" / f, bm / "lib")
        (mn / "mosio.json").write_text(json.dumps({"mosio": 0, "name": name, "width": w, "height": h, "fps": FPS,
            "seed": 1, "assets": ["assets/Inter-Bold.otf"], "libraries": ["gsap@3.15.1", "three@0.187.0"],
            "output": {"default": {"codec": "h264", "crf": 18, "preset": "faster", "pix_fmt": "yuv420p"}},
            "scenes": [{"id": "s", "src": "scenes/s.html", "frames": frames}]}))


def render(tool, page, mode, mp4):
    """(seconds, exit code, what it printed)"""
    env = dict(os.environ)
    env.pop("MNEXT_BENCH_X264", None)
    if tool == "bm":
        cmd = [str(BM), "render", ".", "-o", str(mp4), "--fps", str(FPS), "--no-cache"] + (["-w", "1"] if mode == "1" else [])
        cwd = WORK / "bm" / page
    else:
        # as `mosio render` asks for it: auto, one core left free
        workers = ["1"] if mode == "1" else ["auto", "--max-workers", str(max(1, CORES - 1))]
        cmd = [str(MNEXT), "project", str(WORK / "mn" / page), "--out", str(mp4), "--lib", str(LIB), "--workers", *workers]
        cwd = WORK
        if tool == "mneq":
            env["MNEXT_BENCH_X264"] = EQUAL
    mp4.unlink(missing_ok=True)
    began = time.perf_counter()
    try:
        r = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, timeout=1500)
        code, said = r.returncode, (r.stdout + r.stderr).decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        code, said = "timeout", ""
    return time.perf_counter() - began, code, said


def sh(*cmd):
    r = subprocess.run([str(c) for c in cmd], capture_output=True)
    return (r.stdout + r.stderr).decode("utf-8", "replace").strip()


def facts(mp4):
    j = json.loads(sh("ffprobe", "-v", "error", "-count_packets", "-select_streams", "v:0", "-show_entries",
                      "stream=width,height,r_frame_rate,nb_read_packets,profile,pix_fmt", "-of", "json", mp4))
    return j["streams"][0]


def x264(mp4):
    m = re.search(rb"x264 - core [^\x00]*", mp4.read_bytes())
    return m.group(0).decode("latin-1") if m else "no x264 settings in the file"


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    projects()
    rows, notes, encoders = [], [], {}
    for page, (w, h, frames) in PAGES.items():
        print(f"\n==== {page} {w}x{h}, {frames} frames", flush=True)
        print("bloodmotion check:", sh(BM, "check", WORK / "bm" / page, "--json")[:2500], flush=True)
        refused = {}
        # one render of each that is not counted: the first start of a program on Windows is scanned
        for tool in TOOLS:
            s, code, said = render(tool, page, "default", OUT / f"{page}-{tool}.mp4")
            print(f"-- warm-up {tool}: {s:.2f} s, exit {code}\n{said[-3000:]}", flush=True)
            if code != 0 or not (OUT / f"{page}-{tool}.mp4").exists():
                refused[tool] = f"exit {code}: " + " ".join(said.split())[-300:]
        times = {(t, m): [] for t in TOOLS for m in ("default", "1")}
        for run in range(RUNS):
            for mode in ("default", "1"):
                for tool in TOOLS:
                    if tool in refused:
                        continue
                    mp4 = OUT / f"{page}-{tool}.mp4" if mode == "default" else OUT / f"{page}-{tool}-1.mp4"
                    s, code, said = render(tool, page, mode, mp4)
                    ok = code == 0 and mp4.exists()
                    got = facts(mp4) if ok else {}
                    print(f"{page} run {run + 1} {tool} workers={mode}: {s:.2f} s, exit {code} {got}", flush=True)
                    if run == 0 and tool != "bm" and ok:
                        stats = re.findall(r'"workers":\s*\d+|"auto":\s*\{[^}]*\}|"webgl":\s*[^,}]+', said)
                        print("   ", stats, flush=True)
                    if run == 0 and tool == "bm":
                        print("    " + " ".join(said.split())[-600:], flush=True)
                    if not ok:
                        notes.append(f"{page} {tool} workers={mode} run {run + 1}: exit {code}: {' '.join(said.split())[-300:]}")
                        continue
                    want = (w, h, f"{FPS}/1", frames)
                    have = (got["width"], got["height"], got["r_frame_rate"], int(got["nb_read_packets"]))
                    if have != want:
                        notes.append(f"{page} {tool} workers={mode} run {run + 1}: {have}, not {want}")
                        continue
                    times[tool, mode].append(s)
        for tool in TOOLS:
            mp4 = OUT / f"{page}-{tool}.mp4"
            if tool in refused:
                rows.append((page, tool, "both", "refused", "", ""))
                notes.append(f"{page} {tool} refused: {refused[tool]}")
                continue
            sh("ffmpeg", "-v", "error", "-y", "-i", mp4, "-vf", f"select=eq(n\\,{frames // 2})", "-frames:v", "1", OUT / f"{page}-{tool}.png")
            encoders[page, tool] = x264(mp4)
            for mode in ("default", "1"):
                t = times[tool, mode]
                size = (OUT / (f"{page}-{tool}.mp4" if mode == "default" else f"{page}-{tool}-1.mp4"))
                rows.append((page, tool, mode, f"{statistics.median(t):.2f}" if t else "failed",
                             f"{min(t):.2f}-{max(t):.2f} (n={len(t)})" if t else "", f"{size.stat().st_size / 1e6:.2f}" if t else ""))
        for tool in ("mn", "mneq"):
            a, b = OUT / f"{page}-bm.png", OUT / f"{page}-{tool}.png"
            if a.exists() and b.exists():
                notes.append(f"{page}: SSIM of the middle frames, bloodmotion against {tool}: "
                             + sh("ffmpeg", "-i", a, "-i", b, "-lavfi", "ssim", "-f", "null", "-").split("SSIM ")[-1].split("\n")[0])
    lines = ["| page | tool | workers | median s | min-max s | MB |", "|---|---|---|---|---|---|"]
    lines += [f"| {p} | {TOOLS[t]} | {m} | {med} | {spread} | {mb} |" for p, t, m, med, spread, mb in rows]
    lines += ["", "Notes"] + [f"- {n}" for n in notes]
    lines += ["", "x264 settings read from the files"] + [f"- {p} {t}: {v}" for (p, t), v in encoders.items()]
    text = "\n".join(lines) + "\n"
    (OUT / "results.md").write_text(text, encoding="utf-8")
    print("\n" + (WORK / "versions.txt").read_text(encoding="utf-8-sig", errors="replace"))
    print(text)


main()
