#!/usr/bin/env python3
"""Apply one step of fixtures/w6-revisions/edits.json to a project copy.
usage: apply-edit.py <edits.json> <step-id> <project-dir>
Rollback steps are not applied here (the harness calls `mosio rollback`)."""
import json, shutil, sys
from pathlib import Path

edits, step_id, proj = json.load(open(sys.argv[1])), sys.argv[2], Path(sys.argv[3])
step = next(s for s in edits["steps"] if s["id"] == step_id)
for op in step["ops"]:
    kind = op["op"]
    if kind == "replace_text":
        f = proj / op["file"]; t = f.read_text()
        assert t.count(op["find"]) == 1, f"'{op['find']}' must occur exactly once in {op['file']}"
        f.write_text(t.replace(op["find"], op["replace"]))
    elif kind == "replace_json":
        f = proj / "mosio.json"; m = json.loads(f.read_text())
        *path, last = [p for p in op["pointer"].split("/") if p]
        node = m
        for p in path: node = node[int(p)] if isinstance(node, list) else node[p]
        node[int(last) if isinstance(node, list) else last] = op["value"]
        f.write_text(json.dumps(m, indent=2))
    elif kind == "copy_asset":
        shutil.copyfile(proj / op["src"], proj / op["dst"])
    elif kind == "move_scene":
        f = proj / "mosio.json"; m = json.loads(f.read_text())
        old = [s["id"] for s in m["scenes"]]
        kinds = [(t["kind"], t["frames"]) for t in sorted(m["transitions"], key=lambda t: old.index(t["from"]))]
        sc = next(s for s in m["scenes"] if s["id"] == op["id"]); m["scenes"].remove(sc); m["scenes"].insert(op["index"], sc)
        ids = [s["id"] for s in m["scenes"]]
        # transitions are re-bound by position: the k-th transition keeps its kind and length
        m["transitions"] = [{"from": ids[k], "to": ids[k + 1], "kind": kinds[k][0], "frames": kinds[k][1]} for k in range(len(kinds))]
        f.write_text(json.dumps(m, indent=2))
    elif kind == "rollback":
        pass
    else:
        sys.exit(f"unknown op {kind}")
print(json.dumps({"applied": step_id, "ops": [o["op"] for o in step["ops"]]}))
