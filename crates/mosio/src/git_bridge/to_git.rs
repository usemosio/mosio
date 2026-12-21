use super::*;

/// `mosio git export`.
pub fn export(project: &Path, dir: &Path, o: &ExportOpts) -> Result<Value> {
    let git = Git::detect()?;
    let st = Store::open(project)?;
    let authors = AuthorMap::load(o.author_map.as_deref())?;
    // 1. which refs
    let heads = refs::list_refs(project, "heads");
    let tags = refs::list_refs(project, "tags");
    let (mut sel_heads, mut sel_tags): (RefList, RefList) = (Vec::new(), Vec::new());
    if o.refs.is_empty() {
        (sel_heads, sel_tags) = (heads, tags);
    } else {
        for r in &o.refs {
            let h = heads.iter().find(|(n, _)| n == r);
            let t = tags.iter().find(|(n, _)| n == r);
            ensure!(h.is_some() || t.is_some(), "E_GIT_REF_UNKNOWN: there is no take or tag named {r:?} (mosio take list, mosio tag list)");
            if let Some(h) = h.filter(|h| !sel_heads.contains(h)) {
                sel_heads.push(h.clone());
            }
            if let Some(t) = t.filter(|t| !sel_tags.contains(t)) {
                sel_tags.push(t.clone());
            }
        }
    }
    // 2. the target directory
    if dir.exists() {
        ensure!(dir.is_dir(), "E_GIT_EXPORT_DIR: {} is not a directory", dir.display());
        let empty = std::fs::read_dir(dir)?.next().is_none();
        if !empty {
            let git_dir = dir.join(".git");
            ensure!(
                read_export_state(&git_dir)?.is_some(),
                "E_GIT_EXPORT_DIR: {} is not empty and is not a repository made by mosio git export; use an empty directory",
                dir.display()
            );
        }
    } else {
        std::fs::create_dir_all(dir)?;
    }
    let dir = crate::platform::canonicalize(dir)?;
    if !dir.join(".git").exists() {
        git.out(Some(&dir), &["init", "-q"])?;
    }
    let git_dir = dir.join(".git");
    let settings = json!({ "media": o.media.name(), "inline_cap": o.inline_cap, "authors": authors.fingerprint() });
    let mut state = match read_export_state(&git_dir)? {
        Some(s) => {
            ensure!(
                s.settings == settings,
                "E_GIT_EXPORT_SETTINGS: this repository was exported with {} (media, inline cap, author map); the commits would differ. Use the same options or an empty directory",
                s.settings
            );
            s
        }
        None => ExportState { schema: EXPORT_SCHEMA.into(), settings, commits: BTreeMap::new() },
    };
    // 3. the revisions
    let tips: Vec<String> = {
        let mut t: Vec<String> = sel_heads.iter().chain(sel_tags.iter()).map(|(_, id)| id.clone()).collect();
        t.sort();
        t.dedup();
        t
    };
    let (order, recs) = topo_order(&st, &tips)?;
    let known: Vec<String> = order.iter().filter_map(|r| state.commits.get(r).cloned()).collect();
    let present: HashSet<String> =
        git.batch_check(&dir, &known)?.into_iter().flatten().filter(|(_, t)| t == "commit").map(|(oid, _)| oid).collect();
    let mut sha_of: HashMap<String, String> =
        order.iter().filter_map(|r| state.commits.get(r).filter(|s| present.contains(*s)).map(|s| (r.clone(), s.clone()))).collect();
    let todo: Vec<&String> = order.iter().filter(|r| !sha_of.contains_key(*r)).collect();
    let mut ex = Exporter {
        st: &st,
        git_dir: git_dir.clone(),
        media: o.media,
        cap: o.inline_cap,
        lfs_seen: HashMap::new(),
        lfs_new: 0,
        lfs_bytes: 0,
    };
    // 4. new commits through fast-import
    if !todo.is_empty() {
        let marks_file = tempfile::NamedTempFile::new_in(&git_dir)?;
        let mut child = git
            .cmd(Some(&dir))
            .args(["fast-import", "--quiet", "--force"])
            .arg(format!("--export-marks={}", marks_file.path().display()))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("E_GIT_MISSING: cannot run git")?;
        let result = (|| -> Result<HashMap<String, u64>> {
            let mut w = BufWriter::new(child.stdin.take().context("git stdin")?);
            let mut next_mark = 1u64;
            let mut blob_marks: HashMap<String, u64> = HashMap::new();
            let mut rev_marks: HashMap<String, u64> = HashMap::new();
            let mut plans: HashMap<String, BTreeMap<String, Content>> = HashMap::new();
            for id in &todo {
                let rec = &recs[*id];
                let files = st.load(id).map_err(|e| anyhow::anyhow!("E_GIT_EXPORT_REVISION: {e:#}"))?.files;
                let plan = ex.plan(&files)?;
                let base_plan = match rec.parents.first() {
                    Some(p) => Some(match plans.get(p) {
                        Some(x) => x.clone(),
                        None => ex.plan(&st.load(p)?.files)?,
                    }),
                    None => None,
                };
                // changes against the first parent
                let mut changes: Vec<(String, Option<Content>)> = Vec::new();
                for (p, c) in &plan {
                    if base_plan.as_ref().and_then(|b| b.get(p)).map(Content::key) != Some(c.key()) {
                        changes.push((p.clone(), Some(c.clone())));
                    }
                }
                if let Some(b) = &base_plan {
                    for p in b.keys().filter(|p| !plan.contains_key(*p)) {
                        changes.push((p.clone(), None));
                    }
                }
                for (_, c) in &changes {
                    if let Some(c) = c {
                        let key = c.key();
                        if let std::collections::hash_map::Entry::Vacant(slot) = blob_marks.entry(key) {
                            let bytes = ex.bytes_of(c)?;
                            writeln!(w, "blob\nmark :{next_mark}")?;
                            write_data(&mut w, &bytes)?;
                            slot.insert(next_mark);
                            next_mark += 1;
                        }
                    }
                }
                let ident = authors.identity(rec.author.as_ref());
                let when = format!("{} +0000", rec.created_unix);
                let mark = next_mark;
                next_mark += 1;
                writeln!(w, "reset {TMP_REF}\n\ncommit {TMP_REF}\nmark :{mark}")?;
                writeln!(w, "author {} {when}\ncommitter {} {when}", ident.name_email, ident.name_email)?;
                write_data(&mut w, commit_message(rec).as_bytes())?;
                for (i, p) in rec.parents.iter().enumerate() {
                    let target = match (rev_marks.get(p), sha_of.get(p)) {
                        (Some(m), _) => format!(":{m}"),
                        (None, Some(s)) => s.clone(),
                        _ => bail!("E_GIT_EXPORT_REVISION: parent {p} of {id} was not exported"),
                    };
                    writeln!(w, "{} {target}", if i == 0 { "from" } else { "merge" })?;
                }
                for (p, c) in &changes {
                    match c {
                        Some(c) => writeln!(w, "M 100644 :{} {}", blob_marks[&c.key()], c_quote(p))?,
                        None => writeln!(w, "D {}", c_quote(p))?,
                    }
                }
                writeln!(w)?;
                rev_marks.insert((*id).clone(), mark);
                plans.insert((*id).clone(), plan);
            }
            w.flush()?;
            Ok(rev_marks)
        })();
        let output = child.wait_with_output()?;
        let rev_marks = match (result, output.status.success()) {
            (Ok(m), true) => m,
            (_, false) => return Err(Git::fail(&["fast-import"], &output.stderr)),
            (Err(e), true) => return Err(e),
        };
        let marks = std::fs::read_to_string(marks_file.path())?;
        let by_mark: HashMap<u64, String> = marks
            .lines()
            .filter_map(|l| {
                let (m, s) = l.split_once(' ')?;
                Some((m.strip_prefix(':')?.parse().ok()?, s.to_string()))
            })
            .collect();
        for (rev, m) in rev_marks {
            let sha = by_mark.get(&m).with_context(|| format!("E_GIT_FAILED: fast-import wrote no commit for {rev}"))?;
            state.commits.insert(rev.clone(), sha.clone());
            sha_of.insert(rev, sha.clone());
        }
        let _ = git.out(Some(&dir), &["update-ref", "-d", TMP_REF]);
    }
    // 5. refs, HEAD, working tree
    let mut stdin_cmds = String::new();
    for (n, id) in &sel_heads {
        stdin_cmds.push_str(&format!("update refs/heads/{n} {}\n", sha_of[id]));
    }
    for (n, id) in &sel_tags {
        stdin_cmds.push_str(&format!("update refs/tags/{n} {}\n", sha_of[id]));
    }
    if !stdin_cmds.is_empty() {
        let mut child = git
            .cmd(Some(&dir))
            .args(["update-ref", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("E_GIT_MISSING: cannot run git")?;
        child.stdin.take().context("git stdin")?.write_all(stdin_cmds.as_bytes())?;
        let output = child.wait_with_output()?;
        ensure!(output.status.success(), Git::fail(&["update-ref"], &output.stderr));
    }
    let current = match st.current_head() {
        Head::Branch(n) => Some(n),
        _ => None,
    };
    let head_branch = current.filter(|c| sel_heads.iter().any(|(n, _)| n == c)).or_else(|| sel_heads.first().map(|(n, _)| n.clone()));
    if let Some(b) = &head_branch {
        git.out(Some(&dir), &["symbolic-ref", "HEAD", &format!("refs/heads/{b}")])?;
        git.out(Some(&dir), &["reset", "--hard", "-q"])?;
    } else if let Some((_, id)) = sel_tags.first() {
        git.out(Some(&dir), &["checkout", "-q", "-f", "--detach", &sha_of[id]])?;
    }
    write_file_atomic(&git_dir.join(EXPORT_STATE), &serde_json::to_vec_pretty(&state)?)?;
    Ok(json!({
        "ok": true,
        "dir": dir,
        "media": o.media.name(),
        "revisions": order.len(),
        "new_commits": todo.len(),
        "branches": sel_heads.iter().map(|(n, id)| json!({ "name": n, "revision": id, "commit": sha_of[id] })).collect::<Vec<_>>(),
        "tags": sel_tags.iter().map(|(n, id)| json!({ "name": n, "revision": id, "commit": sha_of[id] })).collect::<Vec<_>>(),
        "head": head_branch,
        "lfs_objects_written": ex.lfs_new,
        "lfs_bytes_written": ex.lfs_bytes,
        "lossy": ["take metadata (title, goal, state) is not exported", "prompts and ops are commit trailers only", "file modes are always 100644"],
    }))
}
