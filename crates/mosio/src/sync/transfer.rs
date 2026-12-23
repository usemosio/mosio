use super::*;

// ------------------------------------------------------------------------------------------------------ helpers

#[derive(Default)]
pub(super) struct Stats {
    pub(super) objects: usize,
    pub(super) chunks: usize,
    pub(super) bytes: u64,
    /// bytes a resumed download already had
    pub(super) resumed: u64,
}

pub(super) fn who() -> String {
    std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| "mosio".into())
}

pub(super) fn hash_mismatch(what: &str, id: &str) -> anyhow::Error {
    sync_err("E_SYNC_HASH", format!("{what} {id} does not hash to its id; it was not stored"))
}

pub(super) fn from_store(e: StoreError, what: &str, id: &str) -> anyhow::Error {
    match e {
        StoreError::Mismatch { .. } => hash_mismatch(what, id),
        e => anyhow::anyhow!("{e}"),
    }
}

/// Parents first. `ids` is closed upward within itself (every parent of a member that is not in it is already known).
pub(super) fn parents_first(ids: &[String], parents_of: &dyn Fn(&str) -> Vec<String>) -> Vec<String> {
    let set: BTreeSet<&String> = ids.iter().collect();
    let mut out = Vec::new();
    let mut done: BTreeSet<String> = BTreeSet::new();
    for id in ids {
        let mut st: Vec<(String, bool)> = vec![(id.clone(), false)];
        while let Some((c, expanded)) = st.pop() {
            if expanded {
                if done.insert(c.clone()) {
                    out.push(c);
                }
                continue;
            }
            if done.contains(&c) || !set.contains(&c) {
                continue;
            }
            st.push((c.clone(), true));
            for p in parents_of(&c) {
                st.push((p, false));
            }
        }
    }
    out
}

pub(super) fn missing_all(rem: &dyn Remote, kind: Kind, ids: &[String]) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for part in ids.chunks(BATCH) {
        out.extend(rem.missing(kind, part)?);
    }
    Ok(out)
}

pub(super) fn rev_bytes(st: &Store, id: &str) -> Result<Vec<u8>> {
    st.read_state(&format!(".mosio/revs/{id}.json"), revision::MAX_REVISION_BYTES)
        .with_context(|| format!("E_REVISION: revision {id} has no record in this store"))
}

pub(super) fn parse_remote_rev(id: &str, bytes: &[u8]) -> Result<Revision> {
    let r: Revision =
        serde_json::from_slice(bytes).map_err(|e| sync_err("E_SYNC_PROTOCOL", format!("revision {id}: not a revision record: {e}")))?;
    if r.schema != REVISION_SCHEMA {
        return Err(sync_err(
            "E_SYNC_FORMAT",
            format!("revision {id} has schema {:?}; this mosio reads {REVISION_SCHEMA} (a remote written by another version?)", r.schema),
        ));
    }
    if r.id != id || !is_digest(&r.tree) || revision_id(&r.tree, &r.parents) != id {
        return Err(hash_mismatch("revision", id));
    }
    Ok(r)
}

/// Hook for the acceptance tests: kill the process after N uploads (an interrupted push), or corrupt one upload.
#[derive(Default)]
pub(super) struct TestFaults {
    pub(super) die_after: Option<usize>,
    pub(super) tamper: bool,
    /// wait this long between the last upload and the ref update (lets a test line two pushes up on one ref)
    pub(super) hold_ms: Option<u64>,
    /// pause this long after every MiB of a streamed upload (lets a test kill the client mid-transfer)
    pub(super) stream_delay_ms: Option<u64>,
}

impl TestFaults {
    pub(super) fn from_env() -> TestFaults {
        TestFaults {
            die_after: std::env::var("MOSIO_SYNC_DIE_AFTER").ok().and_then(|v| v.parse().ok()),
            tamper: std::env::var_os("MOSIO_SYNC_TAMPER").is_some(),
            hold_ms: std::env::var("MOSIO_SYNC_HOLD_MS").ok().and_then(|v| v.parse().ok()),
            stream_delay_ms: std::env::var("MOSIO_SYNC_STREAM_DELAY_MS").ok().and_then(|v| v.parse().ok()),
        }
    }
}

/// The reader a streamed upload sends from: counts what goes out, and carries the test faults (a flipped first byte, a
/// pause per MiB). A failure of the file's own reader (the local copy does not hash to its name) is kept for the report.
pub(super) struct Meter<'a> {
    pub(super) inner: Box<dyn Read + 'a>,
    pub(super) sent: u64,
    pub(super) tamper: bool,
    pub(super) delay: Option<u64>,
    pub(super) since_pause: usize,
    pub(super) failure: Option<String>,
}

impl Read for Meter<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = match self.inner.read(buf) {
            Ok(n) => n,
            Err(e) => {
                self.failure = Some(e.to_string());
                return Err(e);
            }
        };
        if self.tamper && n > 0 {
            self.tamper = false;
            buf[0] ^= 0xff;
        }
        self.sent += n as u64;
        self.since_pause += n;
        if let Some(ms) = self.delay
            && self.since_pause >= STREAM_BLOCK
        {
            self.since_pause = 0;
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        Ok(n)
    }
}

/// One object to upload.
pub(super) struct Job {
    pub(super) kind: Kind,
    pub(super) id: String,
    /// `Some(size)` for a file that goes up as a stream
    pub(super) stream: Option<u64>,
}

/// The worker pool's shared state: the remote, the local store and what has been sent.
pub(super) struct Uploader<'a> {
    pub(super) rem: &'a dyn Remote,
    pub(super) fs: &'a FsBlobStore,
    pub(super) puts: AtomicUsize,
    pub(super) bytes: AtomicU64,
    pub(super) resumed: AtomicU64,
    pub(super) streamed: AtomicUsize,
    pub(super) die_after: Option<usize>,
    pub(super) tamper: AtomicBool,
    pub(super) delay_ms: Option<u64>,
}

impl Uploader<'_> {
    pub(super) fn count(&self) {
        let n = self.puts.fetch_add(1, Ordering::SeqCst) + 1;
        if self.die_after.is_some_and(|d| n >= d) {
            std::process::exit(137);
        }
    }

    pub(super) fn put(&self, kind: Kind, id: &str, bytes: &[u8]) -> Result<()> {
        let mut tampered;
        let mut data = bytes;
        if matches!(kind, Kind::Blob | Kind::Chunk) && !bytes.is_empty() && self.tamper.swap(false, Ordering::SeqCst) {
            tampered = bytes.to_vec();
            tampered[0] ^= 0xff;
            data = &tampered;
        }
        self.rem.put(kind, id, data)?;
        self.bytes.fetch_add(data.len() as u64, Ordering::SeqCst);
        self.count();
        Ok(())
    }

    /// A file of `size` bytes as a stream, from where the remote's partial copy ends (a second try when the offset the
    /// remote reported was stale).
    pub(super) fn put_stream(&self, id: &str, size: u64) -> Result<()> {
        if self.rem.presigns() {
            return self.put_presigned(id, size);
        }
        for attempt in 0..2 {
            let held = self.rem.upload_offset(id)?;
            // a copy that already has every byte but was never published is sent again from the start
            let off = if held < size { held } else { 0 };
            let mut reader = self.fs.open_reader(id).map_err(|e| anyhow::anyhow!("{e}"))?;
            std::io::copy(&mut reader.by_ref().take(off), &mut std::io::sink()).map_err(|e| anyhow::anyhow!("reading {id}: {e}"))?;
            let mut meter = Meter {
                inner: reader,
                sent: 0,
                tamper: self.tamper.swap(false, Ordering::SeqCst),
                delay: self.delay_ms,
                since_pause: 0,
                failure: None,
            };
            let out = self.rem.put_blob_stream(id, size, off, &mut meter);
            match out {
                Ok(h) if h == size => {
                    self.bytes.fetch_add(meter.sent, Ordering::SeqCst);
                    self.resumed.fetch_add(off, Ordering::SeqCst);
                    self.streamed.fetch_add(1, Ordering::SeqCst);
                    self.count();
                    return Ok(());
                }
                Ok(h) => {
                    return Err(sync_err(
                        "E_REMOTE_UNREACHABLE",
                        format!("the remote holds {h} of the {size} bytes of file {id} after the upload; run the push again to resume"),
                    ));
                }
                Err(e) if attempt == 0 && e.downcast_ref::<SyncError>().is_some_and(|s| s.code == "E_SYNC_OFFSET") => continue,
                Err(e) => {
                    if let Some(f) = meter.failure {
                        return Err(anyhow::anyhow!("file {id} in this store is damaged: {f}"));
                    }
                    return Err(e);
                }
            }
        }
        Err(sync_err("E_SYNC_OFFSET", format!("the remote and this client cannot agree where the upload of {id} resumes")))
    }

    /// A file straight to the server's storage through presigned URLs (no request to the server carries it).
    fn put_presigned(&self, id: &str, size: u64) -> Result<()> {
        let reader = self.fs.open_reader(id).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut meter = Meter {
            inner: reader,
            sent: 0,
            tamper: self.tamper.swap(false, Ordering::SeqCst),
            delay: self.delay_ms,
            since_pause: 0,
            failure: None,
        };
        match self.rem.put_blob_presigned(id, size, &mut meter) {
            Ok(_) => {
                self.bytes.fetch_add(meter.sent, Ordering::SeqCst);
                self.streamed.fetch_add(1, Ordering::SeqCst);
                self.count();
                Ok(())
            }
            Err(e) => match meter.failure {
                Some(f) => Err(anyhow::anyhow!("file {id} in this store is damaged: {f}")),
                None => Err(e),
            },
        }
    }

    pub(super) fn run(&self, j: &Job) -> Result<()> {
        match (j.kind, j.stream) {
            (Kind::Blob, Some(size)) => self.put_stream(&j.id, size),
            (Kind::Blob, None) => {
                let b = self.fs.get(&j.id).map_err(|e| anyhow::anyhow!("{e}"))?;
                self.put(Kind::Blob, &j.id, &b)
            }
            (Kind::Manifest, _) => {
                let b = self
                    .fs
                    .manifest_bytes(&j.id)
                    .with_context(|| format!("E_CACHE: the chunk list of {} is gone from this store", j.id))?;
                self.put(Kind::Manifest, &j.id, &b)
            }
            (Kind::Chunk, _) => {
                let b = self.fs.get_chunk(&j.id).map_err(|e| anyhow::anyhow!("{e}"))?;
                self.put(Kind::Chunk, &j.id, &b)
            }
            (Kind::Rev, _) => bail!("E_INTERNAL: revision records are not uploaded by the pool"),
        }
    }

    /// Run `jobs` on up to `workers` threads. The first failure stops the others from starting new objects and is
    /// returned; objects already uploaded stay (the next push skips them).
    pub(super) fn run_all(&self, jobs: &[Job], workers: usize) -> Result<()> {
        let next = AtomicUsize::new(0);
        let abort = AtomicBool::new(false);
        let first: Mutex<Option<anyhow::Error>> = Mutex::new(None);
        std::thread::scope(|sc| {
            for _ in 0..workers.min(jobs.len()).max(1) {
                sc.spawn(|| {
                    while !abort.load(Ordering::SeqCst) {
                        let i = next.fetch_add(1, Ordering::SeqCst);
                        let Some(j) = jobs.get(i) else { break };
                        if let Err(e) = self.run(j) {
                            abort.store(true, Ordering::SeqCst);
                            first.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert(e);
                            break;
                        }
                    }
                });
            }
        });
        match first.into_inner().unwrap_or_else(|p| p.into_inner()) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}
