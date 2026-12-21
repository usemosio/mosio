/**
 * Placeholder frames for the showcase (no external images; the design's sample image is a Wonder CDN asset that the
 * product must not hot-link). Vertical 9:16 frames on the scene tokens, with a caption bar and the unsafe band.
 */
export function frame(o: { caption: number; tint?: string; shrink?: boolean }): string {
  const w = 1080;
  const h = 1920;
  const tint = o.tint ?? "#2f6feb";
  const cy = Math.round(o.caption * h);
  const g = o.shrink ? 0.8 : 1;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}">
<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${tint}" stop-opacity="0.55"/><stop offset="1" stop-color="#0b1626"/></linearGradient>
<pattern id="hatch" width="14" height="14" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="2" height="14" fill="#ffffff26"/></pattern></defs>
<rect width="${w}" height="${h}" fill="#0b1626"/><rect width="${w}" height="${h}" fill="url(#g)"/>
<rect x="${(w - 640 * g) / 2}" y="${520}" width="${640 * g}" height="${520 * g}" rx="36" fill="#f4f7fb" fill-opacity="0.12" stroke="#f4f7fb" stroke-opacity="0.35" stroke-width="4"/>
<circle cx="${w / 2}" cy="${520 + 260 * g}" r="${150 * g}" fill="none" stroke="#f4f7fb" stroke-opacity="0.5" stroke-width="10"/>
<rect x="96" y="${cy}" width="${w - 96 * 2 - 40}" height="70" rx="8" fill="#f4f7fb"/>
<rect x="0" y="${h - 320}" width="${w}" height="320" fill="url(#hatch)"/>
</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}
