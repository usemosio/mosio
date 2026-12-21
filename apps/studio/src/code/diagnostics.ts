/**
 * `mosio check` findings → editor diagnostics. The Core names the place inside the message
 * (`scene 'features' scenes/03-features.html:31: <what>`) and puts the computed fix in `fix`; this turns that into
 * { file, line } records for the Problems list and into CodeMirror-shaped diagnostics for the open file.
 * Pure: no DOM, no CodeMirror import, so it runs under vitest in node.
 */
import type { FindingData } from "@mosio/protocol";

export type ProblemSeverity = "error" | "warning" | "info";

export interface Problem {
  code: string;
  severity: ProblemSeverity;
  /** project-relative file, or null when the finding names none (project-level problems) */
  file: string | null;
  /** 1-based line, or null */
  line: number | null;
  scene: string | null;
  /** the finding's text without the scene/file/line prefix */
  message: string;
  fix: string | null;
}

/** `scene 'id' path/file.ext:LINE[:COL]: text`, or a bare `path/file.ext:LINE` anywhere in the message */
const SCENE_PREFIX = /^scene '([^']+)'\s+/;
const LOCATION = /([A-Za-z0-9_./-]+\.(?:html|css|js|mjs|json)):(\d+)(?::\d+)?(?::\s*|\s+|$)/;

export function parseFinding(f: FindingData): Problem {
  const detail = f.detail ?? "";
  const scene = SCENE_PREFIX.exec(detail)?.[1] ?? f.scene_id ?? null;
  const loc = LOCATION.exec(detail);
  const message = loc && loc.index <= (SCENE_PREFIX.exec(detail)?.[0].length ?? 0) ? detail.slice(loc.index + loc[0].length) : detail;
  return {
    code: f.code,
    severity: f.severity === "error" ? "error" : f.severity === "info" ? "info" : "warning",
    file: loc?.[1] ?? null,
    line: loc ? Number(loc[2]) : null,
    scene,
    message: message.trim(),
    fix: f.fix ?? null,
  };
}

export const parseFindings = (fs: readonly FindingData[]) => fs.map(parseFinding);

/** errors first, then warnings, then info; stable inside a group by file and line */
export function sortProblems(ps: readonly Problem[]): Problem[] {
  const rank = { error: 0, warning: 1, info: 2 } as const;
  return [...ps].sort((a, b) => rank[a.severity] - rank[b.severity] || (a.file ?? "").localeCompare(b.file ?? "") || (a.line ?? 0) - (b.line ?? 0));
}

export interface EditorDiagnostic {
  from: number;
  to: number;
  severity: ProblemSeverity;
  message: string;
  source: string;
}

/** `Code: message` plus the computed fix on its own line, as shown in the editor tooltip */
export const diagnosticText = (p: Problem) => `${p.code}: ${p.message}${p.fix ? `\nFix: ${p.fix}` : ""}`;

/**
 * Diagnostics of one file. `lineRange(n)` gives the document range of 1-based line n (trimmed to its text) or null
 * when the document has no such line (the file changed since the check): such a finding stays in the Problems list
 * and is not drawn in the editor.
 */
export function toDiagnostics(problems: readonly Problem[], file: string, lineRange: (line: number) => { from: number; to: number } | null): EditorDiagnostic[] {
  const out: EditorDiagnostic[] = [];
  for (const p of problems) {
    if (p.file !== file || p.line === null) continue;
    const r = lineRange(p.line);
    if (!r) continue;
    out.push({ from: r.from, to: Math.max(r.to, r.from), severity: p.severity, message: diagnosticText(p), source: "mosio check" });
  }
  return out;
}

/** problem counts per file (tab badges) */
export function countsByFile(ps: readonly Problem[]): Map<string, { errors: number; warnings: number }> {
  const m = new Map<string, { errors: number; warnings: number }>();
  for (const p of ps) {
    if (!p.file) continue;
    const c = m.get(p.file) ?? { errors: 0, warnings: 0 };
    if (p.severity === "error") c.errors++;
    else if (p.severity === "warning") c.warnings++;
    m.set(p.file, c);
  }
  return m;
}
