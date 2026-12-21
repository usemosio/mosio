/**
 * Edits to a scene's camera block (`<script type="application/mosio-camera">`), made from the camera view: aim a stop
 * at another element, or shift a shot's framing. Pure text in, text out; the controller writes it as a revision.
 * The stops of a shot are numbered the way the preview agent reports them: a tour's `targets` in order, otherwise
 * `from` (when set), each `via`, then `to`.
 */
const BLOCK = /(<script\s+type=["']application\/mosio-camera["'][^>]*>)([\s\S]*?)(<\/script>)/i;

type Shot = Record<string, unknown> & { shot?: string };
type Head = { shots: Shot[] } & Record<string, unknown>;

export class CameraEditError extends Error {}

function read(html: string): { head: Head; array: boolean; m: RegExpExecArray } {
  const m = BLOCK.exec(html);
  if (!m) throw new CameraEditError("this scene has no camera block");
  let raw: unknown;
  try {
    raw = JSON.parse(m[2]!);
  } catch {
    throw new CameraEditError("the camera block is not valid JSON; fix it in Code first");
  }
  if (Array.isArray(raw)) return { head: { shots: raw as Shot[] }, array: true, m };
  if (!raw || typeof raw !== "object" || !Array.isArray((raw as Head).shots)) throw new CameraEditError("the camera block has no shots");
  return { head: raw as Head, array: false, m };
}

/** one shot per line, like the camera blocks in the docs */
function format(head: Head, array: boolean): string {
  const shots = head.shots.map((s) => "    " + JSON.stringify(s).replace(/":/g, '": ').replace(/,"/g, ', "'));
  const list = `[\n${shots.join(",\n")}\n  ]`;
  if (array) return `\n${list}\n`;
  const rest = Object.entries(head).filter(([k]) => k !== "shots").map(([k, v]) => `"${k}": ${JSON.stringify(v)}`);
  return `\n{ ${[...rest, `"shots": ${list}`].join(",\n  ")} }\n`;
}

function write(html: string, edit: (head: Head) => void): string {
  const { head, array, m } = read(html);
  edit(head);
  return html.slice(0, m.index) + m[1] + format(head, array) + m[3] + html.slice(m.index + m[0].length);
}

function shotAt(head: Head, index: number): Shot {
  const s = head.shots[index];
  if (!s || typeof s !== "object") throw new CameraEditError(`shot #${index} is not in the camera block`);
  return s;
}

const asId = (id: string) => (id.startsWith("#") ? id : `#${id}`);

/** aim stop `stop` of shot `shot` at the element `id` (its data-mosio-id) */
export function retargetStop(html: string, shot: number, stop: number, id: string): string {
  return write(html, (head) => {
    const s = shotAt(head, shot);
    if (s.shot === "tour") {
      const t = s.targets;
      if (!Array.isArray(t) || stop < 0 || stop >= t.length) throw new CameraEditError(`shot #${shot} has no stop ${stop + 1}`);
      t[stop] = asId(id);
      return;
    }
    const via = s.via === undefined ? [] : Array.isArray(s.via) ? s.via : [s.via];
    const keys: ["from" | "via" | "to", number][] = [...(s.from !== undefined ? [["from", 0] as ["from", number]] : []), ...via.map((_, i) => ["via", i] as ["via", number]), ["to", 0]];
    const k = keys[stop];
    if (!k) throw new CameraEditError(`shot #${shot} has no stop ${stop + 1}`);
    if (k[0] === "via") {
      via[k[1]] = asId(id);
      s.via = via;
    } else s[k[0]] = asId(id);
  });
}

/** shift a shot's framing by [dx, dy] frame px (added to its `offset`) */
export function nudgeShot(html: string, shot: number, dx: number, dy: number): string {
  return write(html, (head) => {
    const s = shotAt(head, shot);
    const o = Array.isArray(s.offset) && s.offset.length === 2 ? (s.offset as number[]) : [0, 0];
    const next = [Math.round((Number(o[0]) || 0) + dx), Math.round((Number(o[1]) || 0) + dy)];
    if (next.every((v) => v === 0)) delete s.offset;
    else s.offset = next;
  });
}
