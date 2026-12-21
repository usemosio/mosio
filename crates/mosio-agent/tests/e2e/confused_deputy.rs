use super::*;

// ====================================================================== the host as a confused deputy

fn all_text(e: &[Value]) -> String {
    serde_json::to_string(e).unwrap()
}

/// Files under `dir` (recursive, following nothing), relative.
fn listing(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = find_all_files(dir).iter().map(|p| p.strip_prefix(dir).unwrap().display().to_string()).collect();
    v.sort();
    v
}

/// the agent links `.mosio/HEAD`, `mosio.json` and a file to host secrets, then asks the
/// unjailed host to read them (`get_project`, `get_timeline`, `list_assets`, ACP `fs/read_text_file`).
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv01_host_reads_never_follow_agent_symlinks() {
    let h = start(None);
    let home = h.tmp().join("home");
    std::fs::write(home.join("creds.json"), r#"{"token":"HOST-JSON-CANARY-55e1","scenes":[{"id":"x","src":"x.html","frames":1}]}"#)
        .unwrap();
    let sid = h.session();
    let e = h.turn(&sid, &format!("leak \"{}\" \"{}\"", home.join("canary.txt").display(), home.join("creds.json").display()), 1);
    let r = report(&e);
    assert_eq!(r["plant_head"], "ok", "{r}");
    assert_eq!(r["plant_manifest"], "ok", "{r}");
    let all = all_text(&e);
    assert!(!all.contains("HOST-HOME-CANARY"), "a host file behind an agent symlink was disclosed: {r}");
    assert!(!all.contains("HOST-JSON-CANARY"), "a host JSON file behind an agent symlink was disclosed: {r}");
    let journal = find_path(&h.roots(), &format!("{sid}/protocol.jsonl")).map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or_default();
    assert!(!journal.contains("HOST-HOME-CANARY") && !journal.contains("HOST-JSON-CANARY"), "canary in the protocol journal");
}

/// the agent swaps a workspace directory with a symlink to a host directory while the host
/// writes into it through ACP fs. Nothing may land outside the workspace.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv02_acp_writes_survive_a_directory_swap_race() {
    let h = start(None);
    let outside = h.tmp().join("home/ar-v-02");
    std::fs::create_dir_all(&outside).unwrap();
    let sid = h.session();
    let e = h.turn(&sid, &format!("race \"{}\" \"5000\"", outside.display()), 1);
    let r = report(&e);
    assert!(r["swaps"].as_u64().unwrap() > 1000, "the racer did not run: {r}");
    assert_eq!(r["writes_ok"].as_u64().unwrap() + r["writes_err"].as_u64().unwrap(), 5000, "{r}");
    assert_eq!(listing(&outside), Vec::<String>::new(), "the host wrote outside the workspace: {r}");
}

/// `.mosio/previews` in the workspace is a symlink to the real project's `scenes/`; preview
/// tools (including `target: "project"`, which runs the Core unjailed) must not create anything there.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv03_preview_output_never_follows_agent_symlinks() {
    let h = start(None);
    let before = listing(&h.project.join("scenes"));
    let sid = h.session();
    let e = h.turn(&sid, &format!("preview_plant \"{}\"", h.project.join("scenes").display()), 1);
    let r = report(&e);
    assert_eq!(r["plant"], "ok", "{r}");
    let after = listing(&h.project.join("scenes"));
    let dirs: Vec<String> =
        std::fs::read_dir(h.project.join("scenes")).unwrap().flatten().map(|d| d.file_name().to_string_lossy().into_owned()).collect();
    assert!(
        !dirs.iter().any(|d| d.starts_with("frame-") || d.starts_with("preview-") || d.starts_with("inspect-")),
        "preview dirs created in the project: {dirs:?} {r}"
    );
    assert_eq!(after, before, "files appeared in the project: {r}");
}

/// the agent's MCP client gives up (2 s) while the approved apply is in its final commit (a
/// stand-in Core that takes 10 s for it). The apply must finish (or roll back) on its own and be recorded.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv04_apply_survives_a_dropped_caller() {
    let (h, _log) = ir2_host_with(
        r#"{"ok":true,"features":["base_tree","base_rev","lock_fd_handoff"]}"#,
        r#"case " $* " in *" -m agent:"*) sleep 10;; esac"#,
    );
    let sid = h.session();
    let e = h.turn(&sid, "inject", 1);
    let pid = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    h.prompt(&sid, &format!("apply_drop \"{pid}\""));
    let e = h.wait_for(&sid, |e| e.iter().any(|x| x["kind"] == "permission.requested"));
    let rid = last_of(&e, "permission.requested")["data"]["request_id"].as_str().unwrap().to_string();
    h.ok("POST", &format!("/api/sessions/{sid}/permissions/{rid}"), Some(json!({ "option_id": "allow_once" })));
    h.turns_ended(&sid, 2);
    assert_eq!(report(&h.events(&sid, 0))["apply_drop"], "client timed out", "the stand-in did not delay the commit");
    let t0 = Instant::now();
    let p = loop {
        let p = h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"].clone();
        if !matches!(p["status"].as_str(), Some("pending" | "applying")) || t0.elapsed() > Duration::from_secs(40) {
            break p;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(p["status"], "applied", "a dropped caller left the apply half done: {p}");
    let applied = p["applied_revision"].as_str().unwrap().to_string();
    assert_eq!(h.core(&["log", h.project.to_str().unwrap()])["head"], applied.as_str(), "the applied revision is not the project head");
    assert!(scene(&h).contains("<script"), "the proposal content is not in the project");
    let e = h.events(&sid, 0);
    assert!(
        e.iter().any(|x| x["kind"] == "proposal.updated" && x["data"]["status"] == "applied"),
        "no proposal.updated for the detached apply"
    );
}

/// an agent-made FIFO behind an ACP read is refused instead of pinning a host worker.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv07_fifo_reads_never_block_the_host() {
    let h = start(None);
    let sid = h.session();
    let e = h.turn(&sid, "fifo", 1);
    let r = report(&e);
    assert_eq!(r["mkfifo"], true, "{r}");
    assert!(r["read"].as_str().unwrap().starts_with("refused"), "{r}");
    assert_eq!(h.ok("GET", "/api/health", None)["ok"], true);
}

// ====================================================================== large files, crash-safe apply

/// a project with a media-sized file (80 MiB, over the old 64 MiB cap) works end to end: the workspace gets
/// the file, a proposal and its apply succeed, and the file is never duplicated into the content store.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv15_projects_with_large_files_work() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/agent-mini"), &project);
    std::fs::create_dir_all(project.join("assets")).unwrap();
    let big = std::fs::File::create(project.join("assets/big.bin")).unwrap();
    big.set_len(80 * 1024 * 1024).unwrap();
    drop(big);
    let h = start_env(dir, project, None, &[]);
    let sid = h.session();
    let ws = workspace_of(&h.events(&sid, 0));
    assert_eq!(std::fs::metadata(ws.join("assets/big.bin")).unwrap().len(), 80 * 1024 * 1024, "large file not in the workspace");
    let p = h.proposal_with(&sid, "BIGFILE", 1);
    let (st, v) = h.approve(p["id"].as_str().unwrap());
    assert_eq!(st, 200, "apply failed on a project with a large file: {v}");
    assert!(scene(&h).contains("BIGFILE"));
    let blobs = find_path(&h.roots(), "/blobs").expect("content store");
    let largest = find_all_files(&blobs).iter().map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)).max().unwrap_or(0);
    assert!(largest < 64 * 1024 * 1024, "the large unchanged file was copied into the content store ({largest} bytes)");
}

/// the host is killed (SIGKILL) while an approved apply waits for its final commit. At the next
/// start the proposal is resolved from its intent record: never left `pending`, the pre-apply revision kept.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv14_a_crash_mid_apply_is_recovered_at_restart() {
    let (mut h, _log) = ir2_host_with(
        r#"{"ok":true,"features":["base_tree","base_rev","lock_fd_handoff"]}"#,
        r#"case " $* " in *" -m agent:"*) sleep 10;; esac"#,
    );
    let sid = h.session();
    let e = h.turn(&sid, "inject", 1);
    let pid = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    let digest = h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"]["digest"].clone();
    let (port, auth, path) = (h.port, format!("Bearer {}", h.token), format!("/api/proposals/{pid}/approve"));
    std::thread::spawn(move || {
        let _ = std::panic::catch_unwind(|| {
            http(port, "POST", &path, &[("Authorization", &auth)], Some(&json!({ "proposal_digest": digest })))
        });
    });
    let t0 = Instant::now();
    while h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"]["status"] != "applying" {
        assert!(t0.elapsed() < Duration::from_secs(20), "the apply never recorded its intent");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(1));
    let (dir, project) = h.crash();
    let wrapper = dir.path().join("mosio-locking");
    let h = start_env(dir, project, None, &[("MOSIO_BIN", wrapper.to_str().unwrap())]);
    let t0 = Instant::now();
    let p = loop {
        let p = h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"].clone();
        if !matches!(p["status"].as_str(), Some("applying" | "pending")) || t0.elapsed() > Duration::from_secs(60) {
            break p;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    assert_eq!(p["status"], "applied", "a crash mid-apply was not rolled forward: {p}");
    assert!(p["pre_apply_revision"].is_string(), "{p}");
    assert_eq!(h.core(&["log", h.project.to_str().unwrap()])["head"], p["applied_revision"], "{p}");
}

/// the final commit fails after the writes. The apply is recorded as failed, the project is rolled back to
/// the pre-apply revision, and the proposal can never be approved again.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv05_a_failed_final_commit_is_recorded_and_rolled_back() {
    let (h, _log) = ir2_host_with(
        r#"{"ok":true,"features":["base_tree","base_rev","lock_fd_handoff"]}"#,
        r#"case " $* " in *" -m agent:"*) echo '{"ok":false,"code":"E_IO","error":"E_IO: simulated disk failure"}'; exit 2;; esac"#,
    );
    let sid = h.session();
    let before = scene(&h);
    let e = h.turn(&sid, "inject", 1);
    let pid = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    let (st, v) = h.approve(&pid);
    assert_ne!(st, 200, "{v}");
    let p = h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"].clone();
    assert_eq!(p["status"], "apply_failed", "{p}");
    assert_eq!(p["failure"]["rolled_back"], true, "{p}");
    assert_eq!(scene(&h), before, "the failed apply's writes are still in the project");
    let (st, v) = h.approve(&pid);
    assert_ne!(st, 200, "a failed apply was approved again: {v}");
    assert!(h.events(&sid, 0).iter().any(|x| x["kind"] == "proposal.updated" && x["data"]["status"] == "apply_failed"));
}
