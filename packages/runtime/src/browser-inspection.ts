/**
 * Browser-side `inspection.run` and `times.list` (docs/STUDIO-CLOUD-HOST.md, 4.2): the same element measurer `mosio inspect`
 * runs (crates/mosio/src/inspect/inspector.js, through the preview agent's `inspect` op), driven over a live preview document.
 * No Node imports: this runs in the Studio page for hosts that have no Core process.
 *
 * What it does NOT do, on purpose (these stay with the Cloud Run deep check): evidence images and crops, the motion, craft and
 * camera findings, the pixel checks, the double-render nondeterminism compare, and `E_FONT_FALLBACK` (it needs CDP).
 * The assembly rules below (beat frames, first-beat skip, one finding per code and element) are copies of `inspect.rs`;
 * tests/browser/inspection-parity.spec.ts keeps them equal.
 */
import { MosioError, boxFromCore, findingFromCore, type MethodResult } from "@mosio/protocol";

/** one live preview document of one scene, reached through the preview agent's MessagePort */
export interface PreviewOps {
  call(op: string, args?: Record<string, unknown>, timeoutMs?: number): Promise<unknown>;
}

export interface BrowserScene {
  id: string;
  frames: number;
}

/** frames `mosio inspect` measures in a scene of `frames` frames (inspect.rs `beats`) */
export function beatFrames(frames: number): number[] {
  const last = Math.max(0, Math.floor(frames) - 1);
  return [...new Set([0.15, 0.5, 0.9].map((p) => Math.round(last * p)))].sort((a, b) => a - b);
}

/** severity from the code prefix (inspect.rs `severity`) */
export const severityOf = (code: string): "error" | "warning" | "info" => (code.startsWith("W_") ? "warning" : code.startsWith("I_") ? "info" : "error");

type Dict = Record<string, unknown>;
const isDict = (v: unknown): v is Dict => !!v && typeof v === "object" && !Array.isArray(v);

/** a finding in the Core's `mosio inspect` JSON shape (what `findingFromCore` reads), without an evidence image */
export type CoreShapedFinding = Dict & { code: string; severity: string; scene: string; id?: string; frame?: number };
export interface BrowserStill {
  scene: string;
  frame: number;
  boxes: Dict[];
}
export interface SceneInspection {
  findings: CoreShapedFinding[];
  stills: BrowserStill[];
  /** `W_BROWSER_INSPECT_SKIPPED` style notes: why a scene was only partly measured */
  notes: string[];
}

const FINDING_KEYS = ["fix_options", "covered_by", "clipped_by", "card", "overflow_px", "ratio", "needed"] as const;

/** the box an element row from the measurer becomes in a still (inspect.rs `ElementBox::from_js`, without the text flag logic) */
function boxRow(e: Dict): Dict {
  const hasText = typeof e.text === "string";
  const fs = Array.isArray(e.findings) ? (e.findings as Dict[]) : [];
  return {
    id: e.id,
    rect: e.rect,
    visible: e.visible,
    ...(hasText ? { text: e.text, text_overflow: fs.some((x) => x.code === "E_TEXT_OVERFLOW") } : {}),
  };
}

/**
 * Seek `ops` to each beat frame of one scene, run the measurer and collect findings like `mosio inspect` does:
 * geometric findings of the first beat are skipped (entrance animations) unless they are contrast, `E_OFF_CANVAS` is skipped
 * for scenes with a camera, and each (code, element) pair is reported once.
 */
export async function inspectScene(ops: PreviewOps, scene: BrowserScene, o: { hasCamera?: boolean } = {}): Promise<SceneInspection> {
  const bs = beatFrames(scene.frames);
  const out: SceneInspection = { findings: [], stills: [], notes: [] };
  const seen = new Set<string>();
  for (const f of bs) {
    await ops.call("seek", { frame: f });
    const r = await ops.call("inspect", f === bs[bs.length - 1] ? { unidentified: true } : {});
    if (!isDict(r)) throw new MosioError("E_BAD_RESPONSE", `inspect of ${scene.id} returned no result`);
    const elements = (Array.isArray(r.elements) ? r.elements : []).filter(isDict);
    for (const e of elements) {
      for (const fnd of (Array.isArray(e.findings) ? e.findings : []).filter(isDict)) {
        const code = String(fnd.code ?? "");
        if (f === bs[0] && bs.length > 1 && code !== "W_LOW_CONTRAST") continue;
        if (o.hasCamera && code === "E_OFF_CANVAS") continue;
        const id = String(e.id ?? "");
        if (seen.has(`${code}\u0000${id}`)) continue;
        seen.add(`${code}\u0000${id}`);
        const ff: CoreShapedFinding = { code, severity: severityOf(code), scene: scene.id, id, frame: f, detail: fnd.detail, fix: fnd.fix };
        for (const k of FINDING_KEYS) if (fnd[k] != null) ff[k] = fnd[k];
        if (Array.isArray(fnd.rect) && fnd.rect.length === 4) {
          const [x, y, width, height] = fnd.rect.map((v) => (typeof v === "number" ? v : 0));
          ff.rect = { x, y, width, height };
        }
        out.findings.push(ff);
      }
    }
    out.stills.push({ scene: scene.id, frame: f, boxes: elements.map(boxRow) });
    if (f === bs[bs.length - 1]) {
      const u = r.unidentified;
      const count = isDict(u) && typeof u.count === "number" ? u.count : 0;
      if (count > 0) {
        const samples = (isDict(u) && Array.isArray(u.samples) ? u.samples : []).slice(0, 5);
        out.findings.push({
          code: "W_TEXT_NO_ID",
          severity: "warning",
          scene: scene.id,
          count,
          samples,
          detail: `${count} visible text element(s) have no data-mosio-id on them or on an ancestor, so inspect cannot check them`,
          fix: "run `mosio ids <project> --write`",
        });
      }
    }
  }
  return out;
}

/** the protocol `InspectionReport` from per-scene browser results; stills carry the boxes only (no image: the UI draws them on the live frame) */
export function inspectionReport(results: SceneInspection[]): MethodResult<"inspection.run"> {
  const findings = results.flatMap((r) => r.findings).map((f) => findingFromCore(f));
  const count = (s: string) => findings.filter((f) => f.severity === s).length;
  return {
    ok: count("error") === 0,
    errors: count("error"),
    warnings: count("warning"),
    findings,
    stills: results.flatMap((r) => r.stills).map((s) => ({ scene_id: s.scene, frame: s.frame, image: "", boxes: s.boxes.filter((b) => typeof b.id === "string").map(boxFromCore) })),
    contact_sheet: null,
  };
}

/**
 * The reply of the agent's `declared` op (`__mosio._timePoints()`) as one scene of `times.list`
 * (scene_report in timing.rs: the same warnings). `declared` null = the page has no Core runtime.
 */
export function sceneTimes(scene: BrowserScene, fps: number, declared: unknown): MethodResult<"times.list">["scenes"][number] {
  const d = isDict(declared) ? declared : { points: [], unknown: [], late: [] };
  const points = (Array.isArray(d.points) ? d.points : []).filter(isDict).map((p) => ({
    label: String(p.label),
    default: Number(p.default),
    value: Number(p.value),
    overridden: p.overridden === true,
  }));
  const unknown = (Array.isArray(d.unknown) ? d.unknown : []).filter((x): x is string => typeof x === "string");
  const dur = scene.frames / fps;
  const warnings: { code: string; message: string; fix?: string }[] = [];
  for (const u of unknown) {
    warnings.push({ code: "W_TIME_LABEL_UNKNOWN", message: `timing.json overrides ${scene.id}/${u}, but the scene declares no time point '${u}' (the override is ignored)`, fix: `reset it (mosio edit … time-point ${scene.id} ${u} reset) or declare it with __mosio.at("${u}", seconds)` });
  }
  for (const p of points.filter((x) => x.overridden)) {
    if (dur > 0 && Math.abs(p.value - p.default) > dur / 4) {
      warnings.push({ code: "W_TIME_FAR", message: `${scene.id}/${p.label} is moved ${(p.value - p.default).toFixed(3)}s from its default ${p.default}s (more than a quarter of the scene)`, fix: "check the override, or change the default in the scene code" });
    }
  }
  const order = (key: "default" | "value") => points.map((p, i) => [p[key], i] as const).sort((a, b) => a[0] - b[0] || a[1] - b[1]).map(([, i]) => points[i]!.label);
  const [byDefault, byValue] = [order("default"), order("value")];
  if (byDefault.join("\u0000") !== byValue.join("\u0000")) {
    warnings.push({ code: "W_TIME_REORDER", message: `the overrides reorder the time points of ${scene.id}: ${byDefault.join(", ")} by default, ${byValue.join(", ")} now`, fix: "intended? otherwise move the handle back past its neighbour" });
  }
  for (const l of (Array.isArray(d.late) ? d.late : []).filter((x): x is string => typeof x === "string")) {
    warnings.push({ code: "W_TIME_LATE", message: `${scene.id}/${l} is first declared after frame 0 (in seek code), so a timeline cannot show a handle for it`, fix: `call __mosio.at("${l}", seconds) once when the scene loads and keep the value` });
  }
  return { scene: scene.id, frames: scene.frames, duration_s: dur, complete: true, points, unknown, warnings };
}

/** a thumbnail of the current frame (agent `capture`), or why the browser cannot draw this scene */
export type BrowserCapture = { ok: true; width: number; height: number; png: string } | { ok: false; reason: string };
export async function captureFrame(ops: PreviewOps, frame: number): Promise<BrowserCapture> {
  await ops.call("seek", { frame });
  const r = await ops.call("capture", {}, 30_000);
  if (isDict(r) && typeof r.unsupported === "string") return { ok: false, reason: r.unsupported };
  if (!isDict(r) || typeof r.png !== "string" || !r.png.startsWith("data:image/png;base64,") || typeof r.width !== "number" || typeof r.height !== "number") {
    throw new MosioError("E_BAD_RESPONSE", "capture returned no PNG");
  }
  return { ok: true, width: r.width, height: r.height, png: r.png };
}

/**
 * Attach to the preview agent of `frame` (a same-origin or isolated-origin iframe that carries `injectPreviewScripts` output with
 * this `nonce`): wait for its hello, hand over a MessagePort, wrap it as {@link PreviewOps}. Replies are untrusted data.
 * `expectOrigin` null = do not check the origin (srcdoc documents).
 */
export function connectPreviewAgent(frame: HTMLIFrameElement, nonce: string, expectOrigin: string | null, timeoutMs = 30_000): Promise<PreviewOps & { close(): void }> {
  return new Promise((resolve, reject) => {
    const pending = new Map<number, { ok: (v: unknown) => void; no: (e: Error) => void; timer: ReturnType<typeof setTimeout> }>();
    let port: MessagePort | null = null;
    let seq = 0;
    const done = () => window.removeEventListener("message", onWin);
    const timer = setTimeout(() => (done(), reject(new MosioError("E_PREVIEW_TIMEOUT", "the preview agent did not answer", { retryable: true }))), timeoutMs);
    const onWin = (e: MessageEvent) => {
      if (!e.source || e.source !== frame.contentWindow || (expectOrigin !== null && e.origin !== expectOrigin) || port) return;
      const d = e.data;
      if (!isDict(d) || d.mosio !== "preview-hello" || d.nonce !== nonce) return;
      const ch = new MessageChannel();
      port = ch.port1;
      port.onmessage = (m) => {
        const r = m.data;
        if (!isDict(r) || typeof r.id !== "number") return;
        const p = pending.get(r.id);
        if (!p) return;
        pending.delete(r.id);
        clearTimeout(p.timer);
        if (r.ok) p.ok(r.result);
        else p.no(new MosioError(String((r.error as Dict | undefined)?.code ?? "E_PREVIEW_AGENT"), String((r.error as Dict | undefined)?.message ?? "agent error")));
      };
      frame.contentWindow!.postMessage({ mosio: "preview-port", nonce }, expectOrigin ?? "*", [ch.port2]);
      clearTimeout(timer);
      done();
      resolve({
        call(op, args = {}, ms = 20_000) {
          return new Promise((ok, no) => {
            const id = ++seq;
            const t = setTimeout(() => (pending.delete(id), no(new MosioError("E_PREVIEW_TIMEOUT", `${op} timed out after ${ms} ms`, { retryable: true }))), ms);
            pending.set(id, { ok, no, timer: t });
            port!.postMessage({ id, op, ...args });
          });
        },
        close() {
          port?.close();
          pending.forEach((p) => (clearTimeout(p.timer), p.no(new MosioError("E_PREVIEW_UNAVAILABLE", "preview closed"))));
          pending.clear();
        },
      });
    };
    window.addEventListener("message", onWin);
  });
}
