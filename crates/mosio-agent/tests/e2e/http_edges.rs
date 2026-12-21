use super::*;

// ====================================================================== host header and cross-site hardening

/// Raw request with the exact header lines given (no implicit Host, so a test can send any Host or none).
fn raw(port: u16, request_line: &str, headers: &[String], body: &str) -> u16 {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut req = format!("{request_line}\r\nContent-Length: {}\r\n", body.len());
    for h in headers {
        req.push_str(h);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    // A WebSocket upgrade that is accepted keeps the socket open; the status line is all that is needed.
    let mut r = BufReader::new(s);
    r.read_line(&mut buf).unwrap();
    buf.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn with_host(h: &Host, method: &str, path: &str, host: Option<&str>, extra: &[&str], body: &str) -> u16 {
    let mut hs: Vec<String> = host.map(|x| format!("Host: {x}")).into_iter().collect();
    hs.push(format!("Authorization: Bearer {}", h.token));
    hs.extend(extra.iter().map(|x| x.to_string()));
    raw(h.port, &format!("{method} {path} HTTP/1.1"), &hs, body)
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn hostcheck_rebinding_host_is_refused_on_every_route() {
    let h = start(None);
    let sid = h.session();
    let p = h.port;
    let ok = [format!("127.0.0.1:{p}"), format!("localhost:{p}"), format!("[::1]:{p}"), format!("LOCALHOST:{p}")];
    for host in &ok {
        assert_eq!(with_host(&h, "GET", "/api/sessions", Some(host), &[], ""), 200, "{host}");
    }
    let bad = [
        "evil.example".to_string(),
        format!("evil.example:{p}"),
        format!("127.0.0.1.evil.example:{p}"),
        "127.0.0.1".to_string(),
        format!("127.0.0.1:{}", p.wrapping_add(1)),
        format!("localhost.:{p}"),
        format!("0.0.0.0:{p}"),
    ];
    let upgrade = ["Upgrade: websocket", "Connection: Upgrade", "Sec-WebSocket-Version: 13", "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ=="];
    for host in &bad {
        let h_ = Some(host.as_str());
        assert_eq!(with_host(&h, "GET", "/api/sessions", h_, &[], ""), 403, "api {host}");
        assert_eq!(with_host(&h, "GET", &format!("/api/health?token={}", h.token), h_, &[], ""), 403, "health {host}");
        assert_eq!(
            with_host(&h, "GET", &format!("/api/sessions/{sid}/stream?token={}", h.token), h_, &upgrade, ""),
            403,
            "websocket {host}"
        );
        assert_eq!(with_host(&h, "GET", "/index.html", h_, &[], ""), 403, "static {host}");
    }
    assert_eq!(with_host(&h, "GET", "/api/sessions", None, &[], ""), 403, "missing Host");
    // the legitimate WebSocket upgrade still works
    let good = format!("127.0.0.1:{p}");
    assert_eq!(with_host(&h, "GET", &format!("/api/sessions/{sid}/stream"), Some(&good), &upgrade, ""), 101);
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn hostcheck_rebinding_host_is_refused_on_mcp_for_both_revisions() {
    let h = start(None);
    let sid = h.session();
    let p = h.port;
    let legacy = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "x", "version": "0" } } }).to_string();
    let stateless = json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": { "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } } }).to_string();
    // The per-session MCP token is not observable from outside, so these carry the host token: a legitimate Host gets
    // past the Host check and fails on the token (401), a rebinding Host must be refused before that (403).
    let mcp_auth = format!("Authorization: Bearer {}", h.token);
    let common = ["Content-Type: application/json", "Accept: application/json, text/event-stream"];
    for (body, extra) in [(&legacy, vec![]), (&stateless, vec!["MCP-Protocol-Version: 2026-07-28", "Mcp-Method: server/discover"])] {
        let mut hs: Vec<String> = common.iter().map(|x| x.to_string()).collect();
        hs.push(mcp_auth.clone());
        hs.extend(extra.iter().map(|x| x.to_string()));
        for host in [format!("evil.example:{p}"), "evil.example".to_string(), format!("127.0.0.1:{}", p.wrapping_add(1))] {
            let mut with = vec![format!("Host: {host}")];
            with.extend(hs.clone());
            assert_eq!(raw(p, &format!("POST /mcp/{sid} HTTP/1.1"), &with, body), 403, "mcp {host}");
        }
        let mut ok = vec![format!("Host: 127.0.0.1:{p}")];
        ok.extend(hs);
        assert_eq!(raw(p, &format!("POST /mcp/{sid} HTTP/1.1"), &ok, body), 401);
    }
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn hostcheck_cross_site_requests_are_refused() {
    let h = start(None);
    let sid = h.session();
    let host = format!("127.0.0.1:{}", h.port);
    {
        let site = "cross-site";
        let sf = format!("Sec-Fetch-Site: {site}");
        assert_eq!(with_host(&h, "GET", "/api/sessions", Some(&host), &[&sf], ""), 403, "{site}");
        assert_eq!(with_host(&h, "POST", &format!("/api/sessions/{sid}/cancel"), Some(&host), &[&sf], ""), 403, "{site} POST");
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
        let mcp = [format!("Host: {host}"), sf, "Content-Type: application/json".to_string()];
        assert_eq!(raw(h.port, &format!("POST /mcp/{sid} HTTP/1.1"), &mcp, &init), 403, "{site} mcp");
    }
    // same-site (the Vite dev UI on another loopback port) is left to the Origin allow-list
    for site in ["same-origin", "same-site", "none"] {
        let sf = format!("Sec-Fetch-Site: {site}");
        assert_eq!(with_host(&h, "GET", "/api/sessions", Some(&host), &[&sf], ""), 200, "{site}");
    }
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn hostcheck_post_bodies_must_be_json() {
    let h = start(None);
    let sid = h.session();
    let host = format!("127.0.0.1:{}", h.port);
    let path = format!("/api/sessions/{sid}/context");
    for ct in ["text/plain", "application/x-www-form-urlencoded", "multipart/form-data; boundary=x"] {
        let c = format!("Content-Type: {ct}");
        assert_eq!(with_host(&h, "POST", &path, Some(&host), &[&c], "{}"), 415, "{ct}");
        // routes whose body is optional or ignored are covered too
        let cancel = format!("/api/sessions/{sid}/cancel");
        assert_eq!(with_host(&h, "POST", &cancel, Some(&host), &[&c], "{}"), 415, "{ct} cancel");
        assert_eq!(with_host(&h, "POST", &format!("/api/sessions/{sid}/fork"), Some(&host), &[&c], "{}"), 415, "{ct} fork");
    }
    // a body without any Content-Type is refused too
    assert_eq!(with_host(&h, "POST", &format!("/api/sessions/{sid}/cancel"), Some(&host), &[], "{}"), 415);
    // JSON, with a charset parameter, and bodiless POSTs still work
    let json_ct = "Content-Type: application/json; charset=utf-8";
    assert_eq!(with_host(&h, "POST", &format!("/api/sessions/{sid}/cancel"), Some(&host), &[json_ct], "{}"), 200);
    assert_eq!(with_host(&h, "POST", &format!("/api/sessions/{sid}/cancel"), Some(&host), &[], ""), 200);
}

// ------------------------------------------------------------------------------------- authoring tools (MCP only)

impl Host {
    /// Run a scripted sequence of MCP tool calls through the jailed mock agent; returns each call's report.
    fn calls(&self, sid: &str, steps: Value, n: usize) -> Vec<Value> {
        let e = self.turn(sid, &format!("calls {steps}"), n);
        report(&e)["calls"].as_array().unwrap().clone()
    }
}

fn err_code(c: &Value) -> &str {
    c["error"]["error"]["code"].as_str().or_else(|| c["error"]["code"].as_str()).unwrap_or("")
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn t10_an_agent_creates_a_project_with_mcp_tools_only() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let h = start_env(dir, project, None, &[]);
    let sid = h.session();
    let hook = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"/shared/base.css\"></head><body>\
                <main class=\"stage\" data-mosio-id=\"hook/stage\"><h1 class=\"title\" data-mosio-id=\"hook/title\">Clean water</h1></main></body></html>";
    let c = h.calls(
        &sid,
        json!([
            { "tool": "get_project" },
            { "tool": "create_project", "args": { "name": "Aurora", "brief": "12 s vertical promo for a self-cleaning bottle", "width": 1080, "height": 1920,
                "scenes": [{"id":"hook","frames":130},{"id":"product","frames":130,"title":"Self-cleaning"},{"id":"cta","frames":130,"title":"Order today"}],
                "transition_frames": 15 } },
            { "tool": "write_file", "args": { "path": "scenes/01-hook.html", "content": hook } },
            { "tool": "edit_file", "args": { "path": "scenes/01-hook.html", "edits": [{ "old_text": "Clean water", "new_text": "Clean water, anywhere" }] } },
            { "tool": "edit_file", "args": { "path": "scenes/01-hook.html", "edits": [{ "old_text": "not there", "new_text": "x" }] } },
            { "tool": "write_file", "args": { "path": ".mosio/HEAD", "content": "x" } },
            { "tool": "read_file", "args": { "path": "scenes/01-hook.html" } },
            { "tool": "list_files", "args": { "prefix": "scenes" } },
            { "tool": "inspect_project" },
            { "tool": "propose_project_patch", "args": { "title": "Create Aurora promo", "rationale": "12 s vertical promo for a self-cleaning bottle" } },
            { "tool": "list_proposals" }
        ]),
        1,
    );
    assert_eq!(err_code(&c[0]), "E_NOT_FOUND", "empty project: {}", c[0]);
    assert!(c[0].to_string().contains("create_project"), "the error points at create_project: {}", c[0]);
    assert!(c[1]["ok"].as_bool().unwrap(), "create_project: {}", c[1]);
    assert_eq!(c[1]["result"]["total_frames"], 360);
    assert!(c[2]["ok"].as_bool().unwrap() && c[3]["ok"].as_bool().unwrap(), "write/edit: {} {}", c[2], c[3]);
    assert_eq!(err_code(&c[4]), "E_INVALID_ARGUMENT", "{}", c[4]);
    assert_eq!(err_code(&c[5]), "E_PATH_DENIED", "{}", c[5]);
    assert!(c[6]["result"]["content"].as_str().unwrap().contains("Clean water, anywhere"));
    assert_eq!(c[7]["result"]["count"], 3, "{}", c[7]);
    assert!(c[8]["ok"].as_bool().unwrap(), "inspect_project on the new workspace: {}", c[8]);
    let p = &c[9]["result"];
    assert!(c[9]["ok"].as_bool().unwrap(), "propose: {}", c[9]);
    assert!(p.get("diff").is_none(), "the semantic diff is opt-in: {p}");
    let files: Vec<&str> = p["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    for f in ["mosio.json", "shared/base.css", "scenes/01-hook.html", "scenes/02-product.html", "scenes/03-cta.html"] {
        assert!(files.contains(&f), "{f} missing from {files:?}");
    }
    assert_eq!(c[10]["result"]["proposals"][0]["id"], p["proposal_id"], "{}", c[10]);
    // No host path in any result.
    let all = serde_json::to_string(&c).unwrap();
    let ws = workspace_of(&h.events(&sid, 0));
    for root in [ws.to_str().unwrap(), h.project.to_str().unwrap(), h.tmp().to_str().unwrap()] {
        assert!(!all.contains(root), "a result contains the host path {root}");
    }
    // The real project is untouched until the human approves; then it is a Mosio project.
    assert!(!h.project.join("mosio.json").exists(), "create_project wrote the real project");
    let (st, v) = h.approve(p["proposal_id"].as_str().unwrap());
    assert_eq!(st, 200, "apply on a new project: {v}");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(h.project.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m["scenes"].as_array().unwrap().len(), 3);
    assert!(scene(&h).contains("Clean water, anywhere"));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn t10_a_folder_that_is_not_a_project_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("notes.txt"), "personal").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_mosio-agent"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .args(["serve", project.to_str().unwrap(), "--port", &free_port().to_string()])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("\"ok\":false") && out.contains("not empty"), "{out}");
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn t10_tool_errors_are_precise_and_results_are_small() {
    let h = start(None);
    let sid = h.session();
    let c = h.calls(
        &sid,
        json!([
            { "tool": "render_preview", "args": { "scene": "zzz" } },
            { "tool": "get_frame", "args": { "scene": "hook", "frame": 999 } },
            { "tool": "inspect_frame", "args": { "scene": "nope" } },
            { "tool": "render_preview", "args": { "frames": [70] } },
            { "tool": "get_project" },
            { "tool": "create_artifact", "args": { "kind": "brief", "title": "b", "data": { "goal": "g", "audience": "a", "message": "m" } } },
            { "tool": "list_artifacts" },
            { "tool": "create_project", "args": { "name": "again", "brief": "b" } }
        ]),
        1,
    );
    assert_eq!(err_code(&c[0]), "E_NOT_FOUND", "unknown scene in render_preview: {}", c[0]);
    assert!(c[0].to_string().contains("hook, cta"), "the fix lists the scenes: {}", c[0]);
    assert_eq!(err_code(&c[1]), "E_INVALID_ARGUMENT", "frame beyond the scene: {}", c[1]);
    assert!(c[1].to_string().contains("0..89"), "{}", c[1]);
    assert_eq!(err_code(&c[2]), "E_NOT_FOUND", "{}", c[2]);
    assert_eq!(err_code(&c[3]), "E_INVALID_ARGUMENT", "frame 70 is beyond cta (60 frames): {}", c[3]);
    assert!(c[4]["result"].get("dir").is_none(), "no host dir in get_project: {}", c[4]);
    assert!(c[5]["ok"].as_bool().unwrap(), "{}", c[5]);
    assert!(c[6]["result"]["artifacts"][0].get("data").is_none(), "list_artifacts is a summary: {}", c[6]);
    assert_eq!(err_code(&c[7]), "E_ALREADY_RESOLVED", "{}", c[7]);
    // The tool contracts carry the artifact schemas and per-tool target descriptions.
    let tools = h.ok("GET", "/api/tools", None)["tools"].clone();
    let def = |n: &str| tools.as_array().unwrap().iter().find(|t| t["name"] == n).unwrap().clone();
    let any = &def("create_artifact")["input_schema"]["properties"]["data"]["anyOf"];
    assert_eq!(any.as_array().unwrap().len(), 10);
    assert!(any.to_string().contains("\"goal\""));
    assert!(def("render_export")["input_schema"]["properties"]["target"]["description"].as_str().unwrap().contains("approval"));
    assert!(!def("get_project")["input_schema"]["properties"]["target"]["description"].as_str().unwrap().contains("approval"));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn t10_message_chunks_are_journaled_before_the_turn_ends() {
    let h = start(None);
    let sid = h.session();
    for n in 1..=3 {
        let e = h.turn(&sid, "burst", n);
        let ended = e.iter().filter(|x| x["kind"] == "turn.ended").nth(n - 1).unwrap()["seq"].as_u64().unwrap();
        let turn = e.iter().filter(|x| x["kind"] == "turn.ended").nth(n - 1).unwrap()["turn_id"].clone();
        let chunks: Vec<u64> =
            e.iter().filter(|x| x["kind"] == "message.chunk" && x["turn_id"] == turn).map(|x| x["seq"].as_u64().unwrap()).collect();
        assert_eq!(chunks.len(), 300, "turn {n}: chunks of the turn");
        assert!(chunks.iter().all(|s| *s < ended), "turn {n}: a chunk was journaled after turn.ended");
    }
}

/// The host is killed while an approved apply waits for its final commit (stand-in Core: 10 s on `-m agent:`).
/// Returns the restarted host and the proposal id; `before_restart` runs on the project while the host is down.
fn crashed_mid_apply(before_restart: impl FnOnce(&Path)) -> (Host, String) {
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
    before_restart(&project);
    let wrapper = dir.path().join("mosio-locking");
    (start_env(dir, project, None, &[("MOSIO_BIN", wrapper.to_str().unwrap())]), pid)
}

pub(super) const HUMAN_EDIT: &str = "<!doctype html><p>human edit while the host was down</p>";

/// AR-V-18: the host stops mid-apply and a human edits another file before it restarts. Recovery must not commit
/// that edit under the agent's name: the proposal is `apply_failed` and the edit is left alone, uncommitted.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv18_edits_made_after_a_crash_are_never_committed_as_the_agents() {
    let (h, pid) = crashed_mid_apply(|p| std::fs::write(p.join("scenes/02-cta.html"), HUMAN_EDIT).unwrap());
    let p = h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"].clone();
    assert_eq!(p["status"], "apply_failed", "recovery is awaited before serving and must not roll forward: {p}");
    let log = h.core(&["log", h.project.to_str().unwrap()]);
    assert_eq!(log["head"], p["pre_apply_revision"], "nothing was committed after the pre-apply revision: {log}");
    assert!(std::fs::read_to_string(h.project.join("scenes/02-cta.html")).unwrap().contains("human edit"));
}

/// AR-V-20: reverting an `apply_failed` proposal that was not rolled back commits the current state first (so the
/// later human edit stays in the history), then restores the pre-apply revision.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv20_reverting_a_failed_apply_keeps_later_edits_in_the_history() {
    let (h, pid) = crashed_mid_apply(|p| std::fs::write(p.join("scenes/02-cta.html"), HUMAN_EDIT).unwrap());
    let p = h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"].clone();
    assert_eq!(p["status"], "apply_failed", "{p}");
    assert_eq!(p["failure"]["rolled_back"], false, "{p}");
    let pre = p["pre_apply_revision"].as_str().unwrap().to_string();
    let r = h.ok("POST", &format!("/api/proposals/{pid}/revert"), Some(json!({})));
    assert_eq!(r["proposal"]["status"], "reverted", "{r}");
    let cta = std::fs::read_to_string(h.project.join("scenes/02-cta.html")).unwrap();
    assert!(!cta.contains("human edit"), "the project is back at the pre-apply revision");
    let fixture = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/agent-mini/scenes/01-hook.html")).unwrap();
    assert_eq!(scene(&h), fixture, "the proposal's writes are gone");
    let log = h.core(&["log", h.project.to_str().unwrap()]);
    assert!(log.to_string().contains("before reverting failed agent proposal"), "the state before the revert was committed: {log}");
    let saved =
        log["revisions"].as_array().unwrap().iter().find(|r| r.to_string().contains("before reverting failed agent proposal")).unwrap();
    let id = saved["id"].as_str().or_else(|| saved["revision"].as_str()).unwrap();
    assert_ne!(id, pre);
    let d = h.core(&["diff", h.project.to_str().unwrap(), &pre, id]);
    assert!(d.to_string().contains("02-cta"), "the human edit is in the saved revision: {d}");
    // A reverted proposal cannot be approved again.
    assert_ne!(h.approve(&pid).0, 200);
}

/// AR-V-20: a large (streamed, > 8 MiB) blob changed in the content store after the proposal was made is refused at
/// apply time; nothing is written.
#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn arv20_a_tampered_large_blob_is_never_applied() {
    let h = start(None);
    let sid = h.session();
    let ws = workspace_of(&h.events(&sid, 0));
    std::fs::create_dir_all(ws.join("assets")).unwrap();
    std::fs::write(ws.join("assets/big.bin"), vec![7u8; 9 * 1024 * 1024]).unwrap();
    let before = scene(&h);
    let p = h.proposal_with(&sid, "TAMPER", 1);
    let big =
        p["changes"].as_array().unwrap().iter().find(|c| c["path"] == "assets/big.bin").expect("the large file is in the proposal").clone();
    assert!(big["flags"].to_string().contains("large file"), "{big}");
    let d = big["new_digest"].as_str().unwrap();
    let blob = find_path(&h.roots(), "/blobs").unwrap().join(&d[..2]).join(d);
    let mut bytes = std::fs::read(&blob).expect("the large blob is stored");
    bytes[4 * 1024 * 1024] ^= 0xff;
    std::fs::write(&blob, &bytes).unwrap();
    let (st, v) = h.approve(p["id"].as_str().unwrap());
    assert_ne!(st, 200, "a tampered blob was applied: {v}");
    assert!(!h.project.join("assets/big.bin").exists(), "the tampered file reached the project");
    assert_eq!(scene(&h), before, "no other file of the proposal was written");
    let s = h.ok("GET", &format!("/api/proposals/{}", p["id"].as_str().unwrap()), None)["proposal"]["status"].clone();
    assert_ne!(s, "applied");
}
