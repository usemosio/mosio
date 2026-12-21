import { makeZip } from "./zip.ts";
import type { Example } from "./engine.ts";

/** README.txt inside the zip: how to carry on with the CLI */
export function readmeFor(ex: Example, fontsNote: boolean): string {
  return [
    `${ex.title} (from the Mosio browser playground)`,
    "",
    "This folder is a Mosio project. Continue with the CLI:",
    "",
    "  mosio check .",
    "  mosio render . -o out.mp4",
    "",
    "Install the CLI: https://github.com/usemosio/mosio (docs/INSTALL.md).",
    "",
    "Libraries: mosio.json pins gsap; `mosio doctor` shows whether the pinned libraries are installed.",
    ...(fontsNote
      ? [
          "",
          "Fonts: the scenes use Inter, which is not part of this folder. Put Inter-Regular.otf, Inter-Bold.otf and",
          "Inter-ExtraBold.otf in assets/fonts/ (or edit the \"assets\" list in mosio.json and the @font-face rules in shared/prim.css).",
          "The browser preview used your browser's sans-serif, so text widths differ slightly from a render.",
        ]
      : []),
    "",
  ].join("\n");
}

export function projectZip(ex: Example, files: Record<string, string>, fontsEmbedded: boolean): Uint8Array {
  const entries: Record<string, string> = { [`${ex.id}/README.txt`]: readmeFor(ex, !fontsEmbedded) };
  for (const [path, text] of Object.entries(files)) entries[`${ex.id}/${path}`] = text;
  return makeZip(entries);
}

export function downloadBlob(name: string, bytes: Uint8Array, type = "application/zip") {
  const url = URL.createObjectURL(new Blob([bytes as BlobPart], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
