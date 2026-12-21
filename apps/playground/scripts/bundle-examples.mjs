#!/usr/bin/env node
// Bundles the playground's examples and the pinned libraries into src/generated/ (gitignored), at build time.
//
//   examples.json  every example project as { files: { path: text } } plus its gallery metadata
//                  - showcase/product-launch (the whole project)
//                  - small examples cut from primitives/ (text-kinetic, caption-bounce-in, iris, count-up)
//                  - showcase/speaker-qris is listed as a CLI-only card (Blender render + Three.js + a .glb that is not in the repo)
//   libs.json      { libs: { "gsap@3.15.1": source }, fonts: { "assets/fonts/X.otf": data-URL } }
//
// Network: only at BUILD time and only for GSAP, exactly as the toolchain pin says (toolchain.lock.json: tarball URL,
// tarball sha256 and file sha256, both verified). Nothing is fetched at runtime. Offline or air-gapped builds point
// MOSIO_GSAP_FILE at a copy of package/dist/gsap.min.js (its sha256 is verified the same way).
//
// Fonts: Inter is not stored in the repo (see scripts/showcase-launch.sh). By default no font is embedded and the scenes
// fall back to the browser's sans-serif (the preview says so). Set MOSIO_FONT_DIR to a folder with Inter-Regular.otf,
// Inter-Bold.otf and Inter-ExtraBold.otf to embed them as data URLs (Inter is OFL-1.1).
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const APP = path.resolve(HERE, "..");
const ROOT = path.resolve(APP, "../..");
const OUT = path.join(APP, "src", "generated");
const CACHE = path.join(APP, ".cache");
const sha256 = (b) => createHash("sha256").update(b).digest("hex");
const read = (p) => fs.readFileSync(p, "utf8");
const die = (m) => { console.error(`[playground] ${m}`); process.exit(1); };

// ---------- GSAP (pinned) ----------
const lock = JSON.parse(read(path.join(ROOT, "toolchain.lock.json")));
const G = lock.libraries.gsap;
const GSAP_ID = `gsap@${G.version}`;

function gsapSource() {
  const check = (buf, from) => {
    if (sha256(buf) !== G.file_sha256) die(`${from}: sha256 does not match the pin in toolchain.lock.json (expected ${G.file_sha256})`);
    return buf.toString("utf8");
  };
  if (process.env.MOSIO_GSAP_FILE) return check(fs.readFileSync(process.env.MOSIO_GSAP_FILE), "MOSIO_GSAP_FILE");
  const cached = path.join(CACHE, `gsap-${G.version}.min.js`);
  if (fs.existsSync(cached)) return check(fs.readFileSync(cached), cached);
  return fetchGsap(cached);
}

function fetchGsap(cached) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "mosio-gsap-"));
  try {
    const tgz = path.join(tmp, "gsap.tgz");
    // build-time download of the pinned tarball; curl keeps this script dependency-free
    execFileSync("curl", ["-fsSL", "--retry", "3", "-o", tgz, G.tarball], { stdio: ["ignore", "inherit", "inherit"] });
    if (sha256(fs.readFileSync(tgz)) !== G.tarball_sha256) die(`downloaded GSAP tarball does not match the pin (expected ${G.tarball_sha256})`);
    const js = execFileSync("tar", ["-xzOf", tgz, G.file_in_tarball], { maxBuffer: 64 << 20 });
    if (sha256(js) !== G.file_sha256) die("extracted gsap.min.js does not match the pin");
    fs.mkdirSync(CACHE, { recursive: true });
    fs.writeFileSync(cached, js);
    return js.toString("utf8");
  } catch (e) {
    die(`could not get ${GSAP_ID}: ${e.message}\n  Offline? Set MOSIO_GSAP_FILE=/path/to/gsap.min.js (sha256 ${G.file_sha256}).`);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

// ---------- fonts (optional) ----------
const FONT_FILES = ["Inter-Regular.otf", "Inter-Bold.otf", "Inter-ExtraBold.otf"];
function fonts() {
  const dir = process.env.MOSIO_FONT_DIR;
  if (!dir) return {};
  if (!FONT_FILES.every((f) => fs.existsSync(path.join(dir, f)))) die(`MOSIO_FONT_DIR=${dir} must contain ${FONT_FILES.join(", ")}`);
  return Object.fromEntries(FONT_FILES.map((f) => [`assets/fonts/${f}`, `data:font/otf;base64,${fs.readFileSync(path.join(dir, f)).toString("base64")}`]));
}

// ---------- examples ----------
const TEXT = /\.(html|css|js|json|md|txt)$/;
function walk(dir, base = dir, out = {}) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, base, out);
    else if (TEXT.test(e.name)) out[path.relative(base, p).split(path.sep).join("/")] = read(p);
  }
  return out;
}
function totalFrames(m) {
  const sum = m.scenes.reduce((a, s) => a + s.frames, 0);
  return sum - (m.transitions ?? []).reduce((a, t) => a + t.frames, 0);
}
const REPO = "https://github.com/usemosio/mosio";

const examples = [];

// the showcase project, as it is in the repo (only the audio list is dropped: the browser preview has no audio yet)
{
  const dir = path.join(ROOT, "showcase", "product-launch");
  const files = walk(dir);
  const m = JSON.parse(files["mosio.json"]);
  examples.push({
    id: "product-launch",
    title: "Product launch",
    description: "A 24-second motion-graphics launch video for a fictional notes app: title, UI walkthrough, a stat, a chart, trust logos and a call to action. Six scenes with crossfades, built from the motion primitives.",
    kind: "showcase",
    tags: ["showcase", "6 scenes", "1920x1080"],
    source: "showcase/product-launch",
    width: m.width, height: m.height, fps: m.fps, frames: totalFrames(m), poster: 60,
    cli: [`git clone ${REPO}`, "cd mosio", "mosio check showcase/product-launch"],
    files,
    previewable: true,
  });
}

// CLI-only: needs a Blender render, Three.js and a .glb that are not in the repo, so the browser cannot play it
{
  const m = JSON.parse(read(path.join(ROOT, "showcase", "speaker-qris", "mosio.json")));
  examples.push({
    id: "speaker-qris",
    title: "Speaker QRIS teardown",
    description: m.description,
    kind: "showcase",
    tags: ["showcase", "5 scenes", "CLI only"],
    source: "showcase/speaker-qris",
    width: m.width, height: m.height, fps: m.fps, frames: totalFrames(m), poster: 0,
    cli: [`git clone ${REPO}`, "cd mosio", "mosio render showcase/speaker-qris"],
    files: {},
    previewable: false,
    note: "Not playable in the browser: it needs a Blender (EEVEE) render, Three.js with WebGL and a .glb model that are not part of the web build. Render it with the CLI.",
  });
}

// small examples cut from primitives/ (core + the one primitive, tokens, the primitive's own CSS)
const prim = await import(pathToFileURL(path.join(ROOT, "scripts", "prim.mjs")).href);
const PRIMS = [
  { id: "text-kinetic", title: "Kinetic text", tag: "text" },
  { id: "caption-bounce-in", title: "Caption, word by word", tag: "caption" },
  { id: "iris", title: "Iris transition", tag: "transition" },
  { id: "count-up", title: "Count-up number", tag: "motion" },
];
for (const { id, title, tag } of PRIMS) {
  const dir = path.join(ROOT, "primitives", id);
  const pm = JSON.parse(read(path.join(dir, "primitive.json")));
  const frames = pm.golden.scene_frames;
  const extraCss = path.join(dir, "prim.css");
  const css = read(path.join(ROOT, "primitives", "shared", "prim.css")).trimEnd() + (fs.existsSync(extraCss) ? `\n${read(extraCss).trimEnd()}\n` : "\n");
  const manifest = {
    mosio: 1,
    name: `primitive-${id}`,
    description: pm.summary,
    width: 1920, height: 1080, fps: 30, seed: 1,
    background: "#0b1020",
    libraries: [GSAP_ID],
    shared: ["shared/tokens.css", "shared/prim.css", "shared/mosio-prims.js"],
    assets: FONT_FILES.map((f) => `assets/fonts/${f}`),
    scenes: [{ id, src: `scenes/${id}.html`, frames }],
    transitions: [],
    audio: [],
  };
  const files = {
    "mosio.json": JSON.stringify(manifest, null, 2) + "\n",
    [`scenes/${id}.html`]: read(path.join(dir, "scene.html")),
    "shared/tokens.css": read(path.join(ROOT, "primitives", "shared", "tokens.css")),
    "shared/prim.css": css,
    "shared/mosio-prims.js": prim.bundle([id]),
  };
  examples.push({
    id,
    title,
    description: pm.summary,
    kind: "primitive",
    tags: ["primitive", tag, `${(frames / 30).toFixed(1)} s`],
    source: `primitives/${id}`,
    width: 1920, height: 1080, fps: 30, frames, poster: pm.golden.frames[1] ?? 0,
    cli: ["mosio init my-video", `node scripts/prim.mjs install my-video ${id}`, `# then copy primitives/${id}/scene.html to my-video/scenes/ and list it in mosio.json`],
    files,
    previewable: true,
  });
}

fs.mkdirSync(OUT, { recursive: true });
const fontData = fonts();
fs.writeFileSync(path.join(OUT, "examples.json"), JSON.stringify(examples));
fs.writeFileSync(path.join(OUT, "libs.json"), JSON.stringify({ libs: { [GSAP_ID]: gsapSource() }, fonts: fontData, fontsEmbedded: Object.keys(fontData).length > 0 }));
console.log(`[playground] ${examples.length} examples, ${GSAP_ID}, fonts ${Object.keys(fontData).length ? "embedded" : "not embedded (sans-serif fallback)"} -> ${path.relative(ROOT, OUT)}`);
