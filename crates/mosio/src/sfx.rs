//! `mosio media sfx list | fetch | add`: a curated pack of recorded sound effects (earshot MIT, Kenney CC0), an optional
//! download like the cutout models (docs/media/SFX.md).
//!
//! - The catalogue (`data/sfx-catalogue.json`) is embedded, so `list` works before the pack is fetched; once the pack
//!   is installed, its own `catalogue.json` (pinned by sha256 in `toolchain.lock.json`, `sfx`) is the one that is read.
//! - The pack is one stored zip, pinned by sha256 and unpacked into `$MOSIO_HOME/sfx/<name>`. Every file is checked
//!   against the catalogue's sha256 before the install is published, and again on each `add` and by `mosio doctor`.
//! - `add` copies one take into a project's `assets/media/` through the ordinary media import, so the file is probed,
//!   fully decoded and declared as an asset, ready for an audio clip.

use crate::lifecycle;
use crate::media_edit;
use crate::project::Project;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SCHEMA: &str = "mosio.sfx/1";
pub const ROLES: [&str; 4] = ["ui", "motion", "story", "ending"];
const EMBEDDED: &str = include_str!("../data/sfx-catalogue.json");

#[derive(clap::Subcommand, Debug, Clone)]
pub enum SfxCmd {
    /// List the sounds in the pack (works before the pack is fetched)
    List {
        /// only this role: ui, motion, story or ending
        #[arg(long)]
        role: Option<String>,
        /// only sounds with this tag
        #[arg(long)]
        tag: Option<String>,
        /// machine-readable output (default: a text table)
        #[arg(long)]
        json: bool,
    },
    /// Download the pack, verify it against the pinned sha256 and install it under $MOSIO_HOME/sfx
    Fetch {
        /// never touch the network (also MOSIO_OFFLINE=1)
        #[arg(long)]
        offline: bool,
        /// reinstall even when the installed pack verifies
        #[arg(long)]
        force: bool,
    },
    /// Copy one sound into a project's assets/media/ and declare it as an asset (fetches the pack on first use)
    Add {
        /// sound id (see `list`)
        id: String,
        /// which take (default 1)
        #[arg(long, default_value_t = 1)]
        take: u32,
        /// the project directory
        #[arg(long)]
        to: PathBuf,
        /// project-relative destination (default assets/media/<id>.flac, or <id>-t<N>.flac for a later take)
        #[arg(long = "as")]
        as_path: Option<String>,
        /// never touch the network (also MOSIO_OFFLINE=1)
        #[arg(long)]
        offline: bool,
        /// place it too: the scene whose time `--at` counts in (the clip then moves with this scene when it is retimed or moved)
        #[arg(long, requires = "at")]
        scene: Option<String>,
        /// seconds into `--scene` where the sound must land (its onset, not the file start: the lead is subtracted)
        #[arg(long, requires = "scene")]
        at: Option<f64>,
        /// the audio track to place it on (created when missing)
        #[arg(long, default_value = "sfx")]
        track: String,
        /// clip gain in dB
        #[arg(long, allow_negative_numbers = true)]
        gain: Option<f64>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Take {
    take: u32,
    file: String,
    sha256: String,
    bytes: u64,
    seconds: f64,
    lead: f64,
    align: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Sound {
    id: String,
    role: String,
    category: String,
    tags: Vec<String>,
    duration_s: f64,
    lead_s: f64,
    align: String,
    source: String,
    licence: String,
    takes: Vec<Take>,
}

#[derive(Debug, Clone, Deserialize)]
struct Catalogue {
    schema: String,
    pack: String,
    sounds: Vec<Sound>,
}

#[derive(Debug, Clone)]
struct Pack {
    name: String,
    url: String,
    archive_sha256: String,
    size_bytes: u64,
    catalogue_sha256: String,
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn pack_from_lock(lock: &Value) -> Result<Pack> {
    let s = lock.get("sfx").ok_or_else(|| anyhow!("E_SFX_LOCK: toolchain.lock.json has no `sfx` entry"))?;
    let text = |k: &str| s.get(k).and_then(Value::as_str).map(String::from).ok_or_else(|| anyhow!("E_SFX_LOCK: sfx.{k} is missing"));
    let p = Pack {
        name: text("name")?,
        url: text("url")?,
        archive_sha256: text("archive_sha256")?,
        size_bytes: s.get("size_bytes").and_then(Value::as_u64).ok_or_else(|| anyhow!("E_SFX_LOCK: sfx.size_bytes is missing"))?,
        catalogue_sha256: text("catalogue_sha256")?,
    };
    ensure!(
        is_sha256(&p.archive_sha256) && is_sha256(&p.catalogue_sha256),
        "E_SFX_LOCK: sfx needs sha256 digests (scripts/sfx-pack.py --update-lock writes them)"
    );
    ensure!(p.url.starts_with("https://") || p.url.starts_with("file://"), "E_SFX_LOCK: sfx.url must be an https:// (or file://) url");
    ensure!(
        !p.name.is_empty() && p.name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'),
        "E_SFX_LOCK: sfx.name must be a plain name"
    );
    Ok(p)
}

fn parse_catalogue(text: &str) -> Result<Catalogue> {
    let c: Catalogue = serde_json::from_str(text).context("E_SFX_CATALOGUE: parsing the sound catalogue")?;
    ensure!(c.schema == SCHEMA, "E_SFX_CATALOGUE: catalogue schema {} is not {SCHEMA}", c.schema);
    for s in &c.sounds {
        ensure!(!s.takes.is_empty() && !s.id.is_empty(), "E_SFX_CATALOGUE: sound {} has no takes", s.id);
        for t in &s.takes {
            let plain = t.file.strip_prefix("flac/").is_some_and(|n| {
                !n.is_empty() && n.ends_with(".flac") && !n.contains('/') && !n.starts_with('.') && n.bytes().all(|b| b.is_ascii_graphic())
            });
            ensure!(plain && is_sha256(&t.sha256), "E_SFX_CATALOGUE: sound {} has an unusable take entry {}", s.id, t.file);
        }
    }
    Ok(c)
}

fn install_dir(home: &Path, p: &Pack) -> PathBuf {
    home.join("sfx").join(&p.name)
}

fn sha(p: &Path) -> Result<String> {
    ensure!(
        std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()),
        "E_SFX_PACK: {} is missing or is not a regular file",
        p.display()
    );
    crate::doctor::sha256_file(p)
}

enum State {
    Missing,
    Ok,
    Bad(String),
}

/// The installed pack: its catalogue must be the pinned one and every file must match the catalogue.
fn state(dir: &Path, pack: &Pack) -> (State, Option<Catalogue>) {
    let cat_path = dir.join("catalogue.json");
    if !cat_path.exists() {
        return (State::Missing, None);
    }
    match sha(&cat_path) {
        Ok(h) if h == pack.catalogue_sha256 => {}
        Ok(h) => return (State::Bad(format!("catalogue.json has sha256 {h}, the lock pins {}", pack.catalogue_sha256)), None),
        Err(e) => return (State::Bad(format!("{e:#}")), None),
    }
    let cat = match std::fs::read_to_string(&cat_path).map_err(anyhow::Error::from).and_then(|t| parse_catalogue(&t)) {
        Ok(c) => c,
        Err(e) => return (State::Bad(format!("{e:#}")), None),
    };
    for t in cat.sounds.iter().flat_map(|s| &s.takes) {
        match sha(&dir.join(&t.file)) {
            Ok(h) if h == t.sha256 => {}
            Ok(h) => return (State::Bad(format!("{} has sha256 {h}, the catalogue says {}", t.file, t.sha256)), Some(cat)),
            Err(e) => return (State::Bad(format!("{e:#}")), Some(cat)),
        }
    }
    (State::Ok, Some(cat))
}

fn offline(flag: bool) -> bool {
    flag || std::env::var_os("MOSIO_OFFLINE").is_some_and(|v| !v.is_empty() && v != "0")
}

fn curl(url: &str, dest: &Path, max_bytes: u64) -> Result<()> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "--proto", "=https,file", "--tlsv1.2", "--retry", "2", "--connect-timeout", "20", "--max-time", "1800"])
        .args(["--max-filesize", &max_bytes.to_string(), "-o"])
        .arg(dest)
        .arg(url);
    let o = lifecycle::output(&mut cmd, "curl", lifecycle::global())
        .map_err(|e| if format!("{e:#}").starts_with("E_CANCELLED") { e } else { anyhow!("E_SFX_OFFLINE: cannot run curl: {e:#}") })?;
    ensure!(
        o.status.success(),
        "E_SFX_OFFLINE: downloading {url} failed ({}); connect once and run `mosio media sfx fetch`",
        String::from_utf8_lossy(&o.stderr).trim()
    );
    Ok(())
}

/// Download, verify (archive, then every file), unpack into a staging directory and publish it with a rename.
fn install(home: &Path, pack: &Pack) -> Result<PathBuf> {
    let root = home.join("sfx");
    std::fs::create_dir_all(&root).with_context(|| format!("E_SFX_PACK: cannot write {} (is MOSIO_HOME owned by you?)", root.display()))?;
    let archive = root.join(format!(".download-{}.zip", std::process::id()));
    let staging = root.join(format!(".staging-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let cleanup = |e: anyhow::Error| {
        let _ = std::fs::remove_file(&archive);
        let _ = std::fs::remove_dir_all(&staging);
        e
    };
    curl(&pack.url, &archive, pack.size_bytes.saturating_mul(2).max(1 << 20)).map_err(cleanup)?;
    let got = sha(&archive).map_err(cleanup)?;
    if got != pack.archive_sha256 {
        return Err(cleanup(anyhow!(
            "E_SFX_HASH: the SFX pack downloaded with sha256 {got}, the lock pins {}; nothing was installed",
            pack.archive_sha256
        )));
    }
    std::fs::create_dir_all(&staging).map_err(|e| cleanup(e.into()))?;
    let mut cmd = Command::new("unzip");
    cmd.args(["-q", "-o"]).arg(&archive).arg("-d").arg(&staging);
    let out = lifecycle::output(&mut cmd, "unzip", lifecycle::global())
        .map_err(|e| cleanup(anyhow!("E_SFX_PACK: unzip is needed to unpack the SFX pack: {e:#}")))?;
    if !out.status.success() {
        return Err(cleanup(anyhow!("E_SFX_PACK: the SFX pack does not unpack: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    let _ = std::fs::remove_file(&archive);
    match state(&staging, pack) {
        (State::Ok, _) => {}
        (State::Bad(why), _) => {
            return Err(cleanup(anyhow!("E_SFX_PACK: the downloaded pack does not match its catalogue ({why}); nothing was installed")));
        }
        (State::Missing, _) => {
            return Err(cleanup(anyhow!("E_SFX_PACK: the downloaded pack has no catalogue.json; nothing was installed")));
        }
    }
    let dest = install_dir(home, pack);
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&staging, &dest).map_err(|e| cleanup(anyhow!("installing the SFX pack: {e}")))?;
    Ok(dest)
}

/// The installed, verified pack; downloaded first when missing (or bad) and `may_fetch`.
fn ensure_installed(home: &Path, pack: &Pack, may_fetch: bool, force: bool) -> Result<(PathBuf, Catalogue, bool)> {
    let dir = install_dir(home, pack);
    if !force {
        match state(&dir, pack) {
            (State::Ok, Some(c)) => return Ok((dir, c, false)),
            (State::Bad(why), _) if !may_fetch => {
                bail!("E_SFX_HASH: the installed SFX pack is damaged ({why}); run `mosio media sfx fetch --force`")
            }
            _ => {}
        }
    }
    ensure!(may_fetch, "E_SFX_MISSING: the SFX pack is not installed and downloads are off; run `mosio media sfx fetch` once while online");
    install(home, pack)?;
    match state(&dir, pack) {
        (State::Ok, Some(c)) => Ok((dir, c, true)),
        _ => bail!("E_SFX_PACK: the installed pack does not verify"),
    }
}

fn load(lock_path: &Path) -> Result<(Value, Pack, PathBuf)> {
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(lock_path)?).context("parsing toolchain.lock.json")?;
    let pack = pack_from_lock(&lock)?;
    let home = crate::cutout::mosio_home(lock_path);
    Ok((lock, pack, home))
}

fn filtered<'a>(c: &'a Catalogue, role: Option<&str>, tag: Option<&str>) -> Result<Vec<&'a Sound>> {
    if let Some(r) = role {
        ensure!(ROLES.contains(&r), "E_SFX_ROLE: role must be one of {}, got {r:?}", ROLES.join(", "));
    }
    Ok(c.sounds.iter().filter(|s| role.is_none_or(|r| s.role == r) && tag.is_none_or(|t| s.tags.iter().any(|x| x == t))).collect())
}

/// The catalogue to show: the installed pack's when it verifies, else the embedded one.
fn view(pack: &Pack, home: &Path) -> (Catalogue, Option<PathBuf>) {
    let dir = install_dir(home, pack);
    match state(&dir, pack) {
        (State::Ok, Some(c)) => (c, Some(dir)),
        _ => (parse_catalogue(EMBEDDED).expect("the embedded catalogue parses (checked by a unit test)"), None),
    }
}

pub fn list_value(lock_path: &Path, role: Option<&str>, tag: Option<&str>) -> Result<Value> {
    let (_, pack, home) = load(lock_path)?;
    let (cat, dir) = view(&pack, &home);
    let sounds = filtered(&cat, role, tag)?;
    let rows: Vec<Value> = sounds
        .iter()
        .map(|s| {
            let mut v = json!({ "id": s.id, "role": s.role, "category": s.category, "tags": s.tags, "duration_s": s.duration_s,
                "lead_s": s.lead_s, "align": s.align, "source": s.source, "licence": s.licence, "takes": s.takes.len() });
            if let Some(d) = &dir {
                v["paths"] = json!(s.takes.iter().map(|t| d.join(&t.file)).collect::<Vec<_>>());
            }
            v
        })
        .collect();
    Ok(
        json!({ "ok": true, "schema": SCHEMA, "pack": cat.pack, "installed": dir.is_some(), "root": dir, "count": rows.len(), "sounds": rows }),
    )
}

pub fn list_text(lock_path: &Path, role: Option<&str>, tag: Option<&str>) -> Result<String> {
    let (_, pack, home) = load(lock_path)?;
    let (cat, dir) = view(&pack, &home);
    let sounds = filtered(&cat, role, tag)?;
    let mut out = format!("{:<20} {:<7} {:>6} {:>7} {:>5}  {}\n", "id", "role", "dur s", "lead s", "takes", "tags");
    for s in &sounds {
        out += &format!("{:<20} {:<7} {:>6.2} {:>7.3} {:>5}  {}\n", s.id, s.role, s.duration_s, s.lead_s, s.takes.len(), s.tags.join(","));
    }
    out += &match dir {
        Some(d) => format!("{} sounds ({} installed at {})\n", sounds.len(), cat.pack, d.display()),
        None => format!("{} sounds ({} not installed: mosio media sfx fetch)\n", sounds.len(), cat.pack),
    };
    Ok(out)
}

pub fn run(cmd: &SfxCmd, lock_path: &Path) -> Result<Value> {
    match cmd {
        SfxCmd::List { role, tag, .. } => list_value(lock_path, role.as_deref(), tag.as_deref()),
        SfxCmd::Fetch { offline: off, force } => {
            let (_, pack, home) = load(lock_path)?;
            ensure!(!offline(*off), "E_SFX_OFFLINE: fetch needs the network, but --offline / MOSIO_OFFLINE is set");
            let (dir, cat, fetched) = ensure_installed(&home, &pack, true, *force)?;
            let paths: serde_json::Map<String, Value> =
                cat.sounds.iter().map(|s| (s.id.clone(), json!(s.takes.iter().map(|t| dir.join(&t.file)).collect::<Vec<_>>()))).collect();
            let files: usize = cat.sounds.iter().map(|s| s.takes.len()).sum();
            Ok(json!({ "ok": true, "schema": SCHEMA, "fetched": fetched, "pack": cat.pack, "sounds": cat.sounds.len(), "files": files,
                "root": dir, "catalogue": dir.join("catalogue.json"), "credits": dir.join("CREDITS.md"), "notice": dir.join("NOTICE"),
                "licence": "MIT (earshot) and CC0-1.0 (Kenney); see NOTICE and CREDITS.md in the pack", "paths": paths }))
        }
        SfxCmd::Add { id, take, to, as_path, offline: off, scene, at, track, gain } => {
            let (_, pack, home) = load(lock_path)?;
            let fps = Project::load_checked(to)?.fps_int();
            let (dir, cat, _) = ensure_installed(&home, &pack, !offline(*off), false)?;
            let s = cat
                .sounds
                .iter()
                .find(|s| s.id == *id)
                .ok_or_else(|| anyhow!("E_SFX_UNKNOWN: no sound '{id}' in the pack (mosio media sfx list shows the ids)"))?;
            let t = s
                .takes
                .iter()
                .find(|t| t.take == *take)
                .ok_or_else(|| anyhow!("E_SFX_TAKE: sound '{id}' has {} take(s), not take {take}", s.takes.len()))?;
            let rel = as_path.clone().unwrap_or_else(|| {
                if t.take == 1 { format!("assets/media/{}.flac", s.id) } else { format!("assets/media/{}-t{}.flac", s.id, t.take) }
            });
            let src = dir.join(&t.file);
            ensure!(sha(&src)? == t.sha256, "E_SFX_HASH: {} changed on disk; run `mosio media sfx fetch --force`", src.display());
            let imported = media_edit::import(to, &src, Some(&rel), media_edit::DEFAULT_MAX_IMPORT_GIB << 30)?;
            let frames = ((t.seconds * fps as f64).ceil() as u64).max(1);
            let lead_frames = (t.lead * fps as f64).round() as u64;
            let mut v = json!({ "ok": true, "schema": SCHEMA, "id": s.id, "take": t.take, "asset": rel, "seconds": t.seconds, "lead_s": t.lead,
                "align": t.align, "source": s.source, "licence": s.licence, "fps": fps,
                "clip": { "src": rel, "frames": frames },
                "place": format!("to land the sound on frame F, start the clip at F - {lead_frames} (lead {:.3} s, {}); or add with --scene S --at SECONDS", t.lead, t.align),
                "import": imported });
            if let (Some(scene), Some(at)) = (scene, at) {
                let _lock = media_edit::lock(to)?;
                let placed = place(to, &Cue { sound: &s.id, src: &rel, frames, lead_frames, scene, at: *at, track, gain: *gain })?;
                let (rev, created) = crate::revision::Store::open(to)?.commit(&format!("sfx: {} at {scene} {at}s", s.id))?;
                v["placed"] = placed;
                v["revision"] = json!({ "id": rev.id, "created": created });
            }
            Ok(v)
        }
    }
}

/// One sound to place at a scene time.
struct Cue<'a> {
    sound: &'a str,
    src: &'a str,
    frames: u64,
    lead_frames: u64,
    scene: &'a str,
    at: f64,
    track: &'a str,
    gain: Option<f64>,
}

/// Put `c` on its audio track so the sound's onset lands on `c.at` seconds into `c.scene`: the clip starts `lead`
/// frames earlier. The scene's start comes from the program (transitions included), so the agent never does the frame
/// arithmetic, and the clip starts inside its scene, so `mosio edit` moves it when the scene is retimed or moved.
fn place(dir: &Path, c: &Cue) -> Result<Value> {
    let mut p = Project::load_single(dir)?;
    let fps = p.fps_int();
    let spans = crate::scene_edit::spans(&p);
    let Some((_, start, end)) = spans.iter().find(|(id, _, _)| id == c.scene) else {
        let ids: Vec<&str> = spans.iter().map(|(id, _, _)| id.as_str()).collect();
        bail!("E_SFX_SCENE: no scene '{}' (scenes: {})", c.scene, ids.join(", "));
    };
    let len_s = (end - start) as f64 / fps as f64;
    ensure!(c.at.is_finite() && c.at >= 0.0 && c.at < len_s, "E_SFX_AT: --at {} is outside scene '{}' (0 to {len_s:.3} s)", c.at, c.scene);
    let land = start + (c.at * fps as f64).round() as u64;
    ensure!(
        land >= c.lead_frames,
        "E_SFX_AT: the sound's lead is {} frames, so it cannot land on frame {land}; place it later",
        c.lead_frames
    );
    let first = land - c.lead_frames;
    let frames = c.frames.min(p.total_frames().saturating_sub(first)).max(1);
    let mut id = format!("{}-{land}", c.sound);
    let taken = |id: &str, p: &Project| p.tracks.iter().any(|t| t.clips.iter().any(|k| k.id == id));
    for n in 2.. {
        if !taken(&id, &p) {
            break;
        }
        id = format!("{}-{land}-{n}", c.sound);
    }
    let mut clip = json!({ "id": id, "src": c.src, "start": first, "frames": frames });
    if let Some(g) = c.gain {
        clip["gain_db"] = json!(g);
    }
    let clip: crate::project::Clip = serde_json::from_value(clip)?;
    match p.tracks.iter_mut().find(|t| t.id == c.track) {
        Some(t) => {
            ensure!(t.kind == "audio", "E_SFX_TRACK: track '{}' is a {} track; name an audio track with --track", c.track, t.kind);
            t.clips.push(clip);
            t.clips.sort_by_key(|k| k.start);
        }
        None => p.tracks.push(serde_json::from_value(json!({ "id": c.track, "kind": "audio", "clips": [clip] }))?),
    }
    let report = p.check(dir, true);
    if let Some(e) = report.errors.first() {
        bail!("{}: placing the sound would make the project invalid: {}", e.code, e.message);
    }
    media_edit::atomic_write(dir, &dir.join("mosio.json"), p.to_manifest()?.as_bytes())?;
    Ok(json!({ "track": c.track, "clip": id, "start": first, "frames": frames, "lands_on": land, "scene": c.scene, "at": c.at }))
}

/// `mosio doctor` rows: the installed pack, if any, against the lock.
pub fn doctor_checks(lock: &Value, home: &Path) -> Vec<(String, &'static str, String)> {
    let pack = match pack_from_lock(lock) {
        Ok(p) => p,
        Err(e) => return vec![("sfx.pack".into(), "fail", format!("{e:#}"))],
    };
    let dir = install_dir(home, &pack);
    let mut v = vec![match state(&dir, &pack) {
        (State::Ok, Some(c)) => ("sfx.pack_sha256".into(), "ok", format!("{} ({} sounds) verified", pack.name, c.sounds.len())),
        (State::Ok, None) | (State::Missing, _) => {
            ("sfx.pack_sha256".into(), "info", format!("{} not installed (optional): mosio media sfx fetch", pack.name))
        }
        (State::Bad(why), _) => ("sfx.pack_sha256".into(), "fail", format!("{} does not match the lock: {why}", pack.name)),
    }];
    v.push(("sfx.licences".into(), "info", "earshot MIT, Kenney CC0; see THIRD_PARTY_NOTICES.md and docs/media/SFX.md".into()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalogue_is_the_pinned_one_and_well_formed() {
        let lock: Value = serde_json::from_str(include_str!("../../../toolchain.lock.json")).unwrap();
        let pack = pack_from_lock(&lock).unwrap();
        let h = {
            use sha2::{Digest, Sha256};
            format!("{:x}", Sha256::digest(EMBEDDED.as_bytes()))
        };
        assert_eq!(h, pack.catalogue_sha256, "run scripts/sfx-pack.py --update-lock after changing the pack");
        let c = parse_catalogue(EMBEDDED).unwrap();
        assert!(c.sounds.len() >= 80);
        for s in &c.sounds {
            assert!(ROLES.contains(&s.role.as_str()), "{}: role {}", s.id, s.role);
            assert!(s.licence == "MIT" || s.licence == "CC0-1.0", "{}: licence {}", s.id, s.licence);
            assert!(s.takes.iter().enumerate().all(|(i, t)| t.take as usize == i + 1));
        }
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("assets/media")).unwrap();
        std::fs::write(d.path().join("assets/media/hit.flac"), b"x").unwrap();
        for s in ["a", "b"] {
            std::fs::write(d.path().join(format!("{s}.html")), "<html></html>").unwrap();
        }
        std::fs::write(
            d.path().join("mosio.json"),
            r#"{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"assets":["assets/media/hit.flac"],
               "scenes":[{"id":"a","src":"a.html","frames":60},{"id":"b","src":"b.html","frames":90}]}"#,
        )
        .unwrap();
        d
    }

    fn cue(scene: &str, at: f64) -> Cue<'_> {
        Cue { sound: "hit", src: "assets/media/hit.flac", frames: 20, lead_frames: 3, scene, at, track: "sfx", gain: Some(-4.0) }
    }

    #[test]
    fn lands_the_onset_on_the_scene_time() {
        let d = project();
        let v = place(d.path(), &cue("b", 1.0)).unwrap();
        // scene b starts at 60; 1.0 s = 30 frames; the clip starts 3 frames (the lead) earlier
        assert_eq!((v["lands_on"].as_u64(), v["start"].as_u64()), (Some(90), Some(87)));
        let p = Project::load_single(d.path()).unwrap();
        let t = p.tracks.iter().find(|t| t.id == "sfx").unwrap();
        assert_eq!((t.kind.as_str(), t.clips[0].start, t.clips[0].gain_db), ("audio", 87, -4.0));
        // a second cue on the same frame gets its own id
        assert_eq!(place(d.path(), &cue("b", 1.0)).unwrap()["clip"], "hit-90-2");
    }

    #[test]
    fn refuses_unknown_scenes_and_times_outside_the_scene() {
        let d = project();
        assert!(format!("{:#}", place(d.path(), &cue("zz", 1.0)).unwrap_err()).contains("E_SFX_SCENE"));
        assert!(format!("{:#}", place(d.path(), &cue("a", 2.0)).unwrap_err()).contains("E_SFX_AT"));
        assert!(format!("{:#}", place(d.path(), &cue("a", 0.0)).unwrap_err()).contains("E_SFX_AT"));
    }
}
