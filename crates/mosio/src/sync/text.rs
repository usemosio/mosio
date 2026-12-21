use super::*;

// ------------------------------------------------------------------------------------------------------- text

pub fn push_text(v: &Value) -> String {
    if v["up_to_date"] == true {
        return format!(
            "{}/{} is up to date ({})\n",
            v["remote"].as_str().unwrap_or(""),
            v["ref"].as_str().unwrap_or(""),
            v["new"].as_str().unwrap_or("")
        );
    }
    let forced_tags: Vec<&str> = v["tags"]["forced"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    format!(
        "pushed {} to {}/{}{}: {} revision(s), {} object(s) ({} skipped), {} chunk(s) ({} skipped), {} bytes{}{}\n",
        v["new"].as_str().unwrap_or(""),
        v["remote"].as_str().unwrap_or(""),
        v["ref"].as_str().unwrap_or(""),
        if v["forced"] == true { " (forced)" } else { "" },
        v["revisions"]["sent"],
        v["objects"]["sent"],
        v["objects"]["skipped"],
        v["chunks"]["sent"],
        v["chunks"]["skipped"],
        v["bytes"]["sent"],
        match v["tags"]["sent"].as_u64() {
            Some(n) if n > 0 => format!("; {n} tag(s)"),
            _ => String::new(),
        },
        if forced_tags.is_empty() { String::new() } else { format!(" (moved with --force: {})", forced_tags.join(", ")) },
    )
}

pub fn fetch_text(v: &Value) -> String {
    let mut out = String::new();
    for r in v["refs"].as_array().into_iter().flatten().filter(|r| r["updated"] == true) {
        out.push_str(&format!(
            "{}/{}: {} -> {}\n",
            v["remote"].as_str().unwrap_or(""),
            r["name"].as_str().unwrap_or(""),
            r["old"].as_str().unwrap_or("(new)"),
            r["new"].as_str().unwrap_or("")
        ));
    }
    for c in v["tags"]["conflicts"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "tag {}: kept {} here; the remote has {} ({})\n",
            c["name"].as_str().unwrap_or(""),
            c["local"].as_str().unwrap_or(""),
            c["remote"].as_str().unwrap_or(""),
            if c["reason"] == "take-exists" {
                "a take of that name is here"
            } else {
                "tags are not overwritten; mosio tag delete it to take the remote's"
            }
        ));
    }
    out.push_str(&format!(
        "fetched {} revision(s), {} object(s), {} chunk(s), {} bytes{}{}\n",
        v["revisions"]["fetched"],
        v["objects"]["fetched"],
        v["chunks"]["fetched"],
        v["bytes"]["received"],
        match v["lazy_files"].as_u64() {
            Some(n) if n > 0 => format!("; {n} large file(s) left to download on demand"),
            _ => String::new(),
        },
        match v["tags"]["created"].as_array().map(Vec::len) {
            Some(n) if n > 0 => format!("; {n} new tag(s)"),
            _ => String::new(),
        }
    ));
    out
}

pub fn pull_text(v: &Value) -> String {
    format!("{} {}: {}\n", v["take"].as_str().unwrap_or(""), v["action"].as_str().unwrap_or(""), v["to"].as_str().unwrap_or(""))
}

pub fn clone_text(v: &Value) -> String {
    format!(
        "cloned {} into {} (take {} at {}){}\n",
        v["url"].as_str().unwrap_or(""),
        v["dir"].as_str().unwrap_or(""),
        v["take"].as_str().unwrap_or(""),
        v["tip"].as_str().unwrap_or(""),
        match v["lazy_files"].as_u64() {
            Some(n) if n > 0 => format!("; {n} large file(s) are downloaded when something reads them"),
            _ => String::new(),
        }
    )
}

pub fn fsck_remote_text(v: &Value) -> String {
    let mut out = String::new();
    for f in v["findings"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "error   {}: {}\n        fix: {}\n",
            f["code"].as_str().unwrap_or(""),
            f["message"].as_str().unwrap_or(""),
            f["fix"].as_str().unwrap_or("")
        ));
    }
    let s = &v["stats"];
    out.push_str(&format!(
        "{}: {} error(s); {} ref(s), {} revision(s), {} tree(s), {} file(s), {} chunk(s) on {}\n",
        if v["ok"] == true { "fsck remote ok" } else { "fsck remote FAILED" },
        v["summary"]["errors"],
        s["refs"],
        s["revisions"],
        s["trees"],
        s["files"],
        s["chunks"],
        v["remote"]["url"].as_str().unwrap_or("")
    ));
    out
}
