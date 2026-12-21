//! A session's agent connection: running a turn, connecting and authenticating, and handling what the agent sends.

use super::*;

impl Host {
    pub(super) async fn run_turn(self: &Arc<Self>, s: &Arc<Session>, turn_id: &str, text: &str) -> AResult<Value> {
        let cancel = lock(&s.turn).as_ref().map(|t| t.cancel.clone()).unwrap_or_default();
        let conn = tokio::select! {
            c = self.ensure_conn(s) => c?,
            _ = cancel.cancelled() => return Err(AgentError::new(E_CANCELLED, "cancelled before the agent was ready")),
        };
        let mut blocks = Vec::new();
        if s.needs_history.swap(false, Ordering::SeqCst)
            && let Some(t) = s.transcript(6000)
        {
            blocks.push(acp::text_block(&t));
        }
        let ctx = s.context();
        if let Some(p) = ctx.preamble(&self.cfg.budget) {
            blocks.push(acp::text_block(&p));
        }
        blocks.push(acp::text_block(text));
        let ws = s.workspace();
        for a in ctx.attachments.iter().filter(|a| matches!(a.kind.as_str(), "frame" | "image" | "video" | "asset" | "diagnostics")) {
            if let Ok(p) = permission::confine(&ws, &a.reference) {
                let mime = match p.extension().and_then(|e| e.to_str()) {
                    Some("png") => Some("image/png"),
                    Some("jpg" | "jpeg") => Some("image/jpeg"),
                    Some("mp4") => Some("video/mp4"),
                    Some("json") => Some("application/json"),
                    _ => None,
                };
                blocks.push(acp::resource_link(&format!("file://{}", p.display()), &a.label, mime));
            }
        }
        let params = json!({ "sessionId": conn.agent_session(), "prompt": blocks });
        let fut = conn.peer.request("session/prompt", params, None);
        tokio::pin!(fut);
        let mut timed_out = false;
        let res = tokio::select! {
            r = &mut fut => r,
            _ = cancel.cancelled() => self.wind_down(s, &conn, &mut fut).await,
            _ = tokio::time::sleep(self.cfg.turn_timeout) => { timed_out = true; self.wind_down(s, &conn, &mut fut).await }
        };
        let _ = turn_id;
        conn.caught_up(Duration::from_secs(2)).await;
        match res {
            Ok(v) => {
                let stop = v.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn").to_string();
                let mut out = json!({ "stop_reason": stop });
                // Token usage only when the provider reports it (unstable PromptResponse.usage); never estimated.
                if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                    out["usage"] = u.clone();
                }
                if timed_out {
                    return Err(AgentError::new(
                        E_TIMEOUT,
                        format!("the turn exceeded {} s and was cancelled", self.cfg.turn_timeout.as_secs()),
                    )
                    .retryable());
                }
                Ok(out)
            }
            Err(e) if e.code == E_PROVIDER_EXITED => {
                self.drop_conn(s, "the agent process exited during the turn").await;
                Err(AgentError::new(E_PROVIDER_EXITED, "the agent process stopped during the turn")
                    .retryable()
                    .fix("send the message again; the session resumes"))
            }
            Err(e) => Err(e),
        }
    }

    /// After cancel or timeout: send `session/cancel`, cancel open permission requests, wait for the agent to end the
    /// turn (it must answer `cancelled`), and kill it if it does not within the grace period.
    pub(super) async fn wind_down(
        &self,
        s: &Arc<Session>,
        conn: &Arc<Conn>,
        fut: &mut std::pin::Pin<&mut impl std::future::Future<Output = AResult<Value>>>,
    ) -> AResult<Value> {
        let _ = conn.peer.notify("session/cancel", json!({ "sessionId": conn.agent_session() }));
        let pending: Vec<(String, PendingPermission)> = lock(&s.perms).drain().collect();
        for (rid, p) in pending {
            let _ = p.tx.send(None);
            s.emit(s.turn_id().as_deref(), "permission.resolved", json!({ "request_id": rid, "outcome": "cancelled", "by": "cancel" }));
        }
        match tokio::time::timeout(self.cfg.cancel_grace, fut.as_mut()).await {
            Ok(r) => r,
            Err(_) => {
                self.drop_conn(s, "the agent did not stop after session/cancel; process killed").await;
                Ok(json!({ "stopReason": "cancelled" }))
            }
        }
    }

    pub(super) async fn drop_conn(&self, s: &Arc<Session>, reason: &str) {
        if let Some(c) = s.conn.lock().await.take() {
            let mut p = c.process.lock().await;
            p.terminate(self.cfg.kill_grace).await;
            let tail: Vec<String> = lock(&p.stderr_tail).iter().cloned().collect();
            let code = p.child.try_wait().ok().flatten().and_then(|st| st.code());
            s.emit(s.turn_id().as_deref(), "provider.exited", json!({ "reason": reason, "exit_code": code, "stderr_tail": tail }));
        }
        if s.turn_id().is_some() {
            s.set_state(SessionState::Interrupted, Some(reason));
        }
    }

    pub(super) fn mcp_servers(&self, s: &Session, caps: &AgentCaps) -> Vec<Value> {
        let url = format!("{}/mcp/{}", self.cfg.mcp_base_url.trim_end_matches('/'), s.id);
        let srv = if caps.mcp_http {
            McpServer::Http { name: "mosio".into(), url, headers: vec![("Authorization".into(), format!("Bearer {}", s.mcp_token))] }
        } else {
            // Baseline stdio: a tiny proxy that forwards to the same HTTP endpoint.
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "mosio-agent".into());
            McpServer::Stdio {
                name: "mosio".into(),
                command: exe,
                args: vec!["mcp-stdio".into(), "--url".into(), url],
                env: vec![("MOSIO_MCP_TOKEN".into(), s.mcp_token.clone())],
            }
        };
        vec![srv.to_json()]
    }

    /// Start the provider if needed, negotiate capabilities and attach an agent session (resume / load / new).
    pub(super) async fn ensure_conn(self: &Arc<Self>, s: &Arc<Session>) -> AResult<Arc<Conn>> {
        let mut slot = s.conn.lock().await;
        if let Some(c) = slot.as_ref()
            && !c.peer.is_closed()
        {
            return Ok(c.clone());
        }
        *slot = None;
        s.set_state(SessionState::Starting, None);
        let meta = s.meta();
        let spec = provider::find(&self.cfg.providers, &meta.provider)?;
        let ws = s.workspace();
        let project = self.cfg.project.clone();
        let (home, run) = (store::home_dir(&project, &s.id), store::run_dir(&project, &s.id));
        let s_eg = s.clone();
        let on_egress: provider::EgressHook = Arc::new(move |authority: &str, ok: bool| {
            s_eg.emit(s_eg.turn_id().as_deref(), "egress", crate::jail::decision_event(authority, ok));
            store::audit(&s_eg.meta().project, "egress", json!({ "session": s_eg.id, "authority": authority, "allowed": ok }));
        });
        let mcp_port = self.cfg.mcp_base_url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(7421);
        let cx = provider::SpawnCtx {
            jail: &self.cfg.jail,
            workspace: &ws,
            home: &home,
            run: &run,
            mcp_port,
            egress_extra: self.cfg.egress_extra.clone(),
            on_egress,
        };
        let (mut process, stdout, stdin) = provider::spawn(&spec, &cx, &[])?;
        let (ttx, mut trx) = tokio::sync::mpsc::unbounded_channel::<Traffic>();
        let (peer, inbox) = Peer::start(stdout, stdin, Some(ttx));
        {
            let s2 = s.clone();
            tokio::spawn(async move {
                while let Some(t) = trx.recv().await {
                    lock(&s2.journal).protocol(t.outbound, &t.message);
                }
            });
        }
        let init =
            peer.request("initialize", acp::initialize_params(mosio_telemetry::release_version!()), Some(self.cfg.request_timeout)).await;
        let caps = match init.and_then(|v| acp::parse_initialize(&v)) {
            Ok(c) => c,
            Err(e) => {
                process.terminate(self.cfg.kill_grace).await;
                return Err(e);
            }
        };
        s.emit(None, "provider.ready", json!({ "provider": spec.id, "capabilities": caps }));
        let servers = self.mcp_servers(s, &caps);
        let conn = Arc::new(Conn {
            peer: peer.clone(),
            caps: caps.clone(),
            agent_session: Mutex::new(String::new()),
            process: tokio::sync::Mutex::new(process),
            suppress: AtomicBool::new(false),
            handled: Default::default(),
            handled_tick: tokio::sync::Notify::new(),
        });
        self.clone().pump(s.clone(), conn.clone(), inbox);
        let strategy = acp::attach_strategy(&caps, meta.provider_session_id.is_some());
        if let (Attach::Resume | Attach::Load, Some(psid)) = (strategy, meta.provider_session_id.clone()) {
            // session/load replays the history as session/update before answering; Mosio already has it.
            conn.suppress.store(strategy == Attach::Load, Ordering::SeqCst);
            let r = peer
                .request(
                    acp::method_for(strategy),
                    json!({ "sessionId": psid, "cwd": ws, "mcpServers": servers }),
                    Some(self.cfg.request_timeout),
                )
                .await;
            conn.suppress.store(false, Ordering::SeqCst);
            match r {
                Ok(resp) => {
                    *lock(&conn.agent_session) = psid.clone();
                    s.emit(None, "session.attached", json!({ "strategy": strategy, "agent_session": psid, "modes": resp.get("modes"), "config_options": resp.get("configOptions") }));
                    *slot = Some(conn.clone());
                    return Ok(conn);
                }
                Err(e) => {
                    s.emit(None, "notice", json!({ "level": "warning", "text": format!("could not {} the agent session ({}); starting a new one primed with the Mosio history", acp::method_for(strategy), e.message) }));
                }
            }
        }
        let new_session = || peer.request("session/new", json!({ "cwd": ws, "mcpServers": servers }), Some(self.cfg.request_timeout));
        let mut r = new_session().await;
        if let Err(e) = &r
            && is_auth_required(e)
            && let Some(m) = self.auth_method(&spec, &caps)
        {
            // ACP `authenticate` with the advertised method whose credential the host has.
            match peer.request("authenticate", json!({ "methodId": m }), Some(self.cfg.request_timeout)).await {
                Ok(_) => {
                    s.emit(None, "notice", json!({ "level": "info", "text": format!("authenticated with the agent's {m} method") }));
                    r = new_session().await;
                }
                Err(e) => r = Err(e),
            }
        }
        let sid = match r.map(|resp| (resp.get("sessionId").and_then(Value::as_str).map(str::to_string), resp)) {
            Ok((Some(sid), resp)) => (sid, resp),
            Ok((None, _)) => {
                conn.process.lock().await.terminate(self.cfg.kill_grace).await;
                return Err(AgentError::new(E_PROVIDER_PROTOCOL, "session/new returned no sessionId"));
            }
            Err(e) => {
                conn.process.lock().await.terminate(self.cfg.kill_grace).await;
                return Err(self.map_auth(e, &caps));
            }
        };
        let (sid, resp) = sid;
        if meta.provider_session_id.is_some() {
            // The previous agent session could not be resumed or loaded: prime the new one with the transcript.
            s.needs_history.store(true, Ordering::SeqCst);
        }
        *lock(&conn.agent_session) = sid.clone();
        lock(&s.meta).provider_session_id = Some(sid.clone());
        let _ = store::save_meta(&s.meta());
        s.emit(None, "session.attached", json!({ "strategy": Attach::New, "agent_session": sid, "fallback_from": if strategy == Attach::New { Value::Null } else { json!(strategy) }, "modes": resp.get("modes"), "config_options": resp.get("configOptions") }));
        *slot = Some(conn.clone());
        Ok(conn)
    }

    /// An advertised agent-run auth method the host can satisfy: the provider's credential variable is set.
    pub(super) fn auth_method(&self, spec: &ProviderSpec, caps: &AgentCaps) -> Option<String> {
        let has_credential = spec.env_pass.iter().any(|k| redact::is_secret_env(k) && std::env::var(k).is_ok_and(|v| !v.is_empty()));
        if !has_credential {
            return None;
        }
        let api =
            |m: &&acp::AuthMethod| m.kind == "agent" && (m.id.contains("api-key") || m.id.contains("api_key") || m.id.contains("apikey"));
        caps.auth_methods.iter().find(api).map(|m| m.id.clone())
    }

    pub(super) fn map_auth(&self, e: AgentError, caps: &AgentCaps) -> AgentError {
        if is_auth_required(&e) {
            AgentError::new(E_AUTH_REQUIRED, format!("the agent needs authentication: {}", e.message))
                .fix("set the provider's API key in the host environment (see the provider's auth notes); Mosio does not collect or store provider credentials")
                .details(json!({ "auth_methods": caps.auth_methods }))
        } else {
            e
        }
    }

    /// Route everything the agent sends to the host: updates, permission requests, fs requests, connection loss.
    pub(super) fn pump(self: Arc<Self>, s: Arc<Session>, conn: Arc<Conn>, mut inbox: tokio::sync::mpsc::UnboundedReceiver<Incoming>) {
        tokio::spawn(async move {
            while let Some(m) = inbox.recv().await {
                match m {
                    Incoming::Notification { method, params } if method == "session/update" => {
                        if !conn.suppress.load(Ordering::SeqCst) {
                            self.on_update(&s, &params);
                        }
                    }
                    Incoming::Notification { method, .. } => log::debug("acp.notification.ignored", json!({ "method": method })),
                    Incoming::Request { id, method, params } => {
                        let (h, s2, c2) = (self.clone(), s.clone(), conn.clone());
                        tokio::spawn(async move {
                            let r = h.on_request(&s2, &method, &params).await;
                            let _ = c2.peer.respond(id, r);
                        });
                    }
                    Incoming::Closed { reason } => {
                        let mine = s.conn.lock().await.as_ref().is_some_and(|c| Arc::ptr_eq(c, &conn));
                        if mine {
                            self.drop_conn(&s, &format!("agent connection closed: {reason}")).await;
                        }
                        break;
                    }
                }
                conn.handled.fetch_add(1, Ordering::SeqCst);
                conn.handled_tick.notify_waiters();
            }
        });
    }

    pub(super) fn on_update(&self, s: &Session, params: &Value) {
        let u = params.get("update").cloned().unwrap_or(Value::Null);
        let kind = u.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
        let turn = s.turn_id();
        let t = turn.as_deref();
        let text_of = |u: &Value| u.pointer("/content/text").and_then(Value::as_str).map(str::to_string);
        match kind {
            "agent_message_chunk" | "agent_thought_chunk" | "user_message_chunk" => {
                let role = match kind {
                    "agent_message_chunk" => "agent",
                    "agent_thought_chunk" => "thought",
                    _ => "user",
                };
                let mut d = json!({ "role": role, "message_id": u.get("messageId") });
                match text_of(&u) {
                    Some(x) => d["text"] = json!(x),
                    None => d["content"] = u.get("content").cloned().unwrap_or(Value::Null),
                }
                s.emit(t, "message.chunk", d);
            }
            "tool_call" => {
                if let (Some(id), Some(k)) = (u.get("toolCallId").and_then(Value::as_str), u.get("kind").and_then(Value::as_str)) {
                    lock(&s.tool_kinds).insert(id.into(), k.into());
                }
                s.emit(t, "tool.call", tool_fields(&u));
            }
            "tool_call_update" => {
                s.emit(t, "tool.update", tool_fields(&u));
            }
            "plan" => {
                s.emit(t, "plan", json!({ "entries": u.get("entries") }));
            }
            "plan_update" | "plan_removed" => {
                s.emit(t, "plan", json!({ "op": kind, "update": u }));
            }
            "usage_update" => {
                // Reported by the provider only; cost appears only when the provider sends it.
                s.emit(t, "usage", json!({ "used": u.get("used"), "size": u.get("size"), "cost": u.get("cost") }));
            }
            "notice" => {
                s.emit(t, "notice", u);
            }
            "current_mode_update" | "config_option_update" | "available_commands_update" | "session_info_update" => {
                s.emit(t, "session.info", json!({ "update": kind, "data": u }));
            }
            _ => {
                s.emit(t, "provider.update", json!({ "update": kind, "data": u }));
            }
        }
    }

    pub(super) async fn on_request(&self, s: &Arc<Session>, method: &str, params: &Value) -> Result<Value, RpcError> {
        let ws = s.workspace();
        let map = |e: AgentError| RpcError { code: -32602, message: e.to_string(), data: Some(json!({ "code": e.code })) };
        match method {
            "session/request_permission" => {
                let tc = params.get("toolCall").cloned().unwrap_or(Value::Null);
                let tcid = tc.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
                let kind = tc
                    .get("kind")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| lock(&s.tool_kinds).get(&tcid).cloned())
                    .unwrap_or_else(|| "other".into());
                let locs: Vec<String> = tc
                    .get("locations")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.get("path").and_then(Value::as_str).map(str::to_string))
                    .collect();
                // No location means "somewhere": treated as outside the workspace.
                let in_ws = !locs.is_empty() && locs.iter().all(|p| permission::confine_lexical(&ws, p).is_ok());
                let class = permission::classify_acp_kind(&kind, in_ws);
                let options = params.get("options").cloned().unwrap_or(json!([]));
                let key = permission::grant_key(class, &kind, &locs);
                let choice =
                    self.decide(s, "acp", &key, class, json!({ "tool_call": tc, "kind": kind, "locations": locs }), options.clone()).await;
                Ok(acp::permission_outcome(choice.as_deref()))
            }
            "fs/read_text_file" => {
                let rel = permission::confine_lexical(&ws, params.get("path").and_then(Value::as_str).unwrap_or("")).map_err(map)?;
                let bytes = crate::snapshot::read_confined(&ws, &rel).map_err(map)?;
                if bytes.len() > 4 * 1024 * 1024 {
                    return Err(RpcError::new(-32602, "file larger than 4 MiB"));
                }
                let text = String::from_utf8(bytes).map_err(|_| RpcError::new(-32602, "not a UTF-8 text file"))?;
                let line = params.get("line").and_then(Value::as_u64).map(|l| l.max(1) as usize);
                let limit = params.get("limit").and_then(Value::as_u64).map(|l| l as usize);
                let content = match (line, limit) {
                    (None, None) => text,
                    (l, n) => text.lines().skip(l.unwrap_or(1) - 1).take(n.unwrap_or(usize::MAX)).collect::<Vec<_>>().join("\n"),
                };
                Ok(json!({ "content": content }))
            }
            "fs/write_text_file" => {
                let rel = permission::confine_lexical(&ws, params.get("path").and_then(Value::as_str).unwrap_or("")).map_err(map)?;
                let content =
                    params.get("content").and_then(Value::as_str).ok_or_else(|| RpcError::invalid_params("content is required"))?;
                if content.len() > 4 * 1024 * 1024 {
                    return Err(RpcError::new(-32602, "content larger than 4 MiB"));
                }
                // Never `.mosio/`, `out/` or agent configuration; never through a symlink.
                crate::snapshot::confine_rel(&rel, false).map_err(map)?;
                let choice = self
                    .decide(
                        s,
                        "fs",
                        "fs:write",
                        Class::WriteWorkspace,
                        json!({ "path": rel, "bytes": content.len() }),
                        mosio_options(Class::WriteWorkspace),
                    )
                    .await;
                if choice.as_deref().is_none_or(|c| c.starts_with("reject")) {
                    return Err(RpcError::new(-32001, "write denied by the Mosio permission policy"));
                }
                let baseline = proposals::load_base(&self.cfg.project, &s.id).map(|b| b.files).unwrap_or_default();
                crate::authoring::exclusive(&ws, || crate::authoring::put(&ws, &baseline, &rel, content.as_bytes())).map_err(map)?;
                s.emit(s.turn_id().as_deref(), "workspace.changed", json!({ "path": rel, "bytes": content.len() }));
                Ok(Value::Null)
            }
            other => Err(RpcError::method_not_found(other)),
        }
    }
}
