#!/usr/bin/env python3
"""The pull request comment (and job summary) of the Mosio render preview action.

usage: comment.py REPORT.json ARTIFACT_URL PROJECT SHA WALL_SECONDS

Standard library only. The first line is a hidden marker the action uses to find and update its own comment.
"""
import json
import sys


def main(argv):
    report_path, artifact_url, project, sha, wall = argv[1:6]
    r = json.load(open(report_path, encoding="utf-8"))
    if "share_url" in r:  # a Hub render job (mode hub)
        return hub_comment(r, artifact_url, project, sha, wall)
    segs = r.get("segments") or []
    total = r.get("segments_total", len(segs))
    rendered = r.get("segments_rendered", sum(1 for s in segs if s.get("status") != "hit"))
    frames = r.get("total_frames") or 0
    video = r.get("video") or {}
    fps = video.get("fps") or 30
    seconds = frames / fps if fps else 0
    out = [f"<!-- mosio-render-preview:{project} -->", "### Mosio render preview", ""]
    out.append(f"**[Download the video]({artifact_url})** · `{project}` at `{sha[:7]}`")
    out.append("")
    out.append("| | |")
    out.append("|---|---|")
    out.append(f"| Length | {seconds:.1f} s, {frames} frames |")
    out.append(f"| Rendered this run | {rendered} of {total} segments ({r.get('frames_rendered', 0)} frames) |")
    out.append(f"| From the cache | {total - rendered} segments ({r.get('frames_reused', 0)} frames) |")
    out.append(f"| Render time | {wall} s |")
    changed = [s for s in segs if s.get("status") != "hit"]
    if changed and len(changed) < len(segs):
        out.append("")
        out.append("Rendered again (their inputs changed): " + ", ".join(f"`{s.get('id')}`" for s in changed[:20])
                   + (" ..." if len(changed) > 20 else ""))
    warnings = r.get("warnings") or []
    if warnings:
        out.append("")
        out.append("<details><summary>Warnings</summary>")
        out.append("")
        for w in warnings[:20]:
            if isinstance(w, dict):
                w = f"`{w.get('code', '')}` {w.get('message', '')}".strip()
            out.append(f"- {str(w)[:300]}")
        out.append("")
        out.append("</details>")
    out.append("")
    out.append("<sub>Updated on every push by the Mosio render action.</sub>")
    print("\n".join(out))


def hub_comment(j, link, project, sha, wall):
    total = j.get("segments_total") or 0
    cached = j.get("segments_cached") or 0
    frames = j.get("frames") or 0
    fps = j.get("fps") or 30
    out = [f"<!-- mosio-render-preview:{project} -->", "### Mosio render preview", ""]
    out.append(f"**[Watch the video]({link})** · `{project}` at `{sha[:7]}` · rendered on the Mosio Hub ({j.get('priority', 'preview')})")
    out.append("")
    out.append("| | |")
    out.append("|---|---|")
    out.append(f"| Length | {frames / fps if fps else 0:.1f} s, {frames} frames |")
    out.append(f"| Rendered this run | {total - cached} of {total} segments |")
    out.append(f"| From the Hub's cache | {cached} segments |")
    out.append(f"| Push and render time | {wall} s |")
    out.append("")
    out.append("<sub>Anyone with the link can watch the video. Updated on every push by the Mosio render action.</sub>")
    print("\n".join(out))


if __name__ == "__main__":
    main(sys.argv)
