//! Adding a font item: weights, faces and the managed block in `shared/fonts.css`.

use super::*;

/// `--weights 400,700` as numbers (1-1000); empty when the flag is absent.
pub(super) fn parse_weights(w: &[String]) -> Result<Vec<u32>> {
    w.iter()
        .flat_map(|x| x.split(','))
        .map(|x| {
            x.trim()
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=1000).contains(n))
                .with_context(|| format!("E_REGISTRY_ARGS: --weights takes numbers such as 400,700; got {x:?}"))
        })
        .collect()
}

/// A face weight (`400` or the range `100 900`) covers weight `w` when equal or inside the range.
pub(super) fn weight_covers(face: &str, w: u32) -> bool {
    let mut it = face.split(' ').filter_map(|x| x.parse::<u32>().ok());
    match (it.next(), it.next()) {
        (Some(lo), Some(hi)) => (lo..=hi).contains(&w),
        (Some(x), None) => x == w,
        _ => false,
    }
}

/// The project stylesheet `add` of a font writes its `@font-face` rules to, and how a scene includes it.
pub(super) const FONTS_CSS: &str = "shared/fonts.css";

/// One `@font-face` block per font item, between two marker comments so that adding the item again replaces its block
/// instead of repeating it, and rules the author wrote around it are left alone.
pub(super) fn font_block(full: &str, version: &str, faces: &[(String, String, String, String)]) -> String {
    let mut b = format!("/* mosio:font {full} {version} */\n");
    for (family, file, weight, style) in faces {
        b.push_str(&format!(
            "@font-face {{ font-family: \"{family}\"; src: url(\"/assets/fonts/{file}\") format(\"{}\"); font-weight: {weight}; font-style: {style}; font-display: block; }}\n",
            crate::hyperframes::font_format(file)
        ));
    }
    b.push_str(&format!("/* /mosio:font {full} */\n"));
    b
}

/// `css` with the block of `full` replaced by `block`, or `block` appended when it has none.
pub(super) fn with_font_block(css: &str, full: &str, block: &str) -> String {
    let open = format!("/* mosio:font {full} ");
    let close = format!("/* /mosio:font {full} */\n");
    if let Some(a) = css.find(&open)
        && let Some(e) = css[a..].find(&close)
    {
        return format!("{}{block}{}", &css[..a], &css[a + e + close.len()..]);
    }
    let mut out = css.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out + block
}

/// `mosio registry add @ns/<font> --to P` for a `mosio:font` item, into an existing project (a directory with a
/// `mosio.json`; an empty or other directory is refused: a font is not a project):
/// - each face is written to `assets/fonts/<file>.woff2` (an identical file already there is fine, another one is
///   `E_REGISTRY_TARGET_EXISTS`; writes stay below the project and follow no links) and listed in `assets`;
/// - its `@font-face` rules go to `shared/fonts.css` (listed in the manifest `shared`; scenes include it with
///   `<link rel="stylesheet" href="/shared/fonts.css">`), one marked block per font item, replaced on a second add;
/// - the pin, lock and snapshot are recorded like a recipe's, in one revision.
///
/// Fonts the item lists in `registryDependencies` are installed with it. `--dry-run` reports all of this and writes
/// nothing.
pub(super) fn add_font(ns: &Ns, full: &str, v: &Value, cached: bool, a: &crate::registry::AddArgs) -> Result<Value> {
    let to = a.to;
    ensure!(
        to.join("mosio.json").is_file(),
        "E_REGISTRY_NOT_A_PROJECT: {} has no mosio.json; a font is added to an existing project (mosio init creates one)",
        to.display()
    );
    ensure!(
        a.scene.is_none() && a.duration.is_none() && a.vars.is_empty(),
        "E_REGISTRY_ARGS: --as, --duration and --var do not apply to a font"
    );
    let family = v["family"].as_str().unwrap_or("").to_string();
    let mut fonts = Fonts::default();
    collect_fonts(to, &v["registryDependencies"], 0, &mut vec![full.to_string()], &mut fonts, &mut Vec::new())?;
    // (family, file, weight, style): the item's own faces last-wins over nothing; dependencies keep style normal
    let mut faces: Vec<(String, String, String, String)> =
        fonts.faces.iter().map(|(f, file, w)| (f.clone(), file.clone(), w.clone(), "normal".to_string())).collect();
    let mut bytes = fonts.bytes.clone();
    let mut own = Vec::new();
    let wanted = parse_weights(a.weights)?;
    let all_faces = v["faces"].as_array().cloned().unwrap_or_default();
    if !wanted.is_empty() {
        let mut avail: Vec<String> = all_faces.iter().map(|f| f["weight"].as_str().unwrap_or("400").to_string()).collect();
        avail.sort();
        avail.dedup();
        for w in &wanted {
            ensure!(
                all_faces.iter().any(|f| weight_covers(f["weight"].as_str().unwrap_or("400"), *w)),
                "E_REGISTRY_ARGS: {full} has no face for weight {w}; available weights: {}",
                avail.join(", ")
            );
        }
    }
    for fc in
        all_faces.iter().filter(|f| wanted.is_empty() || wanted.iter().any(|w| weight_covers(f["weight"].as_str().unwrap_or("400"), *w)))
    {
        let p = fc["path"].as_str().unwrap_or("");
        let file = p.strip_prefix("fonts/").unwrap_or(p).to_string();
        let f = v["files"].as_array().into_iter().flatten().find(|f| f["path"] == p).context("E_REGISTRY_FORMAT: font file")?;
        let b = file_bytes(ns, f)?;
        ensure!(bytes.get(&file).is_none_or(|old| *old == b), "E_REGISTRY_DEPENDENCY: two font items ship different bytes for {file}");
        bytes.insert(file.clone(), b);
        own.push((
            fc["family"].as_str().unwrap_or(&family).to_string(),
            file,
            fc["weight"].as_str().unwrap_or("400").to_string(),
            fc["style"].as_str().unwrap_or("normal").to_string(),
        ));
    }
    own.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    faces.retain(|f| !own.iter().any(|o| o.1 == f.1));
    faces.extend(own);
    let root = crate::safefs::Root::open(to)?;
    let rd = |rel: &str| -> Result<Option<Vec<u8>>> { root.read(Path::new(rel), 8 << 20) };
    // an existing file must be the same bytes
    let mut write: Vec<(String, &Vec<u8>)> = Vec::new();
    for (file, b) in &bytes {
        let rel = format!("assets/fonts/{file}");
        match rd(&rel)? {
            Some(old) => ensure!(
                old == *b,
                "E_REGISTRY_TARGET_EXISTS: {} already exists with other content; nothing was written",
                to.join(&rel).display()
            ),
            None => write.push((rel, b)),
        }
    }
    // the item's licence text travels with the font files: `assets/fonts/<item>.<file>` (kept when already there)
    let mut licenses: Vec<(String, Vec<u8>)> = Vec::new();
    let short = full.rsplit_once('/').map_or(full, |x| x.1);
    for f in v["files"].as_array().into_iter().flatten().filter(|f| f["role"] == "license" && !is_url_file(f) && f["encoding"] != "base64")
    {
        let base = f["path"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("");
        let rel = format!("assets/fonts/{short}.{base}");
        if !base.is_empty() && rd(&rel)?.is_none() {
            licenses.push((rel, f["content"].as_str().unwrap_or("").as_bytes().to_vec()));
        }
    }
    let manifest_text = String::from_utf8(rd("mosio.json")?.context("reading mosio.json")?).context("mosio.json is not UTF-8")?;
    let mut m: Value = serde_json::from_str(&manifest_text).context("parsing mosio.json")?;
    for k in ["assets", "shared"] {
        if m.get(k).is_none() {
            m[k] = json!([]);
        }
        ensure!(m[k].is_array(), "E_MANIFEST: {k} is not a list");
    }
    let mut declared = Vec::new();
    for file in bytes.keys() {
        let rel = format!("assets/fonts/{file}");
        if !m["assets"].as_array().unwrap().iter().any(|x| *x == rel.as_str()) {
            m["assets"].as_array_mut().unwrap().push(json!(rel));
            declared.push(rel);
        }
    }
    if !m["shared"].as_array().unwrap().iter().any(|x| *x == FONTS_CSS) {
        m["shared"].as_array_mut().unwrap().push(json!(FONTS_CSS));
    }
    let version = v["version"].as_str().unwrap_or("");
    let old_css = rd(FONTS_CSS)?.map(String::from_utf8).transpose().context("shared/fonts.css is not UTF-8")?.unwrap_or_default();
    let new_css = with_font_block(&old_css, full, &font_block(full, version, &faces));
    let css_changed = new_css != old_css;
    let new_manifest = with_entry(&serde_json::to_string(&m)?, full, v)?;
    Project::parse_checked(&new_manifest, to).context("E_REGISTRY_ADD: the project would no longer be valid")?;
    let mut written: Vec<String> = write.iter().map(|w| w.0.clone()).chain(licenses.iter().map(|l| l.0.clone())).collect();
    if css_changed {
        written.push(FONTS_CSS.to_string());
    }
    let css_families: Vec<String> = {
        let mut f: Vec<String> = faces.iter().map(|x| x.0.clone()).collect();
        f.dedup();
        f
    };
    let mut out = json!({ "ok": true, "id": full, "version": v["version"], "license": v["license"], "sha256": v["sha256"], "cached": cached,
        "dry_run": a.dry_run, "weights": wanted, "family": family, "css": format!("font-family: \"{family}\""), "families": css_families,
        "files": faces.iter().map(|f| format!("assets/fonts/{}", f.1)).collect::<std::collections::BTreeSet<_>>(),
        "written": written, "assets_declared": declared, "stylesheet": FONTS_CSS,
        "faces": faces.iter().map(|f| json!({ "family": f.0, "file": format!("assets/fonts/{}", f.1), "weight": f.2, "style": f.3 })).collect::<Vec<_>>(),
        "font_dependencies": fonts.deps,
        "next": format!("link the stylesheet in each scene's <head> (<link rel=\"stylesheet\" href=\"/{FONTS_CSS}\">), use font-family: \"{family}\", then mosio check and mosio stills") });
    if a.dry_run {
        return Ok(out);
    }
    let work = |dir: &Path| -> Result<()> {
        ensure!(
            std::fs::read_to_string(dir.join("mosio.json")).is_ok_and(|now| now == manifest_text),
            "E_REVISION_CONFLICT: the project changed while the font was being added; nothing was written, run the command again"
        );
        for (rel, b) in &write {
            revision::atomic_write(dir, &dir.join(rel), b)?;
        }
        for (rel, b) in &licenses {
            revision::atomic_write(dir, &dir.join(rel), b)?;
        }
        if css_changed {
            revision::atomic_write(dir, &dir.join(FONTS_CSS), new_css.as_bytes())?;
        }
        revision::atomic_write(dir, &dir.join("mosio.json"), new_manifest.as_bytes())?;
        write_lock(dir, full, v)?;
        write_snapshot(dir, full, v)
    };
    if a.no_commit {
        work(to)?;
        out["revision"] = Value::Null;
    } else {
        out["revision"] = json!(revision::guarded(to, &revision::Base::default(), |st| {
            work(to)?;
            Ok(st.commit(&format!("registry add {full}"))?.0.id)
        })?);
    }
    Ok(out)
}
