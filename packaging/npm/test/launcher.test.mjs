// node --test packaging/npm/test
import test from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isEphemeral, platformPackage, defaultHome, binPath } from "../cli/lib/launcher.mjs";

test("npx cache paths are ephemeral, global installs are not", () => {
  assert.ok(isEphemeral("/home/u/.npm/_npx/abc123/node_modules/@usemosio/cli-linux-x64", {}));
  assert.ok(!isEphemeral("/home/u/.npm-global/lib/node_modules/@usemosio/cli-linux-x64", {}));
  assert.ok(isEphemeral("/anywhere", { MOSIO_STABLE: "1" }));
});

test("platform and home defaults", () => {
  assert.equal(platformPackage("linux", "x64").name, "@usemosio/cli-linux-x64");
  assert.equal(platformPackage("win32", "x64").name, "@usemosio/cli-win32-x64");
  assert.equal(platformPackage("darwin", "arm64").name, "@usemosio/cli-darwin-arm64");
  assert.equal(platformPackage("linux", "arm64").name, undefined);
  assert.equal(defaultHome({ MOSIO_HOME: "/x" }), "/x");
  assert.equal(defaultHome({ XDG_DATA_HOME: "/d" }, "linux"), join("/d", "mosio", "home"));
  assert.equal(defaultHome({ LOCALAPPDATA: "/L", XDG_DATA_HOME: "/d" }, "win32"), join("/L", "mosio", "home"));
  assert.equal(binPath("/r", "mosio", "win32"), join("/r", "bin", "mosio.exe"));
  assert.equal(binPath("/r", "mosio", "linux"), join("/r", "bin", "mosio"));
});

test("the first-run notice's docs/TELEMETRY.md travels with the launcher package", () => {
  const here = fileURLToPath(new URL(".", import.meta.url));
  const pkg = JSON.parse(readFileSync(join(here, "..", "cli", "package.json"), "utf8"));
  assert.ok(pkg.files.includes("docs/TELEMETRY.md"), "listed in files");
  assert.ok(existsSync(join(here, "..", "..", "..", "docs", "TELEMETRY.md")), "the source page exists");
  assert.match(readFileSync(join(here, "..", "build.mjs"), "utf8"), /docs", "TELEMETRY\.md"/, "build.mjs copies it");
  const readme = readFileSync(join(here, "..", "cli", "README.md"), "utf8");
  assert.match(readme, /docs\/TELEMETRY\.md/, "the README names it");
  // npmjs.com rewrites relative links to the (private) repository, where they 404
  assert.doesNotMatch(readme, /\]\((?!https?:)[^)]*\)/, "no relative links in the npm README");
});
