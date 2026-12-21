/**
 * Keyboard shortcuts of the shell (the Player keeps its own single-key editor shortcuts: Space/K, arrows, V/P/B/D,
 * L, Home/End, Esc). Chosen to avoid browser-reserved chords (Ctrl+1…8, Ctrl+Shift+R/N/I/J, Ctrl+W/T).
 */
export const SHORTCUTS = {
  palette: "Ctrl K",
  modeDirect: "Ctrl Shift 1",
  modeReview: "Ctrl Shift 2",
  modeStoryboard: "Ctrl Shift 3",
  openProject: "Ctrl O",
  newProject: "Ctrl Alt N",
  render: "Ctrl Shift E",
  toggleNavigator: "Ctrl B",
  toggleAgent: "Ctrl Alt A",
  toggleInspector: "Ctrl Alt I",
  saveLayout: "Ctrl Alt S",
  undo: "Ctrl Z",
  redo: "Ctrl Shift Z",
  shortcuts: "?",
} as const;
export type ShortcutId = keyof typeof SHORTCUTS;

export interface KeyLike {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

/** "Ctrl Shift 1" → matches Ctrl (or ⌘) + Shift + the 1 key (by code, so Shift does not change the digit) */
export function matchShortcut(chord: string, e: KeyLike): boolean {
  if (chord === "?") return e.key === "?" && !e.ctrlKey && !e.metaKey && !e.altKey;
  const parts = chord.split(" ");
  const key = parts[parts.length - 1]!;
  const want = { ctrl: parts.includes("Ctrl"), shift: parts.includes("Shift"), alt: parts.includes("Alt") };
  if (want.ctrl !== (e.ctrlKey || e.metaKey) || want.shift !== e.shiftKey || want.alt !== e.altKey) return false;
  if (/^[0-9]$/.test(key)) return e.code === `Digit${key}` || e.key === key;
  if (/^[A-Z]$/.test(key)) return e.code === `Key${key}` || e.key.toUpperCase() === key;
  return e.key === key;
}

export function findShortcut(e: KeyLike): ShortcutId | null {
  for (const [id, chord] of Object.entries(SHORTCUTS)) if (matchShortcut(chord, e)) return id as ShortcutId;
  return null;
}
