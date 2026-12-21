//! The main flows: turns, proposals and approvals, cancel and crash recovery, artifacts, auth and MCP revisions.

use super::*;

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn turn_streams_ordered_events_and_creates_a_proposal_without_touching_the_project() {
    let h = start(None);
    let before = scene(&h);
    let sid = h.session();
    h.prompt(&sid, "Change the kicker to \"FRESH TODAY\"");
    let e = h.turns_ended(&sid, 1);
    let k = kinds(&e);
    for want in [
        "session.created",
        "turn.started",
        "provider.ready",
        "session.attached",
        "plan",
        "message.chunk",
        "tool.call",
        "tool.update",
        "mosio.tool.started",
        "proposal.created",
        "usage",
        "turn.ended",
    ] {
        assert!(k.iter().any(|x| x == want), "missing {want} in {k:?}");
    }
    let seqs: Vec<u64> = e.iter().map(|x| x["seq"].as_u64().unwrap()).collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "seq must be gapless and increasing: {seqs:?}");
    assert_eq!(last_of(&e, "turn.ended")["data"]["stop_reason"], "end_turn");
    let usage = last_of(&e, "usage");
    assert_eq!(usage["data"]["used"], 2400);
    assert!(usage["data"]["cost"].is_null(), "cost is only reported when the provider sends it");
    let p = &last_of(&e, "proposal.created")["data"];
    assert_eq!(p["status"], "pending");
    assert_eq!(p["changes"][0]["path"], "scenes/01-hook.html");
    assert!(p["diff"]["changes"].to_string().contains("FRESH TODAY"));
    assert_eq!(scene(&h), before, "the real project must be untouched until approval");
    // replay with since returns only newer events: it starts with the two that followed `since` (the session may have
    // appended more after turn.ended by the time it is asked, so the count is not fixed)
    let since = seqs[seqs.len() - 3];
    let tail = h.events(&sid, since);
    let tail_seqs: Vec<u64> = tail.iter().map(|x| x["seq"].as_u64().unwrap()).collect();
    assert!(
        tail_seqs.len() >= 2 && tail_seqs[..2] == seqs[seqs.len() - 2..],
        "{tail_seqs:?} after {since}, expected {:?} first",
        &seqs[seqs.len() - 2..]
    );
    assert!(tail_seqs.iter().all(|s| *s > since), "{tail_seqs:?}");
    // protocol inspector captured raw ACP traffic
    let proto = h.ok("GET", &format!("/api/sessions/{sid}/protocol"), None);
    assert!(proto["messages"].to_string().contains("\"initialize\""));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn approve_applies_with_revisions_and_revert_restores() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "Change the kicker to \"FRESH TODAY\"");
    let e = h.turns_ended(&sid, 1);
    let pid = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    let before = scene(&h);
    let (st, v) = h.approve(&pid);
    assert_eq!(st, 200, "{v}");
    let p = v["proposal"].clone();
    assert_eq!(p["status"], "applied");
    assert!(scene(&h).contains("FRESH TODAY"));
    let log = h.core(&["log", h.project.to_str().unwrap()]);
    let msgs = log["revisions"].to_string();
    assert!(msgs.contains("before agent proposal") && msgs.contains(&format!("({pid})")), "{msgs}");
    assert_eq!(log["head"], p["applied_revision"]);
    // idempotent
    assert_eq!(h.approve(&pid).1["proposal"]["status"], "applied");
    let r = h.ok("POST", &format!("/api/proposals/{pid}/revert"), None);
    assert_eq!(r["proposal"]["status"], "reverted");
    assert_eq!(scene(&h), before);
    let e = h.events(&sid, 0);
    assert!(e.iter().filter(|x| x["kind"] == "proposal.updated").count() >= 2);
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn a_human_edit_of_another_element_is_merged_with_the_proposal() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "Change the kicker to \"AGENT TEXT\"");
    let e = h.turns_ended(&sid, 1);
    let pid = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    // the project moved on in the same file, in an element the agent did not touch
    let human = scene(&h).replace("Cold brew, ready in the morning.", "HUMAN CAPTION");
    std::fs::write(h.project.join("scenes/01-hook.html"), &human).unwrap();
    let (st, v) = h.approve(&pid);
    assert_eq!(st, 200, "{v}");
    let now = scene(&h);
    assert!(now.contains("AGENT TEXT") && now.contains("HUMAN CAPTION"), "both changes are in the file:\n{now}");
    assert!(!now.contains("<<<<<<<"));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn human_edit_after_the_proposal_is_a_conflict_and_is_never_overwritten() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "Change the kicker to \"AGENT TEXT\"");
    let e = h.turns_ended(&sid, 1);
    let pid = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    let human = scene(&h).replace("NEW THIS SEASON", "HUMAN TEXT");
    std::fs::write(h.project.join("scenes/01-hook.html"), &human).unwrap();
    let (st, v) = h.approve(&pid);
    assert_eq!(st, 409, "{v}");
    assert_eq!(v["error"]["code"], "E_REVISION_CONFLICT");
    assert_eq!(scene(&h), human, "human change kept");
    assert_eq!(h.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"]["status"], "conflict");
    // rebase makes the workspace see the human change; a new proposal then applies cleanly
    h.ok("POST", &format!("/api/sessions/{sid}/rebase"), None);
    h.prompt(&sid, "Change the kicker to \"AGENT AGAIN\"");
    let e = h.turns_ended(&sid, 2);
    let pid2 = last_of(&e, "proposal.created")["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(h.approve(&pid2).0, 200);
    assert!(scene(&h).contains("AGENT AGAIN"));
    assert!(h.ok("POST", &format!("/api/proposals/{pid}/reject"), None)["proposal"]["status"] == "rejected");
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn apply_from_the_agent_requires_human_approval() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "apply: set the kicker to \"APPROVED\"");
    let e = h.wait_for(&sid, |e| e.iter().any(|x| x["kind"] == "permission.requested"));
    let req = last_of(&e, "permission.requested")["data"].clone();
    assert_eq!(req["key"], "tool:apply_project_patch");
    assert_eq!(req["class"], "write_project");
    let opts = req["options"].to_string();
    assert!(!opts.contains("allow_always"), "project writes never offer always-allow: {opts}");
    assert!(!scene(&h).contains("APPROVED"));
    // wrong option id is rejected, a valid one resolves it once
    let rid = req["request_id"].as_str().unwrap();
    assert_eq!(h.call("POST", &format!("/api/sessions/{sid}/permissions/{rid}"), Some(json!({ "option_id": "bogus" }))).0, 400);
    h.ok("POST", &format!("/api/sessions/{sid}/permissions/{rid}"), Some(json!({ "option_id": "allow_once" })));
    assert_eq!(h.call("POST", &format!("/api/sessions/{sid}/permissions/{rid}"), Some(json!({ "option_id": "allow_once" }))).0, 409);
    let e = h.turns_ended(&sid, 1);
    assert!(scene(&h).contains("APPROVED"));
    assert_eq!(last_of(&e, "permission.resolved")["data"]["outcome"], "allowed");
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn denied_and_expired_approvals_do_not_write() {
    let h = start(Some(
        json!({ "read": "allow", "write_workspace": "allow", "write_project": "ask", "render": "ask", "network": "ask", "execute": "deny", "other": "ask", "approval_ttl_s": 1 }),
    ));
    let sid = h.session();
    // execute is denied by policy without asking
    h.prompt(&sid, "permission please");
    let e = h.turns_ended(&sid, 1);
    let r = last_of(&e, "permission.resolved");
    assert_eq!(r["data"]["outcome"], "denied");
    assert_eq!(r["data"]["by"], "policy");
    assert!(e.iter().any(|x| x["kind"] == "message.chunk" && x["data"]["text"].as_str().unwrap_or("").contains("not")));
    // apply request expires after 1 s
    h.prompt(&sid, "apply \"EXPIRED\"");
    let e = h.turns_ended(&sid, 2);
    assert!(e.iter().any(|x| x["kind"] == "permission.resolved" && x["data"]["outcome"] == "expired"));
    assert!(!scene(&h).contains("EXPIRED"));
    let audit = std::fs::read_to_string(find_path(&h.roots(), "/audit.jsonl").expect("audit log")).unwrap();
    assert!(audit.contains("\"expired\"") && audit.contains("\"denied\""));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn cancel_stops_the_turn_and_session_continues() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "slow please");
    h.wait_for(&sid, |e| e.iter().filter(|x| x["kind"] == "message.chunk").count() >= 2);
    let (st, v) = h.call("POST", &format!("/api/sessions/{sid}/prompt"), Some(json!({ "text": "second" })));
    assert_eq!((st, v["error"]["code"].as_str()), (409, Some("E_TURN_ACTIVE")));
    assert_eq!(h.ok("POST", &format!("/api/sessions/{sid}/cancel"), None)["cancelled"], true);
    let e = h.turns_ended(&sid, 1);
    assert_eq!(last_of(&e, "turn.ended")["data"]["stop_reason"], "cancelled");
    let chunks = e.iter().filter(|x| x["kind"] == "message.chunk").count();
    assert!(chunks < 40, "cancel must stop streaming early ({chunks})");
    h.prompt(&sid, "storyboard");
    let e = h.turns_ended(&sid, 2);
    assert_eq!(last_of(&e, "turn.ended")["data"]["stop_reason"], "end_turn");
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn provider_crash_is_reported_and_the_next_prompt_resumes() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "crash now");
    let e = h.turns_ended(&sid, 1);
    assert!(e.iter().any(|x| x["kind"] == "provider.exited"));
    assert_eq!(last_of(&e, "error")["data"]["code"], "E_PROVIDER_EXITED");
    assert_eq!(last_of(&e, "error")["data"]["retryable"], true);
    h.prompt(&sid, "storyboard");
    let e = h.turns_ended(&sid, 2);
    let attached: Vec<&Value> = e.iter().filter(|x| x["kind"] == "session.attached").collect();
    assert_eq!(attached.len(), 2);
    assert_eq!(attached[1]["data"]["strategy"], "resume", "the mock advertises sessionCapabilities.resume");
    assert_eq!(last_of(&e, "turn.ended")["data"]["stop_reason"], "end_turn");
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn agent_file_writes_are_confined_to_the_workspace() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "write file");
    h.turns_ended(&sid, 1);
    let ws = workspace_of(&h.events(&sid, 0));
    assert!(ws.join("notes/agent-notes.md").is_file());
    assert!(!h.project.join("notes").exists(), "the real project is untouched");
    h.prompt(&sid, "outside");
    let e = h.turns_ended(&sid, 2);
    assert!(!ws.parent().unwrap().join("escape.txt").exists());
    assert!(e.iter().any(|x| x["kind"] == "message.chunk" && x["data"]["text"].as_str().unwrap_or("").contains("refused")));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn artifacts_are_versioned_and_need_explicit_approval() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "storyboard");
    let e = h.turns_ended(&sid, 1);
    let a = last_of(&e, "artifact.created")["data"].clone();
    assert_eq!((a["kind"].as_str(), a["status"].as_str(), a["version"].as_u64()), (Some("storyboard"), Some("proposed"), Some(1)));
    let aid = a["id"].as_str().unwrap();
    let mut data = a["data"].clone();
    data["frames"][0]["title"] = json!("Hook (human)");
    let v2 = h.ok("PUT", &format!("/api/artifacts/{aid}"), Some(json!({ "base_version": 1, "data": data, "note": "renamed" })));
    assert_eq!(v2["artifact"]["version"], 2);
    let (st, v) = h.call("PUT", &format!("/api/artifacts/{aid}"), Some(json!({ "base_version": 1, "data": data })));
    assert_eq!((st, v["error"]["code"].as_str()), (409, Some("E_STALE_VERSION")));
    let (st, _) = h.call("PUT", &format!("/api/artifacts/{aid}"), Some(json!({ "base_version": 2, "data": { "frames": [{ "id": "x", "title": "t", "description": "d", "image": { "uri": "https://tracker.example/p.png" } }] } })));
    assert_eq!(st, 400, "remote media URLs are rejected");
    h.ok("POST", &format!("/api/artifacts/{aid}/select"), Some(json!({ "option": "f2" })));
    let ap = h.ok("POST", &format!("/api/artifacts/{aid}/approve"), Some(json!({})));
    assert_eq!((ap["artifact"]["status"].as_str(), ap["artifact"]["approved_version"].as_u64()), (Some("approved"), Some(2)));
    let e = h.events(&sid, 0);
    assert!(e.iter().filter(|x| x["kind"] == "artifact.updated").count() >= 3);
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn auth_origin_and_cross_session_isolation() {
    let h = start(None);
    let sid = h.session();
    let other = h.session();
    assert_eq!(http(h.port, "GET", "/api/sessions", &[], None).0, 401);
    assert_eq!(http(h.port, "GET", "/api/sessions", &[("Authorization", "Bearer nope")], None).0, 401);
    let auth = format!("Bearer {}", h.token);
    assert_eq!(http(h.port, "GET", "/api/sessions", &[("Authorization", &auth), ("Origin", "https://evil.example")], None).0, 403);
    assert_eq!(http(h.port, "GET", "/api/sessions", &[("Authorization", &auth), ("Origin", "http://127.0.0.1:5180")], None).0, 200);
    let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    assert_eq!(http(h.port, "POST", &format!("/mcp/{sid}"), &[("Authorization", "Bearer wrong")], Some(&init)).0, 401);
    // the host token is not an MCP token
    assert_eq!(http(h.port, "POST", &format!("/mcp/{sid}"), &[("Authorization", &auth)], Some(&init)).0, 401);
    assert_eq!(h.call("GET", "/api/sessions/..%2F..%2Fetc", None).0, 404);
    assert_eq!(h.call("GET", "/api/files?path=../../etc/passwd", None).0, 400);
    assert_eq!(h.call("GET", "/api/files?path=mosio.json", None).0, 403);
    // idempotent prompt by client_msg_id
    h.ok("POST", &format!("/api/sessions/{other}/prompt"), Some(json!({ "text": "storyboard", "client_msg_id": "m1" })));
    h.turns_ended(&other, 1);
    assert_eq!(
        h.call("POST", &format!("/api/sessions/{other}/prompt"), Some(json!({ "text": "storyboard", "client_msg_id": "m1" }))).0,
        409
    );
    assert_eq!(h.ok("GET", "/api/sessions", None)["sessions"].as_array().unwrap().len(), 2);
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn host_restart_recovers_interrupted_sessions_and_keeps_history() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "slow");
    h.wait_for(&sid, |e| e.iter().filter(|x| x["kind"] == "message.chunk").count() >= 3);
    let before = h.events(&sid, 0).len();
    let mut h = h;
    let (dir, project) = h.crash();
    let h2 = start_on(dir, project, None);
    let meta = h2.ok("GET", &format!("/api/sessions/{sid}"), None);
    assert_eq!(meta["session"]["state"], "interrupted");
    let e = h2.events(&sid, 0);
    assert!(e.len() > before);
    assert_eq!(last_of(&e, "session.state")["data"]["state"], "interrupted");
    h2.prompt(&sid, "storyboard");
    let e = h2.turns_ended(&sid, 1);
    assert_eq!(last_of(&e, "turn.ended")["data"]["stop_reason"], "end_turn");
    // fork copies history and gets its own workspace
    let f = h2.ok("POST", &format!("/api/sessions/{sid}/fork"), Some(json!({})));
    let fid = f["session"]["id"].as_str().unwrap();
    let fe = h2.events(fid, 0);
    assert!(fe.iter().any(|x| x["kind"] == "turn.started"));
    assert!(workspace_of(&fe).join("mosio.json").is_file());
}

fn handshake_thought(e: &[Value]) -> String {
    e.iter()
        .filter(|x| x["kind"] == "message.chunk" && x["data"]["role"] == "thought")
        .map(|x| x["data"]["text"].as_str().unwrap_or("").to_string())
        .find(|t| t.starts_with("mcp handshake"))
        .unwrap_or_default()
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn mcp_initialize_based_revision_works_end_to_end() {
    let h = start(None);
    let sid = h.session();
    h.prompt(&sid, "Change the kicker to \"LEGACY MCP\"");
    let e = h.turns_ended(&sid, 1);
    let t = handshake_thought(&e);
    assert!(t.contains("initialize") && t.contains("2025-06-18"), "{t}");
    assert!(last_of(&e, "proposal.created")["data"]["diff"].to_string().contains("LEGACY MCP"));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn mcp_stateless_2026_07_28_revision_works_end_to_end() {
    let h = start_with(None, &[("MOCK_AGENT_MCP", "2026-07-28")]);
    let sid = h.session();
    h.prompt(&sid, "Change the kicker to \"STATELESS MCP\"");
    let e = h.turns_ended(&sid, 1);
    let t = handshake_thought(&e);
    assert!(t.contains("server/discover") && t.contains("2026-07-28"), "{t}");
    assert!(e.iter().filter(|x| x["kind"] == "mosio.tool.finished").all(|x| x["data"]["ok"] == true), "{:?}", kinds(&e));
    assert!(last_of(&e, "proposal.created")["data"]["diff"].to_string().contains("STATELESS MCP"));
}

#[test]
#[ignore = "needs agent-ci environment (scripts/agent-ci.sh)"]
fn mcp_endpoint_rejects_requests_without_the_session_token_for_both_revisions() {
    let h = start(None);
    let sid = h.session();
    let legacy = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "x", "version": "0" } } });
    let auth = format!("Bearer {}", h.token);
    assert_eq!(
        http(
            h.port,
            "POST",
            &format!("/mcp/{sid}"),
            &[("Authorization", &auth), ("Accept", "application/json, text/event-stream")],
            Some(&legacy)
        )
        .0,
        401
    );
    let stateless = json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": { "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } } });
    assert_eq!(
        http(
            h.port,
            "POST",
            &format!("/mcp/{sid}"),
            &[("MCP-Protocol-Version", "2026-07-28"), ("Mcp-Method", "server/discover")],
            Some(&stateless)
        )
        .0,
        401
    );
}
