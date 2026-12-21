mod skills;

use super::*;
use std::fs;

fn spec() -> ServerSpec {
    ServerSpec { command: "/opt/mosio/bin/mosio".into(), args: vec!["mcp".into()], env: BTreeMap::new() }
}

fn spec_env() -> ServerSpec {
    let mut s = spec();
    s.env.insert("MOSIO_HOME".into(), "/opt/mosio/.mosio-home".into());
    s
}

/// Golden files live in tests/golden/mcp; `MOSIO_BLESS=1 cargo test -p mosio mcp::` rewrites them.
fn golden(name: &str, actual: &str) {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/mcp").join(name);
    if std::env::var_os("MOSIO_BLESS").is_some() {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, actual).unwrap();
        return;
    }
    let want = fs::read_to_string(&p).unwrap_or_else(|_| panic!("missing golden {name}; run with MOSIO_BLESS=1"));
    assert_eq!(actual, want, "golden {name} differs");
}

const CLAUDE_USER: &str = r#"{
  "numStartups": 12,
  "mcpServers": {
"github": { "type": "http", "url": "https://example.com/mcp" }
  },
  "projects": {}
}
"#;
const CURSOR: &str = r#"{ "mcpServers": { "fs": { "command": "npx", "args": ["-y", "fs-server"] } } }"#;
const CODEX: &str = "# my codex config\nmodel = \"gpt-5\"\n\n[mcp_servers.context7]\ncommand = \"npx\"\nargs = [\"-y\", \"@upstash/context7-mcp\"]\n\n[profiles.fast]\nmodel = \"mini\"\n";

fn round_trip_json(name: &str, existing: Option<&str>, uninstalled: Option<&str>) {
    let (a, ch) = json_install(existing, &spec_env(), "f").unwrap();
    golden(&format!("{name}.merged.json"), &a);
    assert_eq!(ch, if existing.is_none() { Change::Created } else { Change::Added });
    // idempotent: no change, same text
    let (b, ch2) = json_install(Some(&a), &spec_env(), "f").unwrap();
    assert_eq!((b.as_str(), ch2), (a.as_str(), Change::Unchanged));
    // a changed command is an update
    let mut moved = spec_env();
    moved.command = "/elsewhere/mosio".into();
    assert_eq!(json_install(Some(&a), &moved, "f").unwrap().1, Change::Updated);
    // uninstall restores the other servers
    let (u, ch3) = json_uninstall(&a, "f").unwrap();
    assert_eq!(ch3, Change::Removed);
    match (u, uninstalled) {
        (None, None) => {}
        (Some(u), Some(orig)) => {
            let (want, got): (Value, Value) = (serde_json::from_str(orig).unwrap(), serde_json::from_str(&u).unwrap());
            assert_eq!(got, want);
        }
        (u, o) => panic!("uninstall left {u:?}, expected {o:?}"),
    }
    assert_eq!(json_uninstall("{}", "f").unwrap().1, Change::Absent);
}

#[test]
fn claude_json_golden_merge_idempotence_uninstall() {
    round_trip_json("claude-fresh", None, None);
    round_trip_json("claude-user", Some(CLAUDE_USER), Some(CLAUDE_USER));
    // the plain entry (no env) too
    golden("claude-project.merged.json", &json_install(None, &spec(), "f").unwrap().0);
}

#[test]
fn cursor_json_golden_merge_idempotence_uninstall() {
    round_trip_json("cursor-fresh", None, None);
    round_trip_json("cursor-existing", Some(CURSOR), Some(CURSOR));
}

#[test]
fn codex_toml_golden_merge_idempotence_uninstall() {
    let (fresh, ch) = toml_install(None, &spec(), "f").unwrap();
    assert_eq!(ch, Change::Created);
    golden("codex-fresh.config.toml", &fresh);
    let (merged, ch) = toml_install(Some(CODEX), &spec_env(), "f").unwrap();
    assert_eq!(ch, Change::Added);
    golden("codex-merged.config.toml", &merged);
    assert!(merged.starts_with("# my codex config"), "comments are kept");
    let (again, ch) = toml_install(Some(&merged), &spec_env(), "f").unwrap();
    assert_eq!((again.as_str(), ch), (merged.as_str(), Change::Unchanged));
    let mut moved = spec_env();
    moved.command = "/elsewhere/mosio".into();
    assert_eq!(toml_install(Some(&merged), &moved, "f").unwrap().1, Change::Updated);
    let (u, ch) = toml_uninstall(&merged, "f").unwrap();
    assert_eq!(ch, Change::Removed);
    let u = u.unwrap();
    assert!(u.contains("context7") && u.contains("[profiles.fast]") && !u.contains("mosio"), "{u}");
    // a fresh file goes away entirely
    assert_eq!(toml_uninstall(&fresh, "f").unwrap(), (None, Change::Removed));
}

#[test]
fn user_keys_in_the_codex_entry_survive_an_update() {
    let cur = "[mcp_servers.mosio]\ncommand = \"/old/mosio\"\nargs = [\"mcp\"]\nenabled = false\n";
    let (t, ch) = toml_install(Some(cur), &spec(), "f").unwrap();
    assert_eq!(ch, Change::Updated);
    assert!(t.contains("enabled = false") && t.contains("/opt/mosio/bin/mosio"), "{t}");
}

#[test]
fn broken_configs_are_refused_not_overwritten() {
    assert!(json_install(Some("{ nope"), &spec(), "f").is_err());
    assert!(json_install(Some("[1]"), &spec(), "f").is_err());
    assert!(json_install(Some(r#"{"mcpServers": []}"#), &spec(), "f").is_err());
    assert!(toml_install(Some("[mcp_servers"), &spec(), "f").is_err());
    assert!(toml_install(Some("mcp_servers = 3\n"), &spec(), "f").is_err());
}

fn plan<'a>(home: &'a Path, project: &'a Path, spec: &'a ServerSpec, clients: Vec<Client>, scope: Scope, apply: bool) -> Plan<'a> {
    Plan { clients, scope, home, project, spec, kit: None, link: false, skill: false, apply, force: false, cloud: None }
}

#[test]
fn files_are_backed_up_merged_and_removed() {
    let t = tempfile::tempdir().unwrap();
    let (home, proj) = (t.path().join("home"), t.path().join("proj"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj).unwrap();
    fs::write(home.join(".claude.json"), CLAUDE_USER).unwrap();
    fs::create_dir_all(home.join(".codex")).unwrap();
    fs::write(home.join(".codex/config.toml"), CODEX).unwrap();
    let s = spec();
    let all = vec![Client::Claude, Client::Codex, Client::Cursor];

    // dry run writes nothing
    let acts = install(&plan(&home, &proj, &s, all.clone(), Scope::User, false)).unwrap();
    assert_eq!(acts.len(), 3);
    assert_eq!(fs::read_to_string(home.join(".claude.json")).unwrap(), CLAUDE_USER);
    assert!(!home.join(".cursor").exists());

    let acts = install(&plan(&home, &proj, &s, all.clone(), Scope::User, true)).unwrap();
    assert_eq!(acts.iter().filter(|a| a["backup"].is_string()).count(), 2, "only the two existing files are backed up: {acts:?}");
    assert_eq!(fs::read_to_string(home.join(".claude.json.mosio-bak")).unwrap(), CLAUDE_USER);
    assert_eq!(fs::read_to_string(home.join(".codex/config.toml.mosio-bak")).unwrap(), CODEX);
    assert!(home.join(".cursor/mcp.json").is_file());

    // second run: nothing changes, no more backups
    let acts = install(&plan(&home, &proj, &s, all.clone(), Scope::User, true)).unwrap();
    assert!(acts.iter().all(|a| a["action"] == "unchanged"), "{acts:?}");
    assert!(!home.join(".claude.json.mosio-bak.2").exists());

    // project scope writes only below the project
    install(&plan(&home, &proj, &s, all.clone(), Scope::Project, true)).unwrap();
    assert!(proj.join(".mcp.json").is_file() && proj.join(".codex/config.toml").is_file() && proj.join(".cursor/mcp.json").is_file());

    // uninstall (user): other servers stay, the file we created goes
    uninstall(&plan(&home, &proj, &s, all.clone(), Scope::User, true)).unwrap();
    let claude: Value = serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(claude, serde_json::from_str::<Value>(CLAUDE_USER).unwrap());
    assert!(fs::read_to_string(home.join(".codex/config.toml")).unwrap().contains("context7"));
    assert!(!home.join(".cursor/mcp.json").exists());
    let again = uninstall(&plan(&home, &proj, &s, all, Scope::User, true)).unwrap();
    assert!(again.iter().all(|a| a["action"] == "absent"), "{again:?}");
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn a_symlinked_config_stays_a_symlink() {
    let t = tempfile::tempdir().unwrap();
    let (home, dot) = (t.path().join("home"), t.path().join("dotfiles"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&dot).unwrap();
    fs::write(dot.join("mcp.json"), CURSOR).unwrap();
    fs::create_dir_all(home.join(".cursor")).unwrap();
    std::os::unix::fs::symlink(dot.join("mcp.json"), home.join(".cursor/mcp.json")).unwrap();
    install(&plan(&home, t.path(), &spec(), vec![Client::Cursor], Scope::User, true)).unwrap();
    assert!(home.join(".cursor/mcp.json").is_symlink());
    assert!(fs::read_to_string(dot.join("mcp.json")).unwrap().contains("\"mosio\""));
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn detection_uses_the_cli_or_the_config_dir() {
    let t = tempfile::tempdir().unwrap();
    let (home, bin) = (t.path().join("home"), t.path().join("bin"));
    fs::create_dir_all(home.join(".codex")).unwrap();
    fs::create_dir_all(&bin).unwrap();
    assert_eq!(detect(&home, Some(bin.as_os_str())), vec![Client::Codex]);
    let exe = bin.join("cursor-agent");
    fs::write(&exe, "#!/bin/sh\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(detect(&home, Some(bin.as_os_str())), vec![Client::Codex, Client::Cursor]);
    assert!(parse_clients("bogus", &home, None, true).is_err());
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn skill_copy_marker_idempotence_and_safe_uninstall() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("kit/skills").join(SKILL);
    fs::create_dir_all(src.join("references")).unwrap();
    fs::write(src.join("SKILL.md"), "---\nname: mosio-engine\n---\n").unwrap();
    fs::write(src.join("references/a.md"), "a").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", src.join("evil")).unwrap();
    let dest = t.path().join("home/.claude/skills").join(SKILL);
    assert_eq!(skill_install(&src, &dest, false, false, false).unwrap().0, Change::Created);
    assert!(!dest.exists(), "dry run writes nothing");
    assert_eq!(skill_install(&src, &dest, false, true, false).unwrap().0, Change::Created);
    assert!(dest.join("references/a.md").is_file() && dest.join(MARKER).is_file() && !dest.join("evil").exists());
    assert_eq!(skill_install(&src, &dest, false, true, false).unwrap().0, Change::Unchanged);
    fs::write(src.join("references/a.md"), "changed").unwrap();
    assert_eq!(skill_install(&src, &dest, false, true, false).unwrap().0, Change::Updated);
    assert_eq!(fs::read_to_string(dest.join("references/a.md")).unwrap(), "changed");
    assert_eq!(skill_uninstall(Some(&src), &dest, true, false).unwrap().0, Change::Removed);
    assert!(!dest.exists());
    // a directory that is not ours is never touched
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("SKILL.md"), "mine").unwrap();
    let (ch, note) = skill_install(&src, &dest, false, true, false).unwrap();
    assert_eq!(ch, Change::Unchanged);
    assert!(note.is_some());
    assert_eq!(skill_uninstall(Some(&src), &dest, true, false).unwrap().0, Change::Unchanged);
    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "mine");
    // link mode
    fs::remove_dir_all(&dest).unwrap();
    assert_eq!(skill_install(&src, &dest, true, true, false).unwrap().0, Change::Created);
    assert!(dest.is_symlink());
    assert_eq!(skill_install(&src, &dest, true, true, false).unwrap().0, Change::Unchanged);
    assert_eq!(skill_uninstall(Some(&src), &dest, true, false).unwrap().0, Change::Removed);
    assert!(src.join("SKILL.md").is_file(), "uninstall of a link never touches the source");
}

#[test]
fn the_cloud_mcp_url_is_mcp_on_the_issuer_origin() {
    assert_eq!(cloud_mcp_url("https://cloud.example/api/auth"), "https://cloud.example/mcp");
    assert_eq!(cloud_mcp_url(crate::login::DEFAULT_ISSUER), "https://mcp.mosio.me/mcp", "Mosio Cloud's MCP has its own host");
    assert_eq!(cloud_mcp_url("https://app.mosio.me/api/auth/"), "https://mcp.mosio.me/mcp");
    assert_eq!(cloud_mcp_url("http://localhost:8080/api/auth"), "http://localhost:8080/mcp");
}

#[test]
fn the_cloud_server_sits_next_to_mosio_and_goes_with_it() {
    let url = "https://cloud.example/mcp";
    // Claude Code: a remote entry beside the stdio one and the user's own servers; a second run changes nothing
    let (a, _) = json_install(Some(CLAUDE_USER), &spec(), "f").unwrap();
    let (b, ch) = json_set(Some(&a), CLOUD_SERVER, cloud_entry_json(Client::Claude, url), "f").unwrap();
    assert_eq!(ch, Change::Added);
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(v["mcpServers"][CLOUD_SERVER], json!({ "type": "http", "url": url }));
    assert!(v["mcpServers"]["github"].is_object() && v["mcpServers"][SERVER].is_object());
    assert_eq!(json_set(Some(&b), CLOUD_SERVER, cloud_entry_json(Client::Claude, url), "f").unwrap().1, Change::Unchanged);
    let (c, ch) = json_remove(&b, CLOUD_SERVER, "f").unwrap();
    assert_eq!(ch, Change::Removed);
    assert!(!c.unwrap().contains(CLOUD_SERVER));
    // Cursor takes a bare url
    assert_eq!(cloud_entry_json(Client::Cursor, url), json!({ "url": url }));
    // Codex: its own table with the url, comments and other servers kept; idempotent; removed again
    let (t, _) = toml_install(Some(CODEX), &spec(), "f").unwrap();
    let (t2, ch) = toml_cloud_install(Some(&t), url, "f").unwrap();
    assert_eq!(ch, Change::Added);
    assert!(t2.contains("[mcp_servers.mosio-cloud]\nurl = \"https://cloud.example/mcp\"") && t2.starts_with("# my codex config"), "{t2}");
    assert_eq!(toml_cloud_install(Some(&t2), url, "f").unwrap().1, Change::Unchanged);
    assert_eq!(toml_cloud_install(Some(&t2), "https://other.example/mcp", "f").unwrap().1, Change::Updated);
    let (t3, ch) = toml_remove(&t2, CLOUD_SERVER, "f").unwrap();
    assert_eq!(ch, Change::Removed);
    assert!(!t3.unwrap().contains("mosio-cloud"));
}

#[test]
fn antigravity_gets_its_documented_config_file_and_keys() {
    // https://antigravity.google/docs/mcp/: ~/.gemini/config/mcp_config.json (workspace: .agents/mcp_config.json),
    // `mcpServers` with command/args/env, and `serverUrl` for a remote server
    let t = tempfile::tempdir().unwrap();
    let (home, proj) = (t.path().join("home"), t.path().join("proj"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj).unwrap();
    assert_eq!(config_path(Client::Antigravity, Scope::User, &home, &proj), home.join(".gemini/config/mcp_config.json"));
    assert_eq!(config_path(Client::Antigravity, Scope::Project, &home, &proj), proj.join(".agents/mcp_config.json"));
    let s = spec();
    let mut p = plan(&home, &proj, &s, vec![Client::Antigravity], Scope::User, true);
    p.cloud = Some("https://cloud.example/mcp");
    install(&p).unwrap();
    let v: Value = serde_json::from_str(&fs::read_to_string(home.join(".gemini/config/mcp_config.json")).unwrap()).unwrap();
    let e = &v["mcpServers"][SERVER];
    assert!(e["command"].is_string() && e["args"].is_array() && e.get("type").is_none(), "{v:#}");
    // its default is 180 s per tool call; a render can take longer
    assert_eq!(e["timeoutSeconds"], 900, "{v:#}");
    assert_eq!(v["mcpServers"][CLOUD_SERVER], json!({ "serverUrl": "https://cloud.example/mcp" }));
    // a second run changes nothing; uninstall takes both entries away again
    let acts = install(&p).unwrap();
    assert_eq!(acts[0]["action"], "unchanged", "{acts:?}");
    uninstall(&p).unwrap();
    let left = fs::read_to_string(home.join(".gemini/config/mcp_config.json")).unwrap_or_default();
    assert!(!left.contains(SERVER), "{left}");
    // found on a machine that has it; `--client antigravity` names it
    fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
    assert!(detect(&home, None).contains(&Client::Antigravity));
    assert_eq!(parse_clients("antigravity", &home, None, true).unwrap(), vec![Client::Antigravity]);
}
