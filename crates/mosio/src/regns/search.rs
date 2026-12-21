//! `mosio registry search` and `show`: ranking index candidates across namespaces.

use super::*;

pub(super) fn strip_type(t: &str) -> &str {
    t.strip_prefix("mosio:").unwrap_or(t)
}

/// The best `@mosio` score that counts as "a match" when deciding whether `@gfonts` is consulted for a query that does not
/// name a family: BM25 scores of one weighted-field hit on a rare word are about 2 to 5, a stray common word below 2.
pub(super) const GOOD_SCORE: f64 = 2.0;

/// `a` and `b` lower-cased with everything but letters and digits dropped (`Open Sans` and `open-sans` agree).
pub(super) fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Edit distance, for a query that misspells a family by a letter or two.
pub(super) fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            cur.push((prev[j] + usize::from(x != y)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 2 when the query is the family name, 1 when it is close to it (a longer query that contains the family, a family that
/// starts with a query of 5+ letters, or one or two letters off), else 0.
pub(super) fn family_closeness(query: &str, family: &str) -> u8 {
    let (q, f) = (squash(query), squash(family));
    if q.is_empty() || f.is_empty() {
        return 0;
    }
    if q == f {
        return 2;
    }
    let near = edit_distance(&q, &f) <= if f.len() >= 9 { 2 } else { usize::from(f.len() >= 5) };
    u8::from((f.len() >= 5 && q.contains(&f)) || (q.len() >= 5 && f.starts_with(&q)) || near)
}

/// Candidates and result rows of one namespace index; returns how many items it holds (before the filters).
pub(super) fn index_cands(
    ns: &Ns,
    idx: &Value,
    ty: Option<&str>,
    ratio: Option<&str>,
    cands: &mut Vec<crate::regrank::Cand>,
    metas: &mut Vec<Value>,
) -> usize {
    let mut total = 0usize;
    for i in idx["items"].as_array().into_iter().flatten() {
        let (Some(name), Some(t)) = (i["name"].as_str(), i["type"].as_str()) else { continue };
        if !ITEM.is_match(name)
            || type_name(t).is_none()
            || i.get("license").is_some_and(|l| l.as_str().is_none_or(|s| s.trim().is_empty()))
        {
            continue;
        }
        total += 1;
        if ty.is_some_and(|x| strip_type(t) != x) {
            continue;
        }
        if ratio.is_some_and(|r| !i["ratios"].as_array().is_some_and(|a| a.iter().any(|x| x == r))) {
            continue;
        }
        let id = format!("{}/{name}", ns.name);
        cands.push(crate::regrank::Cand {
            id: id.clone(),
            name: name.to_string(),
            title: i["title"].as_str().unwrap_or("").to_string(),
            description: i["description"].as_str().unwrap_or("").to_string(),
            tags: i["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect(),
            use_when: String::new(),
            job: String::new(),
            family: i["family"].as_str().unwrap_or("").to_string(),
            category: i["category"].as_str().unwrap_or("").to_string(),
            subsets: i["subsets"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect(),
            variable: i["variable"].as_bool().unwrap_or(false),
        });
        let mut meta = json!({ "id": id, "ns": ns.name, "name": name, "type": t, "title": i["title"], "description": i["description"],
                               "tags": i["tags"], "ratios": i["ratios"], "version": i["version"] });
        if strip_type(t) == "font" {
            for k in ["family", "category", "subsets", "variable"] {
                meta[k] = i[k].clone();
            }
        }
        metas.push(meta);
    }
    total
}

/// `mosio registry search`: ranked across namespaces (or only `ns`). `@mosio` and the namespaces the user added are
/// ranked first. `@gfonts` (all of Google Fonts) is read only for a font search (no `--type`, or `--type font`, and no
/// `--ratio`), and its fonts are listed after the others: when the query names a family exactly or closely (a query of
/// up to four words), when no other item scores above [`GOOD_SCORE`], or when `--ns @gfonts` asks for it alone. A font
/// from `@gfonts` carries `ns` and `shown_because`.
#[expect(clippy::too_many_arguments)]
pub fn search(
    query: &str,
    ty: Option<&str>,
    ratio: Option<&str>,
    only_ns: Option<&str>,
    official: bool,
    limit: usize,
    legacy: Option<&crate::registry::Pack>,
    page: usize,
) -> Result<Value> {
    // no query: list every item (of --type, --ns, --ratio), `limit` per `page`, @mosio first
    let browse = query.trim().is_empty();
    ensure!(
        browse || query.chars().any(char::is_alphanumeric),
        "E_REGISTRY_QUERY: give some words to search for (e.g. \"how a gear works\"), or none to list everything"
    );
    let all = namespaces(None)?;
    let mut nss: Vec<Ns> = all.iter().filter(|n| n.name != GFONTS_NS).cloned().collect();
    let mut gf: Option<Ns> = all.iter().find(|n| n.name == GFONTS_NS).cloned();
    let mut gf_only = false;
    // the community directory: read for a search over every namespace, or when --ns names one only it lists
    let only_ns = only_ns.map(|o| if o.starts_with('@') { o.to_string() } else { format!("@{o}") });
    let mut dir_ns: Vec<Ns> = Vec::new();
    let mut dir_info = json!({ "consulted": false });
    let mut dir_skipped: Vec<Value> = Vec::new();
    let dir_wanted = !official && only_ns.as_ref().is_none_or(|o| !all.iter().any(|n| n.name == *o));
    if official {
        nss.retain(|n| n.name == BUILTIN_NS);
        gf = None;
    }
    if dir_wanted {
        match directory::load(false) {
            Ok(Some(d)) => {
                let (mut listed, mut revoked) = (0usize, 0usize);
                for n in d.entries {
                    if all.iter().any(|a| a.name == n.name) || only_ns.as_ref().is_some_and(|o| *o != n.name) {
                        continue; // the user's or project's own entry wins; the built-ins cannot be shadowed
                    }
                    listed += 1;
                    if directory::revoked(&n).is_some() {
                        revoked += 1;
                        dir_skipped
                            .push(json!({ "ns": n.name, "error": "E_REGISTRY_REVOKED: revoked in the community directory; not searched" }));
                    } else if dir_ns.len() < directory::MAX_SEARCHED {
                        dir_ns.push(Ns { quick: true, ..n });
                    } else {
                        dir_skipped.push(json!({ "ns": n.name, "error": "not searched: too many directory registries; use --ns @name" }));
                    }
                }
                dir_info = json!({ "consulted": true, "source": d.source, "stale": d.stale, "listed": listed, "revoked": revoked });
            }
            Ok(None) => dir_info = json!({ "consulted": false, "why": "off" }),
            Err(e) => dir_info = json!({ "consulted": false, "error": format!("{e:#}") }),
        }
    }
    if let Some(o) = &only_ns {
        ensure!(
            all.iter().any(|n| n.name == *o) || !dir_ns.is_empty() || dir_skipped.iter().any(|s| s["ns"] == json!(o)),
            "E_REGISTRY_NAMESPACE: no namespace {o}"
        );
        ensure!(
            dir_ns.iter().any(|n| n.name == *o)
                || !dir_skipped
                    .iter()
                    .any(|s| s["ns"] == json!(o) && s["error"].as_str().is_some_and(|e| e.starts_with("E_REGISTRY_REVOKED"))),
            "E_REGISTRY_REVOKED: {o} was revoked in the community directory; it is not searched"
        );
        gf_only = *o == GFONTS_NS;
        nss.retain(|n| n.name == *o);
        if !gf_only {
            gf = None;
        }
    }
    let ty = ty.map(strip_type);
    if let Some(t) = ty {
        ensure!(KNOWN_TYPES.contains(&t), "E_REGISTRY_TYPE: unknown type {t:?}; known: {}", KNOWN_TYPES.join(", "));
    }
    let mut cands: Vec<crate::regrank::Cand> = Vec::new();
    let mut metas: Vec<Value> = Vec::new();
    let (mut errors, mut cached, mut total) = (Vec::new(), Vec::new(), 0usize);
    for ns in &nss {
        let (idx, from_cache) = match load(ns, "registry", check_index) {
            Ok(r) => r,
            Err(e) => {
                errors.push(json!({ "ns": ns.name, "error": e.to_string() }));
                continue;
            }
        };
        if from_cache {
            cached.push(json!(ns.name));
        }
        total += index_cands(ns, &idx, ty, ratio, &mut cands, &mut metas);
    }
    let main_count = nss.len();
    let main_errors = errors.len();
    let mut dir_read = 0usize;
    for chunk in dir_ns.chunks(directory::PARALLEL) {
        let loaded: Vec<Result<(Value, bool)>> = std::thread::scope(|sc| {
            // every reader is started before the first is joined
            let mut hs = Vec::new();
            for ns in chunk {
                hs.push(sc.spawn(move || load(ns, "registry", check_index)));
            }
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("E_REGISTRY_OFFLINE: reader stopped")))).collect()
        });
        for (ns, r) in chunk.iter().zip(loaded) {
            match r {
                Err(e) => dir_skipped.push(json!({ "ns": ns.name, "error": e.to_string() })),
                Ok((idx, from_cache)) => {
                    dir_read += 1;
                    if from_cache {
                        cached.push(json!(ns.name));
                    }
                    let before = metas.len();
                    total += index_cands(ns, &idx, ty, ratio, &mut cands, &mut metas);
                    for m in &mut metas[before..] {
                        m["source"] = json!("directory");
                    }
                    nss.push(ns.clone());
                }
            }
        }
    }
    if dir_info["consulted"] == json!(true) {
        dir_info["searched"] = json!(dir_read);
        dir_info["skipped"] = json!(dir_skipped);
    }
    // the installed legacy pack: scenes, merged in by name (a namespace item of the same name wins), and the only source
    // when no namespace could be read
    let want_legacy =
        legacy.is_some() && ratio.is_none() && ty.is_none_or(|t| t == "scene") && only_ns.as_deref().is_none_or(|o| o == BUILTIN_NS);
    let mut legacy_used = 0usize;
    if let (true, Some(pack)) = (want_legacy, legacy) {
        legacy_used = merge_legacy(&mut cands, &mut metas, pack);
        total += legacy_used;
    }
    ensure!(
        !(main_errors == main_count && main_count > 0 && legacy_used == 0 && dir_read == 0),
        "E_REGISTRY_OFFLINE: no registry could be read: {}",
        json!(errors)
    );
    // the recipe text of items already read (cached) adds its "use when" lines and job to the ranking; nothing is fetched
    for (c, nsn) in cands.iter_mut().zip(metas.iter().map(|m| if m["legacy"] == true { "" } else { m["ns"].as_str().unwrap_or("") })) {
        let Some(ns) = nss.iter().find(|n| n.name == nsn) else { continue };
        let md = std::fs::read_to_string(cache_dir(ns).join(format!("{}.json", c.name)))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["files"].as_array()?.iter().find(|f| f["path"] == "RECIPE.md")?["content"].as_str().map(String::from));
        c.use_when = crate::regrank::use_when(&c.description, md.as_deref());
        c.job = md.as_deref().map(crate::regrank::job).unwrap_or_default();
    }
    let mut ranked = crate::regrank::rank(&cands, query);
    let best = ranked.first().map_or(0.0, |r| r.score);
    // @mosio first, whatever the scores; each group stays in score order
    ranked.sort_by_key(|r| metas[r.idx]["ns"] != BUILTIN_NS);
    let mut matched = ranked.iter().filter(|r| r.score > 0.0).count();
    // a small set is listed whole, best first, so a loose query never returns nothing
    let list_all = browse || cands.len() <= crate::regrank::RETURN_ALL_UNDER;
    let take = if list_all && !browse { limit.clamp(1, 100).max(cands.len()) } else { limit.clamp(1, 100) };
    let skip = if browse { page.max(1).saturating_sub(1).saturating_mul(take) } else { 0 };
    let browse_total = ranked.len();
    let mut results: Vec<Value> = ranked
        .into_iter()
        .filter(|r| list_all || r.score > 0.0)
        .skip(skip)
        .take(take)
        .map(|r| {
            let mut m = metas[r.idx].clone();
            m["use_when"] = json!(cands[r.idx].use_when);
            m["score"] = json!(r.score);
            m["matched_on"] = json!(r.matched);
            m["match"] = json!(if r.score > 0.0 { "matched" } else { "listed: no query word matched" });
            m
        })
        .collect();
    // @gfonts: only for a font search, and only when asked for or when the query names a family or @mosio has nothing good
    let mut gfonts = json!({ "consulted": false });
    if let Some(g) = gf.filter(|_| ty.is_none_or(|t| t == "font") && ratio.is_none() && (!browse || gf_only)) {
        let weak = best < GOOD_SCORE;
        let short = crate::regrank::tokens(query).len() <= 4;
        if gf_only || weak || short {
            match load(&g, "registry", check_index) {
                Err(e) if gf_only => {
                    errors.push(json!({ "ns": g.name, "error": e.to_string() }));
                    ensure!(!results.is_empty() || legacy_used > 0, "E_REGISTRY_OFFLINE: no registry could be read: {}", json!(errors));
                }
                Err(_) => {}
                Ok((idx, from_cache)) => {
                    if from_cache {
                        cached.push(json!(g.name));
                    }
                    let (mut gc, mut gm) = (Vec::new(), Vec::new());
                    total += index_cands(&g, &idx, Some("font"), None, &mut gc, &mut gm);
                    let gr = crate::regrank::rank(&gc, query);
                    let gmatched = gr.iter().filter(|r| r.score > 0.0).count();
                    let room = limit.clamp(1, 100);
                    let row = |i: usize, why: &str, r: Option<&crate::regrank::Ranked>| {
                        let mut m = gm[i].clone();
                        m["use_when"] = json!("");
                        m["score"] = json!(r.map_or(0.0, |r| r.score));
                        m["matched_on"] = json!(r.map_or(json!([]), |r| json!(r.matched)));
                        m["match"] = json!(if r.is_some_and(|r| r.score > 0.0) { "matched" } else { "family name" });
                        m["shown_because"] = json!(why);
                        m
                    };
                    let mut picked: Vec<usize> = Vec::new();
                    let mut rows: Vec<Value> = Vec::new();
                    let mut named: Vec<(u8, usize)> = gc
                        .iter()
                        .enumerate()
                        .filter_map(|(i, c)| Some((family_closeness(query, &c.family), i)).filter(|x| x.0 > 0))
                        .collect();
                    named.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| gc[a.1].id.cmp(&gc[b.1].id)));
                    let because = if gf_only { "--ns @gfonts" } else { "the query names the family" };
                    for (_, i) in named.into_iter().take(if gf_only { room } else { room.min(5) }) {
                        let r = gr.iter().find(|r| r.idx == i);
                        rows.push(row(i, because, r));
                        picked.push(i);
                    }
                    if gf_only || weak {
                        let why = if gf_only { "--ns @gfonts" } else { "no @mosio item matches well" };
                        let taken = picked.clone();
                        for r in gr.iter().filter(|r| r.score > 0.0 && !taken.contains(&r.idx)) {
                            if rows.len() >= room {
                                break;
                            }
                            rows.push(row(r.idx, why, Some(r)));
                        }
                    }
                    if !rows.is_empty() {
                        matched += if gf_only || weak { gmatched } else { rows.len() };
                    }
                    gfonts = json!({ "consulted": true, "listed": rows.len(), "items": gc.len() });
                    results.extend(rows);
                }
            }
        }
    }
    Ok(json!({ "ok": true, "query": query, "matched": matched, "listed_all": list_all, "total_items": total, "returned": results.len(),
               "total": if browse { json!(browse_total) } else { Value::Null }, "page": page.max(1),
               "has_more": browse && skip + results.len() < browse_total,
               "results": results, "cached": cached, "errors": errors, "legacy_pack_items": legacy_used, "gfonts": gfonts,
               "directory": dir_info,
               "next": "mosio registry get <id> reads a result (RECIPE.md and plan.md as text); mosio registry show <id> gives its licence and files" }))
}

/// Adds the installed pack's scenes as candidates, by bare id, skipping any name a namespace item already has. Returns how
/// many were added.
pub(super) fn merge_legacy(cands: &mut Vec<crate::regrank::Cand>, metas: &mut Vec<Value>, pack: &crate::registry::Pack) -> usize {
    let seen: std::collections::HashSet<String> = cands.iter().map(|c| c.name.clone()).collect();
    let before = cands.len();
    for i in pack.items() {
        let (Some(id), Some(ln)) = (i["id"].as_str(), i["name"].as_str()) else { continue };
        if seen.contains(id) {
            continue;
        }
        cands.push(crate::regrank::Cand {
            id: id.to_string(),
            name: id.to_string(),
            title: ln.to_string(),
            description: i["description"].as_str().unwrap_or("").to_string(),
            tags: i["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect(),
            use_when: String::new(),
            job: i["category"].as_str().unwrap_or("").to_string(),
            ..Default::default()
        });
        metas.push(json!({ "id": id, "ns": BUILTIN_NS, "name": id, "type": "mosio:scene", "title": ln, "description": i["description"],
                           "tags": i["tags"], "category": i["category"], "legacy": true, "duration": i["duration"], "license": i["license"] }));
    }
    cands.len() - before
}

/// `mosio registry show @ns/name`.
pub fn show(id: &str) -> Result<Value> {
    let (ns, name) = resolve(id, None)?;
    let (v, cached) = item(&ns, &name)?;
    let files: Vec<Value> = v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            let n = f["content"].as_str().map_or(f["size"].as_u64().unwrap_or(0) as usize, |c| {
                if f["encoding"] == "base64" { decode_file(c).map_or(0, |b| b.len()) } else { c.len() }
            });
            let mut e = json!({ "path": f["path"], "role": f["role"], "encoding": f["encoding"], "bytes": n });
            if is_url_file(f) {
                e["url"] = f["url"].clone();
                e["sha256"] = f["sha256"].clone();
            }
            e
        })
        .collect();
    let mut out = json!({ "ok": true, "id": format!("{}/{name}", ns.name), "type": v["type"], "version": v["version"], "license": v["license"],
               "author": v["author"], "source": v["source"], "credits": v["credits"], "scripts": v["scripts"], "registryDependencies": v["registryDependencies"],
               "sha256": v["sha256"], "verified": true, "cached": cached, "files": files,
               "next": if strip_type(v["type"].as_str().unwrap_or("")) == "recipe" {
                   "mosio registry get <id> to read it; mosio registry add <id> --to <project> to copy its example and pin it" } else { "mosio registry get <id> to read it" } });
    if ns.origin == "hosted" {
        // made by its publisher, never official: the server sets both and the CLI says so
        out["publisher"] = v["publisher"].clone();
        out["official"] = json!(false);
        out["derivatives"] = derivative_count(&ns, &name).map_or(Value::Null, |n| json!(n));
    }
    out["basedOn"] = v["basedOn"].clone();
    let lineage: Vec<String> = v["basedOn"].as_array().into_iter().flatten().map(lineage_line).collect();
    if !lineage.is_empty() {
        out["lineage"] = json!(lineage);
    }
    Ok(out)
}
