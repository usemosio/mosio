//! `mosio kit init`: a valid `kit.md` from scratch, from an embedded template, or from a file, with no account. It goes
//! into the local library (`<library>/<slug>/kit/kit.md`), into any folder (`DIR/kit/kit.md`), or into the current
//! project (`--here`, then applied).

use super::local::{self, BASE, DOC, Lock};
use super::{library, remote, usekit};
use crate::safefs::Root;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The templates, embedded: name and text. `{{name}}` is the Kit's name, `{{name_yaml}}` the same as a YAML string.
pub(crate) const TEMPLATES: [(&str, &str); 4] = [
    ("plain", include_str!("templates/plain.md")),
    ("bold", include_str!("templates/bold.md")),
    ("soft", include_str!("templates/soft.md")),
    ("elegant", include_str!("templates/elegant.md")),
];

/// The template used when none is named.
pub(crate) const DEFAULT_TEMPLATE: &str = "plain";
/// The name used when none is given.
pub(crate) const DEFAULT_NAME: &str = "My Kit";

/// The text of the template `name`.
pub(crate) fn template(name: &str) -> Result<&'static str> {
    TEMPLATES.iter().find(|(n, _)| *n == name).map(|(_, t)| *t).ok_or_else(|| {
        let names: Vec<&str> = TEMPLATES.iter().map(|(n, _)| *n).collect();
        anyhow::anyhow!("E_KIT_TEMPLATE: no template {name:?}; the templates are {}", names.join(", "))
    })
}

/// A Kit name: 1 to 80 characters, no control characters.
pub(crate) fn clean_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 80 || n.chars().any(char::is_control) {
        bail!("E_KIT_NAME: a Kit name is 1 to 80 characters on one line");
    }
    Ok(n.to_string())
}

/// A template with the Kit's name filled in.
pub(crate) fn render(template: &str, name: &str) -> String {
    let yaml = serde_json::to_string(name).unwrap_or_else(|_| "\"\"".into());
    template.replace("{{name_yaml}}", &yaml).replace("{{name}}", name)
}

/// Where the new Kit goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Dest {
    /// the library, as `<slug>/`
    Library,
    /// `DIR/kit/kit.md`
    Dir(PathBuf),
    /// the project's own `kit/kit.md` (the folder has a `mosio.json`)
    Here(PathBuf),
}

pub(crate) struct Opts<'a> {
    pub name: Option<&'a str>,
    pub template: Option<&'a str>,
    pub from: Option<&'a Path>,
    pub force: bool,
    /// bring the Kit's fonts into a project (`--here`) while online
    pub fetch_fonts: bool,
}

/// Writes the Kit. Refuses to overwrite an existing `kit/kit.md` unless `force`.
pub(crate) fn init(lib: &Path, o: &Opts, dest: &Dest, now: &str) -> Result<Value> {
    let (name, text, template_used) = match o.from {
        Some(f) => {
            let text = library::read_doc_file(f)?;
            let doc = remote::valid(&text, &f.display().to_string())?;
            let name = match o.name {
                Some(n) => clean_name(n)?,
                None => doc.core().name,
            };
            (name, text, None)
        }
        None => {
            let t = o.template.unwrap_or(DEFAULT_TEMPLATE);
            let name = clean_name(o.name.unwrap_or(DEFAULT_NAME))?;
            let text = render(template(t)?, &name);
            remote::valid(&text, &format!("template {t}"))?;
            (name, text, Some(t))
        }
    };
    let dir = match dest {
        Dest::Library => library::kit_dir(lib, &name)?,
        Dest::Dir(d) | Dest::Here(d) => d.clone(),
    };
    if dir.join(DOC).symlink_metadata().is_ok() && !o.force {
        bail!("E_KIT_EXISTS: {} already exists; edit it, pick another name, or pass --force to overwrite it", dir.join(DOC).display());
    }
    std::fs::create_dir_all(&dir).map_err(|e| anyhow::anyhow!("E_KIT_LIBRARY: cannot create {}: {e}", dir.display()))?;
    let root = Root::open(&dir)?;
    root.write_atomic(Path::new(DOC), text.as_bytes(), false)?;
    let mut v = json!({
        "ok": true,
        "name": name,
        "slug": library::slug_of(&name).ok(),
        "template": template_used,
        "dir": dir.display().to_string(),
        "path": std::fs::canonicalize(dir.join(DOC)).unwrap_or_else(|_| dir.join(DOC)).display().to_string(),
        "where": match dest { Dest::Library => "library", Dest::Dir(_) => "dir", Dest::Here(_) => "project" },
    });
    if matches!(dest, Dest::Here(_)) {
        // the project's copy: base and lock as for a copied Kit, then the theme
        root.write_atomic(Path::new(BASE), text.as_bytes(), false)?;
        local::write_lock(&root, &Lock::local(&name, now, local::sha256_hex(text.as_bytes()), None))?;
        let (applied, fonts) = usekit::apply_with_fonts(&root, o.fetch_fonts)?;
        v["apply"] = applied.unwrap_or_else(|| json!({ "applied": false }));
        v["fonts"] = fonts.to_json();
    }
    Ok(v)
}

/// The report for a terminal: where it went and what to do next.
pub(crate) fn text(v: &Value) -> String {
    let path = v["path"].as_str().unwrap_or("");
    let name = v["name"].as_str().unwrap_or("");
    let mut t = format!("Wrote {path}\n");
    if let Some(tp) = v["template"].as_str() {
        t.push_str(&format!("  template {tp}, name {name:?}\n"));
    }
    t.push_str("Next:\n  1. edit it by hand (colours, fonts and the sections about your brand)\n");
    match v["where"].as_str().unwrap_or("") {
        "library" => {
            let slug = v["slug"].as_str().unwrap_or("");
            t.push_str(&format!("  2. mosio kit check {slug}\n  3. mosio kit use {slug}   (in a project: its videos now use this Kit)\n"));
        }
        "dir" => t.push_str(&format!(
            "  2. mosio kit check {}\n  3. mosio kit use {}   (in a project)\n",
            v["dir"].as_str().unwrap_or(""),
            v["dir"].as_str().unwrap_or("")
        )),
        _ => t.push_str("  2. mosio kit check\n  3. mosio kit apply   (after each edit; the theme goes into shared/base.css)\n"),
    }
    t.push_str("Nothing here needs an account; `mosio kit push` syncs it with Mosio Cloud when you want that.\n");
    t
}
