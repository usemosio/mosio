/**
 * Parity between the TypeScript view of mosio.json (CoreManifestFile, normalizeManifest) and the format's JSON Schema
 * (schemas/mosio.project-1.schema.json), which the Core checks the same way (project.rs json_schema_parity).
 */
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import {
  type CoreAssetObject, type CoreAssetProxy, type CoreAudioEntry, type CoreLoudness, type CoreManifestFile, type CoreOutputAudio,
  type CoreOutputColor, type CoreOutputPreset, type CoreParamSpec, type CoreParams, type CoreReads, type CoreSceneEntry, type CoreTime,
  type CoreTransitionEntry, assetPath, manifestRate, normalizeManifest,
} from "@mosio/protocol";

const ROOT = resolve(import.meta.dirname, "../..");
const schema = JSON.parse(readFileSync(join(ROOT, "schemas/mosio.project-1.schema.json"), "utf8"));

/** Every top-level key of CoreManifestFile. The type check fails when the interface gains a key missing here. */
const FILE_KEYS = [
  "mosio", "name", "description", "width", "height", "fps", "time", "seed", "background", "libraries", "shared", "assets",
  "scenes", "transitions", "audio", "output", "tracks", "captions", "html_layer", "renderer", "requires", "renders",
  "replay", "params", "extensions", "videos",
] as const satisfies readonly (keyof CoreManifestFile)[];
type Missing = Exclude<keyof CoreManifestFile, (typeof FILE_KEYS)[number]>;
const exhaustive: [Missing] extends [never] ? true : Missing = true;

/** `true` only when the list names every key of T (the type check fails otherwise). */
type Exhaustive<T, K extends readonly (keyof T)[]> = [Exclude<keyof T, K[number]>] extends [never] ? true : Exclude<keyof T, K[number]>;
const k = <T,>() => <const K extends readonly (keyof T)[]>(keys: K, all: Exhaustive<T, K>) => ({ keys, all });
/** The nested types and the schema definition each must equal (keys listed once, checked both ways). */
const NESTED = {
  scene: k<CoreSceneEntry>()(["id", "src", "frames", "replay", "reads", "primary", "seek"], true),
  reads: k<CoreReads>()(["params", "files"], true),
  transition: k<CoreTransitionEntry>()(["from", "to", "kind", "frames", "params", "easing"], true),
  audioTrack: k<CoreAudioEntry>()(["id", "src", "start_frame", "gain_db"], true),
  time: k<CoreTime>()(["mode", "audio_rate"], true),
  params: k<CoreParams>()(["schema", "values"], true),
  paramSpec: k<CoreParamSpec>()(["type", "default", "description", "min", "max", "step", "options"], true),
  assetProxy: k<CoreAssetProxy>()(["path", "sha256"], true),
  outputPreset: k<CoreOutputPreset>()(["codec", "crf", "preset", "pix_fmt", "gop_frames", "scale", "threads", "audio", "color"], true),
  outputAudio: k<CoreOutputAudio>()(["codec", "bitrate_kbps", "sample_rate", "channels", "loudness"], true),
  outputColor: k<CoreOutputColor>()(["primaries", "transfer", "range", "bit_depth"], true),
};
const ASSET_OBJECT = k<CoreAssetObject>()(["path", "sha256", "role", "proxy"], true);
const LOUDNESS = k<CoreLoudness>()(["standard", "mode", "target_lufs", "true_peak_dbtp", "lra_max"], true);

/** A JSON Schema subset validator (the keywords the project schema uses); returns the first problem or null. */
function validate(s: any, v: any, at = ""): string | null {
  if (s.$ref) return validate(schema.$defs[s.$ref.replace("#/$defs/", "")], v, at);
  if ("const" in s && JSON.stringify(s.const) !== JSON.stringify(v)) return `${at}: ${JSON.stringify(v)} is not ${JSON.stringify(s.const)}`;
  if (s.enum && !s.enum.some((e: unknown) => JSON.stringify(e) === JSON.stringify(v))) return `${at}: ${JSON.stringify(v)} not in enum`;
  if (s.oneOf && s.oneOf.filter((alt: any) => validate(alt, v, at) === null).length !== 1) return `${at}: ${JSON.stringify(v)} matches not exactly one alternative`;
  const t = s.type;
  if (t) {
    const ok = t === "object" ? v !== null && typeof v === "object" && !Array.isArray(v)
      : t === "array" ? Array.isArray(v)
      : t === "integer" ? Number.isInteger(v)
      : t === "number" ? typeof v === "number"
      : typeof v === t;
    if (!ok) return `${at}: ${JSON.stringify(v)} is not ${t}`;
  }
  if (typeof v === "number" && ((s.minimum !== undefined && v < s.minimum) || (s.maximum !== undefined && v > s.maximum))) return `${at}: ${v} out of range`;
  if (typeof v === "string" && s.pattern && !new RegExp(s.pattern).test(v)) return `${at}: ${v} does not match ${s.pattern}`;
  if (v && typeof v === "object" && !Array.isArray(v)) {
    for (const r of s.required ?? []) if (!(r in v)) return `${at}: missing ${r}`;
    for (const [k, x] of Object.entries(v)) {
      if (s.propertyNames?.pattern && !new RegExp(s.propertyNames.pattern).test(k)) return `${at}: key ${k}`;
      const ps = s.properties?.[k];
      const e = ps ? validate(ps, x, `${at}/${k}`)
        : s.additionalProperties === false ? `${at}: unknown key ${k}`
        : typeof s.additionalProperties === "object" ? validate(s.additionalProperties, x, `${at}/${k}`) : null;
      if (e) return e;
    }
  }
  if (Array.isArray(v) && s.items) for (const [i, x] of v.entries()) { const e = validate(s.items, x, `${at}/${i}`); if (e) return e; }
  return null;
}

function projects(dir: string, out: string[] = []): string[] {
  for (const n of readdirSync(dir)) {
    if (n === "node_modules" || n.startsWith(".")) continue;
    const p = join(dir, n);
    if (statSync(p).isDirectory()) projects(p, out);
    else if (n === "mosio.json") out.push(p);
  }
  return out;
}

describe("mosio.json format 1", () => {
  it("CoreManifestFile and the schema list the same top-level fields", () => {
    expect(exhaustive).toBe(true);
    expect([...FILE_KEYS].sort()).toEqual(Object.keys(schema.properties).sort());
  });

  it("every nested type has exactly the fields of its schema definition", () => {
    for (const [def, { keys }] of Object.entries(NESTED)) {
      expect([...keys].sort(), def).toEqual(Object.keys(schema.$defs[def].properties).sort());
    }
    expect([...ASSET_OBJECT.keys].sort()).toEqual(Object.keys(schema.$defs.asset.oneOf[1].properties).sort());
    expect([...LOUDNESS.keys].sort()).toEqual(Object.keys(schema.$defs.outputAudio.properties.loudness.properties).sort());
    expect(schema.$defs.outputAudio.properties.loudness.properties.mode.enum).toEqual(["measure", "normalize"] satisfies NonNullable<CoreLoudness["mode"]>[]);
  });

  it("a format-1 manifest using every reserved field validates and normalizes", () => {
    const m: CoreManifestFile = {
      mosio: 1, name: "t", width: 1920, height: 1080, fps: "30000/1001", time: { mode: "cfr", audio_rate: 48000 },
      assets: ["a.png", { path: "v.mov", sha256: "0".repeat(64), role: "footage", proxy: { path: "v.proxy.mp4" } }],
      scenes: [{ id: "a", src: "a.html", frames: 30, replay: "canonical", reads: { params: ["headline"], files: ["a.png"] } }],
      transitions: [], replay: "canonical", requires: ["engine>=1", "key_schema>=1"], extensions: { "studio.layout": { zoom: 1.5 } },
      params: { schema: { headline: { type: "string", default: "Launch" } }, values: { headline: "Now" } },
    };
    expect(validate(schema, m)).toBeNull();
    const n = normalizeManifest(m);
    expect(n.fps).toBeCloseTo(29.97, 2);
    expect(n.rate).toEqual({ num: 30000, den: 1001 });
    expect(n.assets).toEqual(["a.png", "v.mov"]);
    expect(manifestRate({ num: 60, den: 2 })).toEqual({ num: 30, den: 1 });
    expect(manifestRate(24)).toEqual({ num: 24, den: 1 });
    expect(assetPath({ path: "x" })).toBe("x");
    // what the Core refuses, the schema refuses
    expect(validate(schema, { ...m, fps: 29.97 })).not.toBeNull();
    expect(validate(schema, { ...m, assets: [{ path: "a", bogus: 1 }] })).not.toBeNull();
    expect(validate(schema, { ...m, mosio: 2 })).not.toBeNull();
  });

  it("every shipped project validates and normalizes to its own fps and asset paths", () => {
    let n = 0;
    for (const top of ["showcase", "fixtures/w1-kinetic", "fixtures/w3-promo", "fixtures/w4-effects", "fixtures/nm-hybrid-demo"]) {
      for (const f of projects(join(ROOT, top))) {
        const raw = JSON.parse(readFileSync(f, "utf8")) as CoreManifestFile;
        expect(validate(schema, raw), f).toBeNull();
        const m = normalizeManifest(raw);
        expect(typeof m.fps, f).toBe("number");
        expect((m.assets ?? []).every((a) => typeof a === "string"), f).toBe(true);
        n++;
      }
    }
    expect(n).toBeGreaterThanOrEqual(5); // fixtures and showcases only: the recipe examples are gone
  });
});
