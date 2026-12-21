/**
 * Makes one scene a self-contained document for the in-browser preview.
 *
 * The CLI serves a project over HTTP (`/shared/x.css`, `/assets/...`, `/_lib/gsap@3.15.1/gsap.min.js`). The browser
 * preview has no server, so the same references are inlined from the project's own files and the bundled, pinned
 * libraries, and the document runs under the srcdoc CSP (no network at all). A reference that cannot be resolved is
 * left out and reported as a warning instead of being fetched.
 */

export interface Libs {
  /** pinned libraries by id, e.g. "gsap@3.15.1" -> source */
  libs: Record<string, string>;
  /** project path -> data URL (only when fonts were embedded at build time) */
  fonts: Record<string, string>;
}

export interface SceneDoc {
  html: string;
  warnings: string[];
}

const dirname = (p: string) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "");

/** project-relative path of `ref` as seen from `from` (a project path), or null for external / non-file references */
export function resolveRef(ref: string, from: string): string | null {
  const clean = ref.split(/[?#]/)[0]!.trim();
  if (!clean || /^[a-z][a-z0-9+.-]*:/i.test(clean) || clean.startsWith("//")) return null;
  const parts = (clean.startsWith("/") ? clean.slice(1) : [dirname(from), clean].filter(Boolean).join("/")).split("/");
  const out: string[] = [];
  for (const s of parts) {
    if (s === "." || s === "") continue;
    if (s === "..") out.pop();
    else out.push(s);
  }
  return out.join("/");
}

/** `/_lib/gsap@3.15.1/gsap.min.js` -> the bundled source, if that exact pinned file is bundled */
function libSource(path: string, libs: Libs): string | undefined {
  const m = /^_lib\/([A-Za-z0-9_.-]+@[A-Za-z0-9_.+-]+)\/(.+)$/.exec(path);
  if (!m) return undefined;
  const [, id, rest] = m;
  return /^gsap@/.test(id!) && rest === "gsap.min.js" ? libs.libs[id!] : undefined;
}

const scriptSafe = (js: string) => js.replace(/<\/script/gi, "<\\/script");
const styleSafe = (css: string) => css.replace(/<\/style/gi, "<\\/style");

function processCss(css: string, cssPath: string, files: Record<string, string>, libs: Libs, warnings: string[]): string {
  const unresolved = new Set<string>();
  // a @font-face whose file is not available is dropped (the font stack falls back) instead of being blocked by the CSP
  const withoutMissing = css.replace(/@font-face\s*\{[^}]*\}/gi, (block) => {
    const urls = [...block.matchAll(/url\(\s*(["']?)([^)"']+)\1\s*\)/gi)].map((m) => resolveRef(m[2]!, cssPath));
    if (urls.some((u) => u && !libs.fonts[u] && !(u in files))) {
      for (const u of urls) if (u && !libs.fonts[u]) unresolved.add(u);
      return "";
    }
    return block;
  });
  for (const u of unresolved) warnings.push(`font ${u} is not bundled; the preview uses the browser's sans-serif`);
  return withoutMissing.replace(/url\(\s*(["']?)([^)"']+)\1\s*\)/gi, (whole, _q, ref: string) => {
    const p = resolveRef(ref, cssPath);
    return p && libs.fonts[p] ? `url("${libs.fonts[p]}")` : whole;
  });
}

/** Inline stylesheets and scripts of `scenePath`'s document. The CLI-only parts of the page runtime are added by the caller. */
export function buildSceneDoc(files: Record<string, string>, scenePath: string, libs: Libs): SceneDoc {
  const html = files[scenePath];
  if (html === undefined) return { html: "", warnings: [`scene file ${scenePath} is missing`] };
  const warnings: string[] = [];
  const seen = new Set<string>();
  const warn = (m: string) => {
    if (!seen.has(m)) (seen.add(m), warnings.push(m));
  };
  const attr = (tag: string, name: string) => new RegExp(`\\b${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s>]+))`, "i").exec(tag)?.slice(1).find((v) => v !== undefined);

  let out = html.replace(/<link\b[^>]*>/gi, (tag) => {
    if (!/\brel\s*=\s*["']?stylesheet/i.test(tag)) return tag;
    const href = attr(tag, "href");
    if (!href) return tag;
    const p = resolveRef(href, scenePath);
    if (p === null) {
      warn(`external stylesheet ${href} is not loaded (the preview makes no network requests)`);
      return "";
    }
    const css = files[p];
    if (css === undefined) {
      warn(`stylesheet ${href} is not in the project`);
      return "";
    }
    const own: string[] = [];
    const text = processCss(css, p, files, libs, own);
    own.forEach(warn);
    return `<style data-src="${p}">${styleSafe(text)}</style>`;
  });

  out = out.replace(/<script\b([^>]*)>\s*<\/script>/gi, (tag, attrs: string) => {
    const src = attr(attrs, "src");
    if (!src) return tag;
    const p = resolveRef(src, scenePath);
    if (p === null) {
      warn(`external script ${src} is not loaded (the preview makes no network requests)`);
      return "";
    }
    const lib = libSource(p, libs);
    const js = lib ?? files[p];
    if (js === undefined) {
      warn(p.startsWith("_lib/") ? `library ${p.slice(5).split("/")[0]} is not bundled in the browser preview; render this scene with the CLI` : `script ${src} is not in the project`);
      return "";
    }
    if (/\btype\s*=\s*["']?module/i.test(attrs)) {
      warn(`module script ${src} is not supported in the browser preview`);
      return "";
    }
    return `<script data-src="${p}">${scriptSafe(js)}</script>`;
  });

  return { html: out, warnings };
}
