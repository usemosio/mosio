//! The capabilities document: which protocol features this runtime supports.

use serde_json::{Map, Value, json};

/// features that are supported, with a note each
const SUPPORTED: &[(&str, &str)] = &[
    ("project.snapshot", "mosio.json + `mosio log`; tree = content hash of tracked files (Core tracked_files rules)"),
    ("project.check", ""),
    ("timeline.get", "derived projection of the Core layout"),
    ("assets.list", ""),
    (
        "preview.live_video_seek",
        "`__mosio._seek(frame, { live: true })`: inline <video> is set, never awaited; not frame-exact, exports and stills ignore it",
    ),
    (
        "preview.inline_media_proxy",
        "declared video/audio are served by the preview origin as a proxy at the same URL once it is ready; renders, exports and stills always use the originals",
    ),
    ("preview.frame", "`mosio preview --frames`; one Chromium launch per request"),
    ("preview.stills", ""),
    (
        "preview.board",
        "`mosio preview --at SCENE=F ... --progress jsonl`: one run for many scenes, one `preview.still` event per finished still",
    ),
    ("preview.media_proxy", "per declared footage asset (`path`): `mosio media proxy` (540p, same frame timestamps)"),
    ("preview.final_export", "plays the MP4 written by the last successful render.start for HEAD"),
    ("inspection.run", ""),
    ("revisions.log", "newest first, one entry per revision"),
    ("revisions.diff", ""),
    ("revisions.commit", ""),
    ("revisions.rollback", ""),
    ("edit.text", "inline children are kept: `runs` or a plain text that maps onto them"),
    ("edit.style", ""),
    ("files.read", "scene HTML, shared CSS/JS and the recipe params file; confined to the project, no symlinks"),
    ("files.write", "write + commit as one revision under the write lock; base revision and tree checked first"),
    ("notes.read", "`mosio notes list|show`; the capture is served by URL (a copy with a TTL)"),
    ("notes.write", "`mosio notes add|reply|resolve|reopen|delete|restore` under the write lock, as human:studio"),
    ("times.read", "`mosio scene times`"),
    ("times.write", "`mosio edit ... time-point`"),
    ("edit.transform3d", "`mosio edit ... transform3d`"),
    ("render.plan", ""),
    ("render.start", "commits a revision (mutation); exclusive with edits for its whole duration"),
    ("render.cancel", "kills the render process group (SIGTERM, then SIGKILL)"),
    ("render.progress", "`mosio render --progress jsonl`: render.progress events, at most 10/s"),
    ("events.project_changed", "directory polling, trailing debounce"),
    ("events.resume", "in-memory replay buffer (512 events) per bridge process"),
    ("media.probe", "`mosio media probe`; declared assets only (E_UNDECLARED_ASSET)"),
    ("media.filmstrip", "`mosio media filmstrip`"),
    ("media.waveform", "`mosio media waveform`"),
    ("media.still", "`mosio media still`"),
    ("media.cues", "`mosio media captions`"),
    ("media.clips", "`mosio media clips`"),
    ("media.edit", "`mosio media edit` under the write lock; the result carries the post-write tree"),
    ("media.frame", "`mosio media frame`"),
    ("media.cutout", "`mosio media cutout` as a job"),
    ("scene.meta", "`title` and `role` on scenes[] through media.edit"),
    ("project.snapshot_at", "`mosio show` (revision store, read-only)"),
    ("media.scene_edit", "`mosio edit ... scene-move|scene-retime` through media.edit"),
    ("videos", "`mosio videos list|duplicate|set-active` and `--video` on render and plan"),
];

fn yes(note: &str, provisional: bool) -> Value {
    let mut m = Map::new();
    m.insert("supported".into(), Value::Bool(true));
    m.insert("provisional".into(), Value::Bool(provisional));
    if !note.is_empty() {
        m.insert("note".into(), note.into());
    }
    Value::Object(m)
}

fn no(note: &str) -> Value {
    json!({"supported": false, "provisional": false, "note": note})
}

pub fn capabilities(core_commit: Option<&str>, imports: bool) -> Value {
    let mut f = Map::new();
    for (k, n) in SUPPORTED {
        f.insert((*k).into(), yes(n, false));
    }
    f.insert("preview.live".into(), yes("scene documents on a site-distinct preview origin with the Core runtime.js injected", true));
    f.insert("revisions.status".into(), no("approval state belongs to a workflow service bound to revision content hashes"));
    f.insert("edit.asset".into(), no("not exposed by the bridge yet"));
    f.insert(
        "media.import".into(),
        if imports {
            yes("`mosio media import` from the configured import roots only", false)
        } else {
            no("no import roots configured for this runtime")
        },
    );
    f.insert(
        "mutations.conflict_detection".into(),
        json!({"supported": false, "level": "limited", "provisional": true, "note": "HEAD + working-tree token checked under the write lock; not atomic against other processes writing at the same moment"}),
    );
    json!({
        "protocol_version": crate::studio_host::proto::PROTOCOL_VERSION,
        "runtime": {"kind": "local", "name": "mosio studio host (Rust) -> mosio CLI", "version": "0.2.0", "core_commit": core_commit},
        "features": f,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_import_follows_the_import_roots() {
        assert_eq!(capabilities(None, true)["features"]["media.import"]["supported"], true);
        assert_eq!(capabilities(None, false)["features"]["media.import"]["supported"], false);
    }
}
