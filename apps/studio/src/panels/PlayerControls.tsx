/**
 * The player row under the frame: the time on the left (written straight into the text node from the player's frame
 * signal, so playback never re-renders React), 5 s back / play / 5 s forward in the centre, volume and a tiles popover
 * (Kualitas, Kecepatan, Ulang, Teater, Penuh, Grid aman) on the right. Popovers stay mounted and enter/leave through
 * transitions; Esc and a click outside close them.
 */
import { useThemeFlip } from "../shell/TopBar.tsx";
import { memo, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { SAFE_AREA_PRESETS } from "@mosio/protocol";
import { usePlaybackState, usePlayerState, usePreviewProvider, useMosioPlayer } from "@mosio/player-react";
import { Tip } from "@mosio/ui";
import { useStudioContext } from "../state/react.ts";
import { clock } from "../notes/draw.ts";

const Icon = ({ children, size = 18, vb = 20, fill = false }: { children: ReactNode; size?: number; vb?: number; fill?: boolean }) => (
  <svg width={size} height={size} viewBox={`0 0 ${vb} ${vb}`} fill={fill ? "currentColor" : "none"} stroke={fill ? "none" : "currentColor"} strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    {children}
  </svg>
);
const SPEEDS = [1, 1.5, 2, 0.5];

/** closes a popover on a click outside or Esc, and hands the focus back to its button */
function useDismiss(open: boolean, close: () => void, refs: { current: HTMLElement | null }[], back: { current: HTMLElement | null }) {
  useEffect(() => {
    if (!open) return;
    const down = (e: PointerEvent) => !refs.some((r) => r.current?.contains(e.target as Node)) && close();
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      close();
      back.current?.focus();
      e.stopImmediatePropagation();
    };
    document.addEventListener("pointerdown", down);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("pointerdown", down);
      window.removeEventListener("keydown", key, true);
    };
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps -- refs are stable
}

/** "0:12 / 0:40", updated outside React */
const TimeText = memo(function TimeText() {
  const p = useMosioPlayer();
  const ref = useRef<HTMLSpanElement>(null);
  const tot = useRef<HTMLElement>(null);
  const { totalFrames, rate } = usePlaybackState();
  useEffect(() => {
    const fps = rate.num / rate.den;
    const total = clock(totalFrames / fps);
    let last = "";
    const draw = (f: number) => {
      const t = `${clock(f / fps)}|${total}`;
      if (t === last || !ref.current) return;
      last = t;
      ref.current.textContent = clock(f / fps);
      if (tot.current) tot.current.textContent = ` / ${total}`;
    };
    draw(p.frame.get());
    return p.frame.subscribe(draw);
  }, [p, totalFrames, rate]);
  return (
    <span className="rv-time" data-testid="rv-time">
      <span ref={ref} />
      <small ref={tot} />
    </span>
  );
});

export function PlayerControls({ onSeekFx }: { onSeekFx?: (seconds: number) => void }) {
  const p = useMosioPlayer();
  const { workspace } = useStudioContext();
  const { playing, loop, speed, muted, volume, status, rate } = usePlaybackState();
  const safe = usePlayerState((s) => s.safeArea);
  const aspect = usePlayerState((s) => s.width / s.height);
  const { kind, setProvider } = usePreviewProvider();
  const themeFlip = useThemeFlip();
  const [tiles, setTiles] = useState(false);
  const [vol, setVol] = useState(false);
  const [theater, setTheater] = useState(false);
  const tilesBox = useRef<HTMLDivElement>(null);
  const tilesBtn = useRef<HTMLButtonElement>(null);
  const volBox = useRef<HTMLDivElement>(null);
  const volBtn = useRef<HTMLButtonElement>(null);
  useDismiss(tiles, () => setTiles(false), [tilesBox, tilesBtn], tilesBtn);
  useDismiss(vol, () => setVol(false), [volBox, volBtn], volBtn);
  const fps = rate.num / rate.den;
  const ready = status === "ready";
  const jump = (s: number) => {
    p.seek(Math.max(0, Math.min(p.store.get().totalFrames - 1, p.frame.get() + Math.round(s * fps))));
    onSeekFx?.(s);
  };
  const exact = kind === "exact-frame";
  const safeId = SAFE_AREA_PRESETS.find((x) => x.aspects.some((a) => Math.abs(a - aspect) < 0.01))?.id ?? "broadcast";
  const toggleTheater = useCallback(() => {
    const on = !theater;
    setTheater(on);
    workspace.current?.theater?.(on);
  }, [theater, workspace]);
  // leaving the view must give the columns back
  useEffect(() => () => void workspace.current?.theater?.(false), [workspace]);
  return (
    <div className="rv-controls" data-testid="player-controls">
      <div className="rv-cl">
        <TimeText />
      </div>
      <div className="rv-cc">
        <Tip label="Mundur 5 detik">
          <button type="button" className="rv-ib" aria-label="Mundur 5 detik" disabled={!ready} onClick={() => jump(-5)} data-testid="rv-back">
            <Icon>
              <path d="M4.5 9A6 6 0 1 1 6 14.2" />
              <path d="M4 4.5V9h4.5" />
            </Icon>
          </button>
        </Tip>
        <Tip label={playing ? "Jeda" : "Putar"} shortcut="Spasi">
          <button type="button" className="rv-ib big" aria-label={playing ? "Jeda" : "Putar"} disabled={!ready} onClick={() => void p.toggle()} data-testid="play">
            <Icon vb={16} fill>
              {playing ? <path d="M4 3h3v10H4zM9 3h3v10H9z" /> : <path d="M4 2.5v11l9-5.5z" />}
            </Icon>
          </button>
        </Tip>
        <Tip label="Maju 5 detik">
          <button type="button" className="rv-ib" aria-label="Maju 5 detik" disabled={!ready} onClick={() => jump(5)} data-testid="rv-fwd">
            <Icon>
              <path d="M15.5 9A6 6 0 1 0 14 14.2" />
              <path d="M16 4.5V9h-4.5" />
            </Icon>
          </button>
        </Tip>
      </div>
      <div className="rv-cr">
        <Tip label={muted ? "Suara mati" : "Suara"}>
          <button ref={volBtn} type="button" className="rv-ib" aria-label="Suara" aria-haspopup="dialog" aria-expanded={vol} onClick={() => (setVol(!vol), setTiles(false))} data-testid="rv-volume">
            <Icon>
              <path d="M3 8h3l4-3.5v11L6 12H3z" />
              {muted || volume === 0 ? <path d="M13.5 7.5l4 5M17.5 7.5l-4 5" /> : <path d="M13.5 7.5a3.5 3.5 0 0 1 0 5" />}
            </Icon>
          </button>
        </Tip>
        <div ref={volBox} className="rv-vol rv-popover" hidden={!vol} role="dialog" aria-label="Volume">
          <div className="flex items-center gap-2">
            <button type="button" className="rv-ib sm" aria-label={muted ? "Nyalakan suara" : "Matikan suara"} aria-pressed={muted} onClick={() => p.setMuted(!muted)}>
              <Icon size={14}><path d="M3 8h3l4-3.5v11L6 12H3z" />{muted ? <path d="M13.5 7.5l4 5M17.5 7.5l-4 5" /> : <path d="M13.5 7.5a3.5 3.5 0 0 1 0 5" />}</Icon>
            </button>
            <input type="range" min={0} max={1} step={0.05} value={muted ? 0 : volume} aria-label="Volume" onChange={(e) => (p.setMuted(false), p.setVolume(+e.target.value))} style={{ width: 110, accentColor: "var(--accent-blue)" }} />
          </div>
        </div>
        <Tip label="Tampilan">
          <button ref={tilesBtn} type="button" className="rv-ib" aria-label="Tampilan" aria-haspopup="dialog" aria-expanded={tiles} onClick={() => (setTiles(!tiles), setVol(false))} data-testid="rv-view">
            <Icon>
              <rect x="3" y="3" width="6" height="6" rx="1.5" />
              <rect x="11" y="3" width="6" height="6" rx="1.5" />
              <rect x="3" y="11" width="6" height="6" rx="1.5" />
              <rect x="11" y="11" width="6" height="6" rx="3" />
            </Icon>
          </button>
        </Tip>
        <div ref={tilesBox} className="rv-tiles rv-popover" hidden={!tiles} role="dialog" aria-label="Tampilan" data-testid="rv-tiles">
          <button type="button" className="rv-tile" aria-pressed={exact} onClick={() => void setProvider(exact ? "live-html" : "exact-frame").catch(() => {})}>
            <b>{exact ? "Persis" : "Cepat"}</b>
            <span>Kualitas</span>
          </button>
          <button type="button" className="rv-tile" aria-pressed={speed !== 1} onClick={() => p.setSpeed(SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.length] ?? 1)}>
            <b>{speed}×</b>
            <span>Kecepatan</span>
          </button>
          <button type="button" className="rv-tile" aria-pressed={loop} onClick={() => p.setLoop(!loop)}>
            <b>
              <Icon size={18} vb={16}>
                <path d="M3 7a5 5 0 0 1 9-2.5M13 9a5 5 0 0 1-9 2.5" />
                <path d="M12.5 1.5v3h-3M3.5 14.5v-3h3" />
              </Icon>
            </b>
            <span>Ulang</span>
          </button>
          <button type="button" className="rv-tile" aria-pressed={theater} onClick={toggleTheater}>
            <b>
              <Icon size={18} vb={16}>
                <rect x="1.5" y="3.5" width="13" height="9" rx="1.5" />
                <path d="M1.5 10.5h13" />
              </Icon>
            </b>
            <span>Teater</span>
          </button>
          <button type="button" className="rv-tile" onClick={() => (void p.requestFullscreen().catch(() => {}), setTiles(false))}>
            <b>
              <Icon size={18} vb={16}>
                <path d="M2 6V2h4M10 2h4v4M14 10v4h-4M6 14H2v-4" />
              </Icon>
            </b>
            <span>Penuh</span>
          </button>
          <button type="button" className="rv-tile" onClick={themeFlip.flip} data-testid="rv-theme">
            <b>
              {themeFlip.theme === "dark" ? (
                <Icon size={18} vb={16}>
                  <circle cx="8" cy="8" r="3" />
                  <path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1 1M11.6 11.6l1 1M3.4 12.6l1-1M11.6 4.4l1-1" />
                </Icon>
              ) : (
                <Icon size={18} vb={16}>
                  <path d="M13.5 9.5A5.5 5.5 0 0 1 6.5 2.5a5.5 5.5 0 1 0 7 7Z" />
                </Icon>
              )}
            </b>
            <span>{themeFlip.theme === "dark" ? "Terang" : "Gelap"}</span>
          </button>
          <button type="button" className="rv-tile" aria-pressed={safe !== null} onClick={() => p.setSafeArea(safe !== null ? null : safeId)}>
            <b>
              <Icon size={18} vb={16}>
                <rect x="2" y="3" width="12" height="10" rx="1" />
                <path d="M8 3v10M2 8h12" strokeDasharray="1.5 1.5" />
              </Icon>
            </b>
            <span>Grid aman</span>
          </button>
        </div>
      </div>
    </div>
  );
}
