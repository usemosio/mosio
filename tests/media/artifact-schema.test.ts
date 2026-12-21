// The JSON Schema file is the source; the TS types and enum constants must agree with it.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import {
  ARTIFACT_ALPHA,
  ARTIFACT_ENCODINGS,
  ARTIFACT_OUTPUT_KINDS,
  ARTIFACT_PIXEL_FORMATS,
  ARTIFACT_QUALITIES,
  ARTIFACT_STATES,
  ARTIFACT_TRANSFERS,
  PTS_MAX,
  RATIONAL_MAX,
  RENDER_ARTIFACT_SCHEMA,
  type RenderArtifactV2,
} from "@mosio/media";

const schema = JSON.parse(readFileSync(resolve(import.meta.dirname, "../../schemas/mosio.render-artifact-2.schema.json"), "utf8"));
const P = schema.properties;

// a value typed as RenderArtifactV2: the compiler checks it against the TS type, the test against the schema
const sample: RenderArtifactV2 = {
  schema: RENDER_ARTIFACT_SCHEMA,
  artifact_id: "cube",
  revision_id: null,
  producer: { kind: "mosio-fixture-cube", version: "1", capability: "render.3d.procedural", config: {} },
  quality: "final",
  timebase: { num: 1, den: 24 },
  rate: { num: 24, den: 1 },
  frames: { start: 0, count: 1 },
  width: 8,
  height: 8,
  pixel_format: "rgba8",
  alpha: "straight",
  color: { primaries: "bt709", transfer: "srgb", matrix: "rgb", range: "full", encoding: "display" },
  output: { kind: "image_sequence", files: [{ index: 0, pts: 0, path: "frames/00000.png", blake3: "x", bytes: 1 }] },
  inputs: [],
  input_key: "i",
  content_key: "c",
  status: { state: "complete", progress: { frames_done: 1, frames_total: 1 } },
  provenance: {},
  extensions: {},
  diagnostics: {},
};

describe("mosio.render-artifact/2 TS types vs JSON Schema", () => {
  it("top-level fields match exactly", () => {
    expect(Object.keys(sample).sort()).toEqual(Object.keys(P).sort());
    for (const k of schema.required) expect(sample).toHaveProperty(k);
    expect(P.schema.const).toBe(RENDER_ARTIFACT_SCHEMA);
  });
  it("enums match", () => {
    expect(P.quality.enum).toEqual([...ARTIFACT_QUALITIES]);
    expect(P.pixel_format.enum).toEqual([...ARTIFACT_PIXEL_FORMATS]);
    expect(P.alpha.enum).toEqual([...ARTIFACT_ALPHA]);
    expect(P.status.properties.state.enum).toEqual([...ARTIFACT_STATES]);
    expect(P.output.properties.kind.enum).toEqual([...ARTIFACT_OUTPUT_KINDS]);
    expect(P.color.properties.encoding.enum).toEqual([...ARTIFACT_ENCODINGS]);
    expect(P.color.properties.transfer.enum).toEqual([...ARTIFACT_TRANSFERS]);
  });
  it("nested required fields are present in the typed sample", () => {
    const file = sample.output.files![0]!;
    for (const k of P.output.properties.files.items.required) expect(file).toHaveProperty(k);
    for (const k of P.color.required) expect(sample.color).toHaveProperty(k);
    for (const k of P.status.required) expect(sample.status).toHaveProperty(k);
    for (const k of P.producer.required) expect(sample.producer).toHaveProperty(k);
  });
  it("relative-path rule rejects escapes", () => {
    const re = new RegExp(P.output.properties.files.items.properties.path.$ref ? schema.$defs.relpath.not.pattern : "");
    for (const bad of ["/abs", "../x", "a/../b"]) expect(re.test(bad)).toBe(true);
    for (const ok of ["frames/00000.png", "000000.png"]) expect(re.test(ok)).toBe(false);
  });
});

describe("numeric bounds", () => {
  it("rational and pts bounds match the schema", () => {
    const r = schema.$defs.rational.properties;
    expect([r.num.minimum, r.num.maximum, r.den.minimum, r.den.maximum]).toEqual([-RATIONAL_MAX, RATIONAL_MAX, 1, RATIONAL_MAX]);
    const pts = P.output.properties.files.items.properties.pts;
    expect([pts.minimum, pts.maximum]).toEqual([-PTS_MAX, PTS_MAX]);
  });
});
