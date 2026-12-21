/**
 * Project source files the Studio code editor reads and writes (`files.list`, `files.read`, `files.write`).
 * Scenes and shared code only: HTML, CSS and JS, plus the recipe params file. The path rules live here so the client
 * and every runtime refuse the same paths; a runtime adds the physical checks (no symlink on the way, inside the
 * project) on top of this lexical check.
 */
import { z } from "zod";

/** the recipe lock that holds a recipe project's params (`mosio.recipe-lock/1`) */
export const PARAMS_FILE = "recipe.lock.json";
/** largest file the editor reads or writes (bytes of UTF-8) */
export const FILE_MAX_BYTES = 1024 * 1024;
export const EDITABLE_EXTENSIONS = ["html", "css", "js", "mjs"] as const;

/** top-level directories the editor may touch (the Core's `write-file` has the same list) */
export const EDITABLE_DIRS = ["scenes", "shared", "assets"] as const;

/** names the Core's revision store ignores (`revision::ignored`): a change there would be written but never recorded */
export function ignoredByCore(name: string): boolean {
  return (
    name.startsWith(".tmp") ||
    [".git", ".hg", ".svn", "node_modules", ".DS_Store", "Thumbs.db", "4913"].includes(name) ||
    name.startsWith("._") ||
    name.endsWith("~") ||
    (name.startsWith(".") && /\.(swp|swx|swo)$/.test(name))
  );
}

/** why a path is not an editable project file, or null when it is (same rules as the Core's `mosio edit write-file`) */
export function pathProblem(path: string): string | null {
  if (!path || path.length > 256) return "the path is empty or longer than 256 characters";
  if (path.includes("\\") || path.includes("\0")) return "the path has a backslash or a NUL";
  if (path.startsWith("/")) return "the path must be relative to the project";
  const parts = path.split("/");
  if (parts.some((c) => c === "" || c === "." || c === "..")) return "the path has an empty, '.' or '..' component";
  if (parts.some((c) => c.startsWith("."))) return "hidden files and directories (.mosio, .git, ...) are not editable";
  const ign = parts.find(ignoredByCore);
  if (ign) return `the revision store ignores ${ign}, so a change there would not be recorded`;
  if (path === PARAMS_FILE) return null;
  if (parts.length < 2 || !(EDITABLE_DIRS as readonly string[]).includes(parts[0]!)) return `only files below ${EDITABLE_DIRS.map((d) => d + "/").join(", ")} (and ${PARAMS_FILE}) are editable`;
  const ext = parts[parts.length - 1]!.split(".").pop()?.toLowerCase() ?? "";
  if (!(EDITABLE_EXTENSIONS as readonly string[]).includes(ext)) return `only ${EDITABLE_EXTENSIONS.map((e) => "." + e).join(", ")} files are editable`;
  return null;
}

export const EditablePath = z.string().superRefine((p, ctx) => {
  const why = pathProblem(p);
  if (why) ctx.addIssue({ code: "custom", message: why });
});

export type FileRole = "scene" | "shared" | "script" | "style" | "params";
export const FileEntry = z.object({ path: z.string(), size: z.int().nonnegative(), role: z.enum(["scene", "shared", "script", "style", "params"]) });
export type FileEntryData = z.infer<typeof FileEntry>;

/** a file's role from its path and the manifest's scene and shared lists */
export function fileRole(path: string, scenes: readonly string[], shared: readonly string[]): FileRole {
  if (path === PARAMS_FILE) return "params";
  if (scenes.includes(path)) return "scene";
  if (shared.includes(path)) return "shared";
  return path.toLowerCase().endsWith(".css") ? "style" : path.toLowerCase().endsWith(".html") ? "scene" : "script";
}
