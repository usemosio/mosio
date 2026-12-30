#!/usr/bin/env node
// Build the npm packages from a finished build of the repository and `npm pack` them. Publishes nothing.
//
//   node packaging/npm/build.mjs [--version X.Y.Z] [--bin-dir target/release] [--out out/npm] [--no-strip]
//                                [--platform win32-x64] [--optional-platforms linux-x64,win32-x64] [--mnext-dir out/mnext]
//
// --platform: the platform package to build (default: this machine's `${process.platform}-${process.arch}`).
// --optional-platforms: the platform packages @usemosio/cli lists as optionalDependencies (default: only --platform).
// --mnext-dir: a folder with the mnext program, gl/ (ANGLE's libraries) and on Windows the Visual C++ runtime DLLs, put
// beside mosio in bin/.
// A release builds every platform on its own runner and packs the launcher once with the full list.
//
// Needs (all produced by the normal build): target/release/{mosio,mosio-agent} and apps/studio/dist (`npm run build:studio`).
// The Studio host is inside the mosio binary: the platform package carries no node_modules.
// Output: <out>/usemosio-cli-<version>.tgz (launcher) and <out>/usemosio-cli-linux-x64-<version>.tgz (binaries, kit, Studio), plus <out>/packages.json
// (names, versions, sizes, sha256, file counts).
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync, chmodSync } from "node:fs";
import { dirname, join, resolve, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");

function arg(name, dflt) {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? dflt : process.argv[i + 1];
}
const flag = (n) => process.argv.includes(`--${n}`);

const cargoVersion = /^version\s*=\s*"([^"]+)"/m.exec(readFileSync(join(repo, "crates/mosio/Cargo.toml"), "utf8"))?.[1];
const version = arg("version", cargoVersion);
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version ?? "")) throw new Error(`bad version ${version}`);
const binDir = resolve(repo, arg("bin-dir", "target/release"));
const out = resolve(repo, arg("out", "out/npm"));
const stage = join(out, "stage");
const SUPPORTED = { "linux-x64": ["linux", "x64"], "win32-x64": ["win32", "x64"], "darwin-arm64": ["darwin", "arm64"], "darwin-x64": ["darwin", "x64"] };
const PLATFORM = arg("platform", `${process.platform}-${process.arch}`);
if (!SUPPORTED[PLATFORM]) throw new Error(`unsupported --platform ${PLATFORM} (one of ${Object.keys(SUPPORTED).join(", ")})`);
const [OS, CPU] = SUPPORTED[PLATFORM];
const EXE = OS === "win32" ? ".exe" : "";
const OPTIONAL = arg("optional-platforms", PLATFORM).split(",").filter(Boolean);
for (const k of OPTIONAL) if (!SUPPORTED[k]) throw new Error(`unsupported platform ${k} in --optional-platforms`);
const platName = `@usemosio/cli-${PLATFORM}`;
// mosio-agent's jail is Linux-only (bubblewrap); elsewhere the package carries mosio alone until the agent builds there
const BINS = existsSync(join(binDir, `mosio-agent${EXE}`)) || OS === "linux" ? ["mosio", "mosio-agent"] : ["mosio"];

const need = (p, hint) => { if (!existsSync(p)) throw new Error(`missing ${relative(repo, p) || p}: ${hint}`); };
for (const b of BINS) need(join(binDir, `${b}${EXE}`), "cargo build --release --locked -p mosio --features mosio/transcribe -p mosio-agent");
need(join(repo, "apps/studio/dist/index.html"), "npm run build:studio");

rmSync(out, { recursive: true, force: true });
mkdirSync(stage, { recursive: true });

// ---- the platform package: binaries + kit + Studio -------------------------------------------------------------
const plat = join(stage, `cli-${PLATFORM}`);
mkdirSync(join(plat, "bin"), { recursive: true });
// a Mac package built on Linux (scripts/macos-cross-build.sh)
const crossMac = OS === "darwin" && process.platform !== "darwin";
// stripping invalidates the linker's ad-hoc signature, and Apple silicon kills an unsigned binary: sign it again
// (ad hoc, no identity; docs/design/macos.md) and check it
const signMac = (file, id) => {
  if (crossMac) {
    execFileSync("rcodesign", ["sign", "--binary-identifier", id, file], { stdio: ["ignore", "ignore", "inherit"] });
    execFileSync("python3", ["-I", join(repo, "packaging/macos-cross/verify-adhoc.py"), file], { stdio: "inherit" });
  } else {
    execFileSync("codesign", ["--force", "--sign", "-", file], { stdio: "inherit" });
    execFileSync("codesign", ["--verify", "--strict", file], { stdio: "inherit" });
  }
};
for (const name of BINS) {
  const b = `${name}${EXE}`;
  cpSync(join(binDir, b), join(plat, "bin", b));
  if (OS !== "win32") chmodSync(join(plat, "bin", b), 0o755);
  // MSVC release binaries keep their debug info in a separate .pdb; Apple's strip has no --strip-unneeded (-x keeps
  // the global symbols a Mach-O needs)
  // a Mac package built on Linux strips with llvm-strip, which reads Mach-O, and signs with rcodesign; neither may be
  // missing there, since Apple silicon kills an unsigned binary
  if (OS !== "win32" && !flag("no-strip")) {
    const strip = crossMac ? process.env.LLVM_STRIP || "llvm-strip" : "strip";
    const r = spawnSync(strip, OS === "darwin" ? ["-x", join(plat, "bin", b)] : ["--strip-unneeded", join(plat, "bin", b)], { stdio: "inherit" });
    if (r.error && crossMac) throw new Error(`${strip} not available (${r.error.code}): a Mac package built here needs it`);
    if (r.error) console.error(`strip not available (${r.error.code}); shipping ${b} unstripped`);
    if (crossMac && r.status) throw new Error(`${strip} ${b} failed`);
  }
  if (OS === "darwin") signMac(join(plat, "bin", b), name);
}

// mosio looks for mnext beside its own executable, and mnext for gl/ beside its own
const mnextDir = arg("mnext-dir");
if (mnextDir) {
  if (crossMac) throw new Error("--mnext-dir: a Mac package with mnext is built on a Mac");
  const dir = resolve(repo, mnextDir);
  const mnext = `mnext${EXE}`;
  const libs = ["libEGL", "libGLESv2"].map((l) => `${l}.${{ linux: "so", darwin: "dylib", win32: "dll" }[OS]}`);
  // what mnext.exe needs and Windows does not have by itself (it has it with the Visual C++ redistributable)
  const runtime = OS === "win32" ? ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"] : [];
  for (const f of [mnext, ...runtime, ...libs.map((l) => `gl/${l}`)]) need(join(dir, f), "the mnext jobs of .github/workflows/npm-package.yml");
  for (const f of [mnext, ...runtime]) cpSync(join(dir, f), join(plat, "bin", f));
  cpSync(join(dir, "gl"), join(plat, "bin", "gl"), { recursive: true });
  // the licence texts of what is linked into mnext (THIRD_PARTY_NOTICES.md)
  cpSync(join(repo, "packaging", "mnext-licenses"), join(plat, "bin", "mnext-licenses"), { recursive: true });
  cpSync(join(repo, "experiments/mnext/engine-data/hyb/LICENSE.txt"), join(plat, "bin", "mnext-licenses", "HYPHENATION.txt"));
  if (OS !== "win32") {
    chmodSync(join(plat, "bin", mnext), 0o755); // an Actions artifact does not keep the executable bit
    if (!flag("no-strip")) execFileSync("strip", [OS === "darwin" ? "-x" : "--strip-unneeded", join(plat, "bin", mnext)], { stdio: "inherit" });
  }
  if (OS === "darwin") {
    signMac(join(plat, "bin", mnext), "mnext");
    for (const l of libs) signMac(join(plat, "bin", "gl", l), l);
  }
}

const skip = (src) => {
  const parts = relative(repo, src).split(sep);
  return !parts.some((p) => p === "node_modules" || p === ".git" || p === "out" || p === ".mosio-home") && !/\.(mp4|mov|webm|mkv)$/.test(src);
};
const copy = (rel) => cpSync(join(repo, rel), join(plat, rel), { recursive: true, filter: skip });
// the kit `scripts/install.sh --download` expects, plus what `mosio studio` reads from it
for (const rel of ["toolchain.lock.json", "scripts", "primitives", "skills", "fixtures", "apps/studio/dist", "crates/mosio/src/runtime.js", "crates/mosio/src/adapters", "THIRD_PARTY_NOTICES.md", "LICENSE-MIT", "LICENSE-APACHE"]) {
  mkdirSync(dirname(join(plat, rel)), { recursive: true });
  copy(rel);
}
const common = {
  version,
  license: "MIT OR Apache-2.0",
  repository: { type: "git", url: "git+https://github.com/usemosio/mosio.git" },
  homepage: "https://mosio.me",
  publishConfig: { access: "public" },
};
writeFileSync(join(plat, "package.json"), JSON.stringify({
  name: platName,
  ...common,
  description: `Prebuilt ${BINS.join(" and ")} binaries, the kit and the Studio for ${PLATFORM} (installed by @usemosio/cli; not meant to be used alone).`,
  os: [OS],
  cpu: [CPU],
  ...(OS === "linux" ? { libc: ["glibc"] } : {}),
  files: ["bin", "toolchain.lock.json", "scripts", "primitives", "skills", "fixtures", "apps", "crates", "THIRD_PARTY_NOTICES.md", "LICENSE-MIT", "LICENSE-APACHE"],
}, null, 2) + "\n");

// ---- the main package: the launcher ----------------------------------------------------------------------------
const cli = join(stage, "cli");
cpSync(join(here, "cli"), cli, { recursive: true });
for (const f of ["LICENSE-MIT", "LICENSE-APACHE"]) cpSync(join(repo, f), join(cli, f)); // npm only auto-includes files named LICENSE*.*
// the release notes travel with the package: mosio.me/changelog reads them from the newest version on npm (usemosio/web)
cpSync(join(repo, "CHANGELOG.md"), join(cli, "CHANGELOG.md"));
// the first-run notice points here ("see docs/TELEMETRY.md"): the page travels with the package, so the notice's path resolves without the repository
mkdirSync(join(cli, "docs"), { recursive: true });
cpSync(join(repo, "docs", "TELEMETRY.md"), join(cli, "docs", "TELEMETRY.md"));
const cj = JSON.parse(readFileSync(join(cli, "package.json"), "utf8"));
cj.version = version;
cj.optionalDependencies = Object.fromEntries(OPTIONAL.map((k) => [`@usemosio/cli-${k}`, version]));
writeFileSync(join(cli, "package.json"), JSON.stringify(cj, null, 2) + "\n");

// ---- pack --------------------------------------------------------------------------------------------------------
const packed = [];
for (const dir of [plat, cli]) {
  const name = JSON.parse(readFileSync(join(dir, "package.json"), "utf8")).name;
  const raw = execFileSync("npm", ["pack", "--json", "--pack-destination", out], { cwd: dir, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], shell: process.platform === "win32" });
  const info = JSON.parse(raw)[0];
  const file = join(out, info.filename);
  packed.push({
    name, version, file: info.filename, bytes: statSync(file).size, unpacked_bytes: info.unpackedSize, entries: info.entryCount,
    sha256: createHash("sha256").update(readFileSync(file)).digest("hex"),
  });
}
writeFileSync(join(out, "packages.json"), JSON.stringify(packed, null, 2) + "\n");
rmSync(stage, { recursive: true, force: true });
console.log(JSON.stringify(packed, null, 2));
