use super::*;

#[test]
fn edited_skill_copies_are_kept_not_overwritten() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("kit/skills").join(SKILL);
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("SKILL.md"), "v1").unwrap();
    let dest = t.path().join("home/.claude/skills").join(SKILL);
    skill_install(&src, &dest, false, true, false).unwrap();
    // the user edits their copy and adds a file; the kit changes
    fs::write(dest.join("SKILL.md"), "my edit").unwrap();
    fs::write(dest.join("mine.md"), "notes").unwrap();
    fs::write(src.join("SKILL.md"), "v2").unwrap();
    let (ch, note) = skill_install(&src, &dest, false, true, false).unwrap();
    assert_eq!(ch, Change::Unchanged);
    assert!(note.unwrap().contains("local edits"));
    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "my edit");
    // uninstall refuses too
    assert_eq!(skill_uninstall(Some(&src), &dest, true, false).unwrap().0, Change::Unchanged);
    assert!(dest.join("mine.md").is_file());
    // --force replaces it and keeps the old copy
    assert_eq!(skill_install(&src, &dest, false, true, true).unwrap().0, Change::Updated);
    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "v2");
    let bak = dest.with_file_name(format!("{SKILL}.mosio-bak"));
    assert_eq!(fs::read_to_string(bak.join("mine.md")).unwrap(), "notes");
    assert!(fs::read_dir(dest.parent().unwrap()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains(".tmp-")));
    // an edited copy: force uninstall moves it aside
    fs::write(dest.join("SKILL.md"), "edited again").unwrap();
    assert_eq!(skill_uninstall(Some(&src), &dest, true, true).unwrap().0, Change::Removed);
    assert!(!dest.exists() && dest.with_file_name(format!("{SKILL}.mosio-bak.2")).is_dir());
}

fn kit_with(root: &Path) -> PathBuf {
    let kit = root.join("kit");
    fs::create_dir_all(kit.join("skills").join(SKILL)).unwrap();
    fs::write(kit.join("skills").join(SKILL).join("SKILL.md"), "---\nname: mosio-engine\n---\n").unwrap();
    kit
}

fn skill_actions(acts: &[Value]) -> Vec<(String, String)> {
    acts.iter()
        .filter(|a| a["kind"] == "skill")
        .map(|a| {
            let p = a["path"].as_str().unwrap();
            (Path::new(p).file_name().unwrap().to_string_lossy().into_owned(), a["action"].as_str().unwrap().to_string())
        })
        .collect()
}

/// The skill folded into `mosio-engine`; older installs may still hold a marked copy of it.
const OLD_RECIPES_SKILL: &str = "mosio-recipes";

#[test]
fn a_marked_recipes_skill_from_an_earlier_install_is_removed_on_reinstall() {
    let t = tempfile::tempdir().unwrap();
    let (home, proj) = (t.path().join("home"), t.path().join("proj"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj).unwrap();
    let kit = kit_with(t.path());
    let old = kit.join("skills").join(OLD_RECIPES_SKILL);
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("SKILL.md"), "---\nname: mosio-recipes\n---\n").unwrap();
    let s = spec();
    let mk = |apply: bool| Plan { kit: Some(&kit), skill: true, ..plan(&home, &proj, &s, vec![Client::Claude], Scope::User, apply) };
    let skills = home.join(".claude/skills");
    let pair = |a: &str, b: &str| vec![(SKILL.to_string(), a.to_string()), (OLD_RECIPES_SKILL.to_string(), b.to_string())];

    // an older kit shipped it: both installed with markers
    assert_eq!(skill_actions(&install(&mk(true)).unwrap()), pair("create", "create"));
    assert!(skills.join(OLD_RECIPES_SKILL).join(MARKER).is_file());
    // the kit no longer ships it: a dry run plans the removal, the re-install removes the marked copy
    fs::remove_dir_all(&old).unwrap();
    let got = skill_actions(&install(&mk(false)).unwrap());
    assert!(got.contains(&(OLD_RECIPES_SKILL.to_string(), "remove".to_string())), "{got:?}");
    assert!(skills.join(OLD_RECIPES_SKILL).is_dir());
    assert_eq!(skill_actions(&install(&mk(true)).unwrap()), pair("unchanged", "remove"));
    assert!(!skills.join(OLD_RECIPES_SKILL).exists() && skills.join(SKILL).is_dir());
    // a folder of that name the user made themselves (no marker) is never touched
    fs::create_dir_all(skills.join(OLD_RECIPES_SKILL)).unwrap();
    fs::write(skills.join(OLD_RECIPES_SKILL).join("SKILL.md"), "mine").unwrap();
    install(&mk(true)).unwrap();
    assert_eq!(fs::read_to_string(skills.join(OLD_RECIPES_SKILL).join("SKILL.md")).unwrap(), "mine");
    // uninstall removes the engine skill; a second one finds nothing
    assert!(skill_actions(&uninstall(&mk(true)).unwrap()).contains(&(SKILL.to_string(), "remove".to_string())));
    assert!(skill_actions(&uninstall(&mk(true)).unwrap()).contains(&(SKILL.to_string(), "absent".to_string())));
    assert!(fs::read_dir(&skills).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains(".tmp-")));
    // --no-skill manages none
    let none = Plan { skill: false, ..mk(true) };
    assert!(skill_actions(&install(&none).unwrap()).is_empty());
}

#[test]
fn every_shipped_skill_is_installed_and_one_dropped_from_the_kit_is_removed_only_if_ours() {
    let t = tempfile::tempdir().unwrap();
    let (home, proj) = (t.path().join("home"), t.path().join("proj"));
    fs::create_dir_all(&home).unwrap();
    let kit = kit_with(t.path());
    for n in ["mosio-media", "mosio-3d"] {
        fs::create_dir_all(kit.join("skills").join(n)).unwrap();
        fs::write(kit.join("skills").join(n).join("SKILL.md"), format!("---\nname: {n}\n---\n")).unwrap();
    }
    // not skills: no SKILL.md, a foreign name, a backup name
    fs::create_dir_all(kit.join("skills/mosio-empty")).unwrap();
    fs::create_dir_all(kit.join("skills/other")).unwrap();
    fs::write(kit.join("skills/other/SKILL.md"), "x").unwrap();
    // a folder whose frontmatter names another skill is listed but skipped with a warning
    fs::create_dir_all(kit.join("skills/mosio-style")).unwrap();
    fs::write(kit.join("skills/mosio-style/SKILL.md"), "---\nname: mosio-styles\n---\n").unwrap();
    fs::create_dir_all(kit.join("skills/mosio-old.mosio-bak")).unwrap();
    fs::write(kit.join("skills/mosio-old.mosio-bak/SKILL.md"), "x").unwrap();
    assert_eq!(kit_skills(&kit), ["mosio-engine", "mosio-3d", "mosio-media", "mosio-style"]);
    let s = spec();
    let mk = |skill: bool| Plan { kit: Some(&kit), skill, ..plan(&home, &proj, &s, vec![Client::Claude], Scope::User, true) };
    let dir = home.join(".claude/skills");
    let all = |a: &str| kit_skills(&kit).into_iter().map(|n| (n, a.to_string())).collect::<Vec<_>>();
    let first = install(&Plan { apply: false, ..mk(true) }).unwrap();
    let style = first.iter().find(|a| a["path"].as_str().unwrap().ends_with("mosio-style")).unwrap();
    assert_eq!(style["action"], "unchanged");
    assert!(style["note"].as_str().unwrap().contains("\"mosio-styles\""), "{style}");
    fs::write(kit.join("skills/mosio-style/SKILL.md"), "---\nname: mosio-style\n---\n").unwrap();

    // --no-skill installs none
    assert!(skill_actions(&install(&mk(false)).unwrap()).is_empty());
    assert!(!dir.exists());
    // install all, each with its own marker; a re-run changes nothing
    assert_eq!(skill_actions(&install(&mk(true)).unwrap()), all("create"));
    let m: Value = serde_json::from_str(&fs::read_to_string(dir.join("mosio-media").join(MARKER)).unwrap()).unwrap();
    assert_eq!((m["name"].as_str(), m["version"].as_str()), (Some("mosio-media"), Some(mosio_telemetry::release_version!())));
    assert!(m["digest"].is_string());
    assert_eq!(skill_actions(&install(&mk(true)).unwrap()), all("unchanged"));

    // the user edits mosio-media; the kit drops mosio-media and mosio-3d; a user's own mosio-mine is never ours
    fs::write(dir.join("mosio-media/SKILL.md"), "my notes").unwrap();
    fs::create_dir_all(dir.join("mosio-mine")).unwrap();
    fs::write(dir.join("mosio-mine/SKILL.md"), "mine").unwrap();
    fs::remove_dir_all(kit.join("skills/mosio-media")).unwrap();
    fs::remove_dir_all(kit.join("skills/mosio-3d")).unwrap();
    let acts = install(&mk(true)).unwrap();
    let got = skill_actions(&acts);
    assert!(got.contains(&("mosio-3d".into(), "remove".into())), "{got:?}");
    assert!(got.contains(&("mosio-media".into(), "unchanged".into())), "edited copy is kept: {got:?}");
    let note = acts.iter().find(|a| a["path"].as_str().unwrap().ends_with("mosio-media")).unwrap()["note"].as_str().unwrap();
    assert!(note.contains("local edits"), "{note}");
    assert!(!got.iter().any(|(n, _)| n == "mosio-mine"), "{got:?}");
    assert!(!dir.join("mosio-3d").exists());
    assert_eq!(fs::read_to_string(dir.join("mosio-media/SKILL.md")).unwrap(), "my notes");

    // uninstall removes every unedited skill it installed, keeps the edited one and the user's own
    let got = skill_actions(&uninstall(&mk(true)).unwrap());
    assert!(got.contains(&("mosio-engine".into(), "remove".into())));
    assert!(got.contains(&("mosio-media".into(), "unchanged".into())), "{got:?}");
    let mut left: Vec<String> =
        fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != SKILLS_LOCK).collect();
    left.sort();
    assert_eq!(left, ["mosio-media", "mosio-mine"]);
    // --force moves the edited copy aside; --no-skill touches no skill at all
    assert!(skill_actions(&uninstall(&mk(false)).unwrap()).is_empty());
    let force = Plan { force: true, ..mk(true) };
    assert!(skill_actions(&uninstall(&force).unwrap()).contains(&("mosio-media".into(), "remove".into())));
    assert!(dir.join("mosio-media.mosio-bak").is_dir() && dir.join("mosio-mine").is_dir());
}

fn files_of(dir: &Path, files: &[(&str, &[u8])]) -> Vec<(String, PathBuf)> {
    for (rel, bytes) in files {
        fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        fs::write(dir.join(rel), bytes).unwrap();
    }
    skill_files(dir).unwrap()
}

#[test]
fn the_digest_is_length_prefixed_and_covers_nested_marker_names() {
    let t = tempfile::tempdir().unwrap();
    // one file holding the old separators versus two files: the same bytes under the old framing
    let one = files_of(&t.path().join("one"), &[("a", b"x\0b\0y")]);
    let two = files_of(&t.path().join("two"), &[("a", b"x"), ("b", b"y")]);
    assert_eq!(legacy_skill_digest(&one).unwrap(), legacy_skill_digest(&two).unwrap(), "the old framing collides");
    assert_ne!(skill_digest(&one).unwrap(), skill_digest(&two).unwrap());
    // only the top-level marker is left out; a nested file of that name is content
    let d = t.path().join("kit/skills/mosio-engine");
    let before = skill_digest(&files_of(&d, &[("SKILL.md", b"x")])).unwrap();
    fs::write(d.join(MARKER), "{}").unwrap();
    assert_eq!(skill_digest(&skill_files(&d).unwrap()).unwrap(), before);
    let nested = files_of(&d, &[(&format!("references/{MARKER}"), b"n")]);
    assert!(nested.iter().any(|(r, _)| r == &format!("references/{MARKER}")));
    assert_ne!(skill_digest(&nested).unwrap(), before);
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn only_a_marker_mosio_wrote_for_that_folder_makes_a_skill_ours() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("kit/skills").join(SKILL);
    fs::create_dir_all(src.join("references")).unwrap();
    fs::write(src.join("SKILL.md"), "---\nname: mosio-engine\n---\n").unwrap();
    let skills = t.path().join("home/.claude/skills");
    let dest = skills.join(SKILL);

    // a forged `{}` marker and one from another tool are not ours: left alone with a warning, even with --force
    for forged in ["{}", r#"{"installed_by":"someone else","digest":"00"}"#, r#"{"installed_by":"mosio mcp install"}"#] {
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("SKILL.md"), "mine").unwrap();
        fs::write(dest.join(MARKER), forged).unwrap();
        for (ch, note) in [skill_install(&src, &dest, false, true, true).unwrap(), skill_uninstall(Some(&src), &dest, true, true).unwrap()]
        {
            assert_eq!(ch, Change::Unchanged, "{forged}");
            assert!(note.unwrap().starts_with("warning:"), "{forged}");
        }
        assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "mine");
        assert!(installed_skills(&skills, None).is_empty());
        fs::remove_dir_all(&dest).unwrap();
    }
    assert_eq!(fs::read_dir(&skills).unwrap().count(), 0, "nothing moved aside");

    // a real copy saved under another name keeps a marker naming mosio-engine: not ours there
    skill_install(&src, &dest, false, true, false).unwrap();
    let copy = skills.join("mosio-copy");
    fs::create_dir_all(&copy).unwrap();
    for f in ["SKILL.md", MARKER] {
        fs::copy(dest.join(f), copy.join(f)).unwrap();
    }
    assert_eq!(installed_skills(&skills, None), [SKILL]);
    assert_eq!(skill_uninstall(None, &copy, true, true).unwrap().0, Change::Unchanged);
    assert!(copy.join("SKILL.md").is_file());

    // a marker from before 1.0.0 (no name, old digest) is ours and unedited, so it is updated in place
    let files = skill_files(&dest).unwrap();
    let legacy = json!({ "installed_by": INSTALLED_BY, "version": "0.9.0", "digest": legacy_skill_digest(&files).unwrap() });
    fs::write(dest.join(MARKER), legacy.to_string()).unwrap();
    let (ch, note) = skill_install(&src, &dest, false, true, false).unwrap();
    assert_eq!((ch, note), (Change::Updated, None));
    assert_eq!(marker_of(&dest).unwrap()["name"], SKILL);

    // a link out of the skills dir to a real install is never removed as "no longer shipped"
    let elsewhere = t.path().join("elsewhere/mosio-evil");
    fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    fs::rename(&dest, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, skills.join("mosio-evil")).unwrap();
    assert!(!installed_skills(&skills, Some(&t.path().join("kit"))).contains(&"mosio-evil".to_string()));
    assert_eq!(skill_uninstall(None, &skills.join("mosio-evil"), true, true).unwrap().0, Change::Unchanged);
    assert!(elsewhere.join(MARKER).is_file());
}

#[test]
fn hostile_names_are_not_skills() {
    for bad in ["mosio-", "mosio-A", "mosio-a.b", "mosio-engine.mosio-bak", ".mosio-engine.tmp-1", "mosio-\u{e9}", "other", "mosio_x"] {
        assert!(!is_skill_name(bad), "{bad}");
    }
    assert!(is_skill_name("mosio-3d") && is_skill_name("mosio-review"));
}

#[test]
fn a_second_install_waits_for_the_lock_then_fails_with_a_code() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("skills");
    let held = lock_skills_dir(&dir, std::time::Duration::ZERO).unwrap();
    let e = lock_skills_dir(&dir, std::time::Duration::from_millis(300)).unwrap_err().to_string();
    assert!(e.starts_with("E_MCP_SKILL_LOCKED"), "{e}");
    // released by the other run in time: the waiter gets it
    let waiter = std::thread::spawn({
        let dir = dir.clone();
        move || lock_skills_dir(&dir, std::time::Duration::from_secs(10)).map(|_| ())
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(held);
    waiter.join().unwrap().unwrap();
    // the lock file is not a skill
    assert!(kit_skills(t.path()).is_empty() && installed_skills(&dir, None).is_empty());
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn a_failed_update_leaves_the_previous_copy_in_place() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("kit/skills").join(SKILL);
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("SKILL.md"), "v1").unwrap();
    let dest = t.path().join("skills").join(SKILL);
    skill_install(&src, &dest, false, true, false).unwrap();
    // an unreadable source file makes the update fail
    fs::write(src.join("SKILL.md"), "v2").unwrap();
    fs::write(src.join("locked.md"), "x").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(src.join("locked.md"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(src.join("locked.md")).is_ok() {
        return; // running as root: permissions do not stop the read
    }
    assert!(skill_install(&src, &dest, false, true, false).is_err());
    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "v1");
    let left: Vec<_> = fs::read_dir(dest.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, [SKILL]);
}

#[test]
fn a_config_changed_during_the_update_is_not_lost() {
    let t = tempfile::tempdir().unwrap();
    let f = t.path().join("mcp.json");
    fs::write(&f, r#"{"mcpServers":{"a":{"command":"x"}}}"#).unwrap();
    let calls = std::cell::Cell::new(0);
    // another writer (the client) saves between our read and our write, once
    let compute = |e: Option<&str>| -> Result<(Option<String>, Change)> {
        if calls.replace(calls.get() + 1) == 0 {
            fs::write(&f, r#"{"mcpServers":{"a":{"command":"x"},"b":{"command":"y"}}}"#).unwrap();
        }
        let (t, c) = json_install(e, &spec(), "f")?;
        Ok((Some(t), c))
    };
    let (ch, _) = apply_config(&f, true, 0o600, &compute).unwrap();
    assert_eq!(ch, Change::Added);
    let v: Value = serde_json::from_str(&fs::read_to_string(&f).unwrap()).unwrap();
    assert!(v["mcpServers"]["b"].is_object() && v["mcpServers"]["mosio"].is_object(), "the other writer's entry survives: {v}");
    assert_eq!(calls.get(), 2, "recomputed from the new content");
    // a file that never settles aborts with a message instead of overwriting
    let n = std::cell::Cell::new(0);
    let churn = |e: Option<&str>| -> Result<(Option<String>, Change)> {
        n.set(n.get() + 1);
        fs::write(&f, format!(r#"{{"mcpServers":{{}},"n":{}}}"#, n.get())).unwrap();
        let (t, _) = json_install(e, &ServerSpec { command: format!("/c{}", n.get()), ..spec() }, "f")?;
        Ok((Some(t), Change::Updated))
    };
    let e = apply_config(&f, true, 0o600, &churn).unwrap_err().to_string();
    assert!(e.contains("E_MCP_CONFLICT"), "{e}");
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn dangling_links_are_refused_and_new_files_get_the_scope_mode() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(t.path().join("nowhere"), t.path().join("c.json")).unwrap();
    assert!(real_target(&t.path().join("c.json")).is_err());
    let spec = spec();
    let (home, proj) = (t.path().join("h"), t.path().join("p"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj).unwrap();
    install(&plan(&home, &proj, &spec, vec![Client::Cursor], Scope::Project, true)).unwrap();
    install(&plan(&home, &proj, &spec, vec![Client::Cursor], Scope::User, true)).unwrap();
    let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(proj.join(".cursor/mcp.json")), 0o644);
    assert_eq!(mode(home.join(".cursor/mcp.json")), 0o600);
}

#[test]
fn the_entry_names_the_project_at_project_scope() {
    let exe = Path::new("/opt/mosio/bin/mosio");
    let user = server_spec(exe, Scope::User, Path::new("/work/p"), true);
    assert_eq!(user.args, ["mcp", "--allow-new"]);
    let proj = server_spec(exe, Scope::Project, Path::new("/work/p"), true);
    assert_eq!(proj.args, ["mcp", "--project", "/work/p", "--allow-new"]);
    assert_eq!(server_spec(exe, Scope::Project, Path::new("/work/p"), false).args, ["mcp", "--project", "/work/p"]);
}

#[test]
fn codex_and_antigravity_get_the_skills_in_the_shared_agents_directory() {
    let t = tempfile::tempdir().unwrap();
    let (home, proj) = (t.path().join("home"), t.path().join("proj"));
    fs::create_dir_all(&home).unwrap();
    let kit = kit_with(t.path());
    let s = spec();
    let mk = |clients: Vec<Client>| Plan { kit: Some(&kit), skill: true, ..plan(&home, &proj, &s, clients, Scope::User, true) };
    let (claude, agents) = (home.join(".claude/skills").join(SKILL), home.join(".agents/skills").join(SKILL));
    // Cursor reads Claude Code's directory: nothing in the shared one
    install(&mk(vec![Client::Claude, Client::Cursor])).unwrap();
    assert!(claude.join("SKILL.md").is_file() && !agents.exists());
    // Codex alone: only the shared directory, reported as "agents"
    let acts = install(&mk(vec![Client::Codex])).unwrap();
    assert!(agents.join(MARKER).is_file());
    assert!(acts.iter().any(|a| a["kind"] == "skill" && a["client"] == "agents" && a["action"] == "create"), "{acts:?}");
    assert_eq!(skill_actions(&install(&mk(vec![Client::Antigravity])).unwrap()), [(SKILL.to_string(), "unchanged".to_string())]);
    // uninstall removes the copy it made there
    uninstall(&mk(vec![Client::Codex])).unwrap();
    assert!(!agents.exists() && claude.is_dir());
    // project scope: .agents/skills in the project
    install(&Plan { scope: Scope::Project, ..mk(vec![Client::Antigravity]) }).unwrap();
    assert!(proj.join(".agents/skills").join(SKILL).join("SKILL.md").is_file());
}
