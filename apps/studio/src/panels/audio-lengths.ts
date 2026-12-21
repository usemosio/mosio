/**
 * How long each audio file of the project is, read from the file's own metadata in the browser (an <audio> element with
 * preload="metadata": no decode, no CORS). The timeline draws a sound effect as long as it is, not to the end of the
 * video. A file that cannot be read keeps the full span (deriveTimeline's default).
 */
import { useEffect, useState } from "react";
import { originalMediaUrl } from "@mosio/player";

type Asset = { path: string; url?: string };
type Snap = { audio: { src: string }[]; assets: Asset[] };

const probed = new Map<string, Promise<number | null>>();

const MIME: Record<string, string> = { flac: "audio/flac", m4a: "audio/mp4", mp3: "audio/mpeg", wav: "audio/wav", ogg: "audio/ogg" };

/** the length an <audio> element reads from the file's metadata, or null */
function metadataSeconds(src: string): Promise<number | null> {
  return new Promise((done) => {
    const a = new Audio();
    a.preload = "metadata";
    const end = (v: number | null) => {
      a.removeAttribute("src");
      done(v);
    };
    a.onloadedmetadata = () => end(Number.isFinite(a.duration) && a.duration > 0 ? a.duration : null);
    a.onerror = () => end(null);
    a.src = src;
  });
}

/**
 * The file's own metadata first: an <audio> element reads only the start of the file (a `Range` request). Only when it
 * cannot (an older preview origin serves some audio as application/octet-stream, which the element refuses) is the whole
 * file fetched, the way the player's audio engine fetches it, and read as a blob of its real type. Fetching first
 * downloaded a 7 MB music bed twice at every open: the player's fetch runs at the same time, so the cache never answered.
 */
export async function lengthOf(
  metadata: (url: string) => Promise<number | null>,
  whole: (url: string) => Promise<number | null>,
  url: string,
): Promise<number | null> {
  // a browser without an AAC decoder cannot read the preview's light copy of a FLAC: ask for the original then
  return (await metadata(url)) ?? (await metadata(originalMediaUrl(url))) ?? whole(originalMediaUrl(url));
}

function probe(url: string): Promise<number | null> {
  let p = probed.get(url);
  if (!p) {
    const type = MIME[new URL(url, location.href).pathname.split(".").pop()?.toLowerCase() ?? ""];
    const whole = (src: string) =>
      fetch(src, { mode: "cors", credentials: "omit" })
        .then(async (res) => {
          if (!res.ok) throw new Error(String(res.status));
          const blob = await res.blob();
          const local = URL.createObjectURL(type ? new Blob([blob], { type }) : blob);
          try {
            return await metadataSeconds(local);
          } finally {
            URL.revokeObjectURL(local);
          }
        })
        .catch(() => null);
    p = lengthOf(metadataSeconds, whole, url);
    probed.set(url, p);
  }
  return p;
}

/** asset path -> seconds, for the audio files whose length is known so far */
export function useAudioSeconds(snap: Snap | null): Readonly<Record<string, number>> {
  const [secs, setSecs] = useState<Record<string, number>>({});
  const urls = snap ? [...new Set(snap.audio.map((a) => a.src))].map((src) => [src, snap.assets.find((x) => x.path === src)?.url] as const) : [];
  const key = urls.map(([s, u]) => `${s}=${u ?? ""}`).join("|");
  useEffect(() => {
    if (typeof Audio === "undefined") return;
    let alive = true;
    for (const [src, url] of urls) {
      if (!url) continue;
      void probe(url).then((sec) => {
        if (alive && sec !== null) setSecs((m) => (m[src] === sec ? m : { ...m, [src]: sec }));
      });
    }
    return () => {
      alive = false;
    };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps -- `urls` is derived from key
  return secs;
}

export type AudioClip = { id: string; label: string; start: number; end: number };

/**
 * The audio clips of a timeline in drawing order: longest first, so a short sound effect laid over a music bed is drawn
 * above it and stays clickable.
 */
export function audioClips(tl: { tracks: { kind: string; clips: { id: string; label: string; range: { start: number; end: number } }[] }[] }): AudioClip[] {
  return tl.tracks
    .filter((t) => t.kind === "audio")
    .flatMap((t) => t.clips.map((c) => ({ id: c.id, label: c.label, start: c.range.start, end: c.range.end })))
    .sort((a, b) => b.end - b.start - (a.end - a.start) || a.start - b.start);
}
