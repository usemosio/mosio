/**
 * What changed between two versions, in the words the Perubahan tab and the scene marks use. Pure: the engine's
 * change set (`revisions.diff`) and the two scene lists in, marks and lines out.
 */
import type { SceneMark, ChangeItem, VersionDelta } from "./model.ts";

interface SceneRef {
  id: string;
  src?: string;
  start_frame: number;
  frames: number;
}
interface ChangeLike {
  file: string;
  kind: string;
  fields?: unknown;
  id?: string;
}
interface ChangeSetLike {
  changes: ChangeLike[];
  affected_scenes: string[];
  whole_project?: boolean;
}

/** a change in plain words (Indonesian, like the rest of the version views) */
export function describeChange(c: ChangeLike): string {
  const fields = Array.isArray(c.fields) ? (c.fields as string[]) : [];
  if (c.kind === "added") return "berkas baru";
  if (c.kind === "removed") return "berkas dihapus";
  if (c.kind === "element_changed") {
    if (fields.includes("exists")) return "elemen ditambah atau dihapus";
    const parts: string[] = [];
    if (fields.includes("text")) parts.push("teks diubah");
    if (fields.some((f) => f.startsWith("style:"))) parts.push("tampilan diubah");
    if (fields.some((f) => f === "order" || f === "parent")) parts.push("urutan diubah");
    return parts.join(", ") || "elemen diubah";
  }
  if (c.kind === "value_changed") return "pengaturan diubah";
  return "isi diubah";
}

export function buildDelta(to: string, from: string, set: ChangeSetLike, scenesTo: readonly SceneRef[], scenesFrom: readonly SceneRef[]): VersionDelta {
  const before = new Set(scenesFrom.map((s) => s.id));
  const marks: Record<string, SceneMark> = {};
  for (const s of scenesTo) if (!before.has(s.id)) marks[s.id] = "new";
  // a scene is changed when its own file changed or its length did; a shared file or the manifest is not a change to every scene
  const was = new Map(scenesFrom.map((s) => [s.id, s]));
  for (const s of scenesTo) {
    const old = was.get(s.id);
    if (old && !marks[s.id] && (old.frames !== s.frames || set.changes.some((c) => c.file === s.src))) marks[s.id] = "changed";
  }
  const items: ChangeItem[] = [];
  const bySrc = new Map(scenesTo.map((s) => [s.src, s]));
  for (const s of scenesTo) {
    if (marks[s.id] === "new") items.push({ sceneId: s.id, frame: s.start_frame, text: "scene baru" });
  }
  for (const s of scenesTo) {
    if (marks[s.id] !== "changed") continue;
    const own = set.changes.filter((c) => bySrc.get(c.file) === s);
    const words = [...new Set(own.map(describeChange))];
    items.push({ sceneId: s.id, frame: s.start_frame, text: words.length ? words.join(", ") : "berubah" });
  }
  const gone = scenesFrom.filter((s) => !scenesTo.some((t) => t.id === s.id));
  for (const s of gone) items.push({ sceneId: null, frame: null, text: `scene ${s.id} dihapus` });
  if (set.changes.some((c) => !scenesTo.some((s) => s.src === c.file) && c.file !== "mosio.json" && !c.file.startsWith("review/"))) items.push({ sceneId: null, frame: null, text: "berkas bersama diubah (bisa memengaruhi seluruh video)" });
  return { to, from, marks, items, scenes: scenesTo.length };
}

export const countMarks = (d: VersionDelta) => {
  const v = Object.values(d.marks);
  const changed = v.filter((m) => m === "changed").length;
  const added = v.filter((m) => m === "new").length;
  return { changed, added, same: Math.max(0, d.scenes - changed - added) };
};
