use super::*;

// ----------------------------------------------------------------------------------------------------- fetch

/// Download blob `id` (a file, or the chunks of a large file) into `fs`, verified. A chunked file is checked as a
/// whole before its manifest is written, so a manifest that lists real chunks of another file is refused. A file that
/// is not chunked and is big streams into a partial copy and resumes where an interrupted download stopped.
pub(super) fn pull_blob(rem: &dyn Remote, fs: &FsBlobStore, id: &str, form: Option<Form>, lim: &Limits, stats: &mut Stats) -> Result<()> {
    let form = match form {
        Some(f) => f,
        None => {
            *rem.stat(&[id.to_string()])?.get(id).ok_or_else(|| sync_err("E_SYNC_MISSING", format!("file {id} is not on the remote")))?
        }
    };
    if !form.chunked {
        if form.size > lim.max_blob {
            return Err(lim.too_big(&format!("file {id}"), form.size));
        }
        if form.size >= lim.stream_min {
            return pull_stream(rem, fs, id, form.size, stats);
        }
        let b = rem.get(Kind::Blob, id)?;
        stats.bytes += b.len() as u64;
        stats.objects += 1;
        fs.put(id, &b).map_err(|e| from_store(e, "file", id))?;
        return Ok(());
    }
    let mb = rem.get(Kind::Manifest, id)?;
    stats.bytes += mb.len() as u64;
    stats.objects += 1;
    let m = Manifest::parse(&mb, id).map_err(|e| sync_err("E_SYNC_HASH", format!("the chunk list of {id}: {e}")))?;
    let mut whole = blake3::Hasher::new();
    for (c, n) in &m.chunks {
        let bytes = match fs.get_chunk(c) {
            Ok(b) => b,
            Err(_) => {
                let b = rem.get(Kind::Chunk, c)?;
                stats.bytes += b.len() as u64;
                stats.chunks += 1;
                fs.put_chunk_checked(c, &b).map_err(|e| from_store(e, "chunk", c))?;
                b
            }
        };
        if bytes.len() as u64 != *n {
            return Err(hash_mismatch("chunk", c));
        }
        whole.update(&bytes);
    }
    if whole.finalize().to_hex().as_str() != id {
        return Err(hash_mismatch("file", id));
    }
    fs.put_manifest(id, &mb).map_err(|e| from_store(e, "chunk list", id))?;
    Ok(())
}

/// A big unchunked file as a stream into a partial copy, resumed from the bytes an earlier run kept; the whole is
/// hashed before it is kept (`E_SYNC_HASH`, and the partial copy goes).
pub(super) fn pull_stream(rem: &dyn Remote, fs: &FsBlobStore, id: &str, size: u64, stats: &mut Stats) -> Result<()> {
    let mut part = fs.open_partial(id).map_err(|e| anyhow::anyhow!("{e}"))?;
    if part.held() > size {
        part.restart().map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let mut have = part.held();
    stats.resumed += have;
    let mut s = rem.get_blob_stream(id, have)?;
    if s.total != size {
        return Err(sync_err("E_SYNC_HASH", format!("file {id} is {} bytes on the remote, not the {size} it was listed with", s.total)));
    }
    if s.start != have {
        if s.start != 0 {
            return Err(sync_err("E_SYNC_PROTOCOL", format!("the remote answered from byte {} for a download resumed at {have}", s.start)));
        }
        // the remote ignored the offset and sent the file from the start
        part.restart().map_err(|e| anyhow::anyhow!("{e}"))?;
        stats.resumed -= have;
        have = 0;
    }
    let mut buf = vec![0u8; STREAM_BLOCK];
    loop {
        let n = match s.reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(sync_err(
                    "E_REMOTE_UNREACHABLE",
                    format!("the download of file {id} stopped at {} of {size} bytes ({e}); run the command again to resume", have),
                ));
            }
        };
        part.write_all(&buf[..n]).map_err(|e| sync_err("E_REMOTE_STORE", format!("writing the download of {id}: {e}")))?;
        have += n as u64;
        stats.bytes += n as u64;
        if have > size {
            break;
        }
    }
    if have < size {
        return Err(sync_err(
            "E_REMOTE_UNREACHABLE",
            format!("the download of file {id} ended at {have} of {size} bytes; run the command again to resume"),
        ));
    }
    fs.finish_partial(part, size).map_err(|e| from_store(e, "file", id))?;
    stats.objects += 1;
    Ok(())
}

/// Is file `d` here in full: whole, or its manifest and every chunk?
pub(super) fn have_in_full(fs: &FsBlobStore, d: &str) -> bool {
    match fs.manifest_of(d) {
        Some(_) => fs.chunk_defects(d, false).is_empty(),
        None => fs.has(d).unwrap_or(false),
    }
}

/// Fetch every tree below `root` that is not here yet; returns the file digests (digest to a path, for messages).
pub(super) fn fetch_trees(
    rem: &dyn Remote,
    fs: &FsBlobStore,
    root: &str,
    seen: &mut BTreeSet<String>,
    files: &mut BTreeMap<String, String>,
    stats: &mut Stats,
) -> Result<()> {
    let mut stack = vec![(root.to_string(), String::new())];
    while let Some((id, prefix)) = stack.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if !fs.has(&id).unwrap_or(false) {
            let b = rem.get(Kind::Blob, &id)?;
            stats.bytes += b.len() as u64;
            stats.objects += 1;
            fs.put(&id, &b).map_err(|e| from_store(e, "tree object", &id))?;
        }
        let t = crate::tree::read(fs, &id).map_err(|e| sync_err("E_SYNC_HASH", format!("{e:#}")))?;
        for e in t.entries {
            let path = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}/{}", e.name) };
            if e.kind == "tree" {
                stack.push((e.id, path));
            } else {
                files.entry(e.id).or_insert(path);
            }
        }
    }
    Ok(())
}

pub(super) fn fetch_from(project: &Path, name: &str, rem: &dyn Remote, lazy: bool, no_tags: bool, lim: &Limits) -> Result<Value> {
    let st = Store::open(project)?;
    let fs = st.cache().fs_blobs();
    let remote_refs = rem.refs()?;
    let remote_tags = if no_tags { BTreeMap::new() } else { rem.tags()? };
    let have_rec = |id: &str| st.read_state(&format!(".mosio/revs/{id}.json"), 64).is_some();
    let wants: Vec<String> =
        remote_refs.values().chain(remote_tags.values()).filter(|t| !have_rec(t)).cloned().collect::<BTreeSet<_>>().into_iter().collect();
    let mut haves: Vec<String> =
        refs::list_refs(project, "heads").into_iter().chain(refs::list_refs(project, "tags")).map(|(_, t)| t).collect();
    haves.extend(remote_tips(project));
    let revs: Vec<String> = if wants.is_empty() { vec![] } else { rem.negotiate(&wants, &haves)? };
    let revs: Vec<String> = revs.into_iter().filter(|r| !have_rec(r)).collect();
    let mut stats = Stats::default();
    let mut recs: Vec<Revision> = Vec::new();
    for id in &revs {
        let b = rem.get(Kind::Rev, id)?;
        stats.bytes += b.len() as u64;
        recs.push(parse_remote_rev(id, &b)?);
    }
    let (mut seen, mut files) = (BTreeSet::new(), BTreeMap::new());
    for r in &recs {
        fetch_trees(rem, fs, &r.tree, &mut seen, &mut files, &mut stats)?;
    }
    let need: Vec<String> = files.keys().filter(|d| !have_in_full(fs, d)).cloned().collect();
    let forms = rem.stat(&need)?;
    let mut lazy_skipped = 0usize;
    for d in &need {
        let Some(f) = forms.get(d) else {
            return Err(sync_err("E_SYNC_MISSING", format!("file {d} ({}) is not on the remote, though a revision needs it", files[d])));
        };
        if lazy && f.chunked {
            lazy_skipped += 1;
            continue;
        }
        pull_blob(rem, fs, d, Some(*f), lim, &mut stats)?;
    }
    // the records last, parents first: a record in the store means its content is in the store (but for lazy files);
    // then the tags, which need their revisions here: a tag is made when this project has none of that name, a tag of
    // the same name at another revision (or a take of that name) is left alone and reported
    let (mut created, mut unchanged, mut conflicts) = (Vec::<String>::new(), 0usize, Vec::<Value>::new());
    revision::guarded(project, &Base::default(), |st| {
        for r in &recs {
            st.import_record(r)?;
        }
        for (n, t) in &remote_tags {
            match (refs::read_ref(project, "tags", n), refs::read_ref(project, "heads", n)) {
                (Some(l), _) if &l == t => unchanged += 1,
                (Some(l), _) => conflicts.push(json!({ "name": n, "local": l, "remote": t, "reason": "differs" })),
                (None, Some(h)) => conflicts.push(json!({ "name": n, "local": h, "remote": t, "reason": "take-exists" })),
                (None, None) => {
                    refs::update_ref(project, "tags", n, None, t)?;
                    created.push(n.clone());
                }
            }
        }
        Ok(())
    })?;
    let mut updated = Vec::new();
    for (take, tip) in &remote_refs {
        let old = set_tracking(project, name, take, tip)?;
        updated.push(json!({ "name": take, "old": old, "new": tip, "updated": old.as_deref() != Some(tip.as_str()) }));
    }
    Ok(json!({
        "ok": true, "remote": name, "url": rem.url(), "refs": updated, "up_to_date": recs.is_empty() && created.is_empty(),
        "revisions": { "fetched": recs.len() },
        "objects": { "fetched": stats.objects }, "chunks": { "fetched": stats.chunks },
        "bytes": { "received": stats.bytes, "resumed": stats.resumed }, "lazy_files": lazy_skipped,
        "tags": { "total": remote_tags.len(), "created": created, "unchanged": unchanged, "conflicts": conflicts },
    }))
}

/// `mosio fetch [REMOTE] [--no-tags]`: bring the remote's takes into `refs/remotes/<remote>/` and its tags in as tags
/// (an existing tag is never changed); no take moves.
pub fn fetch(project: &Path, remote_name: Option<&str>, no_tags: bool) -> Result<Value> {
    let (name, url) = remote::resolve(project, remote_name)?;
    let rem = remote::open_project(&url, false)?;
    fetch_from(project, &name, &*rem, lazy_marker(project).is_some(), no_tags, &Limits::from_env()?)
}

// ------------------------------------------------------------------------------------------------------ pull

/// `mosio pull [REMOTE] [TAKE]`: fetch, then move the take forward to the remote's tip when that is a fast-forward.
/// A take that has diverged is `E_SYNC_DIVERGED`.
pub fn pull(project: &Path, remote_name: Option<&str>, take: Option<&str>, no_tags: bool) -> Result<Value> {
    pull_with(project, remote_name, take, no_tags, &Limits::from_env()?)
}

pub(super) fn pull_with(project: &Path, remote_name: Option<&str>, take: Option<&str>, no_tags: bool, lim: &Limits) -> Result<Value> {
    let (name, url) = remote::resolve(project, remote_name)?;
    let rem = remote::open_project(&url, false)?;
    let fetched = fetch_from(project, &name, &*rem, lazy_marker(project).is_some(), no_tags, lim)?;
    let st = Store::open(project)?;
    let take = current_take(&st, take)?;
    let remote_tip = tracking(project, &name)?
        .read(&take)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_context(|| format!("E_SYNC_NO_REF: the remote {name} has no take {take:?}"))?;
    let (action, from) = revision::guarded(project, &Base::default(), |st| {
        let local = refs::read_ref(project, "heads", &take);
        let Some(l) = local else {
            // a take this project does not have yet
            let rev = st.load(&remote_tip)?;
            let entry = ReflogEntry {
                old: None,
                new: remote_tip.clone(),
                event: "pull".into(),
                author: None,
                at: refs::now_secs(),
                msg: format!("pull {name}/{take}"),
            };
            if matches!(st.current_head(), Head::Unset) {
                st.restore_files(&rev.files, None)?;
                refs::write_head_branch(project, &take)?;
            }
            refs::append_reflog(project, &refs::branch_log_rel(&take), &entry)?;
            refs::update_ref(project, "heads", &take, None, &remote_tip)?;
            return Ok(("created", None));
        };
        if l == remote_tip {
            return Ok(("up-to-date", Some(l)));
        }
        let g = mergebase::closure(&[&l, &remote_tip], &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default());
        if mergebase::is_ancestor(&g, &remote_tip, &l) {
            return Ok(("up-to-date", Some(l))); // the remote is behind this take
        }
        if !mergebase::is_ancestor(&g, &l, &remote_tip) {
            // diverged: merge the remote's tip into the take, element by element (conflicts are `E_MERGE_CONFLICT`,
            // answered with `mosio merge P <remote tip> --resolve ...`)
            let meta = revision::CommitMeta::default();
            let v = if st.current_head() == Head::Branch(take.clone()) {
                crate::merge::merge_into_current(st, &remote_tip, false, vec![], Some(&format!("merge {name}/{take} into {take}")), &meta)?
            } else {
                crate::merge::keep_merge(st, &format!("{name}/{take}"), &take, &remote_tip, &l, vec![], &meta)?
            };
            let _ = v;
            return Ok(("merged", Some(l)));
        }
        let entry = ReflogEntry {
            old: Some(l.clone()),
            new: remote_tip.clone(),
            event: "pull".into(),
            author: None,
            at: refs::now_secs(),
            msg: format!("fast-forward to {name}/{take}"),
        };
        if st.current_head() == Head::Branch(take.clone()) {
            let rev = st.load(&remote_tip)?;
            let status = st.status()?;
            if status["dirty"] == true {
                bail!(
                    "E_TAKE_DIRTY: the working tree has uncommitted changes; commit them (or mosio take switch --snapshot to another take) before pulling into {take}"
                );
            }
            st.restore_files(&rev.files, None)?;
            st.move_head(Some(&l), &remote_tip, "pull", &entry.msg, None)?;
        } else {
            refs::append_reflog(project, &refs::branch_log_rel(&take), &entry)?;
            refs::update_ref(project, "heads", &take, Some(&l), &remote_tip)?;
        }
        Ok(("fast-forward", Some(l)))
    })?;
    Ok(
        json!({ "ok": true, "remote": name, "take": take, "action": action, "from": from, "to": remote_tip, "head": refs::read_ref(project, "heads", &take), "fetched": fetched }),
    )
}

// ----------------------------------------------------------------------------------------------------- clone

/// `mosio clone URL DIR [--lazy-media]`.
pub fn clone(url: &str, dir: &Path, lazy: bool) -> Result<Value> {
    clone_with(url, dir, lazy, &Limits::from_env()?)
}

pub(super) fn clone_with(url: &str, dir: &Path, lazy: bool, lim: &Limits) -> Result<Value> {
    let url = match remote::parse_url(url)? {
        remote::Target::File(p) if p.is_relative() => std::env::current_dir()?.join(p).to_string_lossy().into_owned(),
        // the user typed this URL: MOSIO_REMOTE_TOKEN may go to its host, now and on later pushes and pulls
        remote::Target::Http(u) => {
            remote::remember_token_host(&u);
            url.to_string()
        }
        remote::Target::File(_) => url.to_string(),
    };
    let created = !dir.exists();
    if !created && (!dir.is_dir() || std::fs::read_dir(dir)?.next().is_some()) {
        return Err(sync_err("E_CLONE_TARGET", format!("{} exists and is not an empty directory", dir.display())));
    }
    let rem = remote::open(&url, false)?;
    let heads = rem.refs()?;
    let take = if heads.contains_key(refs::DEFAULT_TAKE) {
        refs::DEFAULT_TAKE.to_string()
    } else {
        heads.keys().next().cloned().unwrap_or_default()
    };
    let Some(tip) = heads.get(&take).cloned() else {
        return Err(sync_err("E_SYNC_EMPTY", format!("{url} has no takes yet; push something to it first")));
    };
    let work = || -> Result<Value> {
        std::fs::create_dir_all(dir.join(".mosio"))?;
        remote::remote_add(dir, "origin", &url)?;
        if lazy {
            write_lazy(dir, "origin", &BTreeMap::new())?;
        }
        let fetched = fetch_from(dir, "origin", &*rem, lazy, false, lim)?;
        revision::guarded(dir, &Base::default(), |st| {
            let rev = st.load(&tip)?;
            let entry = ReflogEntry {
                old: None,
                new: tip.clone(),
                event: "clone".into(),
                author: None,
                at: refs::now_secs(),
                msg: format!("clone {url}"),
            };
            st.restore_files(&rev.files, None)?;
            refs::append_reflog(dir, &refs::branch_log_rel(&take), &entry)?;
            refs::update_ref(dir, "heads", &take, None, &tip)?;
            refs::write_head_branch(dir, &take)
        })?;
        Ok(json!({
            "ok": true, "url": url, "dir": dir, "take": take, "tip": tip, "lazy": lazy,
            "lazy_files": lazy_files(dir).len(), "fetched": fetched,
        }))
    };
    work().inspect_err(|_| {
        if created {
            let _ = std::fs::remove_dir_all(dir);
        }
    })
}
