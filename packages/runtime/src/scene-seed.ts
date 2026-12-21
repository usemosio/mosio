/**
 * The per-scene seed, exactly as the Core derives it (crates/mosio/src/render.rs `scene_seed`): the first four bytes
 * (little-endian) of BLAKE3("<project seed>/<scene id>"). Live preview injects this value as `__MOSIO_CFG.seed`, so
 * `Math.random`, `crypto.getRandomValues` and `crypto.randomUUID` give a scene the same values in preview as in render.
 *
 * BLAKE3 (unkeyed hash, 32-byte output) in plain TypeScript: inputs are a few bytes, so speed does not matter.
 */

const IV = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
const PERM = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const CHUNK_START = 1, CHUNK_END = 2, PARENT = 4, ROOT = 8;
const BLOCK = 64, CHUNK = 1024;

const rotr = (x: number, n: number) => ((x >>> n) | (x << (32 - n))) >>> 0;

function compress(cv: readonly number[], m: readonly number[], counter: number, blockLen: number, flags: number): number[] {
  const s = [...cv, IV[0]!, IV[1]!, IV[2]!, IV[3]!, counter >>> 0, Math.floor(counter / 0x100000000) >>> 0, blockLen, flags];
  const g = (a: number, b: number, c: number, d: number, x: number, y: number) => {
    s[a] = (s[a]! + s[b]! + x) >>> 0; s[d] = rotr(s[d]! ^ s[a]!, 16);
    s[c] = (s[c]! + s[d]!) >>> 0; s[b] = rotr(s[b]! ^ s[c]!, 12);
    s[a] = (s[a]! + s[b]! + y) >>> 0; s[d] = rotr(s[d]! ^ s[a]!, 8);
    s[c] = (s[c]! + s[d]!) >>> 0; s[b] = rotr(s[b]! ^ s[c]!, 7);
  };
  let w = [...m];
  for (let r = 0; r < 7; r++) {
    g(0, 4, 8, 12, w[0]!, w[1]!); g(1, 5, 9, 13, w[2]!, w[3]!); g(2, 6, 10, 14, w[4]!, w[5]!); g(3, 7, 11, 15, w[6]!, w[7]!);
    g(0, 5, 10, 15, w[8]!, w[9]!); g(1, 6, 11, 12, w[10]!, w[11]!); g(2, 7, 8, 13, w[12]!, w[13]!); g(3, 4, 9, 14, w[14]!, w[15]!);
    if (r < 6) w = PERM.map((i) => w[i]!);
  }
  for (let i = 0; i < 8; i++) { s[i] = (s[i]! ^ s[i + 8]!) >>> 0; s[i + 8] = (s[i + 8]! ^ cv[i]!) >>> 0; }
  return s;
}

const words = (b: Uint8Array, off: number, len: number) => {
  const w = new Array<number>(16).fill(0);
  for (let i = 0; i < len; i++) w[i >> 2] = (w[i >> 2]! | (b[off + i]! << (8 * (i & 3)))) >>> 0;
  return w;
};

/** The last compression of a node, kept open so the root flag can still be added. */
interface Output { cv: number[]; block: number[]; counter: number; len: number; flags: number }
const chaining = (o: Output) => compress(o.cv, o.block, o.counter, o.len, o.flags).slice(0, 8);

function chunk(b: Uint8Array, off: number, len: number, index: number): Output {
  let cv = IV;
  const blocks = Math.max(1, Math.ceil(len / BLOCK));
  for (let i = 0; i < blocks; i++) {
    const n = Math.min(BLOCK, len - i * BLOCK);
    const flags = (i === 0 ? CHUNK_START : 0) | (i === blocks - 1 ? CHUNK_END : 0);
    const o = { cv, block: words(b, off + i * BLOCK, n), counter: index, len: n, flags };
    if (i === blocks - 1) return o;
    cv = chaining(o);
  }
  throw new Error("unreachable");
}

/** A subtree of whole chunks: the left side takes the largest power of two of chunks that leaves the right non-empty. */
function node(b: Uint8Array, off: number, len: number, first: number): Output {
  if (len <= CHUNK) return chunk(b, off, len, first);
  const chunks = Math.ceil(len / CHUNK);
  let left = 1;
  while (left * 2 < chunks) left *= 2;
  const l = chaining(node(b, off, left * CHUNK, first));
  const r = chaining(node(b, off + left * CHUNK, len - left * CHUNK, first + left));
  return { cv: IV, block: [...l, ...r], counter: 0, len: BLOCK, flags: PARENT };
}

/** BLAKE3 of `input` (32 bytes). */
export function blake3(input: Uint8Array): Uint8Array {
  const o = node(input, 0, input.length, 0);
  const s = compress(o.cv, o.block, 0, o.len, o.flags | ROOT);
  const out = new Uint8Array(32);
  for (let i = 0; i < 32; i++) out[i] = (s[i >> 2]! >>> (8 * (i & 3))) & 255;
  return out;
}

/** The seed the page runtime of `sceneId` gets, from the project's `seed` (mosio.json; 0 when absent). */
export function sceneSeed(projectSeed: number, sceneId: string): number {
  if (!Number.isSafeInteger(projectSeed) || projectSeed < 0) throw new RangeError(`project seed must be a non-negative integer: ${projectSeed}`);
  const h = blake3(new TextEncoder().encode(`${projectSeed}/${sceneId}`));
  return (h[0]! | (h[1]! << 8) | (h[2]! << 16) | (h[3]! << 24)) >>> 0;
}
