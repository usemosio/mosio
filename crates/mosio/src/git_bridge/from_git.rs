use super::*;

/// `mosio git import`.
pub fn import(project: &Path, repo: &Path) -> Result<Value> {
    let git = Git::detect()?;
    ensure!(repo.is_dir(), "E_GIT_NOT_A_REPO: {} is not a directory", repo.display());
    let git_dir_text = git
        .text(Some(repo), &["rev-parse", "--absolute-git-dir"])
        .map_err(|_| anyhow::anyhow!("E_GIT_NOT_A_REPO: {} is not a git repository", repo.display()))?;
    let git_dir = PathBuf::from(git_dir_text);
    // a new project directory, or the repository's own, gets its `.mosio` here; any other directory must be a project
    let same_as_repo = project.canonicalize().ok().zip(repo.canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if !project.exists()
        || std::fs::read_dir(project).is_ok_and(|mut d| d.next().is_none())
        || (same_as_repo && !project.join("mosio.json").is_file())
    {
        std::fs::create_dir_all(project.join(".mosio"))?;
    }
    revision::guarded(project, &Base::default(), |st| {
        let mut map = read_map(project)?;
        // refs of the repository, with the commit each names
        let listing = git.text(Some(repo), &["for-each-ref", "--format=%(refname)", "refs/heads", "refs/tags"])?;
        let names: Vec<String> = listing.lines().map(String::from).collect();
        let peeled = git.batch_check(repo, &names.iter().map(|n| format!("{n}^{{commit}}")).collect::<Vec<_>>())?;
        let mut git_refs: Vec<(String, String)> = Vec::new(); // ("heads/x", commit)
        for (n, p) in names.iter().zip(peeled) {
            if let Some((oid, _)) = p {
                git_refs.push((n.trim_start_matches("refs/").to_string(), oid));
            }
        }
        let mut tips: Vec<String> = git_refs.iter().map(|(_, c)| c.clone()).collect();
        tips.sort();
        tips.dedup();
        // commits, parents first
        let mut commits: Vec<(String, Vec<String>)> = Vec::new();
        if !tips.is_empty() {
            let mut child = git
                .cmd(Some(repo))
                .args(["rev-list", "--topo-order", "--reverse", "--parents", "--stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .context("E_GIT_MISSING: cannot run git")?;
            child.stdin.take().context("git stdin")?.write_all(tips.join("\n").as_bytes())?;
            let output = child.wait_with_output()?;
            ensure!(output.status.success(), Git::fail(&["rev-list"], &output.stderr));
            for l in String::from_utf8_lossy(&output.stdout).lines() {
                let mut it = l.split(' ').map(String::from);
                if let Some(c) = it.next() {
                    commits.push((c, it.collect()));
                }
            }
        }
        let mut imp = Importer {
            st,
            git: &git,
            repo: repo.to_path_buf(),
            git_dir,
            cat: CatFile::new(&git, repo)?,
            blobs: HashMap::new(),
            warnings: Vec::new(),
            placeholders: 0,
            placeholder_seen: HashSet::new(),
            lfs_resolved: 0,
        };
        let (mut new_commits, mut new_revisions) = (0u64, 0u64);
        for (sha, parents) in &commits {
            if map.commits.contains_key(sha) {
                continue;
            }
            let (kind, raw) = imp.cat.get(sha)?;
            ensure!(kind == "commit", "E_GIT_FAILED: {sha} is not a commit");
            let c = parse_commit(&raw)?;
            let files = imp.files_of(&c.tree)?;
            let mut parent_revs: Vec<String> = Vec::new();
            for p in parents {
                let r = map.commits.get(p).with_context(|| format!("E_GIT_FAILED: parent {p} of {sha} was not imported"))?;
                if !parent_revs.contains(r) {
                    parent_revs.push(r.clone());
                }
            }
            let tree = crate::tree::write(st.cache().blobs(), &files)?;
            let id = revision::revision_id(&tree, &parent_revs);
            let (message, trailers) = split_message(&c.message);
            let t = trailers.unwrap_or_default();
            let prompt: Vec<String> = t
                .prompts
                .into_iter()
                .filter(|p| !p.trim().is_empty() && p.chars().count() <= revision::MAX_PROMPT_CHARS)
                .take(revision::MAX_PROMPTS)
                .collect();
            let rev = Revision {
                schema: REVISION_SCHEMA.into(),
                id: id.clone(),
                parents: parent_revs,
                token: revision::tree_id(&files)?,
                tree,
                author: Some(t.author.unwrap_or_else(|| Author { kind: "human".into(), id: author_id(&c.author_name) })),
                message,
                prompt,
                model: t.model.filter(|m| {
                    !m.is_empty()
                        && m.chars().count() <= revision::MAX_MODEL_CHARS
                        && !m.chars().any(|ch| ch.is_control() || ch.is_whitespace())
                }),
                created_unix: c.when,
                ops: t.ops,
                idempotency_key: None,
                take: t.take.filter(|t| refs::check_ref_name(t).is_ok()),
                merge: t.merge,
                files: BTreeMap::new(),
            };
            if st.import_record(&rev)? {
                new_revisions += 1;
            }
            map.commits.insert(sha.clone(), id);
            new_commits += 1;
        }
        // refs
        let mut moved: Vec<Value> = Vec::new();
        let mut taken: HashMap<(&str, String), String> = HashMap::new();
        for (full, commit) in &git_refs {
            let (kind, git_name) = full.split_once('/').unwrap_or(("heads", full));
            let kind = if kind == "tags" { "tags" } else { "heads" };
            let Some(rev) = map.commits.get(commit).cloned() else { continue };
            let Some(name) = ref_name(git_name) else {
                imp.warn("W_GIT_REF_SKIPPED", format!("{full}: no valid take or tag name can be made from it"));
                continue;
            };
            if let Some(other) = taken.insert((kind, name.clone()), full.clone()) {
                imp.warn("W_GIT_REF_SKIPPED", format!("{full}: becomes {name}, which {other} already took"));
                continue;
            }
            let other_kind = if kind == "tags" { "heads" } else { "tags" };
            if refs::read_ref(project, other_kind, &name).is_some() {
                imp.warn(
                    "W_GIT_REF_SKIPPED",
                    format!("{full}: a {} named {name} already exists", if kind == "tags" { "take" } else { "tag" }),
                );
                continue;
            }
            let cur = refs::read_ref(project, kind, &name);
            let action = match cur.as_deref() {
                None => "created",
                Some(c) if c == rev => "unchanged",
                Some(_) if kind == "tags" => {
                    imp.warn("W_GIT_REF_SKIPPED", format!("{full}: the tag {name} exists at another revision and tags never move"));
                    continue;
                }
                Some(c) if is_ancestor(st, c, &rev) => "advanced",
                Some(_) => {
                    imp.warn(
                        "W_GIT_REF_DIVERGED",
                        format!("{full}: the take {name} is not an ancestor of the imported tip; left where it is (take compare)"),
                    );
                    continue;
                }
            };
            if action != "unchanged" {
                if kind == "heads" {
                    refs::append_reflog(
                        project,
                        &refs::branch_log_rel(&name),
                        &ReflogEntry {
                            old: cur.clone(),
                            new: rev.clone(),
                            event: "git-import".into(),
                            author: None,
                            at: refs::now_secs(),
                            msg: format!("import of {full}"),
                        },
                    )?;
                }
                refs::update_ref(project, kind, &name, cur.as_deref(), &rev)?;
            }
            map.refs.insert(full.clone(), MappedRef { name: name.clone(), commit: commit.clone() });
            moved.push(json!({ "ref": full, "name": name, "kind": if kind == "tags" { "tag" } else { "take" }, "revision": rev, "action": action }));
        }
        if matches!(st.current_head(), Head::Unset) {
            let git_head = git.text(Some(repo), &["symbolic-ref", "-q", "--short", "HEAD"]).unwrap_or_default();
            let want = map.refs.get(&format!("heads/{git_head}")).map(|m| m.name.clone());
            let pick = want
                .or_else(|| refs::read_ref(project, "heads", refs::DEFAULT_TAKE).map(|_| refs::DEFAULT_TAKE.to_string()))
                .or_else(|| refs::list_refs(project, "heads").first().map(|(n, _)| n.clone()));
            if let Some(n) = pick {
                refs::write_head_branch(project, &n)?;
            }
        }
        revision::atomic_write(project, &project.join(GIT_MAP), &serde_json::to_vec_pretty(&map)?)?;
        Ok(json!({
            "ok": true,
            "repo": repo,
            "commits": commits.len(),
            "new_commits": new_commits,
            "new_revisions": new_revisions,
            "refs": moved,
            "head": st.current_take(),
            "lfs_resolved": imp.lfs_resolved,
            "placeholders": imp.placeholders,
            "warnings": imp.warnings,
        }))
    })
}

/// Text report for a terminal (`--json` prints the document instead).
pub fn text(v: &Value) -> String {
    let mut s = String::new();
    if v.get("dir").is_some() {
        s.push_str(&format!(
            "exported {} revisions to {} ({} new commits, media {})\n",
            v["revisions"],
            v["dir"].as_str().unwrap_or(""),
            v["new_commits"],
            v["media"].as_str().unwrap_or("")
        ));
        for b in v["branches"].as_array().into_iter().flatten() {
            s.push_str(&format!("  branch {} {}\n", b["name"].as_str().unwrap_or(""), b["commit"].as_str().unwrap_or("")));
        }
        for b in v["tags"].as_array().into_iter().flatten() {
            s.push_str(&format!("  tag    {} {}\n", b["name"].as_str().unwrap_or(""), b["commit"].as_str().unwrap_or("")));
        }
    } else {
        s.push_str(&format!("imported {} new revisions from {} new commits\n", v["new_revisions"], v["new_commits"]));
        for r in v["refs"].as_array().into_iter().flatten() {
            s.push_str(&format!(
                "  {} {} -> {} ({})\n",
                r["kind"].as_str().unwrap_or(""),
                r["name"].as_str().unwrap_or(""),
                r["revision"].as_str().unwrap_or(""),
                r["action"].as_str().unwrap_or("")
            ));
        }
        if v["placeholders"].as_u64().unwrap_or(0) > 0 {
            s.push_str(&format!("  {} placeholder file(s); mosio check lists them\n", v["placeholders"]));
        }
    }
    for w in v["warnings"].as_array().into_iter().flatten() {
        s.push_str(&format!("warning {}: {}\n", w["code"].as_str().unwrap_or(""), w["message"].as_str().unwrap_or("")));
    }
    s
}
