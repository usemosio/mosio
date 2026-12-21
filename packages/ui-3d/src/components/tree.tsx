import { useMemo, useState } from "react";
import type { Object3D } from "../types";
import { ArrowsChevronDown, ArrowsChevronRight, LayoutGrid, LayoutSliders, MediaBox, MediaEye } from "@mosio/ui/icons";

interface Node { obj: Object3D; key: string; children: Node[] }

/** Build a tree from inspect3d's flat object list (parent = semantic id or name of the parent). */
export function buildTree(objects: Object3D[]): Node[] {
  const key = (o: Object3D) => o.id ?? o.name ?? "?";
  const byKey = new Map<string, Node>();
  for (const o of objects) byKey.set(key(o), { obj: o, key: key(o), children: [] });
  const roots: Node[] = [];
  for (const n of byKey.values()) {
    const p = n.obj.parent ? byKey.get(n.obj.parent) : undefined;
    (p ? p.children : roots).push(n);
  }
  const sort = (l: Node[]) => { l.sort((a, b) => a.key.localeCompare(b.key)); l.forEach((c) => sort(c.children)); };
  sort(roots);
  return roots;
}

export interface ObjectTreeProps {
  objects: Object3D[];
  selected?: string | null;
  onSelect?: (id: string) => void;
  /** search filter on semantic id */
  filter?: string;
  /** cached Blender snapshots are not live: rows are shown but cannot drive a live selection */
  live?: boolean;
}

export function ObjectTree({ objects, selected, onSelect, filter = "", live = true }: ObjectTreeProps) {
  const roots = useMemo(() => buildTree(objects), [objects]);
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const match = (n: Node): boolean => !filter || n.key.toLowerCase().includes(filter.toLowerCase()) || n.children.some(match);
  const rows: { n: Node; depth: number }[] = [];
  const walk = (l: Node[], d: number) => { for (const n of l) { if (!match(n)) continue; rows.push({ n, depth: d }); if (!closed.has(n.key)) walk(n.children, d + 1); } };
  walk(roots, 0);
  return (
    <div className="m3d m3d-tree" role="tree" aria-label="3D objects">
      {rows.map(({ n, depth }) => {
        const has = n.children.length > 0;
        const label = n.key.includes("/") ? n.key.split("/").slice(1).join("/") : n.key;
        return (
          <button key={n.key} role="treeitem" aria-selected={selected === n.key} aria-expanded={has ? !closed.has(n.key) : undefined}
            className={`m3d-node${n.obj.visible ? "" : " hidden"}`} style={{ paddingLeft: 6 + depth * 14 }}
            onClick={() => live && onSelect?.(n.key)} title={n.key}>
            <span className="twisty" onClick={(e) => { if (!has) return; e.stopPropagation(); setClosed((s) => { const x = new Set(s); x.has(n.key) ? x.delete(n.key) : x.add(n.key); return x; }); }}>
              {has ? (closed.has(n.key) ? <ArrowsChevronRight size={11} /> : <ArrowsChevronDown size={11} />) : null}
            </span>
            {n.obj.type === "Mesh" ? <MediaBox size={12} /> : n.obj.type.includes("Light") ? <LayoutSliders size={12} /> : <LayoutGrid size={12} />}
            <span className="nm">{label}</span>
            {n.obj.triangles ? <span className="meta">{n.obj.triangles >= 1000 ? `${(n.obj.triangles / 1000).toFixed(1)}k` : n.obj.triangles}</span> : null}
            <span className="eye"><MediaEye size={12} style={n.obj.visible ? undefined : { opacity: 0.35 }} /></span>
          </button>
        );
      })}
      {rows.length === 0 && <span className="m3d-sub" style={{ padding: 8 }}>No objects match.</span>}
    </div>
  );
}
