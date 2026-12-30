#!/usr/bin/env node
// Fail when a Windows program or library needs a Visual C++ runtime DLL that a clean Windows does not have.
//
//   node scripts/win-runtime-check.mjs <folder>
//
// Reads the import tables (also the delay-loaded ones) of every .exe and .dll under the folder. MSVCP140, VCRUNTIME140
// and their relatives come with the Visual C++ redistributable, not with Windows, so each one that is imported must lie
// beside the file that imports it. msvcrt.dll, ucrtbase.dll and api-ms-win-crt-*.dll are part of Windows 10 and later.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";

const RUNTIME = /^(msvcp|msvcr|vcruntime|vccorlib|vcomp|vcamp|concrt|mfc|mfcm|atl)\d+.*\.dll$|^ucrtbased\.dll$/i;

function imports(file) {
  const b = readFileSync(file);
  const pe = b.length > 64 && b.toString("latin1", 0, 2) === "MZ" ? b.readUInt32LE(60) : -1;
  if (pe < 0 || b.toString("latin1", pe, pe + 4) !== "PE\0\0") throw new Error(`${file} is not a Windows program`);
  const opt = pe + 24;
  if (b.readUInt16LE(opt) !== 0x20b) throw new Error(`${file} is not a 64-bit program`);
  const table = opt + b.readUInt16LE(pe + 20);
  const sections = Array.from({ length: b.readUInt16LE(pe + 6) }, (_, i) => table + i * 40)
    .map((s) => ({ rva: b.readUInt32LE(s + 12), size: b.readUInt32LE(s + 16), raw: b.readUInt32LE(s + 20) }));
  const at = (rva) => {
    const s = sections.find((s) => rva >= s.rva && rva < s.rva + s.size);
    if (!s) throw new Error(`${file}: address ${rva} is in no section`);
    return rva - s.rva + s.raw;
  };
  const names = [];
  // data directory entry, size of a descriptor, where in it the address of the DLL's name is
  for (const [entry, size, name] of [[1, 20, 12], [13, 32, 4]]) {
    const rva = b.readUInt32LE(opt + 112 + entry * 8);
    if (!rva) continue;
    for (let d = at(rva); b.readUInt32LE(d + name); d += size) {
      const n = at(b.readUInt32LE(d + name));
      names.push(b.toString("latin1", n, b.indexOf(0, n)));
    }
  }
  if (!names.length) throw new Error(`${file} imports nothing: its import table was not read`);
  return names;
}

const root = process.argv[2];
if (!root) throw new Error("usage: win-runtime-check.mjs <folder>");
const files = readdirSync(root, { recursive: true }).map((f) => join(root, f)).filter((f) => /\.(exe|dll)$/i.test(f));
if (!files.some((f) => /\.exe$/i.test(f))) throw new Error(`no .exe under ${root}`);
let failed = 0;
for (const f of files.sort()) {
  const all = imports(f);
  const beside = readdirSync(dirname(f)).map((n) => n.toLowerCase()); // Windows ignores case in file names
  const missing = all.filter((n) => RUNTIME.test(n) && !beside.includes(n.toLowerCase()));
  console.log(`${missing.length ? "FAIL" : "PASS"} ${f} (${statSync(f).size} bytes): ${all.join(" ")}`);
  if (missing.length) console.log(`::error::${f} needs ${missing.join(", ")}, which Windows does not have without the Visual C++ redistributable`);
  failed += missing.length;
}
process.exit(failed ? 1 : 0);
