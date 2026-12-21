#!/usr/bin/env node
// E2B sandbox driver behind scripts/e2b.sh (E2B JS SDK). See scripts/e2b.sh for usage.
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import { createRequire } from 'node:module'
import { homedir, tmpdir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const prefix = process.env.E2B_SDK_PREFIX || path.join(homedir(), '.local', 'e2b')
const { Sandbox } = createRequire(path.join(prefix, 'package.json'))('e2b')

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..')
// MOSIO_E2B_TEMPLATE, not E2B_TEMPLATE: shared secret stores may set E2B_TEMPLATE for other products.
const TEMPLATE = process.env.MOSIO_E2B_TEMPLATE || 'mosio-engine-ci'
function checkTemplate(t) {
  if (!/^mosio-engine(-|$)/.test(t)) {
    throw new Error(`refusing template '${t}': only mosio-engine* templates run this repo (set MOSIO_E2B_TEMPLATE or --template)`)
  }
  return t
}

// Provenance: what exactly is uploaded. Default = the committed tree (git archive HEAD), so evidence is tied to a
// commit by construction. --dirty uploads the working tree instead and records it as dirty (with a diff hash).
function gitOut(args) { return execFileSync('git', ['-C', REPO, ...args], { encoding: 'utf8', maxBuffer: 1 << 30 }) }
function provenance(dirtyOk) {
  const commit = gitOut(['rev-parse', 'HEAD']).trim()
  const tree = gitOut(['rev-parse', 'HEAD^{tree}']).trim()
  const status = gitOut(['status', '--porcelain', '--untracked-files=normal'])
  const dirty = status.trim().length > 0
  if (dirty && !dirtyOk) {
    die('working tree is dirty; commit first (evidence must be tied to a commit) or pass --dirty to upload the ' +
        'working tree and have the run recorded as dirty:\n' + status, 2)
  }
  const p = { commit, tree, source: dirty ? 'worktree' : 'commit', dirty }
  if (dirty) p.dirty_diff_sha256 = createHash('sha256').update(gitOut(['diff', 'HEAD', '--binary']) + status).digest('hex')
  return p
}
const TAG = 'mosio-engine'                                  // metadata tag=mosio-engine marks our sandboxes
const REMOTE_DIR = process.env.REMOTE_DIR || '/work/mosio'
const JOBS = '/work/jobs'
const DEFAULT_TIMEOUT = '30m', MAX_TIMEOUT_S = 3 * 3600
const POLL_S = Number(process.env.E2B_POLL_S || 10)
// e2b.dev/pricing (2026-11-24), billed per second while running
const RATE_VCPU_S = 0.000014, RATE_GIB_S = 0.0000045

const STATE_DIR = path.join(process.env.XDG_STATE_HOME || path.join(homedir(), '.local', 'state'), 'mosio-e2b')
const STATE = path.join(STATE_DIR, createHash('sha256').update(REPO).digest('hex').slice(0, 12))

const die = (msg, code = 1) => { console.error(`e2b: ${msg}`); process.exit(code) }
const log = (msg) => console.error(`[e2b ${new Date().toISOString().slice(11, 19)}] ${msg}`)
const q = (s) => `'${String(s).replace(/'/g, `'\\''`)}'`
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function seconds(spec) {
  const m = /^(\d+)(s|m|h)?$/.exec(String(spec))
  if (!m) die(`bad duration '${spec}' (use e.g. 90s, 30m, 2h)`, 2)
  const s = Number(m[1]) * { s: 1, m: 60, h: 3600 }[m[2] || 's']
  if (s > MAX_TIMEOUT_S) die(`timeout ${spec} is above the 3h maximum`, 2)
  return s
}

function parse(argv, flags) { // flags: {name: 'bool'|'value'|'list'}
  const o = { _: [] }
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--') { o._.push(...argv.slice(i + 1)); break }
    const k = a.startsWith('--') ? a.slice(2) : null
    if (k && flags[k] === 'bool') o[k] = true
    else if (k && flags[k] === 'value') o[k] = argv[++i]
    else if (k && flags[k] === 'list') (o[k] ||= []).push(argv[++i])
    else if (k) die(`unknown option ${a}`, 2)
    else o._.push(a)
  }
  return o
}

function currentId(explicit) {
  const id = explicit || process.env.MOSIO_E2B_SANDBOX || (fs.existsSync(STATE) && fs.readFileSync(STATE, 'utf8').trim())
  if (!id) die('no sandbox: run `scripts/e2b.sh create` or set MOSIO_E2B_SANDBOX', 2)
  return id
}
const connect = (id) => Sandbox.connect(currentId(id))

async function sh(sbx, cmd, { timeoutS = 120, retries = 3 } = {}) {
  for (let i = 1; ; i++) {
    try {
      return await sbx.commands.run(cmd, { user: 'root', timeoutMs: timeoutS * 1000 })
    } catch (e) {
      if (e?.exitCode !== undefined) return e            // CommandExitError: a real exit status, no retry
      if (i >= retries) throw e
      log(`transport error (${e?.message || e}); retry ${i}/${retries - 1}`)
      await sleep(2000 * i)
    }
  }
}

function costOf(info, secs) {
  return secs * (info.cpuCount * RATE_VCPU_S + (info.memoryMB / 1024) * RATE_GIB_S)
}

// ---------------- subcommands ----------------
async function create(argv) {
  const o = parse(argv, { timeout: 'value', label: 'value', template: 'value' })
  const timeoutS = seconds(o.timeout || DEFAULT_TIMEOUT)
  let git = 'unknown'
  try {
    git = gitOut(['rev-parse', 'HEAD']).trim()
    if (gitOut(['status', '--porcelain']).trim()) git += '-dirty'
  } catch {}
  const sbx = await Sandbox.create(checkTemplate(o.template || TEMPLATE), {
    timeoutMs: timeoutS * 1000,
    lifecycle: { onTimeout: 'kill' },
    metadata: { tag: TAG, label: o.label || 'manual', git },
  }).catch((e) => die(`create failed: ${e?.message || e}` +
    (/greater than/.test(e?.message || '') ? ' (the E2B plan caps sandbox lifetime: Hobby 1h, Pro 24h; pass a shorter --timeout)' : '')))
  const info = await sbx.getInfo()
  fs.mkdirSync(STATE_DIR, { recursive: true })
  fs.writeFileSync(STATE, sbx.sandboxId + '\n')
  log(`created ${sbx.sandboxId} template=${o.template || TEMPLATE} ${info.cpuCount} vCPU / ${info.memoryMB} MB, ` +
      `ends ${info.endAt.toISOString()} (≈ $${costOf(info, 3600).toFixed(3)}/h)`)
  console.log(sbx.sandboxId)
  return sbx
}

async function push(argv, sbx) {
  const po = parse(argv, { sandbox: 'value', dirty: 'bool' })
  sbx ||= await connect(po.sandbox)
  const prov = provenance(!!po.dirty)
  let tgz
  if (prov.source === 'commit') {
    tgz = execFileSync('git', ['-C', REPO, 'archive', '--format=tar.gz', prov.commit], { maxBuffer: 1 << 30 })
  } else {
    const files = execFileSync('git', ['-C', REPO, 'ls-files', '-co', '--exclude-standard', '-z'])
    tgz = execFileSync('tar', ['--null', '-czf', '-', '-C', REPO, '-T', '-'], { input: files, maxBuffer: 1 << 30 })
  }
  const sha = createHash('sha256').update(tgz).digest('hex')
  prov.archive_sha256 = sha
  await sbx.files.write('/tmp/mosio-src.tgz', new Blob([tgz]), { user: 'root', requestTimeoutMs: 300_000 })
  // replace the tree but keep build output, pinned binaries and run output; -m: mtime = now, so cargo
  // always sees pushed sources as newer than the artifacts it already has
  const r = await sh(sbx, `set -e; [ "$(sha256sum /tmp/mosio-src.tgz | cut -d' ' -f1)" = ${sha} ] || { echo checksum mismatch; exit 1; }
    mkdir -p ${q(REMOTE_DIR)} && cd ${q(REMOTE_DIR)}
    find . -mindepth 1 -maxdepth 1 ! -name target ! -name .mosio-home ! -name out -exec rm -rf {} +
    tar -xzmf /tmp/mosio-src.tgz && rm -f /tmp/mosio-src.tgz && echo "pushed $(find . -path ./target -prune -o -path ./out -prune -o -type f -print | wc -l) files"`)
  if (r.exitCode !== 0) die(`push failed: ${r.stdout}${r.stderr}`)
  // the job can read what it is running: MOSIO_PROVENANCE / .mosio-provenance.json in the work dir
  await sbx.files.write(`${REMOTE_DIR}/.mosio-provenance.json`, JSON.stringify(prov, null, 2) + '\n', { user: 'root' })
  log(`${r.stdout.trim()} to ${REMOTE_DIR} (${(tgz.length / 1024).toFixed(0)} KiB, sha256 ${sha.slice(0, 12)}, ` +
      `${prov.source} ${prov.commit.slice(0, 12)}${prov.dirty ? ' DIRTY' : ''})`)
  return prov
}

async function startJob(sbx, cmd) {
  const job = `j${Date.now().toString(36)}`
  const body = `cd ${q(REMOTE_DIR)} && nice -n 10 bash -c ${q(cmd)}`
  const r = await sh(sbx, `mkdir -p ${JOBS} && printf '%s\\n' ${q(body)} > ${JOBS}/${job}.sh && touch ${JOBS}/${job}.log`)
  if (r.exitCode !== 0) die(`could not start job: ${r.stderr}`)
  // envd waits for every child of a foreground command (even setsid/nohup ones), so the job is started as an
  // envd background command with no command timeout and we disconnect: it outlives this client, and the .rc
  // file marks completion. Started once, never retried, so a transport error cannot launch it twice.
  const h = await sbx.commands.run(
    `bash -lc 'echo $$ > ${JOBS}/${job}.pid; bash ${JOBS}/${job}.sh > ${JOBS}/${job}.log 2>&1; echo $? > ${JOBS}/${job}.rc.tmp; mv ${JOBS}/${job}.rc.tmp ${JOBS}/${job}.rc'`,
    { user: 'root', background: true, timeoutMs: 0 })
  await h.disconnect().catch(() => {})
  return job
}

async function follow(sbx, job, localLog) {
  let off = 0, misses = 0
  const out = localLog ? fs.openSync(localLog, 'a') : null
  for (;;) {
    let r
    try {
      r = await sh(sbx, `f=${JOBS}/${job}; [ -f $f.log ] || { echo NOJOB; exit 0; }; ` +
        `rc=$(cat $f.rc 2>/dev/null || { [ -f $f.pid ] && ! kill -0 $(cat $f.pid) 2>/dev/null && [ ! -f $f.rc ] && echo DEAD; } || echo -); ` +
        `echo "$rc"; tail -c +${off + 1} $f.log | head -c 4000000 | base64 -w0`, { timeoutS: 60 })
      misses = 0
    } catch (e) {
      if (++misses > 10) throw e
      log(`poll failed (${e?.message || e}), retrying`); await sleep(POLL_S * 1000); continue
    }
    const [rc, b64 = ''] = r.stdout.split('\n')
    if (rc === 'NOJOB') die(`no such job ${job}`)
    if (rc === 'DEAD') { log(`job ${job} ended without an exit status (killed?)`); if (out) fs.closeSync(out); return 137 }
    const chunk = Buffer.from(b64.trim(), 'base64')
    if (chunk.length) { process.stdout.write(chunk); if (out) fs.writeSync(out, chunk); off += chunk.length }
    if (rc !== '-' && chunk.length < 4000000) { if (out) fs.closeSync(out); return Number(rc) }
    if (chunk.length < 4000000) await sleep(POLL_S * 1000)
  }
}

async function exec(argv, sbx) {
  const o = parse(argv, { fg: 'bool', sandbox: 'value', log: 'value', timeout: 'value' })
  const cmd = o._.join(' ')
  if (!cmd) die('exec needs a command', 2)
  sbx ||= await connect(o.sandbox)
  if (o.fg) { // short commands: stream directly
    const r = await sbx.commands.run(`bash -lc ${q(`cd ${q(REMOTE_DIR)} 2>/dev/null; ${cmd}`)}`, {
      user: 'root', timeoutMs: seconds(o.timeout || '10m') * 1000,
      onStdout: (d) => process.stdout.write(d), onStderr: (d) => process.stderr.write(d),
    }).catch((e) => { if (e?.exitCode !== undefined) return e; throw e })
    return r.exitCode
  }
  const job = await startJob(sbx, cmd)
  log(`job ${job} started (detached; Ctrl-C stops following, not the job: \`scripts/e2b.sh attach ${job}\`)`)
  const t0 = Date.now()
  const rc = await follow(sbx, job, o.log)
  log(`job ${job} exit ${rc} after ${((Date.now() - t0) / 1000).toFixed(0)}s`)
  return rc
}

async function attach(argv) {
  const o = parse(argv, { sandbox: 'value', log: 'value' })
  if (!o._[0]) die('attach needs a job id', 2)
  return follow(await connect(o.sandbox), o._[0], o.log)
}

async function pull(argv, sbx) {
  const o = parse(argv, { sandbox: 'value' })
  const [remote, local] = o._
  if (!remote || !local) die('usage: pull <remote-path> <local-dir>', 2)
  sbx ||= await connect(o.sandbox)
  const abs = remote.startsWith('/') ? remote : `${REMOTE_DIR}/${remote}`
  const tmp = `/tmp/pull-${Date.now().toString(36)}.tgz`
  const r = await sh(sbx, `tar czf ${tmp} -C ${q(path.posix.dirname(abs))} ${q(path.posix.basename(abs))} && sha256sum ${tmp} | cut -d' ' -f1`, { timeoutS: 600 })
  if (r.exitCode !== 0) { log(`pull ${abs}: ${r.stderr.trim()}`); return 1 }
  const bytes = Buffer.from(await sbx.files.read(tmp, { format: 'bytes', user: 'root', requestTimeoutMs: 600_000 }))
  await sh(sbx, `rm -f ${tmp}`)
  if (createHash('sha256').update(bytes).digest('hex') !== r.stdout.trim()) die(`pull ${abs}: checksum mismatch`)
  fs.mkdirSync(local, { recursive: true })
  const x = spawnSync('tar', ['xzf', '-', '-C', local], { input: bytes })
  if (x.status !== 0) die(`pull: local extract failed: ${x.stderr}`)
  log(`pulled ${abs} -> ${path.join(local, path.posix.basename(abs))} (${(bytes.length / 1024).toFixed(0)} KiB)`)
  return 0
}

async function kill(argv) {
  const o = parse(argv, { all: 'bool' })
  let ids = o._
  if (o.all) ids = (await listOurs()).map((s) => s.sandboxId)          // only tag=mosio-engine
  else if (!ids.length) ids = [currentId()]
  for (const id of ids) {
    let info = null
    try { info = await Sandbox.getInfo(id) } catch {}
    if (info && info.metadata?.tag !== TAG) { log(`refusing to kill ${id}: not tagged ${TAG}`); continue }
    const ok = await Sandbox.kill(id)
    const secs = info ? (Date.now() - info.startedAt.getTime()) / 1000 : 0
    log(`${ok ? 'killed' : 'already gone'} ${id}` + (info ? ` after ${secs.toFixed(0)}s, ≈ $${costOf(info, secs).toFixed(3)}` : ''))
    if (fs.existsSync(STATE) && fs.readFileSync(STATE, 'utf8').trim() === id) fs.rmSync(STATE)
  }
}

async function listOurs(all = false) {
  const p = Sandbox.list(all ? {} : { query: { metadata: { tag: TAG } } })
  const out = []
  while (p.hasNext) out.push(...(await p.nextItems()))
  return out
}

async function list(argv) {
  const o = parse(argv, { all: 'bool' })
  const rows = await listOurs(o.all)
  if (!rows.length) { console.log(o.all ? 'no sandboxes' : `no sandboxes tagged ${TAG}`); return }
  for (const s of rows) {
    const secs = (Date.now() - s.startedAt.getTime()) / 1000
    console.log([s.sandboxId, s.state, `${s.cpuCount}vCPU/${s.memoryMB}MB`, s.metadata?.tag || '-', s.metadata?.label || '-',
      `started ${s.startedAt.toISOString()}`, `ends ${s.endAt.toISOString()}`, `≈ $${costOf(s, secs).toFixed(3)} so far`].join('  '))
  }
}

async function extend(argv) {
  const o = parse(argv, { sandbox: 'value' })
  const s = seconds(o._[0] || DEFAULT_TIMEOUT)
  await Sandbox.setTimeout(currentId(o.sandbox), s * 1000)
  log(`timeout reset to ${s}s from now`)
}

// One-shot: create → push → exec (detached, polled) → pull evidence → kill. Evidence is pulled before the
// kill on every exit path, including failure and Ctrl-C.
async function run(argv) {
  const o = parse(argv, { timeout: 'value', label: 'value', pull: 'list', out: 'value', template: 'value', dirty: 'bool' })
  const cmd = o._.join(' ')
  provenance(!!o.dirty) // refuse a dirty tree before paying for a sandbox
  if (!cmd) die('run needs a command', 2)
  const outDir = o.out || path.join(REPO, 'out', 'e2b')
  fs.mkdirSync(outDir, { recursive: true })
  const createArgs = ['--timeout', o.timeout || DEFAULT_TIMEOUT, '--label', o.label || 'run']
  if (o.template) createArgs.push('--template', o.template)
  const sbx = await create(createArgs)
  const t0 = Date.now()
  let done = false, interrupted = false, prov = null
  const finish = async (rc) => {
    if (done) return; done = true
    for (const p of o.pull || []) { try { await pull([p, outDir], sbx) } catch (e) { log(`pull ${p} failed: ${e?.message || e}`) } }
    const info = await sbx.getInfo().catch(() => null)
    await kill([sbx.sandboxId]).catch((e) => log(`kill failed: ${e?.message || e} — kill it with: scripts/e2b.sh kill ${sbx.sandboxId}`))
    const secs = (Date.now() - t0) / 1000
    const summary = { sandbox: sbx.sandboxId, template: o.template || TEMPLATE, label: o.label || 'run', provenance: prov, rc, interrupted,
      cpu: info?.cpuCount, memory_mb: info?.memoryMB, wall_s: Math.round(secs), est_cost_usd: info ? +costOf(info, secs).toFixed(4) : null }
    fs.writeFileSync(path.join(outDir, 'e2b-run.json'), JSON.stringify(summary, null, 2) + '\n')
    log(`run summary: ${JSON.stringify(summary)}`)
    process.exit(rc)
  }
  for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(sig, () => { interrupted = true; log(`${sig}: pulling evidence, then killing ${sbx.sandboxId}`); finish(130) })
  try {
    prov = await push(o.dirty ? ['--dirty'] : [], sbx)
    const rc = await exec(['--log', path.join(outDir, 'job.log'), '--', cmd], sbx)
    await finish(rc)
  } catch (e) {
    log(`error: ${e?.stack || e}`)
    await finish(1)
  }
}

const [sub, ...rest] = process.argv.slice(2)
if (!process.env.E2B_API_KEY) die('E2B_API_KEY is not set (set it in your environment)', 2)
const table = { create: async (a) => { await create(a) }, push, exec, attach, pull, kill, delete: kill, list, extend, run }
if (!table[sub]) die(`unknown subcommand '${sub || ''}'; see scripts/e2b.sh`, 2)
const rc = await table[sub](rest)
process.exit(typeof rc === 'number' ? rc : 0)
