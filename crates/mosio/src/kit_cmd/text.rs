//! Text for a terminal: the short reports of `mosio kit …` (the JSON documents are built where the work is done).

use super::local;
use mosio_tools::kit;
use serde_json::Value;
use std::io::IsTerminal;

pub(super) fn color() -> bool {
    std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

pub(super) fn paint(s: &str, code: &str, on: bool) -> String {
    if on { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() }
}

pub(super) fn warnings_text(v: &Value) -> String {
    v["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| {
            format!(
                "  {}: {}\n    {}\n",
                w["code"].as_str().unwrap_or(""),
                w["message"].as_str().unwrap_or(""),
                w["fix"].as_str().unwrap_or("")
            )
        })
        .collect()
}

pub(super) fn apply_text(v: &Value) -> String {
    let what = if v["changed"] == true { "applied to" } else { "already in" };
    let rev = v["revision"].as_u64().map(|r| format!(" r{r}")).unwrap_or_default();
    format!("Kit {}{rev}: theme {what} {}\n{}", v["name"].as_str().unwrap_or(""), local::BASE_CSS, warnings_text(v))
}

/// `list --cloud`: the workspace's Kits in Mosio Cloud (the default one is shown as "suggested", never applied).
pub(super) fn cloud_list_text(v: &Value) -> String {
    let kits = v["kits"].as_array().cloned().unwrap_or_default();
    if kits.is_empty() {
        return "No Kits in this workspace yet; make one in the dashboard, or `mosio kit push --kit NAME` a local one.\n".into();
    }
    kits.iter()
        .map(|k| {
            let s = |f: &str| k[f].as_str().unwrap_or("").to_string();
            let head = k["head_rev"].as_u64().map(|r| format!("r{r}")).unwrap_or_else(|| "-".into());
            let pending = k["pending"].as_u64().filter(|n| *n > 0).map(|n| format!("  {n} waiting for approval")).unwrap_or_default();
            let suggested = if k["is_default"] == true { "  (suggested)" } else { "" };
            format!("{:<22} {:<5} {:<9} {}{suggested}{pending}\n", s("id"), head, s("kind"), s("name"))
        })
        .collect()
}

/// `list`: the Kits of the local library.
pub(super) fn library_list_text(v: &Value) -> String {
    let kits = v["kits"].as_array().cloned().unwrap_or_default();
    let lib = v["library"].as_str().unwrap_or("");
    if kits.is_empty() {
        return format!(
            "No Kits in {lib} yet.\n  mosio kit init NAME [--template plain|bold|soft|elegant]   make one (no account needed)\n  mosio kit list --cloud   the Kits in Mosio Cloud (needs `mosio login`)\n"
        );
    }
    let mut t = format!("Kits in {lib}\n");
    for k in &kits {
        let s = |f: &str| k[f].as_str().unwrap_or("").to_string();
        let cloud = match (k["linked"] == true, k["revision"].as_u64()) {
            (true, Some(r)) => format!("cloud r{r}"),
            (true, None) => "cloud".to_string(),
            _ => "local only".to_string(),
        };
        let bad = if k["valid"] == false { "  (has problems: `mosio kit check`)" } else { "" };
        t.push_str(&format!("{:<20} {:<22} {:<11} {}{bad}\n", s("slug"), s("name"), cloud, s("path")));
    }
    t
}

pub(super) fn init_text(v: &Value) -> String {
    super::init::text(v)
}

pub(super) fn use_text(v: &Value) -> String {
    let src = &v["source"];
    let mut t = format!(
        "This project now uses Kit {} (from {}: {})\n",
        v["used"].as_str().unwrap_or(""),
        src["name"].as_str().unwrap_or(""),
        src["path"].as_str().unwrap_or("")
    );
    let a = &v["apply"];
    if a["applied"] == true {
        t.push_str(&apply_text(a));
    } else {
        t.push_str(&format!("No theme written: {}\n", a["reason"].as_str().unwrap_or("")));
    }
    t.push_str("Edit the Kit and run `mosio kit use` again to refresh this copy; `mosio kit use --none` stops using it.\n");
    t
}

pub(super) fn drop_text(v: &Value) -> String {
    if v["dropped"] != true {
        return "This project has no Kit; scenes use the recipes' own defaults.\n".into();
    }
    format!(
        "This project no longer uses a Kit{}: theme block {}, {} file(s) removed. Scenes use the recipes' own defaults.\n",
        v["name"].as_str().map(|n| format!(" ({n})")).unwrap_or_default(),
        if v["theme_removed"] == true { "removed from shared/base.css" } else { "was not in shared/base.css" },
        v["files_removed"]
    )
}

pub(super) fn pull_text(v: &Value) -> String {
    let mut t = format!(
        "Pulled {} r{} into {}{} ({} file(s), {} downloaded)\n",
        v["name"].as_str().unwrap_or(""),
        v["revision"],
        local::DOC,
        if v["merged"] == true { ", merged with your edits" } else { "" },
        v["files"],
        v["downloaded"],
    );
    let a = &v["apply"];
    if a["applied"] == true {
        t.push_str(&apply_text(a));
    } else {
        t.push_str(&format!("No theme written: {}\n", a["reason"].as_str().unwrap_or("")));
    }
    t
}

pub(super) fn status_text(v: &Value, s: &local::LocalState) -> String {
    let mut t = String::new();
    match v["state"].as_str().unwrap_or("") {
        "none" => {
            return "No Kit here: scenes use the recipes' own defaults. `mosio kit list` shows your Kits; `mosio kit use NAME` picks one.\n".into();
        }
        "unlinked" => {
            return format!(
                "{} is a hand-written Kit with no lock (not copied from the library or Mosio Cloud). `mosio kit push` can create it in Mosio Cloud.\n",
                local::DOC
            );
        }
        _ => {}
    }
    if let Some(l) = &s.lock {
        t.push_str(&format!("Kit {}\n", l.name));
        if let Some(src) = &l.source {
            t.push_str(&format!("  local source: {} ({})\n", src.name, src.path));
        }
        match (&l.kit_id, l.revision) {
            (Some(id), Some(r)) => t.push_str(&format!("  Mosio Cloud: {id} r{r}, pulled {}\n", l.pulled_at)),
            (Some(id), None) => t.push_str(&format!("  Mosio Cloud: {id}\n")),
            _ => t.push_str("  not linked to Mosio Cloud\n"),
        }
    }
    let linked = s.lock.as_ref().is_some_and(|l| l.kit_id.is_some());
    match v["state"].as_str().unwrap_or("") {
        "local" => t.push_str("Local: no edits since it was copied\n"),
        "clean" => t.push_str("Local: no edits since the pull\n"),
        "missing" => {
            t.push_str(&format!("Local: {} is missing; `mosio kit use NAME` or `mosio kit pull --force` writes it again\n", local::DOC))
        }
        _ => {
            t.push_str(if s.proposed {
                "Local: pushed, waiting for approval (`mosio kit pull` takes the revision once a person approves it)\n"
            } else if linked {
                "Local: edited, not pushed\n"
            } else {
                "Local: edited since it was copied\n"
            });
            match &s.diff {
                Some(d) => d.summary().iter().for_each(|l| t.push_str(&format!("  {l}\n"))),
                None => t.push_str(&format!("  ({} is missing, so the changed sections are unknown)\n", local::BASE)),
            }
        }
    }
    let c = &v["cloud"];
    if c["linked"] == false {
        t.push_str("Cloud: not linked to Mosio Cloud (`mosio kit push` creates it there; everything else works without it)\n");
    } else if let Some(e) = c["error"].as_str() {
        t.push_str(&format!("Cloud: not checked ({e})\n"));
    } else if let Some(h) = c["head_rev"].as_u64() {
        match c["behind"].as_u64().unwrap_or(0) {
            0 => t.push_str(&format!("Cloud: r{h}, up to date\n")),
            n => t.push_str(&format!(
                "Cloud: r{h}, {n} newer revision(s); run `mosio kit pull`{}\n",
                if v["state"] == "modified" { " --merge to keep your edits" } else { "" }
            )),
        }
        if let Some(p) = c["pending"].as_u64().filter(|p| *p > 0) {
            t.push_str(&format!("  {p} suggestion(s) waiting for approval: {}\n", c["url"].as_str().unwrap_or("")));
        }
    }
    t
}

pub(super) fn log_text(v: &Value) -> String {
    let revs = v["revisions"].as_array().cloned().unwrap_or_default();
    if revs.is_empty() {
        return "No revisions.\n".into();
    }
    let mut t = String::new();
    for r in &revs {
        let author =
            r.pointer("/author/name").and_then(Value::as_str).or_else(|| r.pointer("/author/kind").and_then(Value::as_str)).unwrap_or("-");
        let reason = r["reason"].as_str().filter(|s| !s.is_empty()).map(|s| format!("  \"{s}\"")).unwrap_or_default();
        t.push_str(&format!(
            "r{:<4} {}  {}  via {}{reason}\n",
            r["n"],
            r["created_at"].as_str().unwrap_or(""),
            author,
            r["via"].as_str().unwrap_or("-")
        ));
        for l in r["summary"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            t.push_str(&format!("       {l}\n"));
        }
    }
    t
}

pub(super) fn push_text(v: &Value) -> String {
    if v["cancelled"] == true || v["unchanged"] == true {
        return format!("{}\n", v["message"].as_str().unwrap_or(""));
    }
    if v["saved"] == true {
        let mut t = if v["created"] == true {
            format!(
                "Created the Kit in Mosio Cloud as {} (r{}): {}\n",
                v["kit_id"].as_str().unwrap_or(""),
                v["revision"],
                v["dashboard"].as_str().unwrap_or("")
            )
        } else {
            format!("Saved r{} in Mosio Cloud\n", v["revision"])
        };
        if v["apply"]["applied"] == true {
            t.push_str(&apply_text(&v["apply"]));
        }
        return t;
    }
    if v["approval_required"] == true {
        return format!("Waiting for approval in the dashboard: {}\n", v["approve_at"].as_str().unwrap_or(""));
    }
    format!(
        "Sent as a suggestion{}: it waits for a person to approve it in the dashboard:\n  {}\n",
        v["suggestion"].as_str().filter(|s| !s.is_empty()).map(|s| format!(" ({s})")).unwrap_or_default(),
        v["approve_at"].as_str().unwrap_or("")
    )
}

/// A diff for a terminal: changed front matter keys with their old and new values, then each changed section with its
/// changed lines and two lines of context around them.
pub(crate) fn diff_text(d: &kit::Diff, color: bool) -> String {
    let mut t = String::new();
    let (red, green, bold) = ("31", "32", "1");
    for k in &d.front {
        t.push_str(&paint(&format!("front matter: {}", k.key), bold, color));
        t.push('\n');
        if let Some(b) = &k.before {
            t.push_str(&paint(&format!("- {}: {}", k.key, b), red, color));
            t.push('\n');
        }
        if let Some(a) = &k.after {
            t.push_str(&paint(&format!("+ {}: {}", k.key, a), green, color));
            t.push('\n');
        }
    }
    for s in &d.sections {
        let name = if s.heading.is_empty() { "(intro)".to_string() } else { format!("## {}", s.heading) };
        t.push_str(&paint(&format!("{name} ({})", s.change), bold, color));
        t.push('\n');
        let near = |i: usize| s.lines.iter().enumerate().any(|(j, l)| l.tag != " " && i.abs_diff(j) <= 2);
        let mut gap = false;
        for (i, l) in s.lines.iter().enumerate() {
            if l.tag == " " && !near(i) {
                gap = true;
                continue;
            }
            if gap {
                t.push_str("  ...\n");
                gap = false;
            }
            let line = format!("{} {}", l.tag, l.text);
            t.push_str(&match l.tag {
                "-" => paint(&line, red, color),
                "+" => paint(&line, green, color),
                _ => line,
            });
            t.push('\n');
        }
    }
    t
}
