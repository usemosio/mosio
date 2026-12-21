/**
 * Human wording for errors the Studio shows: a short sentence of what happened and what to do, with the raw code and
 * message kept underneath (copyable) for whoever fixes it. Only patterns we can explain reliably are mapped; anything
 * else falls back to the code and message as they came.
 */
export interface HumanError {
  title: string;
  fix?: string;
  raw: string;
}

const RULES: { test: (code: string, msg: string) => boolean; title: string; fix: string }[] = [
  {
    test: (c, m) => /E_BROWSER_SANDBOX_USERNS/.test(c + m) || (/E_BROWSER_CRASHED/.test(c + m) && /No usable sandbox|user namespaces|Failed to move to new namespace/i.test(m)),
    title: "Rendering could not start: this machine blocks the browser sandbox the renderer needs.",
    fix: "On Linux with AppArmor (Ubuntu 23.10+), allow user namespaces for Mosio's renderer, or run in a container started with a profile that allows them. Run `mosio doctor`: its chrome.sandbox_userns check prints the exact commands.",
  },
  {
    test: (c) => /E_BROWSER_CRASHED/.test(c),
    title: "The renderer's browser stopped unexpectedly.",
    fix: "Try again. If it keeps happening, run `mosio doctor` and send its report with the details below.",
  },
  {
    test: (c, m) => /E_EDIT_TEXT_STRUCTURE/.test(c + m),
    title: "This text is built from blocks (lines, nested parts or media), so it can't be edited as text here.",
    fix: "Change it in Code, or use Copy for your agent and ask it to rewrite the text.",
  },
  {
    test: (c, m) => /E_EDIT_TEXT/.test(c + m) && /child elements/i.test(m),
    title: "This text has styled parts inside it (for example a highlighted word), so it can't be replaced as one piece.",
    fix: "Click the part you want to change and edit that, or use Copy for your agent and ask it to rewrite the text.",
  },
  {
    test: (c, m) => /E_NOTES_NO_REVISION/.test(c + m),
    title: "This project has no saved version yet, so the note could not be attached to one.",
    fix: "Studio saves a first version for you when you add a note; if this still shows, add the note again.",
  },
  {
    test: (c, m) => /E_REVISION_CONFLICT/.test(c + m),
    title: "The project changed while you were editing (another edit or your agent got there first).",
    fix: "The view is refreshed; make the change again.",
  },
  {
    test: (_c, m) => /Failed to fetch|NetworkError|ECONNREFUSED/i.test(m),
    title: "Studio could not reach its host.",
    fix: "Check that the Studio host is still running, then try again.",
  },
];

/** a message without the codes it may start with (a code repeated in front of the sentence reads like a crash) */
const bare = (m: string) => m.replace(/^(?:[EW]_[A-Z0-9_]+:\s*)+/, "").trim();

export function humanError(code: string | null | undefined, message: string | null | undefined): HumanError {
  const c = code ?? "";
  const m = message ?? "";
  const raw = [c, m].filter(Boolean).join(": ");
  const r = RULES.find((x) => x.test(c, m));
  if (r) return { title: r.title, fix: r.fix, raw };
  // unmapped: the Core's own sentence, without the code in front (Copy still has it)
  const t = bare(m);
  return { title: t ? t[0]!.toUpperCase() + t.slice(1) : raw || "Something failed.", raw };
}

/** one line for a person: the human sentence (and what to do) for any thrown error; the raw code stays out of sight */
export function userMessage(e: unknown): string {
  const err = e as { code?: string; message?: string } | null;
  const h = humanError(typeof err?.code === "string" ? err.code : null, e instanceof Error ? e.message : String(e));
  return h.fix ? `${h.title} ${h.fix}` : h.title;
}
