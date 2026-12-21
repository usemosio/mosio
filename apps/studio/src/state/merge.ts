/**
 * `mosio merge` as the Studio sees it: the conflict document the Core prints, and the one place that turns a person's
 * answers into `--resolve KEY=ours|theirs|<json>` arguments. Shared by the host (which builds the Core command) and
 * the conflict view. Nothing here writes a file: the Core merges, and never writes conflict markers.
 */

export type ConflictKind = "edit_edit" | "delete_edit" | "add_add" | "move_edit" | "binary" | "parse";

/** an element as a conflict shows it for the `exists` and `element` fields */
export interface ElementSummary {
  tag?: string;
  attrs?: Record<string, string>;
  text?: string;
  parent?: string | null;
}
/** a whole file (binary or oversized): what the Core knows without opening it */
export interface FileDigest {
  digest: string;
  bytes: number;
}
/** string (text, attribute, style, JSON scalar), null (absent), element summary, file digest, list of ids (order), parent id */
export type ConflictValue = string | number | boolean | null | string[] | ElementSummary | FileDigest | Record<string, unknown> | unknown[];

export interface Conflict {
  kind: ConflictKind;
  file: string;
  /** element id, JSON path, or "" for the whole file */
  id: string;
  field: string;
  base: ConflictValue;
  ours: ConflictValue;
  theirs: ConflictValue;
  /** exactly what `--resolve` takes */
  key: string;
  fallback?: boolean;
  why?: string;
}

export interface CleanChange {
  file: string;
  id: string;
  field: string;
  from: "ours" | "theirs" | "both";
}

export type MergeState = "clean" | "conflict" | "up_to_date" | "fast_forward";

/** the document of `mosio merge` (`--dry-run`, or a merge that was applied) */
export interface MergeDoc {
  ok?: boolean;
  merge: MergeState;
  dry_run?: boolean;
  take?: string | null;
  ours: string;
  theirs: string;
  base: string[];
  conflicts: Conflict[];
  clean: CleanChange[];
  fallback: string[];
  /** the merge revision, when one was recorded */
  revision?: string;
}

export interface TakeInfo {
  name: string;
  state: string;
  tip: string;
  base_take: string | null;
  ahead: number;
  behind: number;
  updated_unix: number;
  current: boolean;
  title: string | null;
  goal: string | null;
}
export interface TakesView {
  current: string | null;
  takes: TakeInfo[];
}

/** one answer: a side, or a value the person typed (JSON text; `null` removes an attribute or style property) */
export type Choice = { side: "ours" | "theirs" } | { json: string };
/** what the host takes for one conflict */
export interface ResolutionInput {
  key: string;
  choice: "ours" | "theirs" | { json: string };
}

export const MERGE_TARGET_RE = /^[A-Za-z0-9][A-Za-z0-9._/@{}-]{0,127}$/;
export const MAX_RESOLUTIONS = 500;
export const MAX_RESOLUTION_JSON = 64 * 1024;

/** the value of `--resolve KEY=<value>` */
export function resolveValue(choice: ResolutionInput["choice"]): string {
  if (choice === "ours" || choice === "theirs") return choice;
  return choice.json;
}

/** the `KEY=ours|theirs|<json>` argument of one conflict */
export function resolveArg(key: string, choice: ResolutionInput["choice"]): string {
  return `${key}=${resolveValue(choice)}`;
}

/** why a resolution cannot be sent (null: fine). The Core still has the last word. */
export function checkResolution(r: unknown): string | null {
  if (!r || typeof r !== "object") return "a resolution must be an object";
  const { key, choice } = r as { key?: unknown; choice?: unknown };
  if (typeof key !== "string" || !key.includes("#") || key.length > 1024 || /[\0\r\n]/.test(key)) return "a resolution needs the conflict's key";
  if (choice === "ours" || choice === "theirs") return null;
  const j = (choice as { json?: unknown } | null)?.json;
  if (typeof j !== "string" || j.length > MAX_RESOLUTION_JSON) return `${key}: the value must be JSON text of at most ${MAX_RESOLUTION_JSON} characters`;
  try {
    JSON.parse(j);
  } catch {
    return `${key}: the value is not valid JSON`;
  }
  return null;
}

/** fields whose value a person can type: a string, or any JSON for `value` (others take a side only) */
export function editable(field: string): "string" | "json" | null {
  if (field === "text" || field.startsWith("attr:") || field.startsWith("style:")) return "string";
  if (field === "value") return "json";
  return null;
}

/** the answer for an edited value: text fields become a JSON string, `value` is JSON as typed, `remove` is null */
export function editChoice(field: string, text: string, remove = false): { json: string } | { error: string } {
  const kind = editable(field);
  if (!kind) return { error: "this kind of change takes one of the two sides" };
  if (remove && kind === "string" && field !== "text") return { json: "null" };
  if (kind === "string") return { json: JSON.stringify(text) };
  try {
    JSON.parse(text);
  } catch {
    return { error: "not valid JSON" };
  }
  return { json: text.trim() };
}

/** every conflict answered? then the resolutions in conflict order, else null */
export function buildResolutions(conflicts: readonly Conflict[], answers: Readonly<Record<string, ResolutionInput["choice"] | undefined>>): ResolutionInput[] | null {
  const out: ResolutionInput[] = [];
  for (const c of conflicts) {
    const choice = answers[c.key];
    if (!choice) return null;
    out.push({ key: c.key, choice });
  }
  return out;
}

/** a value as text for a pane: strings as they are, anything else as indented JSON, absent as null */
export function showValue(v: ConflictValue | undefined): string {
  if (v === undefined || v === null) return "(absent)";
  if (typeof v === "string") return v === "" ? "(empty)" : v;
  return JSON.stringify(v, null, 2);
}

/** the text an Edit box starts from: the string itself, or JSON for a `value` */
export function editStart(c: Conflict, from: "ours" | "theirs"): string {
  const v = c[from];
  if (editable(c.field) === "json") return v === undefined ? "null" : JSON.stringify(v);
  return typeof v === "string" ? v : "";
}

/** `scenes/a.html` · `hook/title` · text: a short label for a conflict */
export function conflictLabel(c: Conflict): string {
  const where = c.id ? `${c.file} · ${c.id}` : c.file;
  return `${where} · ${c.field}`;
}

export const KIND_LABEL: Record<ConflictKind, string> = {
  edit_edit: "Both changed it",
  delete_edit: "One deleted it, one changed it",
  add_add: "Both added it",
  move_edit: "One moved it, one deleted it",
  binary: "File changed on both sides",
  parse: "Result would not be valid",
};
