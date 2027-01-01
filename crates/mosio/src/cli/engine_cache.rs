//! The segment cache of a render with mnext: the cache, the entries and the keys are those of a Chromium render
//! (`export::plan`), with what only mnext draws with added to the keys: its program, the libraries it draws WebGL with,
//! the fonts of the project, which it loads for every scene, and the files each page may read. So the two engines never
//! read each other's entries, and another mnext reads none of the old ones. The same key means that this mnext took the
//! scene before; what it refuses is never stored.
//!
//! mnext makes one video per scene and one per transition and joins them without encoding again. `--units DIR` hands it
//! the ones the cache has and gets the others back (experiments/mnext/src/project.rs).

use super::engine::{Job, command, gl_info, video_size};
use super::*;
use crate::cache::{Cache, Entry, KEY_SCHEMA, hash_file};
use crate::export::{SegKind, Segment};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// The units of one video: what the cache has of them, and where mnext puts the rest.
pub(super) struct Units {
    /// None with `--no-cache`
    cache: Option<Cache>,
    pub(super) plan: export::Plan,
    /// what the cache has of each segment
    found: Vec<Option<Entry>>,
    /// the sound: its key and what the cache has of it; None without sound
    sound: Option<(String, Option<Entry>)>,
    /// the folder of `--units`
    dir: PathBuf,
}

impl Units {
    /// Looks up every unit of the video and lays out in `dir` what mnext is to reuse. `reads`: what each page may read.
    pub(super) fn find(j: &Job, reads: &serde_json::Map<String, Value>, dir: PathBuf) -> Result<Units> {
        let cache = if j.o.no_cache { None } else { Some(Cache::open_for(j.dir, j.o.cache_dir.as_deref())?) };
        let program = crate::binid::remembered("blake3", j.bin, || hash_file(j.bin))?;
        let env = env(&program)?;
        let gl_settings = ["MNEXT_GL_DEVICE", "MNEXT_GL_ADAPTER"].map(|k| std::env::var(k).ok());
        let common = json!({
            "gl": gl_libraries(j.bin),
            "gl_settings": gl_settings,
            "fonts": fonts(j.p, j.dir)?,
            // how many pieces a scene is encoded in goes by it
            "workers": j.workers.map_or(json!("auto"), |n| json!(n)),
        });
        let mut o = export::Opts { capture: "mnext".into(), hw: None, ..j.o.clone() };
        for s in &j.p.scenes {
            let mut k = common.clone();
            k["reads"] = reads.get(&s.id).cloned().unwrap_or_default();
            o.scene_keys.insert(s.id.clone(), k);
        }
        let plan = export::plan(j.p, j.dir, &env, cache.as_ref(), &o)?;
        let get = |key: &str| cache.as_ref().and_then(|c| c.get(key)).filter(|(_, blob)| encode::is_media_container(blob)).map(|f| f.0);
        let found = plan.segments.iter().map(|s| if s.status == "hit" { get(&s.key) } else { None }).collect();
        // (a sound file that is not there is mnext's to name)
        let key = export::audio_key(j.p, j.dir, &env, &plan).ok().flatten();
        let sound = key.map(|k| {
            let k = export::h(&json!({ "unit": "mnext_sound", "renderer": env.fingerprint, "track": k }));
            let hit = if o.fresh { None } else { get(&k) };
            (k, hit)
        });
        let mut u = Units { cache, plan, found, sound, dir };
        std::fs::create_dir_all(&u.dir).with_context(|| format!("E_OUTPUT: cannot create {}", u.dir.display()))?;
        u.settle(j)?;
        let blob = |e: &Entry| u.cache.as_ref().and_then(|c| c.verified_blob(&e.blob)).and_then(|b| std::path::absolute(b).ok());
        let (mut scenes, mut transitions) = (serde_json::Map::new(), serde_json::Map::new());
        for (s, e) in u.plan.segments.iter().zip(&u.found) {
            let Some(e) = e else { continue };
            match s.kind {
                SegKind::Body { scene, .. } => scenes.insert(j.p.scenes[scene].id.clone(), json!(blob(e))),
                SegKind::Transition { a, .. } => transitions.insert(j.p.scenes[a].id.clone(), json!(blob(e))),
            };
        }
        let sound = u.sound.as_ref().and_then(|s| s.1.as_ref()).and_then(blob);
        let have = json!({ "scenes": scenes, "transitions": transitions, "sound": sound });
        let file = u.dir.join("have.json");
        std::fs::write(&file, serde_json::to_vec(&have)?).with_context(|| format!("E_OUTPUT: cannot write {}", file.display()))?;
        Ok(u)
    }

    /// Takes back what cannot be used as it is: a damaged entry, WebGL drawn on another card than the one there is now,
    /// and a scene whose frames a new transition needs and the cache does not have. Those frames are unpacked here.
    fn settle(&mut self, j: &Job) -> Result<()> {
        for i in 0..self.found.len() {
            if self.plan.segments[i].status == "hit" && self.found[i].is_none() {
                self.miss(i, "its entry in the cache is damaged");
            }
        }
        let cards: Vec<(usize, String)> = (0..self.found.len())
            .filter_map(|i| Some((i, self.found[i].as_ref()?.inputs["drawn"]["webgl_renderer"].as_str()?.to_string())))
            .collect();
        if !cards.is_empty() {
            let now = gl_info(j.bin, Duration::from_secs(5)).ok().and_then(|v| v["renderer"].as_str().map(String::from));
            for (i, _) in cards.into_iter().filter(|(_, was)| Some(was) != now.as_ref()) {
                let why = "its WebGL was drawn on another graphics card";
                self.miss(i, why);
                let SegKind::Body { scene, .. } = self.plan.segments[i].kind else { continue };
                for t in 0..self.found.len() {
                    if matches!(self.plan.segments[t].kind, SegKind::Transition { a, b, .. } if a == scene || b == scene) {
                        self.miss(t, why);
                    }
                }
            }
        }
        // the frames that the transitions to be made blend, of scenes that are not drawn: (segment, blob, first frame, count)
        let mut edges = Vec::new();
        for t in self.plan.segments.iter().filter(|t| t.status == "miss") {
            let SegKind::Transition { a, b, frames, a_start, .. } = t.kind else { continue };
            for (i, first) in [(self.plan.last_body(a), a_start), (self.plan.first_body(b), 0)] {
                if let Some(e) = &self.found[i] {
                    edges.push((i, if i == self.plan.last_body(a) { &e.tail } else { &e.head }.first().cloned(), first, frames));
                }
            }
        }
        // (as they were drawn: at the size of the video)
        let (width, height) = video_size(j.p, j.preset).unwrap_or((j.p.width, j.p.height));
        let frame = width as usize * height as usize * 4;
        let unpacked = each(&edges, |(i, blob, first, count)| {
            let blob = self.cache.as_ref().zip(blob.as_ref()).and_then(|(c, d)| c.verified_blob(d));
            blob.is_some_and(|b| unpack(&b, &self.scene_dir(j, *i), *first, *count, frame).is_ok())
        });
        for (i, _) in edges.iter().map(|e| e.0).zip(unpacked).filter(|(_, ok)| !ok) {
            let _ = std::fs::remove_dir_all(self.scene_dir(j, i));
            self.miss(i, "its frames for a transition are not in the cache");
        }
        Ok(())
    }

    fn miss(&mut self, i: usize, why: &str) {
        self.found[i] = None;
        let s = &mut self.plan.segments[i];
        if s.status == "hit" {
            (s.status, s.reason) = ("miss".into(), why.into());
        }
    }

    /// Where the pieces of segment `i` are: in the folder of its scene, a transition in that of its first one.
    fn scene_dir(&self, j: &Job, i: usize) -> PathBuf {
        let (SegKind::Body { scene, .. } | SegKind::Transition { a: scene, .. }) = self.plan.segments[i].kind;
        self.dir.join(&j.p.scenes[scene].id)
    }

    /// The folder for `--units`; None when nothing is taken from a cache or put there.
    pub(super) fn dir(&self) -> Option<&Path> {
        self.cache.as_ref().map(|_| self.dir.as_path())
    }

    /// What mnext says of the scenes it drew, with what the cache knows of the others put into it.
    pub(super) fn complete(&self, stats: &mut Value) {
        let bodies = self.plan.segments.iter().zip(&self.found).filter(|(s, _)| matches!(s.kind, SegKind::Body { .. }));
        for ((_, e), stat) in bodies.zip(stats["scene_stats"].as_array_mut().into_iter().flatten()) {
            if let Some(e) = e {
                *stat = e.inputs["drawn"].clone();
            }
        }
        if let Some((_, Some(e))) = &self.sound
            && e.inputs["audio_lufs"].is_number()
        {
            stats["audio_lufs"] = e.inputs["audio_lufs"].clone();
        }
    }

    /// Puts what mnext made into the cache. The entry of a unit is written last, when all it names is there.
    pub(super) fn store(&self, j: &Job, stats: &Value) -> Result<()> {
        let Some(cache) = &self.cache else { return Ok(()) };
        // the frames of the transitions first: compressing them is most of the work, and it is shared by the cores
        let mut packs = Vec::new();
        for (i, s) in self.plan.segments.iter().enumerate().filter(|(_, s)| s.status == "miss") {
            if let SegKind::Body { scene, start, end } = s.kind {
                for (first, last) in [(0, start), (end, j.p.scenes[scene].frames)] {
                    packs.push((self.scene_dir(j, i), first, last));
                }
            }
        }
        let mut packed =
            each(&packs, |(dir, first, last)| if first == last { Ok(vec![]) } else { pack(cache, dir, *first, *last).map(|d| vec![d]) })
                .into_iter();
        let put = |s: &str, file: &Path, inputs: Value, head: Vec<String>, tail: Vec<String>| {
            let e = Entry { schema: KEY_SCHEMA.into(), blob: cache.put_file(file)?, frames: vec![], stateful: false, inputs, head, tail };
            cache.put(s, &e)
        };
        for (i, s) in self.plan.segments.iter().enumerate().filter(|(_, s)| s.status == "miss") {
            let dir = self.scene_dir(j, i);
            match s.kind {
                SegKind::Body { scene, .. } => {
                    let (head, tail) = (packed.next().context("E_INTERNAL: head")??, packed.next().context("E_INTERNAL: tail")??);
                    let mut inputs = s.inputs.clone();
                    let of = |k: &str| stats["scene_stats"][scene][k].clone();
                    inputs["drawn"] = json!({ "webgl": of("webgl"), "webgl_renderer": of("webgl_renderer") });
                    put(&s.key, &dir.join("video.mp4"), inputs, head, tail)?;
                }
                SegKind::Transition { .. } => put(&s.key, &dir.join("next.mp4"), s.inputs.clone(), vec![], vec![])?,
            }
        }
        if let Some((key, None)) = &self.sound {
            put(key, &self.dir.join("sound.m4a"), json!({ "unit": "mnext_sound", "audio_lufs": stats["audio_lufs"] }), vec![], vec![])?;
        }
        Ok(())
    }

    /// The units in the result, as `export::Report` names them; and, for the next render's reasons, in `last_render`.
    pub(super) fn report(&self, j: &Job, v: &mut Value) -> Result<()> {
        let segments = &self.plan.segments;
        let of = |status: &'static str| segments.iter().filter(move |s| s.status == status);
        let frames = |s: &mut dyn Iterator<Item = &Segment>| s.map(|s| u64::from(s.frames)).sum::<u64>();
        v["segments_total"] = json!(segments.len());
        v["segments_reused"] = json!(of("hit").count());
        v["segments_rendered"] = json!(of("miss").count());
        v["frames_rendered"] = json!(frames(&mut of("miss")));
        v["frames_reused"] = json!(frames(&mut of("hit")));
        v["segments"] = json!(segments);
        v["cache_bytes"] = json!(self.cache.as_ref().map_or(0, Cache::size_bytes));
        if self.cache.is_some() {
            crate::safefs::Root::open(j.dir)?
                .write_atomic(Path::new(&j.o.last_render), &serde_json::to_vec_pretty(&json!({ "segments": segments }))?, false)
                .with_context(|| format!("writing {}", j.o.last_render))?;
        }
        Ok(())
    }
}

/// What the keys take from a renderer: here the mnext program in Chromium's place.
fn env(program: &str) -> Result<render::Env> {
    Ok(render::Env {
        fingerprint: format!("mnext:{program}"),
        ffmpeg_build_id: encode::ffmpeg_build_id()?,
        chrome: PathBuf::new(),
        chrome_version: String::new(),
        lib_dir: PathBuf::new(),
        extra_flags: vec![],
        renders: Default::default(),
        render_keys: Default::default(),
        lock: PathBuf::new(),
        gpu_pick: None,
        raster: Default::default(),
    })
}

/// The hash of every library mnext can draw WebGL with (`gl::dir` in experiments/mnext/src/gl.rs).
fn gl_libraries(bin: &Path) -> BTreeMap<String, String> {
    let set = command(bin).get_envs().find(|(k, _)| *k == "MNEXT_GL").and_then(|(_, v)| v.map(PathBuf::from));
    // (a program that was started through a link looks beside itself)
    let bin = crate::platform::canonicalize(bin).unwrap_or_else(|_| bin.to_path_buf());
    let dir = set.unwrap_or_else(|| bin.with_file_name("gl"));
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| f.path().is_file());
    files
        .map(|f| {
            let digest = crate::binid::remembered("blake3", &f.path(), || hash_file(&f.path())).unwrap_or_else(|_| "unreadable".into());
            (f.file_name().to_string_lossy().into_owned(), digest)
        })
        .collect()
}

/// The project's font files in the order mnext loads them for every scene, with their hashes.
fn fonts(p: &project::Project, dir: &Path) -> Result<Vec<(String, String)>> {
    let font = |a: &&String| [".otf", ".ttf", ".woff", ".woff2"].iter().any(|e| a.to_ascii_lowercase().ends_with(e));
    p.assets.iter().filter(font).filter(|a| dir.join(a).exists()).map(|a| Ok((a.clone(), hash_file(&dir.join(a))?))).collect()
}

/// `f` of every item, on as many threads as there are cores.
fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let (next, done) = (AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|sc| {
        for _ in 0..cores.min(items.len()) {
            sc.spawn(|| {
                while let Some((i, item)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, items.get(i)?))) {
                    let r = f(item);
                    done.lock_or_recover().push((i, r));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// Frames `[first, last)` of `dir`, as drawn (`<frame>.bgra`), into one blob. Frames that follow each other are nearly the
/// same, so each is kept as its difference from the one before (bytes, wrapping; the first from black): mostly zeros.
fn pack(cache: &Cache, dir: &Path, first: u32, last: u32) -> Result<String> {
    let mut z = zstd::stream::write::Encoder::new(Vec::new(), 1)?;
    let (mut frame, mut before, mut change) = (Vec::new(), Vec::new(), Vec::new());
    for k in first..last {
        frame.clear();
        std::fs::File::open(dir.join(format!("{k}.bgra")))?.read_to_end(&mut frame)?;
        before.resize(frame.len(), 0);
        change.resize(frame.len(), 0);
        for ((c, now), was) in change.iter_mut().zip(&frame).zip(&before) {
            *c = now.wrapping_sub(*was);
        }
        z.write_all(&change)?;
        std::mem::swap(&mut frame, &mut before);
    }
    cache.put_bytes(&z.finish()?)
}

/// The opposite: `count` frames of `size` bytes, the first of them `first`, into `dir`.
fn unpack(blob: &Path, dir: &Path, first: u32, count: u32, size: usize) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut z = zstd::stream::read::Decoder::new(std::fs::File::open(blob)?)?;
    let (mut frame, mut change) = (vec![0u8; size], vec![0; size]);
    for k in first..first + count {
        z.read_exact(&mut change)?;
        for (f, c) in frame.iter_mut().zip(&change) {
            *f = f.wrapping_add(*c);
        }
        std::fs::write(dir.join(format!("{k}.bgra")), &frame)?;
    }
    anyhow::ensure!(z.read(&mut [0])? == 0, "E_CACHE: more frames than the transition has");
    Ok(())
}
