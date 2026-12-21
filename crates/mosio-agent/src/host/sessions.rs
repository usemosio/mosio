//! The host's sessions: recovery, opening, creating and forking sessions, prompts, cancel and close.

use super::*;

impl Host {
    pub fn new(cfg: HostConfig) -> Arc<Host> {
        Arc::new_cyclic(|me| Host {
            cfg,
            sessions: Mutex::new(HashMap::new()),
            jobs: Jobs::default(),
            me: me.clone(),
            txns: Arc::default(),
            recovering: AtomicBool::new(false),
        })
    }

    /// Resolve interrupted applies in the background. Until it ends, session creation, fork, rebase and proposal
    /// decisions are refused (retryable), so nothing sees a half-applied project; everything else is served.
    pub fn start_recovery(self: &Arc<Self>) -> tokio::task::JoinHandle<usize> {
        self.recovering.store(true, Ordering::SeqCst);
        let h = self.clone();
        tokio::spawn(async move {
            // Cleared when the task ends in any way, a panic included, so the host never stays gated.
            struct Clear(Arc<Host>);
            impl Drop for Clear {
                fn drop(&mut self) {
                    self.0.recovering.store(false, Ordering::SeqCst);
                }
            }
            let _clear = Clear(h.clone());
            h.recover_proposals().await
        })
    }

    pub(super) fn ready(&self) -> AResult<()> {
        if self.recovering.load(Ordering::SeqCst) {
            return Err(AgentError::new(E_TURN_ACTIVE, "the host is still resolving an apply interrupted by the last stop")
                .retryable()
                .fix("try again in a moment"));
        }
        Ok(())
    }

    /// Load persisted sessions and mark any that were mid-turn as interrupted (crash/restart recovery).
    pub fn recover(self: &Arc<Self>) -> usize {
        let mut n = 0;
        for m in store::list_sessions(&self.cfg.project) {
            if let Ok(s) = self.open_session(m) {
                let st = s.meta().state;
                match st {
                    SessionState::Starting | SessionState::Running | SessionState::AwaitingPermission | SessionState::Cancelling => {
                        s.set_state(SessionState::Interrupted, Some("the host stopped during a turn; prompt again to resume"));
                        n += 1;
                    }
                    SessionState::Ready => s.set_state(SessionState::Idle, Some("host restarted")),
                    _ => {}
                }
            }
        }
        n
    }

    pub(super) fn open_session(&self, meta: SessionMeta) -> AResult<Arc<Session>> {
        if let Some(s) = lock(&self.sessions).get(&meta.id) {
            return Ok(s.clone());
        }
        let journal = Journal::open(&meta.project, &meta.id)?;
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        redact::register(&token);
        let s = Arc::new(Session {
            id: meta.id.clone(),
            needs_history: AtomicBool::new(meta.forked_from.is_some() && meta.provider_session_id.is_none()),
            meta: Mutex::new(meta),
            journal: Mutex::new(journal),
            tx: broadcast::channel(1024).0,
            conn: tokio::sync::Mutex::new(None),
            turn: Mutex::new(None),
            turn_prompt: Mutex::new(Vec::new()),
            perms: Mutex::new(HashMap::new()),
            context: Mutex::new(VisualContext::default()),
            tool_kinds: Mutex::new(HashMap::new()),
            mcp_token: token,
        });
        lock(&self.sessions).insert(s.id.clone(), s.clone());
        Ok(s)
    }

    pub fn session(&self, id: &str) -> AResult<Arc<Session>> {
        if let Some(s) = lock(&self.sessions).get(id) {
            return Ok(s.clone());
        }
        let m = store::load_meta(&self.cfg.project, id)?;
        self.open_session(m)
    }

    pub fn list(&self) -> Vec<SessionMeta> {
        store::list_sessions(&self.cfg.project)
    }

    pub async fn create_session(self: &Arc<Self>, provider_id: &str, title: Option<&str>) -> AResult<Arc<Session>> {
        self.ready()?;
        provider::find(&self.cfg.providers, provider_id)?;
        let id = new_id("ses");
        let now = store::now_ms();
        let meta = SessionMeta {
            id: id.clone(),
            project: self.cfg.project.clone(),
            provider: provider_id.into(),
            title: title.filter(|t| !t.trim().is_empty()).unwrap_or("New session").chars().take(120).collect(),
            created_ms: now,
            updated_ms: now,
            state: SessionState::Idle,
            provider_session_id: None,
            base_revision: None,
            forked_from: None,
            client_msg_ids: vec![],
            always_allow: vec![],
            always_deny: vec![],
            last_seq: 0,
        };
        store::save_meta(&meta)?;
        let base = proposals::sync_workspace(&self.cfg.project, &id)?.tree;
        let mut meta = meta;
        meta.base_revision = Some(base.clone());
        store::save_meta(&meta)?;
        let s = self.open_session(meta)?;
        s.emit(None, "session.created", json!({ "provider": provider_id, "title": s.meta().title, "base_revision": base, "workspace": store::workspace_dir(&self.cfg.project, &id) }));
        store::audit(&self.cfg.project, "session.created", json!({ "session": id, "provider": provider_id }));
        Ok(s)
    }

    /// Mosio-level fork: copy history up to `at_seq` and the workspace into a new session. The provider gets a new
    /// agent session primed with the transcript (ACP `session/fork` is unstable and not relied on).
    pub async fn fork_session(self: &Arc<Self>, src_id: &str, at_seq: Option<u64>) -> AResult<Arc<Session>> {
        self.ready()?;
        let src = self.session(src_id)?;
        let sm = src.meta();
        let at = at_seq.unwrap_or(sm.last_seq).min(sm.last_seq);
        let id = new_id("ses");
        let now = store::now_ms();
        let meta = SessionMeta {
            id: id.clone(),
            title: format!("{} (fork)", sm.title).chars().take(120).collect(),
            created_ms: now,
            updated_ms: now,
            state: SessionState::Idle,
            provider_session_id: None,
            forked_from: Some(store::ForkRef { session_id: src_id.into(), at_seq: at }),
            client_msg_ids: vec![],
            always_allow: vec![],
            always_deny: vec![],
            last_seq: 0,
            ..sm.clone()
        };
        store::save_meta(&meta)?;
        // Host copy with no-follow reads; the fork never inherits the source's workspace revision data.
        proposals::copy_workspace(&self.cfg.project, src_id, &id)?;
        let s = self.open_session(meta)?;
        for e in src.events_since(0).into_iter().filter(|e| e.seq <= at && e.kind != "session.created" && e.kind != "session.state") {
            s.emit_id(e.turn_id.as_deref(), &e.kind, e.data, Some(format!("fork:{}:{}", id, e.id)));
        }
        s.emit(None, "session.created", json!({ "provider": sm.provider, "title": s.meta().title, "forked_from": src_id, "at_seq": at, "base_revision": sm.base_revision, "workspace": store::workspace_dir(&self.cfg.project, &id) }));
        s.needs_history.store(true, Ordering::SeqCst);
        Ok(s)
    }

    pub fn set_context(&self, sid: &str, ctx: VisualContext) -> AResult<()> {
        ctx.validate(&self.cfg.budget)?;
        let s = self.session(sid)?;
        let chips = ctx.chips();
        *lock(&s.context) = ctx;
        s.emit(None, "context.updated", json!({ "chips": chips }));
        Ok(())
    }

    /// The model behind a provider, for the revisions its session makes: `MOSIO_AGENT_MODEL` (the operator's setting),
    /// else the model the provider is configured with, else `provider:<id>` (ACP does not report the model in use).
    pub(super) fn model_of(&self, provider: &str) -> Option<String> {
        if let Ok(m) = std::env::var("MOSIO_AGENT_MODEL")
            && !m.trim().is_empty()
        {
            return Some(m);
        }
        let spec = self.cfg.providers.iter().find(|p| p.id == provider)?;
        let configured =
            spec.env_set.iter().find(|(k, v)| matches!(k.as_str(), "ANTHROPIC_MODEL" | "OPENAI_MODEL" | "MODEL") && !v.is_empty());
        Some(configured.map_or_else(|| format!("provider:{provider}"), |(_, v)| v.clone()))
    }

    // ------------------------------------------------------------------------------------------------- turns

    /// Start a turn. Returns the turn id immediately; progress arrives as events. Idempotent on `client_msg_id`.
    pub fn prompt(self: &Arc<Self>, sid: &str, text: &str, ctx: Option<VisualContext>, client_msg_id: Option<&str>) -> AResult<String> {
        let s = self.session(sid)?;
        if text.trim().is_empty() || text.len() > 32_000 {
            return Err(AgentError::new(E_INVALID_ARGUMENT, "message must be 1..32000 characters"));
        }
        if let Some(c) = ctx {
            c.validate(&self.cfg.budget)?;
            *lock(&s.context) = c;
        }
        if let Some(cid) = client_msg_id {
            if !store::valid_id(cid) {
                return Err(AgentError::new(E_INVALID_ARGUMENT, "client_msg_id must be [A-Za-z0-9_-]{1,64}"));
            }
            let m = s.meta();
            if m.client_msg_ids.iter().any(|x| x == cid) {
                return Err(AgentError::new(E_ALREADY_RESOLVED, "this message was already sent").details(json!({ "client_msg_id": cid })));
            }
        }
        if s.meta().state == SessionState::Closed {
            return Err(AgentError::new(E_FORBIDDEN, "the session is closed"));
        }
        let turn_id = new_id("turn");
        *lock(&s.turn_prompt) = vec![text.to_string()];
        {
            let mut t = lock(&s.turn);
            if t.is_some() {
                return Err(AgentError::new(E_TURN_ACTIVE, "a turn is already running").fix("wait or cancel it"));
            }
            *t = Some(ActiveTurn { id: turn_id.clone(), cancel: Cancel::default() });
        }
        {
            let mut m = lock(&s.meta);
            if let Some(cid) = client_msg_id {
                m.client_msg_ids.push(cid.into());
                let n = m.client_msg_ids.len();
                if n > 500 {
                    m.client_msg_ids.drain(..n - 500);
                }
            }
        }
        let chips = s.context().chips();
        s.emit(Some(&turn_id), "turn.started", json!({ "text": text, "context": chips, "client_msg_id": client_msg_id }));
        s.set_state(SessionState::Running, None);
        let host = self.clone();
        let (s2, t2, text) = (s, turn_id.clone(), text.to_string());
        tokio::spawn(async move {
            let r = host.run_turn(&s2, &t2, &text).await;
            let ended = match r {
                Ok(v) => v,
                Err(e) => {
                    s2.error(&e);
                    json!({ "stop_reason": if e.code == E_CANCELLED { "cancelled" } else { "error" }, "error_code": e.code })
                }
            };
            s2.emit(Some(&t2), "turn.ended", ended);
            *lock(&s2.turn) = None;
            let has_conn = s2.conn.lock().await.is_some();
            let st = s2.meta().state;
            if !matches!(st, SessionState::Interrupted | SessionState::Failed | SessionState::Closed) {
                s2.set_state(if has_conn { SessionState::Ready } else { SessionState::Idle }, None);
            }
        });
        Ok(turn_id)
    }

    pub async fn cancel(&self, sid: &str) -> AResult<bool> {
        let s = self.session(sid)?;
        let c = lock(&s.turn).as_ref().map(|t| t.cancel.clone());
        self.jobs.cancel_session(sid);
        match c {
            Some(c) => {
                s.set_state(SessionState::Cancelling, None);
                c.cancel();
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn close(&self, sid: &str) -> AResult<()> {
        let s = self.session(sid)?;
        self.cancel(sid).await?;
        if let Some(c) = s.conn.lock().await.take() {
            if c.caps.close {
                let _ = c.peer.request("session/close", json!({ "sessionId": c.agent_session() }), Some(Duration::from_secs(5))).await;
            }
            c.process.lock().await.terminate(self.cfg.kill_grace).await;
        }
        s.set_state(SessionState::Closed, Some("closed by the user"));
        Ok(())
    }
}
