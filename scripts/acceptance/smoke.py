#!/usr/bin/env python3
"""Smoke test: load every fixture scene in the pinned chrome-headless-shell and save one still.

This is NOT the Mosio renderer (that is the Rust CDP driver). It only proves the fixtures are
well-formed against the pinned browser: each scene loads from a local origin with all other network
denied, a minimal stand-in for `window.__mosio` seeks it to one frame, and a screenshot is written.
Console errors are collected so fault fixtures can be eyeballed. Timing here is meaningless.

usage: smoke.py <chrome> <mosio_home> <fixtures_dir> <out_dir> [--no-sandbox]
"""
import http.server, json, os, re, subprocess, sys, threading, urllib.parse
from pathlib import Path

chrome, home, fixtures, out = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]), Path(sys.argv[4])
extra = ["--no-sandbox"] if "--no-sandbox" in sys.argv else []
out.mkdir(parents=True, exist_ok=True)

# Stand-in runtime: seeks GSAP timelines, onSeek callbacks and document.getAnimations() to frame ?f=N.
STUB = r"""
(() => {
  const q = new URLSearchParams(location.search), fps = +(q.get('fps') || 30), frame = +(q.get('f') || 0), t = frame / fps;
  let s = 7 >>> 0; const rnd = () => { s = (s + 0x6D2B79F5) >>> 0; let x = s; x = Math.imul(x ^ x >>> 15, x | 1); x ^= x + Math.imul(x ^ x >>> 7, x | 61); return ((x ^ x >>> 14) >>> 0) / 4294967296; };
  Math.random = rnd;
  const tls = [], cbs = [];
  window.__mosio = { fps, frame, time: t, random: rnd,
    timeline(tl) { tls.push(tl); tl.pause(); tl.totalTime(t); },
    onSeek(fn) { cbs.push(fn); fn(t, frame); },
    delayFrame(label) { return { done() {} }; } };
  addEventListener('load', () => {
    for (const a of document.getAnimations()) { try { a.pause(); a.currentTime = t * 1000; } catch (e) {} }
    tls.forEach(tl => tl.totalTime(t)); cbs.forEach(fn => fn(t, frame));
  });
})();
"""

# Codec probe: can the pinned browser decode the H.264 and VP9 clips?
PROBE = """<!doctype html><body><script>
const r = {}; let n = 0;
for (const [k, src, type] of [['vp9','/assets/video/demo.webm','video/webm; codecs="vp9"'],['h264','/assets/video/demo-h264.mp4','video/mp4; codecs="avc1.640028"']]) {
  const v = document.createElement('video'); r[k] = { canPlayType: v.canPlayType(type) };
  v.muted = true; v.src = src; v.onloadeddata = () => { r[k].decoded = v.videoWidth + 'x' + v.videoHeight; done(); };
  v.onerror = () => { r[k].error = v.error && v.error.code; done(); };
}
function done() { if (++n === 2) document.body.setAttribute('data-result', JSON.stringify(r)); }
</script></body>"""

class Handler(http.server.SimpleHTTPRequestHandler):
    root: Path = fixtures
    def log_message(self, *a): pass
    def translate_path(self, path):
        p = urllib.parse.urlparse(path).path
        if p.startswith("/_lib/"):
            return str(home / "lib" / p[len("/_lib/"):])
        return str(self.root / p.lstrip("/"))
    def do_GET(self):
        p = urllib.parse.urlparse(self.path).path
        if p in ("/_m0/stub.js", "/_m0/codec_probe.html"):
            b = (STUB if p.endswith(".js") else PROBE).encode(); self.send_response(200)
            self.send_header("Content-Type", "text/javascript" if p.endswith(".js") else "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b); return
        if p.endswith(".html"):
            f = Path(self.translate_path(self.path))
            if f.is_file():
                html = f.read_text()
                html = html.replace("<head>", '<head><script src="/_m0/stub.js"></script>', 1)
                b = html.encode(); self.send_response(200); self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b); return
        return super().do_GET()

def serve(root):
    h = type("H", (Handler,), {"root": root})
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), h)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv

def shot(url, w, h, png, budget=3000):
    args = [chrome, "--headless", "--disable-gpu", "--hide-scrollbars", "--force-color-profile=srgb", "--mute-audio",
            "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1", "--enable-logging=stderr", "--v=0",
            f"--window-size={w},{h}", f"--virtual-time-budget={budget}", f"--screenshot={png}", *extra, url]
    r = subprocess.run(args, capture_output=True, text=True, timeout=120)
    console = [l for l in r.stderr.splitlines() if "CONSOLE" in l or "Uncaught" in l or "Failed to load" in l]
    return r.returncode, console, r.stderr

results = []
projects = sorted({p.parent for p in fixtures.rglob("mosio.json")})
for proj in projects:
    m = json.loads((proj / "mosio.json").read_text())
    srv = serve(proj)
    port = srv.server_address[1]
    for sc in m["scenes"]:
        f = min(60, sc["frames"] - 1)
        name = f"{m['name']}__{sc['id']}__f{f}.png"
        url = f"http://127.0.0.1:{port}/{sc['src']}?f={f}&fps={m['fps']}"
        rc, console, err = shot(url, m["width"], m["height"], str(out / name))
        ok = rc == 0 and (out / name).is_file() and (out / name).stat().st_size > 0
        results.append({"project": m["name"], "scene": sc["id"], "frame": f, "png": name if ok else None, "exit": rc,
                        "console": console[:8], "error": None if ok else err.strip().splitlines()[-3:]})
        print(("OK  " if ok else "FAIL"), m["name"], sc["id"], f"console={len(console)}", flush=True)
    srv.shutdown()

srv = serve(fixtures / "w3-promo")
r = subprocess.run([chrome, "--headless", "--disable-gpu", "--virtual-time-budget=8000", "--dump-dom", *extra,
                    f"http://127.0.0.1:{srv.server_address[1]}/_m0/codec_probe.html"], capture_output=True, text=True, timeout=120)
srv.shutdown()
mm = re.search(r'data-result="([^"]*)"', r.stdout)
codec = json.loads(mm.group(1).replace("&quot;", '"')) if mm else {"error": "no result", "stderr": r.stderr[-400:]}

summary = {"chrome": chrome, "sandbox_flag": extra, "scenes": len(results), "ok": sum(1 for x in results if x["png"]),
           "codec_probe": codec, "results": results}
(out / "smoke.json").write_text(json.dumps(summary, indent=2))
print(json.dumps({k: v for k, v in summary.items() if k != "results"}, indent=2))
sys.exit(0 if summary["ok"] == summary["scenes"] else 1)
