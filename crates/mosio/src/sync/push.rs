use super::*;

// ----------------------------------------------------------------------------------------------------- push

/// What a set of revisions needs, by kind.
#[derive(Default)]
pub(super) struct Closure {
    /// tree objects
    pub(super) trees: BTreeSet<String>,
    /// files stored whole
    pub(super) blobs: BTreeSet<String>,
    /// files stored in pieces: digest to its chunks
    pub(super) manifests: BTreeMap<String, Vec<(String, u64)>>,
    /// files this store does not have (a partial clone's)
    pub(super) absent: BTreeSet<String>,
}

pub(super) fn gather(st: &Store, revs: &[String]) -> Result<Closure> {
    let fs = st.cache().fs_blobs();
    let mut c = Closure::default();
    for id in revs {
        let r = st.load_record(id)?;
        if r.schema != REVISION_SCHEMA {
            return Err(sync_err(
                "E_SYNC_FORMAT",
                format!("revision {id} is in the older {} format; run any mosio command that writes to migrate it first", r.schema),
            ));
        }
        let (mut trees, mut files) = (Vec::new(), BTreeMap::new());
        crate::tree::walk(st.cache().blobs(), &r.tree, &mut trees, &mut files)?;
        c.trees.extend(trees);
        for d in files.into_values() {
            if let Some(m) = fs.manifest_of(&d) {
                c.manifests.insert(d, m.chunks);
            } else if fs.has(&d).unwrap_or(false) {
                c.blobs.insert(d);
            } else {
                c.absent.insert(d);
            }
        }
    }
    Ok(c)
}

pub(super) fn current_take(st: &Store, take: Option<&str>) -> Result<String> {
    match take {
        Some(t) => {
            refs::check_ref_name(t)?;
            Ok(t.to_string())
        }
        None => match st.current_head() {
            Head::Branch(n) => Ok(n),
            _ => bail!("E_TAKE_NOT_FOUND: HEAD is detached; name the take to push"),
        },
    }
}

/// Upload workers when neither `--jobs` nor `MOSIO_SYNC_JOBS` says.
pub const DEFAULT_JOBS: usize = 4;
pub(super) const MAX_JOBS: usize = 16;

/// What a push is asked to do beyond naming the remote and the take.
#[derive(Clone, Default)]
pub struct PushOpts {
    /// move a remote take that is not an ancestor, and a remote tag that is somewhere else
    pub force: bool,
    /// upload workers (default: `MOSIO_SYNC_JOBS`, else [`DEFAULT_JOBS`])
    pub jobs: Option<usize>,
    /// send the take only
    pub no_tags: bool,
}

pub(super) fn resolve_jobs(flag: Option<usize>) -> Result<usize> {
    let n = match flag {
        Some(n) => n,
        None => match std::env::var("MOSIO_SYNC_JOBS") {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("E_ARGS: MOSIO_SYNC_JOBS={v:?} is not a number of upload workers (1 to {MAX_JOBS})"))?,
            _ => DEFAULT_JOBS,
        },
    };
    if n == 0 || n > MAX_JOBS {
        bail!("E_ARGS: {n} upload workers is not allowed (1 to {MAX_JOBS})");
    }
    Ok(n)
}

/// `mosio push [REMOTE] [TAKE] [--force] [--jobs N] [--no-tags]`.
pub fn push(project: &Path, remote_name: Option<&str>, take: Option<&str>, opts: &PushOpts) -> Result<Value> {
    push_with(project, remote_name, take, opts, TestFaults::from_env(), Limits::from_env()?)
}

/// A tag the push creates or moves on the remote.
pub(super) struct TagMove {
    pub(super) name: String,
    pub(super) old: Option<String>,
    pub(super) new: String,
    pub(super) force: bool,
}

pub(super) fn push_with(
    project: &Path,
    remote_name: Option<&str>,
    take: Option<&str>,
    opts: &PushOpts,
    faults: TestFaults,
    limits: Limits,
) -> Result<Value> {
    let force = opts.force;
    let jobs = resolve_jobs(opts.jobs)?;
    let st = Store::open(project)?;
    let (name, url) = remote::resolve(project, remote_name)?;
    let rem = remote::open_project(&url, true)?;
    // the server's own limits (GET /v1/limits) tighten ours: a file it would refuse is refused here, before any upload
    let limits = match rem.server_limits()? {
        Some(s) => Limits { max_blob: limits.max_blob.min(s.max_blob), stream_min: limits.stream_min.min(s.stream_min) },
        None => limits,
    };
    let take = current_take(&st, take)?;
    let tip = refs::read_ref(project, "heads", &take)
        .with_context(|| format!("E_TAKE_NOT_FOUND: there is no take {take:?} to push (mosio take list)"))?;
    let remote_heads = rem.refs()?;
    let remote_tip = remote_heads.get(&take).cloned();
    // tags: which the remote lacks, which it has elsewhere; decided before anything is sent
    let local_tags = if opts.no_tags { vec![] } else { refs::list_refs(project, "tags") };
    let remote_tags = if opts.no_tags { BTreeMap::new() } else { rem.tags()? };
    if remote_tags.contains_key(&take) {
        return Err(remote::tag_exists(&take, remote_tags.get(&take).map(String::as_str), "tag-exists"));
    }
    let (mut tag_moves, mut tag_conflicts): (Vec<TagMove>, Vec<Value>) = (vec![], vec![]);
    for (n, t) in &local_tags {
        if let Some(h) = remote_heads.get(n) {
            tag_conflicts.push(json!({ "name": n, "local": t, "remote": h, "reason": "take-exists" }));
            continue;
        }
        match remote_tags.get(n) {
            Some(r) if r == t => {}
            None => tag_moves.push(TagMove { name: n.clone(), old: None, new: t.clone(), force: false }),
            Some(r) if force => tag_moves.push(TagMove { name: n.clone(), old: Some(r.clone()), new: t.clone(), force: true }),
            Some(r) => tag_conflicts.push(json!({ "name": n, "local": t, "remote": r, "reason": "exists" })),
        }
    }
    if let Some(first) = tag_conflicts.first() {
        let names: Vec<&str> = tag_conflicts.iter().filter_map(|c| c["name"].as_str()).collect();
        let reason = first["reason"].as_str().unwrap_or("exists");
        return Err(sync_err_with(
            "E_SYNC_TAG_EXISTS",
            if reason == "take-exists" {
                format!("the remote has a take named like the tag(s) {}; a tag cannot share its name with a take", names.join(", "))
            } else {
                format!(
                    "the tag(s) {} are on the remote at other revisions; a tag is not moved unless the push says --force (or push with --no-tags)",
                    names.join(", ")
                )
            },
            json!({ "ref": first["name"], "current": first["remote"], "reason": reason, "tags": tag_conflicts }),
        ));
    }
    let tags_json = |sent: usize| {
        json!({
            "total": local_tags.len(), "sent": sent, "skipped": local_tags.len() - sent,
            "forced": tag_moves.iter().filter(|m| m.force).map(|m| m.name.clone()).collect::<Vec<_>>(),
        })
    };
    let take_needed = remote_tip.as_deref() != Some(tip.as_str());
    let base =
        json!({ "ok": true, "remote": name, "url": rem.url(), "ref": take, "old": remote_tip, "new": tip, "forced": false, "jobs": jobs });
    let zero = |v: &mut Value| {
        v["revisions"] = json!({ "sent": 0 });
        v["objects"] = json!({ "total": 0, "sent": 0, "skipped": 0, "streamed": 0 });
        v["chunks"] = json!({ "total": 0, "sent": 0, "skipped": 0 });
        v["bytes"] = json!({ "sent": 0, "resumed": 0 });
    };
    if !take_needed && tag_moves.is_empty() {
        set_tracking(project, &name, &take, &tip)?;
        let mut v = base;
        zero(&mut v);
        v["tags"] = tags_json(0);
        v["up_to_date"] = json!(true);
        return Ok(v);
    }
    let graph = |tips: &[&str]| mergebase::closure(tips, &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default());
    let mut forced = false;
    if take_needed && let Some(r) = &remote_tip {
        let g = graph(&[&tip]);
        if !mergebase::is_ancestor(&g, r, &tip) {
            if !force {
                return Err(remote::diverged(&take, Some(r), "not-fast-forward"));
            }
            forced = true;
        }
    }
    // the revisions the remote lacks: walk back from the tips (the take's and the tags') a level at a time until the remote has them
    let mut send: Vec<String> = Vec::new();
    let mut frontier: Vec<String> = Vec::new();
    if take_needed {
        frontier.push(tip.clone());
    }
    for m in &tag_moves {
        if !frontier.contains(&m.new) {
            frontier.push(m.new.clone());
        }
    }
    let mut seen: BTreeSet<String> = frontier.iter().cloned().collect();
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for id in missing_all(&*rem, Kind::Rev, &frontier)? {
            let rec = st.load_record(&id).with_context(|| format!("E_REVISION: revision {id} is in the history but has no record here"))?;
            for p in rec.parents {
                if seen.insert(p.clone()) {
                    next.push(p);
                }
            }
            send.push(id);
        }
        frontier = next;
    }
    let order = parents_first(&send, &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default());
    let c = gather(&st, &order)?;
    // which of the objects the remote lacks (this is the dedupe)
    let whole: Vec<String> = c.trees.iter().chain(c.blobs.iter()).cloned().collect();
    let man_ids: Vec<String> = c.manifests.keys().cloned().collect();
    let chunk_lens: BTreeMap<String, u64> = c.manifests.values().flatten().cloned().collect();
    let chunk_ids: Vec<String> = chunk_lens.keys().cloned().collect();
    let miss_whole = missing_all(&*rem, Kind::Blob, &whole)?;
    let miss_man = missing_all(&*rem, Kind::Manifest, &man_ids)?;
    let miss_chunks = missing_all(&*rem, Kind::Chunk, &chunk_ids)?;
    let absent: Vec<String> = c.absent.iter().cloned().collect();
    if let Some(d) = missing_all(&*rem, Kind::Blob, &absent)?.into_iter().next() {
        return Err(sync_err(
            "E_SYNC_MISSING",
            format!(
                "file {d} is not downloaded here (a partial clone) and the remote does not have it; run `mosio fetch` or render once to download it, then push"
            ),
        ));
    }
    let fs = st.cache().fs_blobs();
    // the upload list: files that stream first (the long transfers start early), then the small objects
    let mut list: Vec<Job> = Vec::new();
    let mut small: Vec<Job> = Vec::new();
    for id in c.trees.iter().chain(c.blobs.iter()).filter(|i| miss_whole.contains(*i)) {
        let size = fs.size(id).map_err(|e| anyhow::anyhow!("{e}"))?;
        if size > limits.max_blob {
            return Err(limits.too_big(&format!("file {id}"), size));
        }
        let job = Job { kind: Kind::Blob, id: id.clone(), stream: (size >= limits.stream_min).then_some(size) };
        if job.stream.is_some() { list.push(job) } else { small.push(job) }
    }
    list.extend(small);
    list.extend(miss_man.iter().map(|id| Job { kind: Kind::Manifest, id: id.clone(), stream: None }));
    list.extend(miss_chunks.iter().map(|id| Job { kind: Kind::Chunk, id: id.clone(), stream: None }));
    let hold = faults.hold_ms;
    let up = Uploader {
        rem: &*rem,
        fs,
        puts: AtomicUsize::new(0),
        bytes: AtomicU64::new(0),
        resumed: AtomicU64::new(0),
        streamed: AtomicUsize::new(0),
        die_after: faults.die_after,
        tamper: AtomicBool::new(faults.tamper),
        delay_ms: faults.stream_delay_ms,
    };
    up.run_all(&list, jobs)?;
    // every object is there: now the revision records, parents first, one at a time
    for id in &order {
        up.put(Kind::Rev, id, &rev_bytes(&st, id)?)?;
    }
    if let Some(ms) = hold {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    // and only now do refs move: the take by compare-and-swap, then the tags
    if take_needed {
        rem.cas_ref(&take, remote_tip.as_deref(), &tip, force && forced, &who())?;
    }
    set_tracking(project, &name, &take, &tip)?;
    for m in &tag_moves {
        rem.cas_tag(&m.name, m.old.as_deref(), &m.new, m.force, &who())?;
    }
    let (sent_objs, sent_chunks) = (miss_whole.len() + miss_man.len(), miss_chunks.len());
    let total_objs = whole.len() + man_ids.len();
    let mut v = base;
    v["forced"] = json!(forced);
    v["up_to_date"] = json!(false);
    v["revisions"] = json!({ "sent": order.len() });
    v["objects"] = json!({ "total": total_objs, "sent": sent_objs, "skipped": total_objs - sent_objs, "streamed": up.streamed.load(Ordering::SeqCst) });
    v["chunks"] = json!({ "total": chunk_ids.len(), "sent": sent_chunks, "skipped": chunk_ids.len() - sent_chunks });
    v["bytes"] = json!({ "sent": up.bytes.load(Ordering::SeqCst), "resumed": up.resumed.load(Ordering::SeqCst) });
    v["tags"] = tags_json(tag_moves.len());
    Ok(v)
}
