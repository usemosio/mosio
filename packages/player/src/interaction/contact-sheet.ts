/** Contact sheet: N evenly spaced frames of a range composed into one PNG (for agent review context). */
import type { FrameRange } from "@mosio/protocol";

export function sampleFrames(range: FrameRange, count: number): number[] {
  const len = range.end - range.start;
  if (len <= 0 || count <= 0) return [];
  if (count >= len) return Array.from({ length: len }, (_, i) => range.start + i);
  // centre of each of `count` equal buckets: deterministic and covers the whole range
  return Array.from({ length: count }, (_, i) => range.start + Math.floor(((2 * i + 1) * len) / (2 * count)));
}

export async function composeSheet(images: { frame: number; blob: Blob }[], opts: { columns?: number; cellWidth?: number; label?: (f: number) => string } = {}): Promise<Blob> {
  const bitmaps = await Promise.all(images.map((i) => createImageBitmap(i.blob)));
  const cols = opts.columns ?? Math.min(4, images.length);
  const rows = Math.ceil(images.length / cols);
  const cw = opts.cellWidth ?? 270;
  const ar = bitmaps[0] ? bitmaps[0].height / bitmaps[0].width : 1;
  const ch = Math.round(cw * ar);
  const pad = 8;
  const labelH = 18;
  const c = document.createElement("canvas");
  c.width = cols * (cw + pad) + pad;
  c.height = rows * (ch + labelH + pad) + pad;
  const x = c.getContext("2d")!;
  x.fillStyle = "#0a0a0f";
  x.fillRect(0, 0, c.width, c.height);
  x.font = "12px Inter, Arial, sans-serif";
  bitmaps.forEach((bm, i) => {
    const cx = pad + (i % cols) * (cw + pad);
    const cy = pad + Math.floor(i / cols) * (ch + labelH + pad);
    x.drawImage(bm, cx, cy, cw, ch);
    x.fillStyle = "#a1a1aa";
    x.fillText(opts.label ? opts.label(images[i]!.frame) : `frame ${images[i]!.frame}`, cx, cy + ch + 13);
    bm.close();
  });
  return new Promise((res, rej) => c.toBlob((b) => (b ? res(b) : rej(new Error("toBlob failed"))), "image/png"));
}
