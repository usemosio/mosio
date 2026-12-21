//! Permissions, tool calls and proposals.

use super::*;

impl Host {
    /// Policy + human approval. Returns the selected option id, or None (cancelled / denied without a reject option).
    pub(super) async fn decide(
        &self,
        s: &Arc<Session>,
        source: &str,
        key: &str,
        class: Class,
        details: Value,
        options: Value,
    ) -> Option<String> {
        let allow_opt = |kinds: &[&str]| -> Option<String> {
            options
                .as_array()?
                .iter()
                .find(|o| o.get("kind").and_then(Value::as_str).is_some_and(|k| kinds.contains(&k)))?
                .get("optionId")?
                .as_str()
                .map(str::to_string)
        };
        let turn = s.turn_id();
        let meta = s.meta();
        let mut rule = if meta.always_deny.iter().any(|k| k == key) {
            Rule::Deny
        } else if meta.always_allow.iter().any(|k| k == key) && Policy::always_allowed(class) {
            Rule::Allow
        } else {
            self.cfg.policy.rule(class)
        };
        // Policy allow never picks a provider-side "always" option the human did not see.
        if rule == Rule::Allow && allow_opt(&["allow_once"]).is_none() {
            rule = Rule::Ask;
        }
        let audit = |outcome: &str, by: &str, opt: &Option<String>| {
            store::audit(
                &self.cfg.project,
                "permission",
                json!({ "session": s.id, "source": source, "key": key, "class": class, "outcome": outcome, "by": by, "option": opt, "details": details }),
            );
        };
        match rule {
            Rule::Allow => {
                let o = allow_opt(&["allow_once"]);
                audit("allowed", "policy", &o);
                s.emit(
                    turn.as_deref(),
                    "permission.resolved",
                    json!({ "request_id": null, "outcome": "allowed", "by": "policy", "class": class, "key": key }),
                );
                o
            }
            Rule::Deny => {
                let o = acp::reject_option(&options);
                audit("denied", "policy", &o);
                s.emit(
                    turn.as_deref(),
                    "permission.resolved",
                    json!({ "request_id": null, "outcome": "denied", "by": "policy", "class": class, "key": key, "details": details }),
                );
                o
            }
            Rule::Ask => {
                let rid = new_id("perm");
                let (tx, rx) = oneshot::channel();
                let mut ttl = Duration::from_secs(self.cfg.policy.approval_ttl_s);
                if source == "mosio" {
                    // An MCP tool call waits on this answer: expire before the client's tool timeout.
                    ttl = ttl.min(self.cfg.tool_approval_ttl);
                }
                // "always" options are not offered for classes that require per-action approval.
                let options = if Policy::always_allowed(class) {
                    options
                } else {
                    Value::Array(
                        options
                            .as_array()
                            .cloned()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|o| o.get("kind").and_then(Value::as_str) != Some("allow_always"))
                            .collect(),
                    )
                };
                lock(&s.perms).insert(rid.clone(), PendingPermission { options: options.clone(), tx });
                let prev = s.meta().state;
                // If the caller goes away (MCP client timeout or disconnect), the card is withdrawn.
                let mut guard = PermGuard { s: s.clone(), rid: rid.clone(), prev, armed: true };
                let requested_at = store::now_ms();
                s.set_state(SessionState::AwaitingPermission, None);
                s.emit(
                    turn.as_deref(),
                    "permission.requested",
                    json!({
                        "request_id": rid, "source": source, "class": class, "key": key, "details": details, "options": options,
                        // both ends of the approval window, for the expiry bar (additive fields).
                        "requested_at_ms": requested_at,
                        "expires_at_ms": requested_at + ttl.as_millis() as u64,
                    }),
                );
                let (choice, by) = match tokio::time::timeout(ttl, rx).await {
                    Ok(Ok(c)) => (c, "user"),
                    Ok(Err(_)) => (None, "cancel"),
                    Err(_) => {
                        lock(&s.perms).remove(&rid);
                        (acp::reject_option(&options), "expiry")
                    }
                };
                guard.armed = false;
                if s.meta().state == SessionState::AwaitingPermission {
                    s.set_state(if prev == SessionState::AwaitingPermission { SessionState::Running } else { prev }, None);
                }
                let kind_of = |id: &str| {
                    options
                        .as_array()
                        .and_then(|a| a.iter().find(|o| o.get("optionId").and_then(Value::as_str) == Some(id)))
                        .and_then(|o| o.get("kind"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                let k = choice.as_deref().map(kind_of).unwrap_or_default();
                if k == "allow_always" && Policy::always_allowed(class) {
                    let mut m = lock(&s.meta);
                    if !m.always_allow.iter().any(|x| x == key) {
                        m.always_allow.push(key.into());
                    }
                } else if k == "reject_always" {
                    let mut m = lock(&s.meta);
                    if !m.always_deny.iter().any(|x| x == key) {
                        m.always_deny.push(key.into());
                    }
                }
                let _ = store::save_meta(&s.meta());
                let outcome = if by == "expiry" {
                    "expired"
                } else if choice.is_none() {
                    "cancelled"
                } else if k.starts_with("allow") {
                    "allowed"
                } else {
                    "denied"
                };
                if by != "cancel" {
                    s.emit(
                        turn.as_deref(),
                        "permission.resolved",
                        json!({ "request_id": rid, "outcome": outcome, "option_id": choice, "option_kind": k, "by": by }),
                    );
                }
                audit(outcome, by, &choice);
                choice
            }
        }
    }

    /// Human answer to an approval request. Idempotent: a second answer gets E_ALREADY_RESOLVED.
    pub fn resolve_permission(&self, sid: &str, rid: &str, option_id: Option<&str>) -> AResult<()> {
        let s = self.session(sid)?;
        let p = lock(&s.perms)
            .remove(rid)
            .ok_or_else(|| AgentError::new(E_ALREADY_RESOLVED, "the request was already answered, expired or cancelled"))?;
        if let Some(o) = option_id {
            let valid = p.options.as_array().is_some_and(|a| a.iter().any(|x| x.get("optionId").and_then(Value::as_str) == Some(o)));
            if !valid {
                lock(&s.perms).insert(rid.into(), p);
                return Err(AgentError::new(E_INVALID_ARGUMENT, format!("unknown option {o:?}")));
            }
        }
        let _ = p.tx.send(option_id.map(str::to_string));
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------- tools

    /// Called by the MCP endpoint. Enforces the permission policy, then runs the tool in this session's scope.
    pub async fn call_tool(&self, sid: &str, name: &str, args: Value) -> AResult<tools::Reply> {
        let s = self.session(sid)?;
        let def = tools::find(name).ok_or_else(|| AgentError::new(E_NOT_FOUND, format!("unknown tool {name}")))?;
        if serde_json::to_vec(&args).map(|b| b.len()).unwrap_or(usize::MAX) > 512 * 1024 {
            return Err(AgentError::new(E_INVALID_ARGUMENT, "arguments larger than 512 KiB"));
        }
        let mut args = args;
        if let Some(o) = args.as_object_mut() {
            o.remove("_approved_digest"); // never accepted from an agent
        }
        let (class, key) = tools::class_for(name, &args);
        let turn = s.turn_id();
        let call_id = new_id("call");
        s.emit(
            turn.as_deref(),
            "mosio.tool.started",
            json!({ "call_id": call_id, "tool": name, "contract": def.contract(), "class": class, "args": journal_args(&args) }),
        );
        let fail = |e: AgentError| {
            s.emit(turn.as_deref(), "mosio.tool.finished", json!({ "call_id": call_id, "tool": name, "ok": false, "error": e }));
            Err(e)
        };
        // A session can only ever apply its own proposal, and the approval names the exact content.
        let mut extra = json!({});
        if name == "apply_project_patch" {
            let pid = args.get("proposal_id").and_then(Value::as_str).unwrap_or("");
            match proposals::load(&self.cfg.project, pid) {
                Ok(p) if p.session_id == s.id => {
                    extra = json!({ "proposal_id": p.id, "proposal_digest": p.digest, "changes": p.changes.iter().map(|c| json!({ "path": c.path, "kind": c.kind, "code_changed": c.code_changed, "flags": c.flags })).collect::<Vec<_>>() });
                }
                _ => return fail(AgentError::new(E_NOT_FOUND, format!("no proposal {pid} in this session"))),
            }
        }
        if class != Class::Read {
            let details = json!({ "tool": name, "title": def.title, "args": journal_args(&args), "summary": tool_summary(name, &args), "proposal": extra });
            let choice = self.decide(&s, "mosio", &key, class, details, mosio_options(class)).await;
            if choice.as_deref().is_none_or(|c| c.starts_with("reject")) {
                return fail(AgentError::new(E_PERMISSION_DENIED, format!("the user did not approve {name}")));
            }
        }
        let cancel = lock(&s.turn).as_ref().map(|t| t.cancel.clone()).unwrap_or_default();
        let meta = s.meta();
        let ctx = ToolCtx {
            core: self.cfg.core.clone(),
            project: self.cfg.project.clone(),
            workspace: s.workspace(),
            session_id: s.id.clone(),
            base_revision: meta.base_revision.clone(),
            base: proposals::load_base(&self.cfg.project, &s.id).ok(),
            context: s.context(),
            intent: proposals::Intent::of_turn(&lock(&s.turn_prompt), self.model_of(&meta.provider).as_deref()),
            jobs: self.jobs.clone(),
            cancel,
        };
        let t0 = std::time::Instant::now();
        let r = if name == "apply_project_patch" {
            // The digest is the one the human approved above (host-set, never the agent's); detached.
            let pid = extra.get("proposal_id").and_then(Value::as_str).unwrap_or_default();
            let digest = extra.get("proposal_digest").and_then(Value::as_str).unwrap_or_default();
            let roots = tools::host_roots(&ctx.workspace, &ctx.project);
            let roots: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
            self.approve_proposal(pid, digest)
                .await
                .map(|p| tools::ToolOutput {
                    result: tools::relativize(
                        json!({ "proposal_id": p.id, "status": p.status, "applied_revision": p.applied_revision, "failure": p.failure }),
                        &roots,
                    ),
                    ..Default::default()
                })
                .map_err(|e| tools::relativize_err(e, &roots))
        } else {
            tools::execute(&ctx, name, &args).await
        };
        store::audit(
            &self.cfg.project,
            "tool",
            json!({ "session": s.id, "tool": name, "ok": r.is_ok(), "ms": t0.elapsed().as_millis() as u64 }),
        );
        match r {
            Ok(o) => {
                for (k, d) in o.events {
                    s.emit(turn.as_deref(), &k, d.clone());
                    if k == "proposal.updated" && d.get("status").and_then(Value::as_str) == Some("applied") {
                        self.after_apply(&d);
                    }
                }
                s.emit(
                    turn.as_deref(),
                    "mosio.tool.finished",
                    json!({ "call_id": call_id, "tool": name, "ok": true, "ms": t0.elapsed().as_millis() as u64 }),
                );
                Ok(tools::Reply { result: o.result, images: o.images })
            }
            Err(e) => {
                s.emit(turn.as_deref(), "mosio.tool.finished", json!({ "call_id": call_id, "tool": name, "ok": false, "error": e }));
                Err(e)
            }
        }
    }

    /// The applied proposal's own session (never the caller's) advances its base to the applied content.
    pub(super) fn after_apply(&self, proposal: &Value) {
        let Ok(p) = serde_json::from_value::<proposals::Proposal>(proposal.clone()) else { return };
        if let (Ok(owner), Ok(base)) = (self.session(&p.session_id), proposals::advance_base(&self.cfg.project, &p)) {
            lock(&owner.meta).base_revision = Some(base.tree);
            let _ = store::save_meta(&owner.meta());
        }
    }

    // --------------------------------------------------------------------------------------- human decisions

    pub(super) fn owner(&self, session_id: &str) -> Option<Arc<Session>> {
        self.session(session_id).ok()
    }

    /// Run a project transaction (apply, revert) as a detached task. A dropped caller (an MCP client that timed out,
    /// a closed HTTP request) only loses the answer: the transaction under the project lock runs to its end, or
    /// rolls back, on its own and reports through `proposal.updated`.
    pub(super) async fn detached<F, Fut>(&self, f: F) -> AResult<proposals::Proposal>
    where
        F: FnOnce(Arc<Host>) -> Fut,
        Fut: std::future::Future<Output = AResult<proposals::Proposal>> + Send + 'static,
    {
        let me = self.me.upgrade().ok_or_else(|| AgentError::new(E_INTERNAL, "the host is shutting down"))?;
        let guard = TxnGuard::new(&self.txns);
        let fut = f(me);
        tokio::spawn(async move {
            let _guard = guard;
            fut.await
        })
        .await
        .map_err(|e| AgentError::new(E_INTERNAL, format!("project transaction task failed: {e}")))?
    }

    /// Human approval of the content with `digest` (the digest the UI showed).
    pub async fn approve_proposal(&self, pid: &str, digest: &str) -> AResult<proposals::Proposal> {
        self.ready()?;
        let (pid, digest) = (pid.to_string(), digest.to_string());
        self.detached(move |h| async move { h.apply_now(&pid, &digest).await }).await
    }

    pub(super) async fn apply_now(&self, pid: &str, digest: &str) -> AResult<proposals::Proposal> {
        let p0 = proposals::load(&self.cfg.project, pid)?;
        let s = self.owner(&p0.session_id);
        let r = proposals::apply(&self.cfg.core, &self.cfg.project, pid, digest).await;
        store::audit(
            &self.cfg.project,
            "proposal.approve",
            json!({ "proposal": pid, "digest": digest, "ok": r.is_ok(), "error": r.as_ref().err() }),
        );
        let latest = proposals::load(&self.cfg.project, pid)?;
        if let Some(s) = &s {
            s.emit(None, "proposal.updated", serde_json::to_value(&latest)?);
        }
        if latest.status == proposals::Status::Applied && r.is_ok() {
            self.after_apply(&serde_json::to_value(&latest)?);
        }
        r
    }

    /// Resolve proposals a previous host process left `applying`; see [`proposals::recover`].
    pub async fn recover_proposals(&self) -> usize {
        let _guard = TxnGuard::new(&self.txns);
        let mut n = 0;
        for p in proposals::list(&self.cfg.project, None).into_iter().filter(|p| p.status == proposals::Status::Applying) {
            let r = proposals::recover(&self.cfg.core, &self.cfg.project, &p.id).await;
            store::audit(&self.cfg.project, "proposal.recover", json!({ "proposal": p.id, "ok": r.is_ok(), "error": r.as_ref().err() }));
            let Ok(latest) = proposals::load(&self.cfg.project, &p.id) else { continue };
            n += 1;
            log::info("proposal.recovered", json!({ "proposal": p.id, "status": latest.status }));
            if let (Some(s), Ok(v)) = (self.owner(&latest.session_id), serde_json::to_value(&latest)) {
                s.emit(None, "proposal.updated", v.clone());
                if latest.status == proposals::Status::Applied {
                    self.after_apply(&v);
                }
            }
        }
        n
    }

    /// Wait (up to `max`) until no project transaction is running; graceful shutdown calls this.
    pub async fn drain(&self, max: Duration) -> bool {
        let t0 = std::time::Instant::now();
        while self.txns.load(Ordering::SeqCst) > 0 {
            if t0.elapsed() > max {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }

    pub fn reject_proposal(&self, pid: &str) -> AResult<proposals::Proposal> {
        self.ready()?;
        let p = proposals::reject(&self.cfg.project, pid)?;
        store::audit(&self.cfg.project, "proposal.reject", json!({ "proposal": pid }));
        if let Some(s) = self.owner(&p.session_id) {
            s.emit(None, "proposal.updated", serde_json::to_value(&p)?);
        }
        Ok(p)
    }

    pub async fn revert_proposal(&self, pid: &str) -> AResult<proposals::Proposal> {
        self.ready()?;
        let pid = pid.to_string();
        self.detached(move |h| async move { h.revert_now(&pid).await }).await
    }

    pub(super) async fn revert_now(&self, pid: &str) -> AResult<proposals::Proposal> {
        let p = proposals::revert(&self.cfg.core, &self.cfg.project, pid).await?;
        store::audit(&self.cfg.project, "proposal.revert", json!({ "proposal": pid }));
        if let Some(s) = self.owner(&p.session_id) {
            s.emit(None, "proposal.updated", serde_json::to_value(&p)?);
        }
        Ok(p)
    }

    /// Re-sync a session workspace from the project (after human edits or conflicts). The previous workspace is kept
    /// aside as `<sid>.prev`; the new one is a fresh host copy. A running agent process is stopped first, because its
    /// jail is bound to the old directory.
    pub async fn rebase(&self, sid: &str) -> AResult<String> {
        self.ready()?;
        let s = self.session(sid)?;
        if s.turn_id().is_some() {
            return Err(AgentError::new(E_TURN_ACTIVE, "cannot rebase during a turn"));
        }
        if let Some(c) = s.conn.lock().await.take() {
            c.process.lock().await.terminate(self.cfg.kill_grace).await;
        }
        let base = proposals::sync_workspace(&self.cfg.project, &s.id)?.tree;
        lock(&s.meta).base_revision = Some(base.clone());
        let _ = store::save_meta(&s.meta());
        s.emit(None, "session.rebased", json!({ "base_revision": base }));
        Ok(base)
    }

    pub fn artifact_event(&self, a: &crate::artifacts::Artifact, kind: &str) {
        if let Some(s) = self.owner(&a.session_id) {
            s.emit(None, kind, a.summary());
        }
    }

    pub fn project(&self) -> &Path {
        &self.cfg.project
    }
}
