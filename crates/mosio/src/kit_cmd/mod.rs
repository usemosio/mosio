//! `mosio kit`: Kits (`mosio.kit@1`, docs/KIT-FORMAT.md) are local first. Everything a person or an agent needs to make
//! and use a Kit works offline with no account: `init` (from scratch or a template), edit by hand, `check`, a library of
//! Kits in `~/.mosio/kits` (or any folder), `use` to pick one for a project (and `use --none` to stop), `apply`, `status`
//! and `diff` of local edits. A video uses a Kit only when it is picked: with none, scenes use the recipes' own defaults.
//! A render reads only what is in the project (the theme block in `shared/base.css` and the files under `assets/kit/`),
//! never the cloud.
//!
//! Mosio Cloud is sync and extras: `push`, `pull`, `diff --rev`, `log`, `restore` and `list --cloud` call `/v1/kits…`
//! with the credential of `mosio login` (or `MOSIO_API_KEY`) and answer `E_KIT_LOGIN` without one. They work on a
//! project, or on a library Kit with `--kit NAME` / `--dir DIR`. The cloud adds revision history and restore, team
//! approval, suggestions and auto-build; only a person at a terminal saves a revision (`push`, `restore`: diff and y/N
//! when stdin and stdout are both a TTY); anything else sends a suggestion that waits for approval in the dashboard.

mod fonts;
mod init;
mod library;
mod local;
#[cfg(test)]
mod local_tests;
mod remote;
mod sync;
#[cfg(test)]
mod tests;
mod text;
mod usekit;

use crate::login::IssuerArgs;
use anyhow::{Result, anyhow, bail};
use mosio_tools::kit;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(crate) use text::diff_text;

#[derive(clap::Args)]
pub struct KitArgs {
    #[command(subcommand)]
    pub cmd: KitCmd,
}

/// Where and how: the project and the output form.
#[derive(clap::Args, Clone)]
pub struct At {
    /// the project directory (default: the current directory)
    #[arg(long, short = 'p', value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// print the JSON document (default: a short report for a terminal)
    #[arg(long)]
    pub json: bool,
}

/// Which Kit a command works on when it is not the project's own copy.
#[derive(clap::Args, Clone, Default)]
pub struct Target {
    /// work on this Kit of the local library (~/.mosio/kits, or $MOSIO_KITS_DIR) instead of a project
    #[arg(long = "kit", value_name = "NAME", conflicts_with = "dir")]
    pub lib_kit: Option<String>,
    /// work on the Kit in this folder (DIR/kit/kit.md) instead of a project
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub enum KitCmd {
    /// Write a valid kit.md from scratch or from a template, into the local library. Offline, no account
    #[command(
        after_help = "Examples:\n  mosio kit init demo                      ~/.mosio/kits/demo/kit/kit.md from the plain template\n  mosio kit init Studio Biru --template bold\n  mosio kit init demo --from brand.md      start from a file you have\n  mosio kit init demo --dir ./brand        ./brand/kit/kit.md (pick it later by path)\n  mosio kit init --here                    this project's own kit/kit.md, then apply\n\nTemplates: plain (default), bold, soft, elegant."
    )]
    Init {
        /// the Kit's name (default: My Kit)
        name: Option<String>,
        /// plain (default), bold, soft or elegant
        #[arg(long, short = 't', value_name = "T", conflicts_with = "from")]
        template: Option<String>,
        /// start from this kit.md instead of a template
        #[arg(long, value_name = "FILE")]
        from: Option<PathBuf>,
        /// write DIR/kit/kit.md instead of into the library
        #[arg(long, value_name = "DIR", conflicts_with = "here")]
        dir: Option<PathBuf>,
        /// write the project's own kit/kit.md (needs mosio.json), then apply it
        #[arg(long)]
        here: bool,
        /// overwrite an existing kit.md
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        at: At,
    },
    /// The Kits in your local library (`--cloud`: the workspace's Kits in Mosio Cloud, needs login)
    List {
        /// list the Kits in Mosio Cloud instead (needs `mosio login`)
        #[arg(long)]
        cloud: bool,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// Print the path of a library Kit's kit.md, to edit it by hand
    Path {
        /// the library name
        name: String,
        #[command(flatten)]
        at: At,
    },
    /// Read and validate a kit.md: a library name, a file, a folder, or (default) the project's kit/kit.md; exit 1 when
    /// it has problems. Offline
    Check {
        /// a library Kit name, a kit.md file, or a folder with kit/kit.md
        what: Option<String>,
        #[command(flatten)]
        at: At,
    },
    /// This project uses a Kit: copy a library Kit (or a path) into it, then apply. `--none` stops using one. Offline
    #[command(
        after_help = "Examples:\n  mosio kit use demo                 copy ~/.mosio/kits/demo into this project and apply its theme\n  mosio kit use ./brand -p ./video   a Kit in any folder, for another project\n  mosio kit use                      refresh from the Kit this project was copied from\n  mosio kit use --none               stop using a Kit: scenes use the recipes' own defaults\n\nA video uses a Kit only when you pick one here (or an agent does); none is applied silently."
    )]
    Use {
        /// the library name, or the path of a kit.md or a Kit folder (default: the one this project was copied from)
        what: Option<String>,
        /// stop using a Kit: remove the theme block, kit/ and assets/kit/
        #[arg(long, conflicts_with = "what")]
        none: bool,
        /// overwrite edits in kit/kit.md that are not saved in a Kit
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        at: At,
    },
    /// The same as `use --none`: the project stops using a Kit. Offline
    Drop {
        /// drop edits in kit/kit.md that are not saved in a Kit
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        at: At,
    },
    /// Write the theme block of kit/kit.md into shared/base.css and declare it in mosio.json. Idempotent; fonts are
    /// fetched when online
    Apply {
        #[command(flatten)]
        at: At,
    },
    /// Copy a Kit revision from Mosio Cloud into a project (or a library Kit): kit/kit.md, its files, the lock, then apply
    #[command(
        after_help = "Examples:\n  mosio kit pull brd_1a2b            a Kit from Mosio Cloud (`mosio kit list --cloud`), newest revision\n  mosio kit pull default             the Kit your workspace suggests\n  mosio kit pull brd_1a2b --kit demo into the library Kit `demo` instead of a project\n  mosio kit pull                     the Kit this copy is already linked to\n  mosio kit pull --merge             keep your unpushed edits and merge them onto the newest revision\n\nNeeds `mosio login`. Nothing is pulled unless you name a Kit or the copy is already linked."
    )]
    Pull {
        /// the cloud Kit id, or `default` (the workspace's suggested Kit); default: the one the lock is linked to
        kit: Option<String>,
        /// the revision (default: the newest)
        #[arg(long, value_name = "N")]
        rev: Option<u64>,
        /// overwrite edits in kit/kit.md that were never pushed
        #[arg(long, conflicts_with = "merge")]
        force: bool,
        /// merge edits in kit/kit.md onto the pulled revision, section by section
        #[arg(long)]
        merge: bool,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// Whether kit/kit.md has edits since it was copied or pulled (and which sections), and, when linked to Mosio Cloud
    /// and logged in, whether the cloud has newer revisions
    Status {
        /// do not ask the cloud
        #[arg(long)]
        offline: bool,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// What changed, by front matter key and by section: your edits against the base (offline), or cloud revisions
    #[command(
        after_help = "Examples:\n  mosio kit diff                  your edits since the copy or pull (offline)\n  mosio kit diff --rev 3          cloud revision 3 against your kit/kit.md\n  mosio kit diff --rev 3 --to 5   revision 3 against revision 5\n  mosio kit diff --to 5           the pulled revision against revision 5"
    )]
    Diff {
        /// compare from this cloud revision (default: the pulled one)
        #[arg(long, value_name = "A")]
        rev: Option<u64>,
        /// compare to this cloud revision (default: kit/kit.md)
        #[arg(long, value_name = "B")]
        to: Option<u64>,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// The Kit's revisions in Mosio Cloud: number, when, who, how, why and what changed (`--kit` takes a cloud Kit id
    /// or a library name; default: the Kit this project is linked to)
    Log {
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// Send kit/kit.md to Mosio Cloud: a new revision, or a new Kit when it is not linked yet. At a terminal you see
    /// the diff and confirm; from an agent or a script it becomes a suggestion that a person approves in the dashboard
    Push {
        /// why (shown in the history)
        #[arg(long, short = 'm', value_name = "REASON", default_value = "")]
        message: String,
        /// do not ask (only at a terminal; elsewhere the push is still a suggestion)
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// Make an older cloud revision the newest again (a new revision with its document), confirmed like push
    Restore {
        /// the revision to restore
        rev: u64,
        /// why (default: "Restore rN")
        #[arg(long, short = 'm', value_name = "REASON")]
        message: Option<String>,
        /// do not ask (only at a terminal)
        #[arg(long)]
        yes: bool,
        /// drop edits in kit/kit.md that were never pushed
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
    /// Copy a Kit under a new name: a person does this in the dashboard; this prints where
    Duplicate {
        /// the new Kit's name
        name: String,
        /// the revision to copy (default: the newest)
        #[arg(long, value_name = "N")]
        rev: Option<u64>,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
}

/// What a `kit` command produced: the JSON document, the text for a terminal, and which one to print.
pub struct Out {
    pub doc: Value,
    pub text: String,
    pub json: bool,
}

/// The folder a command works in: a project, or a library Kit folder (laid out like a project's Kit part).
pub(crate) struct Work {
    pub dir: PathBuf,
    /// a library Kit or a `--dir` Kit, not a project: no `mosio.json`, no theme to write
    pub library: bool,
}

fn now() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    crate::studio_host::proto::focus::iso8601_ms(ms)
}

/// The library directory, or why there is none (only an error where it is needed).
fn libdir(lib: &Result<PathBuf>) -> Result<&Path> {
    lib.as_deref().map_err(|e| anyhow!("{e:#}"))
}

/// The folder `--kit NAME`, `--dir DIR` or `--project DIR` names. `create` is for the commands that may make it.
fn work(at: &At, t: &Target, lib: &Result<PathBuf>, create: bool) -> Result<Work> {
    let (dir, what) = match (&t.dir, &t.lib_kit) {
        (Some(d), _) => (d.clone(), d.display().to_string()),
        (None, Some(k)) => (library::kit_dir(libdir(lib)?, k)?, k.clone()),
        (None, None) => return Ok(Work { dir: local::project_dir(at.project.as_deref())?, library: false }),
    };
    if !create && !dir.is_dir() {
        bail!("E_KIT_NOT_FOUND: no Kit {what:?} ({} is not a folder); `mosio kit list` shows the library", dir.display());
    }
    Ok(Work { dir, library: true })
}

/// A mutation under the project lock.
fn locked<T>(dir: &Path, f: impl FnOnce(&crate::safefs::Root) -> Result<T>) -> Result<T> {
    crate::revision::guarded(dir, &crate::revision::Base::default(), |_| f(&crate::safefs::Root::open(dir)?))
}

/// [`locked`] for a project; a library Kit folder is not a project and has no lock to take.
fn locked_work<T>(w: &Work, f: impl FnOnce(&crate::safefs::Root) -> Result<T>) -> Result<T> {
    if w.library { f(&crate::safefs::Root::open(&w.dir)?) } else { locked(&w.dir, f) }
}

fn lock_in(w: &Work) -> Option<local::Lock> {
    crate::safefs::Root::open(&w.dir).ok().and_then(|r| local::read_lock(&r).ok().flatten())
}

pub fn run(a: &KitArgs) -> Result<Out> {
    run_in(a, &library::dir())
}

fn run_in(a: &KitArgs, lib: &Result<PathBuf>) -> Result<Out> {
    match &a.cmd {
        KitCmd::Init { name, template, from, dir, here, force, at } => {
            let dest = if *here {
                init::Dest::Here(local::project_dir(at.project.as_deref())?)
            } else if let Some(d) = dir {
                init::Dest::Dir(d.clone())
            } else {
                init::Dest::Library
            };
            let lp = if dest == init::Dest::Library { libdir(lib)? } else { Path::new("") };
            let o = init::Opts {
                name: name.as_deref(),
                template: template.as_deref(),
                from: from.as_deref(),
                force: *force,
                fetch_fonts: true,
            };
            let v = match &dest {
                init::Dest::Here(d) => locked(d, |_| init::init(lp, &o, &dest, &now()))?,
                _ => init::init(lp, &o, &dest, &now())?,
            };
            let text = text::init_text(&v);
            Ok(Out { doc: v, text, json: at.json })
        }
        KitCmd::List { cloud: true, at, issuer } => {
            let cloud = remote::Cloud::connect_for("list --cloud", issuer.issuer.as_deref())?;
            let v = cloud.get("/v1/kits")?;
            let doc = json!({ "ok": true, "kits": v.get("kits").cloned().unwrap_or_else(|| json!([])) });
            let text = text::cloud_list_text(&doc);
            Ok(Out { doc, text, json: at.json })
        }
        KitCmd::List { cloud: false, at, .. } => {
            let lp = libdir(lib)?;
            let doc = library::list_json(lp, &library::list(lp)?);
            let text = text::library_list_text(&doc);
            Ok(Out { doc, text, json: at.json })
        }
        KitCmd::Path { name, at } => {
            let found = library::resolve(libdir(lib)?, name)?;
            let path = found.doc.display().to_string();
            Ok(Out { doc: json!({ "ok": true, "path": path, "slug": found.slug }), text: format!("{path}\n"), json: at.json })
        }
        KitCmd::Check { what, at } => check(what.as_deref(), at, lib),
        KitCmd::Use { none: true, force, at, .. } => drop_kit(at, *force),
        KitCmd::Drop { force, at } => drop_kit(at, *force),
        KitCmd::Use { what, force, at, .. } => {
            let dir = local::project_dir(at.project.as_deref())?;
            let found = match what {
                Some(w) => library::resolve(libdir(lib)?, w)?,
                None => {
                    let src = lock_in(&Work { dir: dir.clone(), library: false }).and_then(|l| l.source).ok_or_else(|| {
                        anyhow!("E_KIT_NONE_NAMED: name a Kit to use: `mosio kit use NAME` (`mosio kit list` shows your Kits) or a path; `mosio kit use --none` stops using one")
                    })?;
                    library::resolve(libdir(lib)?, &src.path)?
                }
            };
            let v = locked(&dir, |root| usekit::use_in(root, &found, *force, &now(), true))?;
            let text = text::use_text(&v);
            Ok(Out { doc: v, text, json: at.json })
        }
        KitCmd::Apply { at } => {
            let dir = local::project_dir(at.project.as_deref())?;
            // while online, a font Mosio does not bundle is brought into assets/kit/fonts first; offline it stays an import
            let (v, fonts) = locked(&dir, |r| usekit::apply_with_fonts(r, true))?;
            let mut v = v.ok_or_else(|| anyhow!("E_KIT_NO_COLORS: kit/kit.md has no colors.primary, so there is no theme to write"))?;
            v["fonts"] = fonts.to_json();
            let text = text::apply_text(&v);
            Ok(Out { doc: v, text, json: at.json })
        }
        KitCmd::Pull { kit, rev, force, merge, target, at, issuer } => {
            let w = work(at, target, lib, true)?;
            // nothing is pulled implicitly: a Kit is named, or the copy is already linked (checked before any login)
            remote::pull_id(kit.as_deref(), lock_in(&w).as_ref())?;
            let cloud = remote::Cloud::connect_for("pull", issuer.issuer.as_deref())?;
            if w.library {
                std::fs::create_dir_all(&w.dir).map_err(|e| anyhow!("E_KIT_LIBRARY: cannot create {}: {e}", w.dir.display()))?;
            }
            let o = remote::PullOpts { kit: kit.clone(), rev: *rev, force: *force, merge: *merge };
            let v = locked_work(&w, |root| remote::pull_in(&w.dir, root, &cloud, &o, &now()))?;
            let text = text::pull_text(&v);
            Ok(Out { doc: v, text, json: at.json })
        }
        KitCmd::Status { offline, target, at, issuer } => sync::status(at, &work(at, target, lib, false)?, issuer, *offline),
        KitCmd::Diff { rev, to, target, at, issuer } => sync::diff(at, &work(at, target, lib, false)?, issuer, *rev, *to),
        KitCmd::Log { target, at, issuer } => {
            // `--kit` is a library name, or (as it always was) a cloud Kit id
            let id = match target.lib_kit.as_deref().filter(|k| remote::is_cloud_id(k)) {
                Some(id) => id.to_string(),
                None => lock_in(&work(at, target, lib, false)?).and_then(|l| l.kit_id).ok_or_else(|| {
                    anyhow!("E_KIT_NONE_NAMED: this Kit is not linked to Mosio Cloud; name one with `mosio kit log --kit <id>` (`mosio kit list --cloud`)")
                })?,
            };
            sync::log(at, issuer, &id)
        }
        KitCmd::Push { message, yes, target, at, issuer } => {
            sync::push(at, &work(at, target, lib, false)?, issuer, message, *yes, None, false)
        }
        KitCmd::Restore { rev, message, yes, force, target, at, issuer } => {
            let reason = message.clone().unwrap_or_else(|| format!("Restore r{rev}"));
            sync::push(at, &work(at, target, lib, false)?, issuer, &reason, *yes, Some(*rev), *force)
        }
        KitCmd::Duplicate { name, rev, target, at, issuer } => {
            let iss = crate::login::pick_issuer(issuer.issuer.as_deref())?;
            let origin = crate::login::cloud_origin(&iss);
            let id = work(at, target, lib, false).ok().and_then(|w| lock_in(&w)).and_then(|l| l.kit_id);
            let url = id.map_or_else(|| format!("{origin}/kit"), |i| format!("{origin}/kit/{}", crate::login::percent_encode(&i)));
            let rev = rev.map(|r| format!(" (revision {r})")).unwrap_or_default();
            bail!(
                "E_KIT_DASHBOARD_ONLY: duplicating a Kit is a person's action in the dashboard; open {url} and choose Duplicate{rev}, name it {name:?}, then `mosio kit pull <new id>`"
            )
        }
    }
}

fn drop_kit(at: &At, force: bool) -> Result<Out> {
    let dir = local::project_dir(at.project.as_deref())?;
    let v = locked(&dir, |root| usekit::drop_in(root, force))?;
    let text = text::drop_text(&v);
    Ok(Out { doc: v, text, json: at.json })
}

fn check(what: Option<&str>, at: &At, lib: &Result<PathBuf>) -> Result<Out> {
    let path = match what {
        Some(w) => library::resolve(libdir(lib)?, w)?.doc,
        None => at.project.clone().unwrap_or_else(|| PathBuf::from(".")).join(local::DOC),
    };
    let text = library::read_doc_file(&path)?;
    let (doc, issues) = local::check_text(&text);
    let ok = issues.is_empty();
    let core = doc.as_ref().map(kit::KitDoc::core);
    let sections: Vec<Value> = doc
        .iter()
        .flat_map(|d| d.sections.iter())
        .filter(|s| s.key != kit::PREAMBLE)
        .map(|s| json!({ "key": s.key, "heading": s.heading }))
        .collect();
    let v = json!({
        "ok": ok,
        "file": path.display().to_string(),
        "format": kit::FORMAT,
        "name": core.as_ref().map(|c| c.name.clone()),
        "theme": core.as_ref().is_some_and(|c| local::with_derived_background(c).brand().is_some()),
        "sections": sections,
        "issues": issues,
    });
    let mut text = if ok {
        format!(
            "{}: ok, {} ({} section(s){})\n",
            path.display(),
            core.as_ref().map(|c| c.name.as_str()).unwrap_or(""),
            sections.len(),
            if v["theme"] == true { ", has a theme" } else { ", no theme: add colors.primary" }
        )
    } else {
        format!("{}: {} problem(s)\n", path.display(), issues.len())
    };
    for i in &issues {
        text.push_str(&format!("  {}  {}  {}\n", i.path, i.code, i.message));
    }
    Ok(Out { doc: v, text, json: at.json })
}
