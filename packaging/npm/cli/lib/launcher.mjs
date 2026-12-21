// The `mosio` command of the npm package: a thin shim. It finds the platform package that carries the native binaries
// and runs the binary. Everything else (every command, `mosio setup`, the first-run toolchain download) is Rust.
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { cpSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);

const PLATFORMS = {
  "linux-x64": "@usemosio/cli-linux-x64",
  "win32-x64": "@usemosio/cli-win32-x64",
  "darwin-arm64": "@usemosio/cli-darwin-arm64",
  "darwin-x64": "@usemosio/cli-darwin-x64",
};

/** A binary of the platform package (`mosio.exe` on Windows). */
export const binPath = (root, name, platform = process.platform) => join(root, "bin", platform === "win32" ? `${name}.exe` : name);

const err = (m) => process.stderr.write(m.endsWith("\n") ? m : m + "\n");

export function platformPackage(platform = process.platform, arch = process.arch) {
  return { key: `${platform}-${arch}`, name: PLATFORMS[`${platform}-${arch}`] };
}

/** The directory of the installed platform package (its bin/ holds mosio and mosio-agent). */
export function findRoot() {
  if (process.env.MOSIO_PLATFORM_ROOT) return process.env.MOSIO_PLATFORM_ROOT;
  const { key, name } = platformPackage();
  if (!name) {
    err(`mosio: ${key} is not supported yet. Supported: ${Object.keys(PLATFORMS).join(", ")}.\n` +
        `       Other systems can run Mosio in a container: see docs/INSTALL.md.`);
    process.exit(1);
  }
  try {
    return dirname(require.resolve(`${name}/package.json`));
  } catch {
    err(`mosio: the platform package ${name} is not installed.\n` +
        `       It is an optional dependency of @usemosio/cli: reinstall without --omit=optional / --no-optional,\n` +
        `       or install it next to the CLI: npm i -g ${name}`);
    process.exit(1);
  }
}

/** Per-user data directory: %LOCALAPPDATA% on Windows, $XDG_DATA_HOME or ~/.local/share elsewhere. */
export function dataDir(env = process.env, platform = process.platform) {
  if (platform === "win32") return env.LOCALAPPDATA || join(homedir(), "AppData", "Local");
  return env.XDG_DATA_HOME || join(homedir(), ".local", "share");
}

export function defaultHome(env = process.env, platform = process.platform) {
  if (env.MOSIO_HOME) return env.MOSIO_HOME;
  return join(dataDir(env, platform), "mosio", "home");
}

/** Running from the `npx` cache: that directory can be pruned, so MCP configs must not point into it. */
export function isEphemeral(root, env = process.env) {
  if (env.MOSIO_STABLE === "1") return true;
  if (env.MOSIO_STABLE === "0") return false;
  return /[\\/]_npx[\\/]/.test(root);
}

export function stableDir(version, env = process.env, platform = process.platform) {
  return join(dataDir(env, platform), "mosio", "npm", version);
}

/** Copy the platform package to a directory that outlives the npx cache. Returns the new root. */
export function makeStable(root, env = process.env) {
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  const dest = stableDir(pkg.version, env);
  if (existsSync(join(dest, ".complete"))) return dest;
  const tmp = `${dest}.tmp-${process.pid}`;
  rmSync(tmp, { recursive: true, force: true });
  mkdirSync(dirname(dest), { recursive: true });
  cpSync(root, tmp, { recursive: true, dereference: true });
  writeFileSync(join(tmp, ".complete"), `${pkg.version}\n`);
  rmSync(dest, { recursive: true, force: true });
  renameSync(tmp, dest);
  return dest;
}

function childEnv(root, home, env = process.env) {
  return { ...env, MOSIO_HOME: home, MOSIO_KIT: env.MOSIO_KIT || root, MOSIO_NODE: env.MOSIO_NODE || process.execPath };
}

/**
 * Pass signals on to the child. On Windows the child shares this console and gets Ctrl-C itself (and cancels
 * cleanly); `child.kill` there would be TerminateProcess, so the launcher only stays alive until the child exits.
 */
function forwardSignals(child) {
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.on(sig, () => { if (process.platform !== "win32") child.kill(sig); });
  }
}

function run(bin, args, env) {
  const child = spawn(bin, args, { stdio: "inherit", env });
  forwardSignals(child);
  child.on("error", (e) => { err(`mosio: cannot start ${bin}: ${e.message}`); process.exit(127); });
  child.on("exit", (code, signal) => {
    if (signal) { process.removeAllListeners(signal); process.kill(process.pid, signal); } else process.exit(code ?? 1);
  });
}

export async function main(argv = process.argv.slice(2)) {
  let root = findRoot();
  const env = childEnv(root, defaultHome());
  // `mosio mcp install` records the absolute path of the running binary in the agent's config: never an npx cache path
  const isMcpInstall = argv.includes("mcp") && (argv.includes("install") || argv.includes("uninstall"));
  if (isMcpInstall && isEphemeral(root)) {
    if (argv.includes("--dry-run")) {
      err(`mosio: running from a temporary npx directory; a real install first copies itself to ${stableDir(JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version)} (this dry run shows the temporary paths)`);
    } else {
      root = makeStable(root);
      err(`mosio: copied the install to ${root} so the agent configs do not point into the npx cache`);
    }
    env.MOSIO_KIT = root;
  }
  run(binPath(root, "mosio"), argv, env);
}

/** `mosio-agent ...`: run the platform package's agent host. */
export function runAgent(argv) {
  const root = findRoot();
  run(binPath(root, "mosio-agent"), argv, childEnv(root, defaultHome()));
}
