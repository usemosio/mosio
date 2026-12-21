#!/usr/bin/env node
/**
 * Design tokens and icons from Wonder.
 *   npm run ui:tokens                      regenerate src/generated/* from wonder/export.json
 *   npm run ui:tokens:check                CI drift check: generated files must equal generate(wonder/export.json)
 *   node … tokens.ts --diff <fresh.json>   compare a fresh Wonder export with the committed snapshot
 *
 * CI cannot call Wonder (the MCP tools need an authenticated agent session), so the committed snapshot is the
 * reference. Refreshing it: an agent reads Wonder (get_design_context designTokens + get_icons with every name),
 * writes the records verbatim into the same shape, runs `--diff` to review the drift, then `ui:tokens`.
 */
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { diffExports, generate, type WonderExport } from "../src/tokens/generate.ts";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (p: string) => JSON.parse(readFileSync(p, "utf8")) as WonderExport;
const snapshot = read(join(root, "wonder/export.json"));
const args = process.argv.slice(2);

if (args[0] === "--diff") {
  const fresh = read(args[1] ?? "");
  const d = diffExports(snapshot, fresh);
  console.log(JSON.stringify(d, null, 2));
  const n = d.added.length + d.removed.length + d.changed.length;
  console.error(n ? `ui:tokens: ${n} difference(s) between the fresh Wonder export and wonder/export.json` : "ui:tokens: no drift");
  process.exit(n ? 1 : 0);
}

const files = generate(snapshot);
if (args[0] === "--check") {
  const stale: string[] = [];
  for (const [rel, content] of Object.entries(files)) {
    let current = "";
    try {
      current = readFileSync(join(root, rel), "utf8");
    } catch {
      /* missing */
    }
    if (current !== content) stale.push(rel);
  }
  if (stale.length) {
    console.error(`ui:tokens:check FAILED: ${stale.join(", ")} differ from generate(wonder/export.json). Run \`npm run ui:tokens\` and commit.`);
    process.exit(1);
  }
  console.log(`ui:tokens:check ok: ${snapshot.tokens.length} tokens, ${snapshot.icons.length} Wonder icons, ${Object.keys(files).length} generated files match`);
  process.exit(0);
}

for (const [rel, content] of Object.entries(files)) {
  mkdirSync(dirname(join(root, rel)), { recursive: true });
  writeFileSync(join(root, rel), content);
}
console.log(`ui:tokens: wrote ${Object.keys(files).join(", ")}`);
