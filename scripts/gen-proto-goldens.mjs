#!/usr/bin/env node
// Golden generator for crates/mosio/src/studio_host/proto.rs: runs the TypeScript protocol functions (packages/protocol,
// apps/studio/src/state) on real and hand-made inputs and writes the results to
// crates/mosio/src/studio_host/testdata/proto/*.json. It also writes proto/methods.rs (the method registry).
//
//   node scripts/gen-proto-goldens.mjs        (Node >= 22.12 strips the TypeScript types itself; needs `zod` installed)
//
// Every golden file is a list of `{ fn, args, out }` or `{ fn, args, err }`; `args` are JSON values.
import { readFileSync, writeFileSync, mkdirSync, readdirSync, statSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const P = (f) => join(root, "packages/protocol/src", f);
const derive = await import(P("derive.ts"));
const errors = await import(P("errors.ts"));
const schema = await import(P("schema.ts"));
const files = await import(P("files.ts"));
const videos = await import(P("videos.ts"));
const focus = await import(P("focus.ts"));
const agent = await import(P("agent.ts"));
const envelope = await import(P("envelope.ts"));
const merge = await import(join(root, "apps/studio/src/state/merge.ts"));
const hostApi = await import(join(root, "apps/studio/src/state/host-api.ts"));

const out = join(root, "crates/mosio/src/studio_host/testdata/proto");
mkdirSync(out, { recursive: true });
const rt = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
const MosioError = errors.MosioError;

/** run `f` on `args` (JSON-cloned first, like a value that came off the wire) */
function run(fn, args, f) {
  const a = rt(args);
  try {
    const o = f(...rt(a));
    return { fn, args: a, out: o === undefined ? null : rt(o) };
  } catch (e) {
    return { fn, args: a, err: String(e && e.message !== undefined ? e.message : e) };
  }
}
const save = (name, cases) => writeFileSync(join(out, name + ".json"), JSON.stringify(cases, null, 1) + "\n");

// ---------------------------------------------------------------- derive
const fixtures = [];
(function walk(dir, depth) {
  for (const n of readdirSync(dir).sort()) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) {
      if (depth < 3 && n !== "node_modules") walk(p, depth + 1);
    } else if (n === "mosio.json") fixtures.push(p);
  }
})(join(root, "fixtures"), 0);

const manifests = fixtures.map((p) => JSON.parse(readFileSync(p, "utf8")));
const handMade = [
  { mosio: 1, name: "ntsc", width: 1920, height: 1080, fps: "30000/1001", scenes: [{ id: "a", src: "scenes/a.html", frames: 90 }, { id: "b", src: "scenes/b.html", frames: 60 }], transitions: [{ from: "a", to: "b", kind: "crossfade", frames: 15 }], audio: [{ id: "m", src: "assets/m.wav", start_frame: 10, gain_db: -6 }, { id: "n", src: "assets/n.mp3" }], assets: ["assets/logo.png", { path: "assets/clip.mp4", role: "footage", sha256: "ab" }, { path: "assets/f.woff2" }], shared: ["shared/x.css", "shared/y.js"], libraries: ["gsap"], background: "#112233", seed: 42, description: "d" },
  { mosio: 1, name: "objfps", width: 100, height: 50, fps: { num: 60, den: 2 }, scenes: [{ id: "s1", src: "scenes/s1.html", frames: 30 }] },
  { mosio: 0, name: "tracks", width: 640, height: 360, fps: 24, scenes: [{ id: "a", src: "scenes/a.html", frames: 24 }], tracks: [{ id: "v1", clips: [{ start: 0, frames: 100 }, { start: 90, frames: 50 }] }, { id: "v2", clips: [] }] },
  { mosio: 0, name: "meta", width: 640, height: 360, fps: 24, scenes: [{ id: "a", src: "scenes/a.html", frames: 24 }, { id: "b", src: "scenes/b.html", frames: 24 }, { id: "c", src: "scenes/c.html", frames: 24 }, { id: "d", src: "scenes/d.html", frames: 24 }, { id: "e", src: "scenes/e.html", frames: 24 }],
    transitions: [{ from: "a", to: "b", kind: "wipe-left", frames: 6 }, { from: "b", to: "c", kind: "push-left", frames: 30 }],
    extensions: { "mosio.scenes": { scenes: { a: { title: "Intro", role: "intro" }, b: { title: " padded ", role: "Bad Role" }, c: { title: "", role: "x" }, d: { title: "tab\there", role: 5 }, e: { title: "é".repeat(80), role: "a".repeat(32) } } } } },
  { mosio: 0, name: "meta2", width: 2, height: 2, fps: 1, scenes: [{ id: "a", src: "a", frames: 1 }, { id: "b", src: "b", frames: 1 }], extensions: { "mosio.scenes": { scenes: { a: { title: "x".repeat(81) }, b: { role: "a".repeat(33), title: "ok" } } } } },
  { mosio: 0, name: "empty", width: 2, height: 2, fps: 30, scenes: [] },
  // overlapping transitions longer than scenes: total clamps at 0
  { mosio: 0, name: "neg", width: 2, height: 2, fps: 30, scenes: [{ id: "a", src: "a", frames: 10 }, { id: "b", src: "b", frames: 10 }], transitions: [{ from: "a", to: "b", kind: "crossfade", frames: 30 }] },
];
const badFps = [0, 29.97, "abc", "30/0", "/", "30/", -5, { num: 0, den: 1 }, "60/2", "1e3", " 24 ", "24/ 1", { num: 30.5, den: 1 }];

const normCases = [];
for (const m of [...manifests, ...handMade]) normCases.push(run("normalizeManifest", [m], derive.normalizeManifest));
for (const f of badFps) normCases.push(run("normalizeManifest", [{ mosio: 1, name: "x", width: 2, height: 2, fps: f, scenes: [] }], derive.normalizeManifest));
normCases.push(run("normalizeManifest", [{ mosio: 1, name: "x", width: 2, height: 2, scenes: [] }], derive.normalizeManifest));
for (const a of ["a.png", { path: "b.mp4" }, { path: "c", role: "x" }]) normCases.push(run("assetPath", [a], derive.assetPath));
for (const p of ["a.PNG", "x.mp4", "noext", "dir.d/file", "a.woff2", "a.MJS", "a.unknown", "", ".json", "a.b.csv"]) normCases.push(run("assetKind", [p], derive.assetKind));
for (const v of [{ fps: 30 }, { fps: { num: 30000, den: 1001 } }, { fps: { num: "30", den: "2" } }]) normCases.push(run("videoRate", [v], videos.videoRate));
save("normalize", normCases);

const snapCases = [];
const snapOpts = [
  { projectId: "/p/one", revisionId: "abc123", dirty: false, seq: 7, assetUrlSuffix: ".png" },
  { projectId: "/p/two", revisionId: null },
];
const buildOpts = (o) => ({ projectId: o.projectId, revisionId: o.revisionId, ...(o.dirty !== undefined ? { dirty: o.dirty } : {}), ...(o.seq !== undefined ? { seq: o.seq } : {}), ...(o.assetUrlSuffix ? { assetUrl: (p) => (p.endsWith(o.assetUrlSuffix) ? "http://h/" + p : undefined) } : {}) });
const snapOf = (m, o) => derive.snapshotFromManifest(derive.normalizeManifest(m), buildOpts(o));
for (const m of [...manifests, ...handMade]) {
  let norm;
  try { norm = rt(derive.normalizeManifest(m)); } catch { continue; }
  for (const o of snapOpts) {
    const c = run("snapshotFromManifest", [norm, o], (n, oo) => derive.snapshotFromManifest(n, buildOpts(oo)));
    snapCases.push(c);
    if (c.out) snapCases.push(run("deriveTimeline", [c.out], derive.deriveTimeline));
  }
}
save("snapshot", snapCases);

const log = [
  { id: "r1", parent: null, message: "init", created_unix: 100 },
  { id: "r2", parent: "r1", message: "edit", created_unix: 200, author: { kind: "human", id: "studio" }, prompt: ["make it red", "bigger"], model: "m-1", take: "main" },
  { id: "r3", parent: "r2", message: "agent", created_unix: 300, author: { kind: "agent", id: "claude" }, prompt: [], model: "", take: "" },
  { id: "r4", parent: "r3", message: "sys", created_unix: 400, author: { kind: "system", id: "cli" } },
  { id: "r5", parent: "r4", message: "odd", created_unix: 500, author: { kind: "robot", id: "x" } },
  { id: "r6", parent: "r5", message: "null author", created_unix: 600, author: null },
  { id: "r2", parent: "r4", message: "retried", created_unix: 999 },
  { id: "r7", message: "no parent", created_unix: 700, author: { kind: "human" } },
];
save("revisions", [
  run("revisionsFromCoreLog", [log, "r5"], derive.revisionsFromCoreLog),
  run("revisionsFromCoreLog", [log, null], derive.revisionsFromCoreLog),
  run("revisionsFromCoreLog", [log, "nope"], derive.revisionsFromCoreLog),
  run("revisionsFromCoreLog", [[], null], derive.revisionsFromCoreLog),
]);

const base = rt(snapOf(handMade[3], snapOpts[0]));
const diffOf = (fl) => ({ from: "r1", to: "r2", changes: fl.map((f, i) => ({ file: f, kind: i % 2 ? "bytes_changed" : "element_changed", id: "x/y" })) });
const cs = (d, b, r) => run("changeSetFromCoreDiff", r ? [d, b, r] : [d, b], derive.changeSetFromCoreDiff);
save("changeset", [
  cs(diffOf(["scenes/a.html"]), base),
  cs(diffOf(["scenes/e.html", "scenes/a.html", "scenes/b.html"]), base),
  cs(diffOf(["scenes/d.html", "scenes/e.html"]), base),
  cs(diffOf(["mosio.json"]), base),
  cs(diffOf(["review/notes.json", "review/n1.png"]), base),
  cs(diffOf(["shared/x.css", "scenes/c.html"]), base),
  cs(diffOf(["shared/x.css"]), base, { a: ["/shared/x.css"], c: ["shared/x.css", "other"] }),
  cs(diffOf(["shared/x.css", "shared/z.css", "scenes/b.html"]), base, { a: ["shared/x.css"], c: ["shared/x.css"] }),
  cs(diffOf([]), base),
  cs(diffOf(["scenes/a.html"]), rt(snapOf(handMade[0], snapOpts[1]))),
]);

const findings = [
  { code: "E_X", severity: "error", detail: "d", fix: "f", scene: "a", id: "a/t", frame: 3, evidence_image: "e.png", source: "s" },
  { message: "only message" },
  { code: "W_Y", severity: "bogus", message: "m", detail: "" },
  { code: 5, severity: "info", frame: "3", fix: "", scene: "" },
  {},
  { code: "E_Z", severity: "warning", detail: "dd", message: "mm", frame: 0 },
];
const fcases = findings.map((f) => run("findingFromCore", [f], derive.findingFromCore));
const boxes = [
  { id: "a/b", rect: [1, 2, 3, 4], visible: true, text: "hi", text_overflow: true },
  { id: "a/b", rect: [1.5, 2, 3, 4], visible: false },
  { id: "a/b", rect: { x: 1, y: 2, width: 3, height: 4 } },
  { id: "a/b", rect: { left: 1, top: 2, w: 3, h: 4 }, text: 5, text_overflow: "x" },
  { id: "a/b", rect: { x: 1, y: 2, width: 3 } },
  { id: "a/b", rect: [1, 2, 3] },
  { id: 7, rect: "nope" },
  { rect: null },
  { id: "z" },
  { id: "z", rect: { x: "1", y: 2, width: 3, height: 4 } },
  { id: "z", rect: [1, 2, 3, "4"] },
];
for (const b of boxes) fcases.push(run("boxFromCore", [b], derive.boxFromCore));
save("findings", fcases);

// ---------------------------------------------------------------- errors
const ec = [];
const mk = (code, message, opts) => run("MosioError.toJSON", [code, message, opts ?? null], (c, m, o) => new MosioError(c, m, o ?? {}).toJSON());
ec.push(mk("E_BAD", "boom"), mk("E_BUSY", "busy", { retryable: true, fix: "wait", details: { a: 1 } }), mk("E_TIMEOUT", "no flag"), mk("W_X", "E_NESTED: keep"), mk("E_X", "", { details: {} }));
for (const d of [{ code: "E_TIMEOUT", message: "t" }, { code: "E_BUSY", message: "b", retryable: false }, { code: "E_X", message: "x", fix: "f", details: { k: [1] }, retryable: true }, { code: "E_TRANSPORT", message: "x", retryable: true }, { code: "E_OTHER", message: "x" }]) ec.push(run("MosioError.from(object)", [d], (v) => errors.MosioError.from(v).toJSON()));
for (const s of ["E_CORE: it failed", "W_X: multi\nline", "plain failure", "E_lower: x", "E_X:no space", "E_X:  two spaces", ""]) ec.push(run("MosioError.from(message)", [s], (v) => errors.MosioError.from(new Error(v)).toJSON()));
for (const c of ["E_TIMEOUT", "E_TRANSPORT", "E_RENDERER_CRASHED", "E_TARGET_CLOSED", "E_BROWSER_CRASHED", "E_BUSY", "E_CORE", "e_busy"]) ec.push(run("isRetryable", [c], (x) => schema.RETRYABLE_CODES.has(x)));
ec.push(run("protocolVersion", [], () => ({ v: schema.PROTOCOL_VERSION, min: schema.PROTOCOL_MIN_VERSION })));
for (const [c, s] of [[{ min: 2, max: 2 }, { min: 2, max: 3 }], [{ min: 3, max: 4 }, { min: 2, max: 2 }], [{ min: 1, max: 9 }, { min: 2, max: 2 }], [{ min: 1, max: 1 }, { min: 2, max: 2 }]]) ec.push(run("negotiate", [c, s], envelope.negotiate));
save("errors", ec);

// ---------------------------------------------------------------- files
const fc = [];
for (const p of ["scenes/a.html", "scenes/a.HTML", "shared/x.css", "shared/lib/y.js", "assets/z.mjs", "recipe.lock.json", "", "x".repeat(257), "a\\b", "a\0b", "/abs/x.html", "scenes//a.html", "scenes/./a.html", "../a.html", "scenes/../a.html", ".mosio/x.html", "scenes/.hidden.html", "scenes/.tmp1.html", "scenes/a.html~", "scenes/node_modules/a.js", "scenes/4913", "scenes/._x.html", "scenes/a.swp", "scenes/.a.swp", "scenes/Thumbs.db", "scenes/a.png", "other/a.html", "scenes", "scenes/noext", "assets/a.json", "a.html", "scenes/.DS_Store", "x".repeat(256)]) fc.push(run("pathProblem", [p], files.pathProblem));
for (const n of [".tmp", ".tmpx", ".git", ".hg", ".svn", "node_modules", ".DS_Store", "Thumbs.db", "4913", "._a", "a~", ".a.swp", ".a.swx", ".a.swo", "a.swp", "ok"]) fc.push(run("ignoredByCore", [n], files.ignoredByCore));
for (const [p, s, sh] of [["recipe.lock.json", [], []], ["scenes/a.html", ["scenes/a.html"], []], ["shared/x.css", [], ["shared/x.css"]], ["x/y.CSS", [], []], ["x/y.HTML", [], []], ["x/y.js", [], []], ["scenes/a.html", [], ["scenes/a.html"]]]) fc.push(run("fileRole", [p, s, sh], files.fileRole));
fc.push(run("consts", [], () => ({ PARAMS_FILE: files.PARAMS_FILE, FILE_MAX_BYTES: files.FILE_MAX_BYTES, EDITABLE_EXTENSIONS: files.EDITABLE_EXTENSIONS, EDITABLE_DIRS: files.EDITABLE_DIRS })));
save("files", fc);

// ---------------------------------------------------------------- merge + host-api
const mc = [];
for (const t of ["main", "a/b", "A.b_c-d", "x@{1}", "-no", ".no", "", "a".repeat(128), "a".repeat(129), "a b", "é", "a\n", "tak/e{x}"]) mc.push(run("MERGE_TARGET_RE", [t], (s) => merge.MERGE_TARGET_RE.test(s)));
const big = "x".repeat(64 * 1024);
const resolutions = [
  { key: "scenes/a.html#a/t#text", choice: "ours" }, { key: "k#f", choice: "theirs" }, { key: "k#f", choice: { json: "\"hi\"" } }, { key: "k#f", choice: { json: "null" } },
  { key: "k#f", choice: { json: "{bad" } }, { key: "k#f", choice: { json: 5 } }, { key: "k#f", choice: { json: " [1, 2] " } }, { key: "k#f", choice: { json: big } }, { key: "k#f", choice: { json: big + "x" } },
  { key: "nohash", choice: "ours" }, { key: "a\nb#c", choice: "ours" }, { key: "a\0b#c", choice: "ours" }, { key: "a\rb#c", choice: "ours" }, { key: "#".repeat(1024), choice: "ours" }, { key: "#".repeat(1025), choice: "ours" },
  { key: 5, choice: "ours" }, { choice: "ours" }, { key: "k#f" }, { key: "k#f", choice: null }, { key: "k#f", choice: "both" }, { key: "k#f", choice: 3 }, { key: "k#f", choice: [1] },
  null, "str", 5, [], {}, true,
];
for (const r of resolutions) mc.push(run("checkResolution", [r], (x) => merge.checkResolution(x)));
for (const [k, c] of [["k#f", "ours"], ["k#f", "theirs"], ["k#f", { json: "\"v\"" }], ["k#f", { json: "null" }]]) mc.push(run("resolveArg", [k, c], merge.resolveArg));
mc.push(run("consts", [], () => ({ MAX_RESOLUTIONS: merge.MAX_RESOLUTIONS, MAX_RESOLUTION_JSON: merge.MAX_RESOLUTION_JSON })));
save("merge", mc);

const hc = [];
for (const n of ["a", "My Video", "x.y-z_w", "a".repeat(64), "a".repeat(65), "", " lead", "-x", "é", "a/b", "a\n", "a b c"]) hc.push(run("PROJECT_NAME_RE", [n], (s) => hostApi.PROJECT_NAME_RE.test(s)));
for (const n of ["default", "web", "a-b_c", "a".repeat(32), "a".repeat(33), "", "-x", "_x", "a b", "a.b"]) hc.push(run("PRESET_RE", [n], (s) => hostApi.PRESET_RE.test(s)));
const urls = ["", "http://localhost:3000", "https://a.b/c?d#e", "ws://h", "wss://h:1/x", "WS://H", "HTTP://EXAMPLE.com", "ftp://h", "foo", "http://", "http://user@h", "http://user:pw@h", "http://:pw@h", "http://@h", "http://:@h", "https://u:p@h/x", "mailto:x@y", "javascript:alert(1)", "http:h", "http:/h", "http:///h", "http://h:99999", "http://h:80", "http://h:abc", "http://[::1]:8080/x", "http://[::1", "http://exa mple.com", " http://h ", "http://h/%zz", "//h", "http://a@b@c", "http://a%40b@h", "file:///x", "data:text/plain,hi", "http://h\\x", "http://ex<ample.com", "a:b", "1:2", "+x:y", "http://256.1.1.1", "http://1.2.3", "http://h:", "http://h:0", "wss:h", "http://%41", "https://exa_mple.com", "http://h?x@y", "http://h/x@y", "http://h\t.com"];
for (const u of urls) hc.push(run("validAgentHostUrl", [u], hostApi.validAgentHostUrl));
hc.push(run("consts", [], () => ({ DEFAULT_SETTINGS: hostApi.DEFAULT_SETTINGS, RATIOS: hostApi.RATIOS, BLANK_SIZES: hostApi.BLANK_SIZES, BLANK_FPS: hostApi.BLANK_FPS, BLANK_DURATION: hostApi.BLANK_DURATION })));
save("hostapi", hc);

// ---------------------------------------------------------------- focus + agent
const sel = () => ({
  schema: "mosio.selection/1", project_id: "/p/one", revision_id: "abc", composition_id: "hook", element_id: "hook/title", frame: 12, scene_frame: 12,
  time_range: { start: 10, end: 20 }, bounding_box: { x: 1, y: 2, width: 3.5, height: 4 },
  viewport_transform: { composition_width: 1920, composition_height: 1080, stage_width: 960, stage_height: 540, scale: 0.5, offset_x: 0, offset_y: -3.5, device_pixel_ratio: 2, fit: "fit" },
  source_reference: { file: "scenes/hook.html", line: 3, column: 4, selector: "#t", element_id: "hook/title", confidence: "exact" },
  annotation: { id: "an1", shape: { kind: "rect", rect: { x: 1, y: 2, width: 3, height: 4 } }, frame: 12, revision_id: null, note: "n", author: { kind: "user", name: "u" }, created_at: "2026-01-01T00:00:00Z" },
  user_instruction: "make it blue", preview: { provider: "live-html", exact: false }, mapping: "element",
});
const upd = (s = sel()) => ({ projectId: "/p/one", selection: s, playhead: { frame: 12, time_s: 0.4 }, scene_id: "hook", note_id: "n3" });
const fcs = [];
const fu = (raw) => run("FocusUpdate", [raw], (r) => {
  const x = focus.FocusUpdate.safeParse(r);
  if (x.success) return { ok: true, data: x.data };
  const i = x.error.issues[0];
  return { ok: false, path: i.path.join(".") };
});
fcs.push(fu(upd()));
fcs.push(fu({ projectId: "/p", selection: null, playhead: null, scene_id: null }));
fcs.push(fu({ projectId: "/p", selection: null, playhead: null, scene_id: null, note_id: null }));
{
  const s = sel();
  s.extra = 1; // strict at the top
  fcs.push(fu(upd(s)));
}
{
  const s = sel();
  delete s.user_instruction;
  s.annotation = { id: "a", shape: { kind: "freehand", points: [{ x: 0, y: 0, z: 9 }, { x: 1, y: 1 }] }, frame: 0, revision_id: "r", author: { kind: "agent" }, created_at: "t", junk: 1 };
  s.source_reference = { file: "f", confidence: "weird", extra: 1 };
  s.viewport_transform = null; s.bounding_box = null; s.time_range = null; s.scene_frame = null; s.revision_id = null; s.element_id = null; s.mapping = "coordinates";
  s.preview = { provider: "exact-frame", exact: true, more: 1 };
  fcs.push(fu(upd(s)));
}
{
  const s = sel(); s.annotation = { id: "a", shape: { kind: "point", at: { x: 1, y: 2, w: 3 } }, frame: 1, revision_id: null, author: { kind: "user" }, created_at: "t" }; fcs.push(fu(upd(s)));
}
const mutate = (path, v) => {
  const u = upd();
  let o = u;
  const ks = path.split(".");
  for (const k of ks.slice(0, -1)) o = o[k];
  if (v === undefined) delete o[ks.at(-1)]; else o[ks.at(-1)] = v;
  return u;
};
const bads = {
  projectId: ["", 5, "x".repeat(4097)], selection: [5, "x", []], playhead: [{}, 3, { frame: -1, time_s: 0 }, { frame: 1, time_s: -1 }, { frame: 1.5, time_s: 0 }, { frame: 1, time_s: 0, x: 1 }], scene_id: ["", "x".repeat(65), 5], note_id: ["n", "x3", "n1234567890", 5, "n3\n"],
  "selection.schema": ["mosio.selection/2", 5], "selection.project_id": ["", 5, "x".repeat(513)], "selection.revision_id": ["", 5, "x".repeat(129)], "selection.composition_id": [5, null],
  "selection.element_id": ["", "x".repeat(257), 5], "selection.frame": [-1, 1.5, "1", null, 9007199254740992], "selection.scene_frame": [-1, "x"], "selection.time_range": [{ start: 5, end: 2 }, { start: 1 }, 5, { start: -1, end: 2 }],
  "selection.bounding_box": [{ x: 1, y: 1, width: -1, height: 1 }, { x: 1 }, 5], "selection.viewport_transform": [{}, { ...sel().viewport_transform, fit: "zoom" }, { ...sel().viewport_transform, scale: 0 }, { ...sel().viewport_transform, composition_width: 0 }, { ...sel().viewport_transform, stage_width: -1 }, { ...sel().viewport_transform, device_pixel_ratio: 0 }],
  "selection.source_reference": [{}, { file: "f" }, { file: "f", confidence: "exact", line: 0 }, { file: "f", confidence: 5 }, { file: "f", confidence: "exact", element_id: "" }, { file: "f", confidence: "exact", selector: 5 }],
  "selection.annotation": [{}, { id: "a", shape: { kind: "blob" }, frame: 1, revision_id: null, author: { kind: "user" }, created_at: "t" }, { id: "a", shape: { kind: "freehand", points: [{ x: 1, y: 1 }] }, frame: 1, revision_id: null, author: { kind: "user" }, created_at: "t" }, { id: "a", shape: { kind: "point", at: { x: 1 } }, frame: 1, revision_id: null, author: { kind: "user" }, created_at: "t" }, { id: "a", shape: { kind: "point", at: { x: 1, y: 1 } }, frame: 1, revision_id: null, note: "x".repeat(4001), author: { kind: "user" }, created_at: "t" }, { id: "a", shape: { kind: "point", at: { x: 1, y: 1 } }, frame: 1, revision_id: null, author: { kind: "robot" }, created_at: "t" }],
  "selection.user_instruction": ["x".repeat(8001), 5, null], "selection.preview": [{ provider: "x", exact: true }, { provider: "live-html" }, 5], "selection.mapping": ["x", 5],
};
for (const [p, vs] of Object.entries(bads)) for (const v of vs) fcs.push(fu(mutate(p, v)));
for (const p of ["projectId", "selection", "playhead", "scene_id", "selection.schema", "selection.project_id", "selection.revision_id", "selection.composition_id", "selection.element_id", "selection.frame", "selection.scene_frame", "selection.time_range", "selection.bounding_box", "selection.viewport_transform", "selection.source_reference", "selection.annotation", "selection.preview", "selection.mapping"]) fcs.push(fu(mutate(p, undefined)));
{
  const s = sel(); s.mapping = "element"; s.element_id = null; fcs.push(fu(upd(s)));
  const u = upd(); u.extra = 1; fcs.push(fu(u));
  fcs.push(fu(5), fu(null), fu([]), fu("x"));
}
fcs.push(run("focusConsts", [], () => ({ FOCUS_SCHEMA: focus.FOCUS_SCHEMA, FOCUS_MAX_BYTES: focus.FOCUS_MAX_BYTES, FOCUS_STALE_AFTER_S: focus.FOCUS_STALE_AFTER_S, FOCUS_DEBOUNCE_MS: focus.FOCUS_DEBOUNCE_MS, AGENT_SCHEMA: agent.AGENT_SCHEMA, AGENT_STALE_AFTER_S: agent.AGENT_STALE_AFTER_S, AGENT_POLL_MS: agent.AGENT_POLL_MS })));
save("focus", fcs);

const hb = (o = {}) => ({ schema: "mosio.agent/1", client: "claude-code", client_version: "1.2", pid: 100, started: 1000, last_seen: 1990, last_tool: "mosio_snapshot", ...o });
const now = 2000;
const ag = [];
const ev = (docs, n = now, stale) => run("evaluateAgents", [docs, n, stale ?? null], (d, nn, s) => agent.evaluateAgents(d, nn, s === null ? undefined : s));
ag.push(ev([]));
ag.push(ev([hb()]));
ag.push(ev([hb(), hb({ pid: 50, last_seen: 1995, client: "codex", last_tool: undefined, client_version: undefined }), hb({ pid: 7, last_seen: 1000 }), hb({ pid: 8, last_seen: 1995 })]));
ag.push(ev([hb({ last_seen: 1000 })]));
ag.push(ev([hb({ last_seen: 1970 }), hb({ pid: 2, last_seen: 1969 })]));
ag.push(ev([hb({ last_seen: 2500 })]));
ag.push(ev([hb(), { schema: "other" }, 5, null, "x", [], hb({ pid: 0 }), hb({ pid: 3, started: -1 }), hb({ pid: 4, client: "x".repeat(65) }), hb({ pid: 5, last_tool: "x".repeat(65) }), hb({ pid: 6, client_version: 5 }), hb({ pid: 9, junk: 1 }), hb({ pid: 10, last_seen: 1.5 })]));
ag.push(ev([hb({ pid: 1, last_seen: 1980 }), hb({ pid: 2, last_seen: 1980 })], now, 5));
ag.push(ev([hb({ pid: 1, last_seen: 1980 })], now, 20));
ag.push(ev([hb({ pid: 1, last_seen: 1980 })], now, 19));
save("agent", ag);

// ---------------------------------------------------------------- method registry
const rows = Object.entries(envelope.METHODS).map(([name, m]) => ({ name, mutating: m.mutating, cancellable: m.cancellable, feature: m.feature }));
const mcases = [run("METHODS", [], () => rows)];
for (const [name, m] of Object.entries(envelope.METHODS)) {
  if (m.feature && typeof m.feature === "object") for (const p of [{ [m.feature.by]: Object.keys(m.feature.map)[0] }, { [m.feature.by]: "nope" }, {}, null, { [m.feature.by]: 5 }, { [m.feature.by]: "toString" }, { [m.feature.by]: "constructor" }]) mcases.push(run("featureOf", [name, p], envelope.featureOf));
  else mcases.push(run("featureOf", [name, {}], envelope.featureOf));
}
mcases.push(run("FEATURES", [], () => schema.FEATURES));
save("methods", mcases);

const q = (s) => JSON.stringify(s);
let rs = "// Generated by scripts/gen-proto-goldens.mjs from packages/protocol/src/envelope.ts (METHODS) and schema.ts (FEATURES). Do not edit.\n\n";
rs += "/// How a method is gated on a capability (`FeatureRule` in envelope.ts).\n#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum FeatureRule {\n    /// no capability gate\n    None,\n    /// always this feature\n    Fixed(&'static str),\n    /// the feature depends on a string param: (param name, [(param value, feature)])\n    By(&'static str, &'static [(&'static str, &'static str)]),\n}\n\n";
rs += "/// One row of the method registry.\n#[derive(Debug, Clone, Copy)]\npub struct MethodInfo {\n    pub name: &'static str,\n    pub mutating: bool,\n    pub cancellable: bool,\n    pub feature: FeatureRule,\n}\n\n";
rs += "/// Every wire method, in registry order (the hello handshake is not in the registry).\npub const METHODS: &[MethodInfo] = &[\n";
for (const r of rows) {
  const f = r.feature === null ? "FeatureRule::None" : typeof r.feature === "string" ? `FeatureRule::Fixed(${q(r.feature)})` : `FeatureRule::By(${q(r.feature.by)}, &[${Object.entries(r.feature.map).map(([k, v]) => `(${q(k)}, ${q(v)})`).join(", ")}])`;
  rs += `    MethodInfo { name: ${q(r.name)}, mutating: ${r.mutating}, cancellable: ${r.cancellable}, feature: ${f} },\n`;
}
rs += "];\n\n/// The capability names (`FEATURES` in schema.ts).\npub const FEATURES: &[&str] = &[\n";
for (const f of schema.FEATURES) rs += `    ${q(f)},\n`;
rs += "];\n";
const protoDir = join(root, "crates/mosio/src/studio_host/proto");
mkdirSync(protoDir, { recursive: true });
writeFileSync(join(protoDir, "methods.rs"), rs);
console.log("goldens written to", out);
