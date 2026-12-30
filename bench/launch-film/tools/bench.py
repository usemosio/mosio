#!/usr/bin/env python3
"""The benchmark behind results.json. Standard library only. Called by run.sh.

Every timed run is one process from start to exit, by the wall clock. Runs never overlap. Mosio and Hyperframes take turns, so a slow
minute of the machine hits both. Every Mosio run without a browser must report engine "mnext" and no fallback, or the benchmark stops.
"""
import json, os, platform, re, shutil, statistics, subprocess, sys, threading, time

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK, OUT = os.path.join(HERE, "work"), os.path.join(HERE, "out")
RESULTS = os.path.join(HERE, "results.json")
MAC = sys.platform == "darwin"
WARM = 5
PHASES = ["setup", "tune", "full", "video", "engine", "edit", "scenes", "example", "hard", "memory", "ssim"]
FILM = json.load(open(os.path.join(HERE, "src/film.json")))
WORDS = ["drawn", "redrawn", "painted", "encoded", "built"]


def sh(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def first(cmd, pattern=r"(.+)"):
    try:
        r = sh(cmd)
        m = re.search(pattern, r.stdout + r.stderr)
        return m.group(1).strip() if m else None
    except OSError:
        return None


def machine():
    if MAC:
        s = lambda k: first(["sysctl", "-n", k])
        return {"os": "macOS " + (first(["sw_vers", "-productVersion"]) or ""), "kernel": platform.release(), "cpu": s("machdep.cpu.brand_string"),
                "cores": int(s("hw.logicalcpu") or 0), "ram_gib": round(int(s("hw.memsize") or 0) / 2**30, 1), "gpu": "host GPU present"}
    cpu = first(["cat", "/proc/cpuinfo"], r"model name\s*:\s*(.+)")
    os_name = first(["cat", "/etc/os-release"], r'PRETTY_NAME="([^"]+)"')
    kib = int(first(["cat", "/proc/meminfo"], r"MemTotal:\s*(\d+)"))
    return {"os": os_name, "kernel": platform.release(), "cpu": cpu, "cores": os.cpu_count(), "ram_gib": round(kib / 2**20, 1),
            "virtual": first(["systemd-detect-virt"]) or ("yes" if "hypervisor" in open("/proc/cpuinfo").read() else "no"),
            "gpu": "none" if not os.path.isdir("/dev/dri") else "present"}


class Store:
    def __init__(self, fresh):
        self.all = json.load(open(RESULTS)) if os.path.exists(RESULTS) else {"machines": {}}
        m = machine()
        key = re.sub(r"[^a-z0-9]+", "-", f"{'mac' if MAC else 'linux'}-{m['cpu']}-{m['cores']}cores".lower()).strip("-")
        if fresh:
            self.all["machines"].pop(key, None)
        self.d = self.all["machines"].setdefault(key, {"machine": m, "runs": {}, "summary": {}})
        self.key = key

    def save(self):
        tmp = RESULTS + ".tmp"
        json.dump(self.all, open(tmp, "w"), indent=1, ensure_ascii=False)
        os.replace(tmp, RESULTS)

    def runs(self, name):
        return self.d["runs"].setdefault(name, [])


def stat_cpu():
    if MAC:
        return None
    v = [int(x) for x in open("/proc/stat").readline().split()[1:]]
    return sum(v[:8]), v[3] + v[4], v[7]


def quiet():
    """Wait until the machine is idle (under 6% busy for two seconds), at most a minute."""
    if MAC:
        time.sleep(4)
        return None
    for _ in range(30):
        a = stat_cpu(); time.sleep(2); b = stat_cpu()
        busy = 100 * (1 - (b[1] - a[1]) / max(1, b[0] - a[0]))
        if busy < 6:
            break
    return round(busy, 1)


def tree(pid):
    """Memory of a process and everything it started, in KiB. Linux: PSS, so shared pages count once. macOS: RSS, so they count more than once."""
    kids, rss = {}, {}
    for line in sh(["ps", "-axo", "pid=,ppid=,rss="]).stdout.splitlines():
        p, pp, r = (int(x) for x in line.split())
        kids.setdefault(pp, []).append(p); rss[p] = r
    todo, total = [pid], 0
    while todo:
        p = todo.pop(); todo += kids.get(p, [])
        if MAC:
            total += rss.get(p, 0)
            continue
        try:
            total += int(re.search(r"Pss:\s+(\d+)", open(f"/proc/{p}/smaps_rollup").read()).group(1))
        except (OSError, AttributeError):
            pass
    return total


def run(cmd, cwd=HERE, env=None, memory=False):
    """One process, timed. With memory=True it runs under /usr/bin/time and its whole process tree is sampled four times a second."""
    e = dict(os.environ, **(env or {}))
    idle = quiet()
    if memory:
        cmd = ["/usr/bin/time", "-l" if MAC else "-v"] + cmd
    a, t = stat_cpu(), time.perf_counter()
    p = subprocess.Popen(cmd, cwd=cwd, env=e, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    peak = [0]
    if memory:
        def watch():
            while p.poll() is None:
                peak[0] = max(peak[0], tree(p.pid)); time.sleep(0.25)
        threading.Thread(target=watch, daemon=True).start()
    out, err = p.communicate()
    wall = time.perf_counter() - t
    b = stat_cpu()
    r = {"wall_s": round(wall, 3), "exit": p.returncode, "busy_before_pct": idle}
    if a:
        r["steal_pct"] = round(100 * (b[2] - a[2]) / max(1, b[0] - a[0]), 2)
    if memory:
        if MAC:
            m = re.search(r"(\d+)\s+maximum resident set size", err); r["max_rss_mib"] = round(int(m.group(1)) / 2**20)
        else:
            m = re.search(r"Maximum resident set size \(kbytes\): (\d+)", err); r["max_rss_mib"] = round(int(m.group(1)) / 1024)
        r["tree_peak_mib"] = round(peak[0] / 1024)
    if p.returncode:
        raise SystemExit(f"FAILED ({p.returncode}): {' '.join(cmd)}\n{(out + err)[-3000:]}")
    return r, out, err


def probe(path):
    v = json.loads(sh(["ffprobe", "-v", "error", "-count_packets", "-show_entries", "stream=codec_type,codec_name,pix_fmt,width,height,r_frame_rate,nb_read_packets:format=size,duration", "-of", "json", path]).stdout)
    s = [x for x in v["streams"] if x["codec_type"] == "video"][0]
    return {"codec": s["codec_name"], "pix_fmt": s["pix_fmt"], "size": f"{s['width']}x{s['height']}", "rate": s["r_frame_rate"], "frames": int(s["nb_read_packets"]),
            "audio": next((x["codec_name"] for x in v["streams"] if x["codec_type"] == "audio"), None), "bytes": int(v["format"]["size"]), "seconds": round(float(v["format"]["duration"]), 3)}


def first_json(text):
    return json.JSONDecoder().raw_decode(text[text.index("{"):])[0]


def mosio(project, out, workers=None, engine=None, extra=(), **kw):
    """engine=None is Mosio's own default (auto). It has to come back as mnext."""
    cmd = ["mosio", "render", project, "-o", out] + (["--workers", str(workers)] if workers else []) + (["--engine", engine] if engine else []) + list(extra)
    r, stdout, stderr = run(cmd, **kw)
    d = first_json(stdout)
    codes = [w["code"] for w in d.get("warnings") or []]
    want = engine or "mnext"
    if not d["ok"] or d["engine"] != want or "W_ENGINE_FALLBACK" in codes + re.findall(r"W_[A-Z_]+", stderr):
        raise SystemExit(f"expected engine {want} and no fallback, got {d['engine']} {codes}: {' '.join(cmd)}")
    x = (d.get("execution") or {}).get("stats") or {}
    r.update(engine=d["engine"], warnings=codes, workers=d.get("workers"), frames_rendered=d["frames_rendered"], frames_reused=d["frames_reused"])
    if x:
        r["parts_s"] = {k: round(x[k + "_ms"] / 1000, 2) for k in ("check", "scenes", "join", "audio") if k + "_ms" in x}
    seg = d.get("segments")
    if seg:
        r["units"] = {(s.get("unit") or s.get("id") or s.get("name") or str(i)): s.get("status") for i, s in enumerate(seg)}
    r["output"] = probe(out)
    return r


def hyper(project, out, workers=None, extra=(), **kw):
    cmd = ["hyperframes", "render", ".", "-o", out, "--quality", "high", "--crf", "18", "--fps", "30"] + (["-w", str(workers)] if workers else []) + list(extra)
    r, stdout, stderr = run(cmd, cwd=project, **kw)
    text = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", stdout + stderr)
    m = re.search(r"(\w+) capture · ([^·]+) · compile ([\d.]+)s.*?audio ([\d.]+)s.*?capture ([\d.]+)s", text)
    if m:
        r["parts_s"] = {"mode": m.group(1), "gpu": m.group(2).strip(), "compile": float(m.group(3)), "audio": float(m.group(4)), "capture": float(m.group(5))}
    seen = sorted({(int(i), int(n)) for i, n in re.findall(r"\(segment (\d+)/(\d+)\)", text)})
    if seen:
        r["segments_drawn"] = [i for i, _ in seen]; r["segments"] = seen[0][1]
    r["log"] = [x.strip()[:240] for x in text.splitlines() if re.search(r"reus|resum|segment|cache", x, re.I)][:12]
    r["output"] = probe(out)
    return r


def clear_caches():
    """What a machine without earlier renders does not have. Set aside, not deleted."""
    home = os.path.expanduser("~")
    spots = [os.path.join(home, ".cache/hyperframes"), os.path.join(home, ".cache/mosio")]
    tmp = os.environ.get("TMPDIR", "/tmp")
    spots += [os.path.join(tmp, f) for f in os.listdir(tmp) if f.startswith("hyperframes-")]
    keep = os.path.join(WORK, "caches-set-aside", str(int(time.time())))
    done = []
    for s in spots:
        if os.path.exists(s):
            os.makedirs(keep, exist_ok=True); shutil.move(s, os.path.join(keep, os.path.basename(s))); done.append(s.replace(home, "~"))
    for root, dirs, _ in os.walk(os.path.join(HERE, "projects")):
        if ".mosio" in dirs:
            shutil.rmtree(os.path.join(root, ".mosio")); dirs.remove(".mosio")
    if not MAC and os.geteuid() == 0:
        os.sync(); open("/proc/sys/vm/drop_caches", "w").write("3"); done.append("file cache of the system")
    return done


def median(v):
    return round(statistics.median(v), 2)


def summary(runs, frames):
    warm = [r["wall_s"] for r in runs if r["kind"] == "warm"]
    cold = [r["wall_s"] for r in runs if r["kind"] == "cold"]
    m = median(warm)
    return {"cold_s": round(cold[0], 2) if cold else None, "median_s": m, "min_s": round(min(warm), 2), "max_s": round(max(warm), 2), "runs": len(warm),
            "fps": round(frames / m, 1), "output_mib": round(runs[-1]["output"]["bytes"] / 2**20, 2)}


def say(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def build(*args):
    r = sh(["node", os.path.join(HERE, "tools/build.mjs"), *args])
    if r.returncode:
        raise SystemExit(r.stderr)
    return json.loads(r.stdout)


class Bench:
    def __init__(self, store):
        self.s, self.d = store, store.d
        os.makedirs(OUT, exist_ok=True); os.makedirs(WORK, exist_ok=True)
        self.best = self.d["summary"].get("tune", {})

    def pair(self, name, a, b, frames, cold=True, warm=WARM):
        """Mosio and Hyperframes in turns: one cold run each (when asked), one unrecorded warm-up when there is no cold run, then the warm runs."""
        A, B = self.s.runs(name + ".mosio"), self.s.runs(name + ".hyperframes")
        for i in range(-1, warm):
            kind = "warm" if i >= 0 else "cold" if cold else "warm-up"
            for who, runs, fn in (("mosio", A, a), ("hyperframes", B, b)):
                if len(runs) > i + 1:
                    continue
                cleared = clear_caches() if kind == "cold" else None
                r = dict(fn(), kind=kind)
                if cleared:
                    r["cleared"] = cleared
                runs.append(r); self.s.save(); say(name, who, kind, f"{r['wall_s']:.2f}s", f"steal {r.get('steal_pct')}%")
        self.d["summary"][name] = {"frames": frames, "mosio": summary(A, frames), "hyperframes": summary(B, frames)}
        self.s.save()

    def M(self, p, o, **kw):
        return lambda: mosio(os.path.join(HERE, p), os.path.join(OUT, o), workers=self.best["mosio"]["workers"], **kw)

    def H(self, p, o, **kw):
        return lambda: hyper(os.path.join(HERE, p), os.path.join(OUT, o), workers=self.best["hyperframes"]["workers"], env=self.best["hyperframes"].get("env"), **kw)

    # ---------- phases ----------
    def setup(self):
        info = build(); build("--hard")
        r = sh(["node", os.path.join(HERE, "tools/example.mjs")])
        if r.returncode:
            raise SystemExit(r.stderr)
        self.d["film"] = {"frames": info["frames"], "seconds": info["seconds"], "scenes": info["scenes"], "audio_clips": info["audio"]}
        doctor = {c["name"]: c["detail"] for c in first_json(sh(["mosio", "doctor"]).stdout)["checks"]}
        browser = os.environ.get("HYPERFRAMES_BROWSER_PATH") or (sh(["hyperframes", "browser", "path"]).stdout.strip().splitlines() or [""])[-1]
        self.d["versions"] = {
            "mosio": first(["mosio", "--version"], r"([\d.]+)"), "hyperframes": first(["hyperframes", "--version"], r"([\d.]+)"), "node": first(["node", "--version"]),
            "mosio_chromium": doctor.get("chrome.version"), "mosio_ffmpeg": (doctor.get("ffmpeg.version") or "").split(" http")[0],
            "hyperframes_browser": (first([browser, "--version"]) if browser else None), "hyperframes_browser_kind": os.path.basename(browser),
            "hyperframes_ffmpeg": first(["ffmpeg", "-version"], r"(ffmpeg version \S+)"), "gsap": "3.15.1"}
        self.d["settings"] = {"mosio": "mosio render PROJECT -o OUT --workers N (engine: auto; mosio.json asks for H.264, CRF 18, preset fast, yuv420p)",
                              "hyperframes": "hyperframes render . -o OUT --quality high --crf 18 --fps 30 -w N"}
        self.s.save(); say("built", info["frames"], "frames;", self.d["versions"])

    def tune(self):
        """The best worker count of each tool, by trying: the film without sound, two runs each, the lower one counts."""
        build("--no-audio", "--out", os.path.join(WORK, "silent"))
        n = min(12, os.cpu_count() + 2)
        counts = [None] + [c for c in (2, 3, 4, 5, 6, 8, 10, 12) if c <= n]
        rows = self.s.runs("tune")
        shell = os.environ.get("HYPERFRAMES_BROWSER_PATH")
        system = shutil.which("google-chrome")
        plans = [("mosio", c, None) for c in counts] + [("hyperframes", c, None) for c in counts]
        if shell and system and "headless-shell" in shell:
            plans.append(("hyperframes", None, {"HYPERFRAMES_BROWSER_PATH": system}))
        for rnd in (1, 2):
            for who, c, env in plans:
                if env and rnd == 2 and min(r["wall_s"] for r in rows if r["env"]) > 1.2 * min(r["wall_s"] for r in rows if r["tool"] == who and not r["env"]):
                    continue  # the other browser was over 20% slower: one run is enough
                if any(r["tool"] == who and r["asked"] == (c or "auto") and r["env"] == env and r["round"] == rnd for r in rows):
                    continue
                p = os.path.join(WORK, "silent", who)
                r = mosio(p, os.path.join(OUT, "tune-mosio.mp4"), c) if who == "mosio" else hyper(p, os.path.join(OUT, "tune-hyperframes.mp4"), c, env=env)
                rows.append(dict(r, tool=who, asked=c or "auto", env=env, round=rnd)); self.s.save()
                say("tune", who, c or "auto", "system Chrome" if env else "", f"{r['wall_s']:.2f}s")
        best = {}
        for who in ("mosio", "hyperframes"):
            table = {}
            for r in rows:
                if r["tool"] == who:
                    k = (r["asked"], json.dumps(r["env"])); table[k] = min(table.get(k, 1e9), r["wall_s"])
            (asked, env), _ = min(table.items(), key=lambda x: x[1])
            best[who] = {"workers": None if asked == "auto" else asked, "env": json.loads(env),
                         "tried": [{"workers": k[0], "browser": "system Chrome" if json.loads(k[1]) else None, "best_of_2_s": round(v, 2)} for k, v in table.items()]}
        self.best = self.d["summary"]["tune"] = best; self.s.save(); say("best", {k: (v["workers"] or "auto", v["env"]) for k, v in best.items()})

    def full(self):
        self.pair("full", self.M("projects/mosio", "film-mosio.mp4"), self.H("projects/hyperframes", "film-hyperframes.mp4"), self.d["film"]["frames"])

    def video(self):
        build("--no-audio", "--out", os.path.join(WORK, "silent"))
        self.pair("video", self.M("work/silent/mosio", "silent-mosio.mp4"), self.H("work/silent/hyperframes", "silent-hyperframes.mp4"), self.d["film"]["frames"], cold=False)

    def engine(self):
        """The third column: the same Mosio project drawn by Chromium, everything rendered (--no-cache)."""
        runs = self.s.runs("chromium.mosio")
        if not runs:
            runs.append(dict(mosio(os.path.join(HERE, "projects/mosio"), os.path.join(OUT, "film-mosio-chromium.mp4"), engine="chromium", extra=["--no-cache"]), kind="single")); self.s.save()
        r = runs[0]
        self.d["summary"]["chromium"] = {"frames": r["frames_rendered"], "wall_s": round(r["wall_s"], 2), "fps": round(r["frames_rendered"] / r["wall_s"], 1), "workers": r["workers"], "output_mib": round(r["output"]["bytes"] / 2**20, 2)}
        self.s.save(); say("chromium", self.d["summary"]["chromium"])

    def edit(self):
        """One word of one line in the middle scene changes. Each run has a word nobody rendered before."""
        base = os.path.join(WORK, "edit"); target = os.path.join(base, "projects")
        cache = self.s.runs("edit.mosio_incremental")
        for name in ("edit.mosio_full", "edit.hyperframes"):
            self.s.runs(name)
        if len(cache) < WARM:
            shutil.rmtree(base, ignore_errors=True); build("--out", target)
            cache.clear()
            r = mosio(os.path.join(target, "mosio"), os.path.join(OUT, "edit-base.mp4"), engine="chromium"); say("edit: first render fills Mosio's cache", f"{r['wall_s']:.2f}s")
            self.d["edit_base"] = {"mosio_chromium_first_s": round(r["wall_s"], 2)}
        for i, word in enumerate(WORDS):
            new = os.path.join(base, "new"); build("--out", new, "--word", word)
            changed = {"mosio": "scenes/03-edit.html", "hyperframes": "compositions/edit.html"}
            for tool, f in changed.items():
                shutil.copyfile(os.path.join(new, tool, f), os.path.join(target, tool, f))
            for name, fn in (("edit.mosio_incremental", lambda: mosio(os.path.join(target, "mosio"), os.path.join(OUT, "edit-mosio-incremental.mp4"), engine="chromium")),
                             ("edit.mosio_full", lambda: mosio(os.path.join(target, "mosio"), os.path.join(OUT, "edit-mosio.mp4"), workers=self.best["mosio"]["workers"])),
                             ("edit.hyperframes", lambda: hyper(os.path.join(target, "hyperframes"), os.path.join(OUT, "edit-hyperframes.mp4"), workers=self.best["hyperframes"]["workers"], env=self.best["hyperframes"].get("env")))):
                runs = self.s.runs(name)
                if len(runs) > i:
                    continue
                runs.append(dict(fn(), kind="warm", word=word)); self.s.save(); say(name, word, f"{runs[-1]['wall_s']:.2f}s", runs[-1].get("units") or "")
        # does Hyperframes have a way to reuse? Its segment store, asked for explicitly: the same film twice, then the film with one word changed
        ex = self.s.runs("edit.hyperframes_segments")
        if len(ex) < 3:
            ex.clear(); build("--out", target)
            env = dict(self.best["hyperframes"].get("env") or {}, HF_SEGMENTED_CAPTURE="true", HF_SEGMENT_FRAMES="300")  # by default the whole film is one segment, which could never be reused after an edit
            for step, word in (("first", None), ("same film again", None), ("one word changed", "revised")):
                if word:
                    build("--out", new, "--word", word); shutil.copyfile(os.path.join(new, "hyperframes/compositions/edit.html"), os.path.join(target, "hyperframes/compositions/edit.html"))
                r = hyper(os.path.join(target, "hyperframes"), os.path.join(OUT, "edit-hyperframes-segments.mp4"), workers=self.best["hyperframes"]["workers"], env=env, extra=["--keep-segments"] + ([] if step == "first" else ["--resume"]))
                ex.append(dict(r, kind="single", step=step)); self.s.save(); say("edit.hyperframes_segments", step, f"{r['wall_s']:.2f}s", r["log"][:3])
        n = self.d["film"]["frames"]
        inc = cache[-1]
        self.d["summary"]["edit"] = {
            "frames": n, "mosio_full": summary(self.s.runs("edit.mosio_full"), n), "mosio_incremental": dict(summary(cache, n), frames_rendered=inc["frames_rendered"], frames_reused=inc["frames_reused"], units=inc.get("units")),
            "hyperframes": summary(self.s.runs("edit.hyperframes"), n), "hyperframes_segments": [{"step": r["step"], "wall_s": round(r["wall_s"], 2), "segments": r.get("segments"), "segments_drawn": r.get("segments_drawn")} for r in ex]}
        self.s.save()

    def scenes(self):
        for sc in FILM["scenes"]:
            d = os.path.join(WORK, "scenes", sc["id"]); build("--scene", sc["id"], "--out", d)
            self.pair("scene." + sc["id"], self.M(os.path.relpath(d, HERE) + "/mosio", f"scene-{sc['id']}-mosio.mp4"), self.H(os.path.relpath(d, HERE) + "/hyperframes", f"scene-{sc['id']}-hyperframes.mp4"), sc["frames"], cold=False)

    def example(self):
        raw = self.s.runs("example.imported")
        if not raw:
            raw.append(dict(mosio(os.path.join(HERE, "projects/example/imported"), os.path.join(OUT, "example-imported.mp4")), kind="single")); self.s.save()
        self.pair("example", self.M("projects/example/mosio", "example-mosio.mp4"), self.H("projects/example/hyperframes", "example-hyperframes.mp4"), 600)

    def hard(self):
        self.pair("hard", self.M("projects/hard/mosio", "hard-mosio.mp4"), self.H("projects/hard/hyperframes", "hard-hyperframes.mp4"), 150)

    def memory(self):
        out = self.d["summary"].setdefault("memory", {})
        for name, p, q in (("full", "projects/mosio", "projects/hyperframes"), ("hard", "projects/hard/mosio", "projects/hard/hyperframes"), ("example", "projects/example/mosio", "projects/example/hyperframes")):
            for who, fn in (("mosio", self.M(p, "memory.mp4", memory=True)), ("hyperframes", self.H(q, "memory.mp4", memory=True))):
                runs = self.s.runs(f"memory.{name}.{who}")
                if not runs:
                    runs.append(dict(fn(), kind="memory")); self.s.save()
                out.setdefault(name, {})[who] = {"largest_process_mib": runs[0]["max_rss_mib"], "all_processes_mib": runs[0]["tree_peak_mib"]}
                say("memory", name, who, out[name][who])
        self.s.save()

    def ssim(self):
        """Both videos, frame by frame. Transitions are counted apart from the scenes."""
        def frames(a, b):
            r = sh(["ffmpeg", "-hide_banner", "-i", os.path.join(OUT, a), "-i", os.path.join(OUT, b), "-lavfi", "[0:v]setpts=N/30/TB[x];[1:v]setpts=N/30/TB[y];[x][y]ssim=stats_file=-", "-f", "null", "-"])
            return [float(m) for m in re.findall(r"All:([\d.]+)", r.stdout)]
        def cut(v, parts):
            return [{"part": n, "frames": [s, e - 1], "mean": round(sum(v[s:e]) / (e - s), 4), "min": round(min(v[s:e]), 4), "min_at": s + v[s:e].index(min(v[s:e]))} for n, s, e in parts]
        T, sc = FILM["transition_frames"], self.d["film"]["scenes"]
        parts = []
        for i, s in enumerate(sc):
            a, b = s["start"] + (T if i else 0), s["start"] + s["frames"] - (T if i < len(sc) - 1 else 0)
            parts.append((s["id"], a, b))
            if i < len(sc) - 1:
                parts.append((f"{s['id']} to {sc[i + 1]['id']}", b, b + T))
        res = {}
        ex_parts = [("scene-1", 0, 45), ("scene-2-4", 45, 420), ("scene-5", 420, 600)]
        for name, a, b, p in (("film", "film-mosio.mp4", "film-hyperframes.mp4", parts), ("film, Mosio with Chromium", "film-mosio-chromium.mp4", "film-hyperframes.mp4", parts),
                              ("example", "example-mosio.mp4", "example-hyperframes.mp4", ex_parts), ("example as imported", "example-imported.mp4", "example-hyperframes.mp4", ex_parts),
                              ("hard case", "hard-mosio.mp4", "hard-hyperframes.mp4", [("hard", 0, 150)])):
            if not all(os.path.exists(os.path.join(OUT, x)) for x in (a, b)):
                continue
            v = frames(a, b)
            res[name] = {"frames": len(v), "mean": round(sum(v) / len(v), 4), "min": round(min(v), 4), "min_at": v.index(min(v)), "parts": cut(v, p)}
            say("ssim", name, res[name]["mean"], "min", res[name]["min"], "at", res[name]["min_at"])
        self.d["summary"]["ssim"] = res; self.s.save()
        # three moments of every scene, side by side: Mosio left, Hyperframes right
        side = os.path.join(HERE, "report", "side-by-side"); os.makedirs(side, exist_ok=True)
        for s in sc:
            at = [s["start"] + round(s["frames"] * f) for f in (0.25, 0.5, 0.8)]
            pick = "select='" + "+".join(f"eq(n,{n})" for n in at) + "',scale=960:-2,tile=1x3:padding=12:color=white"
            sh(["ffmpeg", "-v", "error", "-y", "-i", os.path.join(OUT, "film-mosio.mp4"), "-i", os.path.join(OUT, "film-hyperframes.mp4"), "-filter_complex", f"[0:v]{pick}[a];[1:v]{pick},pad=iw+12:ih:12:0:white[b];[a][b]hstack", "-frames:v", "1", "-q:v", "3", os.path.join(side, f"{s['id']}.jpg")])
        # how much of the film stands still: frames whose picture is the same as the one before
        r = sh(["ffmpeg", "-v", "error", "-i", os.path.join(OUT, "film-mosio.mp4"), "-vf", "tblend=all_mode=difference,signalstats,metadata=print:file=-", "-f", "null", "-"])
        ymax = [float(x) for x in re.findall(r"signalstats\.YMAX=([\d.]+)", r.stdout)]
        still = [i + 1 for i, y in enumerate(ymax) if y <= 2]
        self.d["summary"]["still_frames"] = {"film": len(still), "of": self.d["film"]["frames"], "by_scene": {s["id"]: sum(1 for n in still if s["start"] <= n < s["start"] + s["frames"]) for s in sc},
                                             "rule": "no pixel's brightness differs from the frame before by more than 2 of 255, in Mosio's output"}
        self.s.save(); say("still frames", self.d["summary"]["still_frames"])


def main():
    args = sys.argv[1:]
    fresh = "--fresh" in args
    want = [a for a in args if not a.startswith("-")] or PHASES
    bad = [w for w in want if w not in PHASES]
    if bad:
        raise SystemExit(f"unknown phase {bad}; phases: {' '.join(PHASES)}")
    s = Store(fresh); b = Bench(s)
    for prefix in (a[8:] for a in args if a.startswith("--again=")):  # measure these runs again; the earlier pass stays in results.json, under "earlier"
        old = {k: s.d["runs"].pop(k) for k in list(s.d["runs"]) if k.startswith(prefix)}
        s.d.setdefault("earlier", []).append({"runs": old, "summary": {k: v for k, v in s.d["summary"].items() if k.startswith(prefix)}})
    s.save(); say(s.key)
    for p in PHASES:
        if p in want:
            say("==", p); getattr(b, p)()
    say("done:", os.path.relpath(RESULTS, HERE))


if __name__ == "__main__":
    main()
