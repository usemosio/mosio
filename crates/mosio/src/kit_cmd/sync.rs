//! The commands that look at a Kit's state or sync it with Mosio Cloud: `status`, `diff`, `log`, `push` and `restore`.
//! `status` and the plain `diff` (your edits against the copied or pulled base) are local and need no account; the
//! cloud parts connect only when they must, and without a login they say so (`E_KIT_LOGIN`).

use super::remote::{self, Cloud};
use super::text::{self, color, diff_text};
use super::{At, Out, Work, local};
use crate::login::IssuerArgs;
use crate::safefs::Root;
use anyhow::{Result, anyhow};
use mosio_tools::kit;
use serde_json::json;
use std::io::{BufRead, IsTerminal, Write};

pub(super) fn status(at: &At, w: &Work, issuer: &IssuerArgs, offline: bool) -> Result<Out> {
    let root = Root::open(&w.dir)?;
    let s = local::local_state(&root)?;
    let mut v = local::status_value(&s);
    match &s.lock {
        Some(lock) if lock.kit_id.is_some() && !offline => {
            v["cloud"] = match Cloud::connect_for("status", issuer.issuer.as_deref()).and_then(|c| remote::cloud_head(&c, lock)) {
                Ok(c) => c,
                Err(e) => json!({ "error": format!("{e:#}") }),
            };
        }
        Some(lock) if lock.kit_id.is_none() => v["cloud"] = json!({ "linked": false }),
        _ => {}
    }
    let text = text::status_text(&v, &s);
    Ok(Out { doc: v, text, json: at.json })
}

pub(super) fn diff(at: &At, w: &Work, issuer: &IssuerArgs, rev: Option<u64>, to: Option<u64>) -> Result<Out> {
    let root = Root::open(&w.dir)?;
    let lock = local::read_lock(&root)?;
    let cloud = || Cloud::connect_for("diff --rev", issuer.issuer.as_deref());
    let not_linked = || {
        anyhow!(
            "E_KIT_NOT_PULLED: this Kit is not linked to Mosio Cloud, so there are no cloud revisions to compare; `mosio kit push` creates it there"
        )
    };
    let id = || lock.as_ref().and_then(|l| l.kit_id.clone()).ok_or_else(not_linked);
    let base = || -> Result<String> {
        let l = lock.as_ref().ok_or_else(|| {
            anyhow!("E_KIT_NOT_PULLED: kit/kit.lock.json is missing, so there is no base to compare with; `mosio kit use NAME` or `mosio kit pull ID` first")
        })?;
        local::read_base(&root, l)?.ok_or_else(|| {
            anyhow!(
                "E_KIT_NO_BASE: {} is missing or was edited{}",
                local::BASE,
                match l.revision {
                    Some(r) => format!("; `mosio kit diff --rev {r}` compares with the cloud instead"),
                    None => String::new(),
                }
            )
        })
    };
    // the Kit's id is known before any login is looked for
    let fetch_rev = |r: u64| -> Result<String> {
        let id = id()?;
        remote::fetch_document(&cloud()?, &id, Some(r))
    };
    let working = || local::read_doc(&root)?.ok_or_else(|| anyhow!("E_KIT_NOT_FOUND: {} is missing", local::DOC));
    let (a_name, a) = match rev {
        Some(r) => (format!("r{r}"), fetch_rev(r)?),
        None => {
            let label = match lock.as_ref().and_then(|l| l.revision) {
                Some(r) => format!("r{r} (pulled)"),
                None => "base (as copied)".to_string(),
            };
            (label, base()?)
        }
    };
    let (b_name, b) = match to {
        Some(r) => (format!("r{r}"), fetch_rev(r)?),
        None => (local::DOC.to_string(), working()?),
    };
    let d = kit::diff(&local::parse(&a, &a_name)?, &local::parse(&b, &b_name)?);
    let mut text = format!("{a_name} -> {b_name}\n");
    if d.is_empty() {
        text.push_str("no changes\n");
    } else {
        text.push_str(&diff_text(&d, color()));
    }
    let doc = json!({ "ok": true, "from": a_name, "to": b_name, "summary": d.summary(), "diff": d });
    Ok(Out { doc, text, json: at.json })
}

/// `log` of the cloud Kit `id`.
pub(super) fn log(at: &At, issuer: &IssuerArgs, id: &str) -> Result<Out> {
    let cloud = Cloud::connect_for("log", issuer.issuer.as_deref())?;
    let v = cloud.get(&format!("{}/revisions", remote::kit_path(id)))?;
    let revs = v.get("revisions").cloned().unwrap_or_else(|| json!([]));
    let doc = json!({ "ok": true, "kit_id": id, "revisions": revs });
    let text = text::log_text(&doc);
    Ok(Out { doc, text, json: at.json })
}

/// `push`, and `restore` (`restore` is `Some(rev)`): validate, show the diff, decide, send. A Kit that is not linked to
/// the cloud yet is created there.
pub(super) fn push(at: &At, w: &Work, issuer: &IssuerArgs, reason: &str, yes: bool, restore: Option<u64>, force: bool) -> Result<Out> {
    let cloud = Cloud::connect_for(if restore.is_some() { "restore" } else { "push" }, issuer.issuer.as_deref())?;
    let decision = remote::gate(std::io::stdin().is_terminal(), std::io::stdout().is_terminal(), yes);
    let v = super::locked_work(w, |root| {
        let prepared = match restore {
            Some(rev) => remote::prepare_restore(root, &cloud, rev, force)?,
            None => remote::prepare_push(root)?,
        };
        let Some(p) = prepared else {
            return Ok(json!({ "ok": true, "saved": false, "unchanged": true, "message": match restore {
                Some(r) => format!("r{r} is already the document of this copy; nothing to restore"),
                None => "kit/kit.md is the pulled revision; nothing to push".to_string(),
            } }));
        };
        let apply = match decision {
            remote::Gate::Suggest => false,
            remote::Gate::Apply => true,
            remote::Gate::Ask => {
                // the question and the diff go to stderr, so stdout stays one document with --json
                let mut err = std::io::stderr();
                let question = match p.lock.revision {
                    Some(r) => {
                        writeln!(err, "{} r{r} -> r{}", p.name, r + 1)?;
                        format!("Save this as revision r{} of {} in Mosio Cloud?", r + 1, p.name)
                    }
                    None => {
                        writeln!(err, "{} (new Kit)", p.name)?;
                        format!("Create {} in Mosio Cloud as a new Kit?", p.name)
                    }
                };
                write!(err, "{}", diff_text(&p.diff, std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none()))?;
                write!(err, "{question} [y/N] ")?;
                err.flush()?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !remote::confirmed(&answer) {
                    return Ok(json!({ "ok": true, "saved": false, "cancelled": true, "message": "nothing was sent" }));
                }
                true
            }
        };
        remote::send(root, &cloud, &p, reason, apply)
    })?;
    let text = text::push_text(&v);
    Ok(Out { doc: v, text, json: at.json })
}
