/** Viewer toolbar parts (design: "Viewer Toolbar" h-11; review state adds compare mode + pending changes). */
import type { ReactNode } from "react";
import { SAFE_AREA_PRESETS } from "@mosio/protocol";
import type { CompareMode, Tool } from "@mosio/player";
import { useMosioPlayer } from "../context.tsx";
import { useElementSelection, usePlayerState, usePreviewProvider, useRenderCount } from "../hooks.ts";
import { Button, SegmentedGroup, SegmentedItem, Tip, Toolbar, ToolbarSpacer } from "@mosio/ui";
import { ActionsEdit3, LayoutColumns, LayoutGrid, LayoutMapPin, LayoutMousePointer, LayoutSquare, MediaEye } from "@mosio/ui/icons";

export function ViewerToolbar({ className, children }: { className?: string; children: ReactNode }) {
  return <Toolbar className={className}>{children}</Toolbar>;
}

export { ToolbarSpacer };

/** what each tool is for, said in the tooltip (the icons alone do not explain it) */
const TOOLS: { value: Tool; label: string; hint: string; key: string; Icon: typeof LayoutMousePointer }[] = [
  { value: "select", label: "Select element", hint: "Select: click an element to see and edit it (double-click text to change it)", key: "V", Icon: LayoutMousePointer },
  { value: "pin", label: "Pin a note", hint: "Pin: click a spot to leave a note at this frame", key: "P", Icon: LayoutMapPin },
  { value: "box", label: "Mark a region", hint: "Box: drag over an area to point at it in a note", key: "B", Icon: LayoutSquare },
  { value: "pen", label: "Draw", hint: "Draw: sketch on the frame to show what you mean", key: "D", Icon: ActionsEdit3 },
];

export function MarkupTools() {
  useRenderCount("MarkupTools");
  const { tool, setTool } = useElementSelection();
  return (
    <SegmentedGroup aria-label="Markup tools" className="h-[30px]" value={[tool]} onValueChange={(v) => v[0] && setTool(v[0] as Tool)}>
      {TOOLS.map(({ value, label, hint, key, Icon }) => (
        <Tip key={value} label={hint} shortcut={key}>
          <SegmentedItem tone="blue" value={value} aria-label={label} className="w-[30px] px-0">
            <Icon size={13} />
          </SegmentedItem>
        </Tip>
      ))}
    </SegmentedGroup>
  );
}

export function SafeZoneToggle({ preset }: { preset?: string }) {
  const p = useMosioPlayer();
  const safe = usePlayerState((s) => s.safeArea);
  const aspect = usePlayerState((s) => s.width / s.height);
  const id = preset ?? SAFE_AREA_PRESETS.find((x) => x.aspects.some((a) => Math.abs(a - aspect) < 0.01))?.id ?? "broadcast";
  const on = safe !== null;
  return (
    <Tip label="Show the areas social apps cover (captions, buttons): keep text out of the hatched parts">
      <Button variant={on ? "strong" : "outline"} size="lg" aria-pressed={on} onClick={() => p.setSafeArea(on ? null : id)}>
        <LayoutGrid size={13} />
        <span>Safe zone</span>
      </Button>
    </Tip>
  );
}

export type Quality = "proxy" | "exact" | "export";

/** Proxy = interactive provider (live HTML or proxy media); Exact = Core-rendered frames. */
export function QualityToggle({ proxyProvider = "live-html", options = ["proxy", "exact"] }: { proxyProvider?: "live-html" | "media-proxy"; options?: Quality[] }) {
  useRenderCount("QualityToggle");
  const { kind, setProvider } = usePreviewProvider();
  const p = useMosioPlayer();
  const value: Quality = kind === "exact-frame" ? "exact" : kind === "final-export" ? "export" : "proxy";
  const map = { proxy: proxyProvider, exact: "exact-frame", export: "final-export" } as const;
  // plain names for what you see: a fast live preview, or the frames exactly as the MP4 will have them
  const label = { proxy: "Live", exact: "Exact", export: "Export" };
  const hint = {
    proxy: "Live: fast, interactive preview in the browser (may differ slightly from the MP4)",
    exact: "Exact: frames rendered by the Core, exactly as the MP4 will look (slower)",
    export: "Export: the last rendered MP4",
  };
  return (
    <SegmentedGroup aria-label="Preview quality" value={[value]} onValueChange={(v) => v[0] && v[0] !== value && void setProvider(map[v[0] as Quality]).catch(() => {})}>
      {options.map((o) => (
        <Tip key={o} label={hint[o]}>
          <SegmentedItem value={o}>
            {label[o]}
          </SegmentedItem>
        </Tip>
      ))}
    </SegmentedGroup>
  );
}

export function CompareButton({ active, onClick }: { active?: boolean; onClick: () => void }) {
  return (
    <Tip label="Compare with the previous revision, side by side (opens Review)">
      <Button variant={active ? "strong" : "outline"} size="lg" aria-pressed={!!active} onClick={onClick}>
        <LayoutColumns size={13} />
        <span>Compare</span>
      </Button>
    </Tip>
  );
}

export function CompareModeToggle({ value, onChange }: { value: CompareMode; onChange: (m: CompareMode) => void }) {
  const items: { v: CompareMode; l: string }[] = [
    { v: "split", l: "Split" },
    { v: "wipe", l: "Wipe" },
    { v: "difference", l: "Difference" },
    { v: "overlay", l: "Overlay" },
  ];
  return (
    <SegmentedGroup strong aria-label="Compare mode" className="h-[30px]" value={[value]} onValueChange={(v) => v[0] && onChange(v[0] as CompareMode)}>
      {items.map((i) => (
        <SegmentedItem key={i.v} value={i.v} className="px-2.5">
          {i.l}
        </SegmentedItem>
      ))}
    </SegmentedGroup>
  );
}

export function PendingChangesToggle({ on, onChange, label = "Pending changes" }: { on: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <Button variant={on ? "amber" : "outline"} size="lg" aria-pressed={on} onClick={() => onChange(!on)}>
      <MediaEye size={13} className="text-accent-amber" />
      <span>{label}</span>
    </Button>
  );
}

export function ToolbarLabel({ children }: { children: ReactNode }) {
  return <span className="font-sans text-xs text-text-secondary">{children}</span>;
}
