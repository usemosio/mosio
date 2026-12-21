/**
 * New video wizard state (pure): a blank video's format (aspect, fps, duration) and the project folder name.
 * `buildRequest` turns it into the typed host request, or the list of problems.
 */
import { BLANK_DURATION, BLANK_FPS, PROJECT_NAME_RE, type CreateVideoRequest, type Ratio } from "./host-api.ts";

export interface WizardState {
  name: string;
  nameTouched: boolean;
  ratio: Ratio;
  fps: number;
  duration_s: number;
}

/** one problem with the wizard's values, at a JSON pointer ("/name", "/fps", "/format/duration_s") */
export interface WizardProblem {
  path: string;
  message: string;
}

export function suggestName(taken: readonly string[] = []): string {
  for (let n = 1; ; n++) {
    const c = n === 1 ? "blank-video" : `blank-video-${n}`;
    if (!taken.includes(c)) return c;
  }
}

export function initialWizard(taken: readonly string[] = []): WizardState {
  return { name: suggestName(taken), nameTouched: false, ratio: "16:9", fps: 30, duration_s: BLANK_DURATION.default };
}

export const setRatio = (st: WizardState, ratio: Ratio): WizardState => ({ ...st, ratio });
export const setFps = (st: WizardState, fps: number): WizardState => ({ ...st, fps });
export const setDuration = (st: WizardState, duration_s: number): WizardState => ({ ...st, duration_s });
export const setName = (st: WizardState, name: string): WizardState => ({ ...st, name, nameTouched: true });

export type BuildResult = { ok: true; request: CreateVideoRequest } | { ok: false; problems: WizardProblem[] };

export function buildRequest(st: WizardState): BuildResult {
  const problems: WizardProblem[] = [];
  if (!PROJECT_NAME_RE.test(st.name)) problems.push({ path: "/name", message: "letters, digits, space, dot, dash, underscore; at most 64 characters" });
  if (!(st.duration_s >= BLANK_DURATION.min && st.duration_s <= BLANK_DURATION.max)) problems.push({ path: "/format/duration_s", message: `must be ${BLANK_DURATION.min} to ${BLANK_DURATION.max} seconds` });
  if (!BLANK_FPS.includes(st.fps)) problems.push({ path: "/fps", message: `one of ${BLANK_FPS.join(", ")}` });
  return problems.length ? { ok: false, problems } : { ok: true, request: { kind: "blank", name: st.name, ratio: st.ratio, fps: st.fps, duration_s: st.duration_s } };
}
