// Emits schema/mosio-protocol.schema.json (JSON Schema 2020-12) from the zod contracts.
// Run: npm run schema (CI: npm run schema:check). The Rust Core can validate its JSON against it or generate types.
//
// Everything is emitted in INPUT mode: what a reader must ACCEPT. zod writes
// additionalProperties:false only for z.strictObject (requests), so every shape a peer sends us stays open, defaulted
// fields are optional, and open enums are plain strings. A self-check below refuses to write a closed receive shape.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { z } from "zod";
import * as S from "../src/schema.ts";
import * as E from "../src/envelope.ts";
import * as N from "../src/notes.ts";

const defs: Record<string, z.ZodType> = {
  Rational: S.RationalSchema, FrameRange: S.FrameRangeSchema, Timestamp: S.TimestampSchema, ProtocolError: S.ProtocolErrorSchema,
  AssetRef: S.AssetRef, ProjectSnapshot: S.ProjectSnapshot, Timeline: S.TimelineSchema, SourceReference: S.SourceReference,
  ViewportTransform: S.ViewportTransform, Annotation: S.AnnotationSchema, AgentContextSelection: S.AgentContextSelection,
  RevisionInfo: S.RevisionInfo, ChangeSet: S.ChangeSet, Finding: S.Finding, InspectionReport: S.InspectionReport,
  PreviewFrame: S.PreviewFrame, LiveDocument: S.LiveDocument, MediaSource: S.MediaSource, RenderPlan: S.RenderPlan,
  RenderJob: S.RenderJob, Capabilities: S.Capabilities, Request: E.RequestEnvelope, Response: E.ResponseEnvelope,
  Cancel: E.CancelEnvelope, Note: N.NoteSchema, Event: E.EventEnvelope, HelloParams: E.HelloParams, HelloResult: E.HelloResult,
};
const out: Record<string, unknown> = {
  $schema: "https://json-schema.org/draft/2020-12/schema",
  $id: `https://mosio.dev/schema/protocol/v${S.PROTOCOL_VERSION}.json`,
  title: `Mosio protocol v${S.PROTOCOL_VERSION}`,
  $defs: Object.fromEntries(Object.entries(defs).map(([k, v]) => [k, z.toJSONSchema(v, { io: "input", unrepresentable: "any" })])),
  methods: Object.fromEntries(
    Object.entries(E.METHODS).map(([k, m]) => [k, {
      mutating: m.mutating, feature: m.feature, cancellable: m.cancellable,
      params: z.toJSONSchema(m.params, { io: "input", unrepresentable: "any" }),
      result: z.toJSONSchema(m.result, { io: "input", unrepresentable: "any" }),
    }]),
  ),
};
// Tagged unions a reader receives (event `type`, clip-source `kind`) must stay open as well (review R3-03): a newer
// peer adds variants. Each such union becomes anyOf(known variants…, generic {<tag>: string}) — anyOf, because the
// generic branch overlaps the known ones.
const SEND_SIDE_DEFS = new Set(["Request", "Cancel", "AgentContextSelection", "Annotation", "ViewportTransform"]);
const openTagged = (node: unknown): void => {
  if (!node || typeof node !== "object") return;
  const n = node as Record<string, unknown>;
  for (const key of ["oneOf", "anyOf"] as const) {
    const list = n[key];
    if (!Array.isArray(list) || list.length < 2) continue;
    for (const tag of ["type", "kind"]) {
      const tagged = list.every((m) => (m as { properties?: Record<string, { const?: unknown }> })?.properties?.[tag]?.const !== undefined);
      if (!tagged) continue;
      delete n[key];
      n.anyOf = [...list, { type: "object", properties: { [tag]: { type: "string" } }, required: [tag], description: `a variant added by a newer peer (unknown ${tag})` }];
      break;
    }
  }
  for (const v of Object.values(n)) openTagged(v);
};
for (const [k, v] of Object.entries(out.$defs as Record<string, unknown>)) if (!SEND_SIDE_DEFS.has(k)) openTagged(v);
for (const m of Object.values(out.methods as Record<string, { result: unknown }>)) openTagged(m.result);

// self-check: receive-side shapes (results, data, events, responses) must never be closed
const SEND_SIDE = new Set(["Request", "Cancel", "AgentContextSelection", "Annotation", "ViewportTransform"]);
const closed: string[] = [];
const walk = (node: unknown, at: string) => {
  if (!node || typeof node !== "object") return;
  if ((node as Record<string, unknown>).additionalProperties === false) closed.push(at);
  for (const [k, v] of Object.entries(node)) walk(v, `${at}/${k}`);
};
for (const [k, v] of Object.entries(out.$defs as Record<string, unknown>)) if (!SEND_SIDE.has(k)) walk(v, `$defs/${k}`);
for (const [k, m] of Object.entries(out.methods as Record<string, { result: unknown }>)) walk(m.result, `methods/${k}/result`);
if (closed.length) throw new Error(`closed receive-side shapes (additionalProperties:false):\n  ${closed.join("\n  ")}`);

mkdirSync(new URL("../schema/", import.meta.url), { recursive: true });
const path = new URL("../schema/mosio-protocol.schema.json", import.meta.url);
const text = JSON.stringify(out, null, 2) + "\n";
if (process.argv.includes("--check")) {
  // CI (no git needed): the committed file must equal what the contracts emit
  const committed = existsSync(path) ? readFileSync(path, "utf8") : "";
  if (committed !== text) {
    console.error(`${path.pathname} is stale: run \`npm run schema\` and commit the result`);
    process.exit(1);
  }
  console.log(`schema up to date (${Object.keys(defs).length} defs, ${Object.keys(E.METHODS).length} methods)`);
  process.exit(0);
}
writeFileSync(path, text);
console.log(`wrote ${path.pathname} (${Object.keys(defs).length} defs, ${Object.keys(E.METHODS).length} methods)`);
