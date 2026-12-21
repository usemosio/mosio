//! `RuntimeServer`: the protocol dispatcher behind `/rpc` (port of packages/runtime/src/server.ts). Version negotiation,
//! sessions and resume, event sequencing with a replay buffer, per-request cancel and deadline, idempotency keys,
//! capability checks and structured errors. Every request runs on its own thread; the reply goes out when the handler
//! finishes, or earlier (`E_CANCELLED` / `E_TIMEOUT`) when the cancel flag or the deadline fires. A handler that cannot stop
//! keeps running, as in the Node server.

use super::iface::{Engine, HandlerCtx, RpcError};
use axum::extract::ws::{Message, WebSocket};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const PROTOCOL_VERSION: u64 = 2;
pub const PROTOCOL_MIN_VERSION: u64 = 2;
const IDEM_TTL: Duration = Duration::from_secs(600);
/// hard cap; entries younger than the TTL are evicted only past this (oldest first)
const IDEM_MAX: usize = 10_000;
const BUFFER_SIZE: usize = 512;
const MAX_IDLE_SESSIONS: usize = 1024;
const RETRYABLE_CODES: [&str; 6] = ["E_TIMEOUT", "E_TRANSPORT", "E_RENDERER_CRASHED", "E_TARGET_CLOSED", "E_BROWSER_CRASHED", "E_BUSY"];

#[path = "rpc_table.rs"]
mod table;
pub use table::{check_params, feature_of, method};
use table::{is_int, kind_of};

// ---------------------------------------------------------------------------------------------------------------
// transport
// ---------------------------------------------------------------------------------------------------------------

/// Where a connection's messages go (a WebSocket in the bridge, a vector in tests).
pub trait Sink: Send + Sync {
    /// false when the peer is gone
    fn send(&self, text: &str) -> bool;
    fn close(&self);
}

/// What a WebSocket writer should do next.
enum Out {
    Text(String),
    Close,
}

/// A connection's outbound queue: the socket loop drains it, so senders (handler threads, `emit`) never block on the network.
struct ChanSink(mpsc::UnboundedSender<Out>);

impl Sink for ChanSink {
    fn send(&self, text: &str) -> bool {
        self.0.send(Out::Text(text.to_string())).is_ok()
    }
    fn close(&self) {
        let _ = self.0.send(Out::Close);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// the server
// ---------------------------------------------------------------------------------------------------------------

type Outcome = Result<Value, Value>;

fn error_json(e: &RpcError) -> Value {
    let mut m = Map::new();
    m.insert("code".into(), json!(e.code));
    m.insert("message".into(), json!(strip_code_prefix(&e.message)));
    if let Some(f) = &e.fix {
        m.insert("fix".into(), json!(f));
    }
    m.insert("retryable".into(), json!(e.retryable || RETRYABLE_CODES.contains(&e.code.as_str())));
    if let Some(d) = &e.details {
        m.insert("details".into(), d.clone());
    }
    Value::Object(m)
}

/// `E_FOO: text` -> `text` (the code travels in its own field)
fn strip_code_prefix(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() > 2 && (b[0] == b'E' || b[0] == b'W') && b[1] == b'_' {
        let mut i = 2;
        while i < b.len() && (b[i].is_ascii_uppercase() || b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
        if i > 2 && s[i..].starts_with(": ") {
            return &s[i + 2..];
        }
    }
    s
}

fn err(code: &str, message: impl Into<String>) -> Value {
    error_json(&RpcError::new(code, message))
}

fn envelope(id: &str, out: &Outcome) -> String {
    match out {
        Ok(r) => json!({"v": PROTOCOL_VERSION, "id": id, "ok": true, "result": r}),
        Err(e) => {
            // MOSIO_STUDIO_TRACE=FILE: failed calls appended to FILE (code and message; the engine removed host paths)
            if let Some(f) = std::env::var_os("MOSIO_STUDIO_TRACE")
                && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(f)
            {
                use std::io::Write;
                let _ = writeln!(file, "rpc {id} error: {}", e.to_string().chars().take(400).collect::<String>());
            }
            json!({"v": PROTOCOL_VERSION, "id": id, "ok": false, "error": e})
        }
    }
    .to_string()
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    if getrandom::fill(&mut b).is_err() {
        // never reached on supported platforms; fall back to something unique enough for a session id
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        for (i, x) in b.iter_mut().enumerate() {
            *x = (t >> ((i % 16) * 8)).to_le_bytes()[0];
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 32 random hex characters (bridge tokens)
pub fn token_hex() -> String {
    random_hex(16)
}

/// random v4 UUID in text form
pub fn uuid_v4() -> String {
    let mut b = random_hex(16).into_bytes();
    b[12] = b'4';
    b[16] = b"89ab"[(b[16] % 4) as usize];
    let s = String::from_utf8(b).unwrap_or_default();
    format!("{}-{}-{}-{}-{}", &s[0..8], &s[8..12], &s[12..16], &s[16..20], &s[20..32])
}

struct Slot {
    v: Mutex<Option<Outcome>>,
    cv: Condvar,
}

impl Slot {
    fn set(&self, o: Outcome) {
        *self.v.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(o);
        self.cv.notify_all();
    }
}

struct IdemEntry {
    at: Instant,
    /// method + params: reusing a key for a different mutation is refused
    fp: String,
    /// the HANDLER's outcome (not the reply race): settles when the mutation really finished
    slot: Arc<Slot>,
}

struct Session {
    channels: Vec<(u64, Arc<dyn Sink>)>,
    /// request ids in flight on any of this session's channels
    ids: HashSet<String>,
}

#[derive(Default)]
struct State {
    seq: u64,
    buffer: VecDeque<(u64, Value)>,
    sessions: HashMap<String, Session>,
    idem: HashMap<String, IdemEntry>,
    conns: HashMap<u64, Arc<dyn Sink>>,
}

struct Inner {
    engine: Arc<dyn Engine>,
    st: Mutex<State>,
    buffer_size: usize,
    next_conn: AtomicU64,
}

impl Inner {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub struct RpcServer(Arc<Inner>);

impl RpcServer {
    pub fn new(engine: Arc<dyn Engine>) -> Self {
        Self::with_buffer(engine, BUFFER_SIZE)
    }

    pub fn with_buffer(engine: Arc<dyn Engine>, buffer_size: usize) -> Self {
        RpcServer(Arc::new(Inner { engine, st: Mutex::new(State::default()), buffer_size, next_conn: AtomicU64::new(1) }))
    }

    /// Broadcast an event to every connected session (and keep it for resume).
    pub fn emit(&self, event: Value) {
        let mut st = self.0.state();
        st.seq += 1;
        let seq = st.seq;
        st.buffer.push_back((seq, event.clone()));
        while st.buffer.len() > self.0.buffer_size {
            st.buffer.pop_front();
        }
        let msg = json!({"v": PROTOCOL_VERSION, "seq": seq, "event": event}).to_string();
        for s in st.sessions.values() {
            for (_, ch) in &s.channels {
                ch.send(&msg);
            }
        }
    }

    /// Attach a transport. Feed it messages with `Conn::on_message`; call `Conn::detach` when it closes.
    pub fn accept(&self, sink: Arc<dyn Sink>) -> Arc<Conn> {
        let id = self.0.next_conn.fetch_add(1, Ordering::Relaxed);
        self.0.state().conns.insert(id, sink.clone());
        Arc::new(Conn {
            srv: self.0.clone(),
            id,
            sink,
            st: Mutex::new(ConnState { session: None, inflight: HashMap::new(), detached: false }),
        })
    }

    /// Serve one WebSocket until it closes. Messages are handled inline (cheap); handlers run on their own threads.
    pub async fn serve_socket(&self, mut socket: WebSocket) {
        let (tx, mut rx) = mpsc::unbounded_channel::<Out>();
        let conn = self.accept(Arc::new(ChanSink(tx)));
        loop {
            tokio::select! {
                incoming = socket.recv() => match incoming {
                    Some(Ok(Message::Text(t))) => conn.on_message(t.as_str()),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                outgoing = rx.recv() => match outgoing {
                    Some(Out::Text(s)) => {
                        if socket.send(Message::Text(s.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Out::Close) | None => {
                        let _ = socket.send(Message::Close(None)).await;
                        break;
                    }
                },
            }
        }
        conn.detach();
    }

    /// Close every connection (bridge shutdown).
    pub fn close_all(&self) {
        let sinks: Vec<Arc<dyn Sink>> = self.0.state().conns.values().cloned().collect();
        for s in sinks {
            s.close();
        }
    }
}

struct ConnState {
    session: Option<String>,
    inflight: HashMap<String, Arc<Pending>>,
    detached: bool,
}

/// One request being served.
struct Pending {
    id: String,
    session: String,
    cancel: Arc<AtomicBool>,
    replied: AtomicBool,
    fin: Mutex<bool>,
    cv: Condvar,
}

pub struct Conn {
    srv: Arc<Inner>,
    id: u64,
    sink: Arc<dyn Sink>,
    st: Mutex<ConnState>,
}

struct Envelope {
    id: String,
    method: String,
    params: Value,
    base_revision: Option<String>,
    base_tree: Option<String>,
    timeout_ms: Option<u64>,
    idempotency_key: Option<String>,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn pos_int(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_u64() {
        return (n > 0).then_some(n);
    }
    let f = v.as_f64()?;
    (f.is_finite() && f.fract() == 0.0 && (1.0..9.0e15).contains(&f)).then_some(f as u64)
}

fn str_len_ok(v: &Value, min: usize, max: usize) -> Option<String> {
    let s = v.as_str()?;
    let n = s.encode_utf16().count();
    (n >= min && n <= max).then(|| s.to_string())
}

/// `RequestEnvelope` (strict object)
fn parse_request(raw: &Map<String, Value>) -> Option<Envelope> {
    const KEYS: [&str; 8] = ["v", "id", "method", "params", "base_revision", "timeout_ms", "idempotency_key", "base_tree"];
    if raw.keys().any(|k| !KEYS.contains(&k.as_str())) {
        return None;
    }
    pos_int(raw.get("v")?)?;
    let id = str_len_ok(raw.get("id")?, 1, 64)?;
    let method = raw.get("method")?.as_str().filter(|m| !m.is_empty())?.to_string();
    let nullable_str = |k: &str, min, max| -> Option<Option<String>> {
        match raw.get(k) {
            None | Some(Value::Null) => Some(None),
            Some(v) => str_len_ok(v, min, max).map(Some),
        }
    };
    let base_revision = nullable_str("base_revision", 1, 128)?;
    let base_tree = nullable_str("base_tree", 8, 128)?;
    let timeout_ms = match raw.get("timeout_ms") {
        None => None,
        Some(v) => Some(pos_int(v)?),
    };
    let idempotency_key = match raw.get("idempotency_key") {
        None => None,
        Some(v) => Some(str_len_ok(v, 8, 128)?),
    };
    Some(Envelope {
        id,
        method,
        params: raw.get("params").cloned().unwrap_or(Value::Null),
        base_revision,
        base_tree,
        timeout_ms,
        idempotency_key,
    })
}

/// `CancelEnvelope` (strict object)
fn parse_cancel(raw: &Map<String, Value>) -> Option<String> {
    if raw.len() != 2 {
        return None;
    }
    pos_int(raw.get("v")?)?;
    str_len_ok(raw.get("cancel")?, 1, 64)
}

impl Conn {
    fn send(&self, text: &str) {
        self.sink.send(text);
    }

    fn reply_now(&self, id: &str, out: Outcome) {
        self.send(&envelope(id, &out));
    }

    /// One incoming text message.
    pub fn on_message(self: &Arc<Self>, text: &str) {
        let Ok(raw) = serde_json::from_str::<Value>(text) else { return };
        let Some(obj) = raw.as_object() else { return };
        if let Some(cancel) = parse_cancel(obj) {
            let p = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflight.get(&cancel).cloned();
            if let Some(p) = p {
                self.fire(&p, Err(err("E_CANCELLED", "cancelled by client")), true);
            }
            return;
        }
        let Some(req) = parse_request(obj) else {
            if let Some(id) = obj.get("id").and_then(Value::as_str) {
                self.reply_now(id, Err(err("E_BAD_REQUEST", "malformed request envelope")));
            }
            return;
        };
        let id = req.id.clone();
        if let Err(e) = self.dispatch(req) {
            self.reply_now(&id, Err(e));
        }
    }

    fn session_id(&self) -> Option<String> {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).session.clone()
    }

    fn dispatch(self: &Arc<Self>, req: Envelope) -> Result<(), Value> {
        let srv = &self.srv;
        // a second request reusing an in-flight id would make responses ambiguous: refuse it, keep the first
        let session = self.session_id();
        let dup = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflight.contains_key(&req.id)
            || session.as_ref().is_some_and(|s| srv.state().sessions.get(s).is_some_and(|s| s.ids.contains(&req.id)));
        if dup {
            return Err(err("E_DUPLICATE_REQUEST", format!("request id {} is already in flight", req.id)));
        }
        if req.method == "session.hello" {
            return self.hello(&req);
        }
        let Some(session) = session else { return Err(err("E_BAD_REQUEST", "session.hello must be the first request")) };
        if req.method == "capabilities.get" {
            self.reply_now(&req.id, Ok(srv.engine.capabilities()));
            return Ok(());
        }
        // unknown methods are refused, never guessed
        let Some(def) = method(&req.method) else { return Err(err("E_UNKNOWN_METHOD", format!("unknown method {}", req.method))) };
        let caps = srv.engine.capabilities();
        let feature = feature_of(def, &req.params);
        if let Some(f) = feature
            && caps.get("features").and_then(|x| x.get(f)).and_then(|x| x.get("supported")).and_then(Value::as_bool) != Some(true)
        {
            return Err(error_json(&RpcError {
                details: Some(json!({ "feature": f })),
                ..RpcError::new("E_UNSUPPORTED", format!("{} is not supported by this runtime", def.name))
            }));
        }
        check_params(def, &req.params).map_err(|m| err("E_BAD_REQUEST", m))?;
        // idempotent replay: same key -> the outcome of the FIRST execution, even if that request timed out, was
        // cancelled or its connection dropped (keys are server-wide, so they survive a non-resumed reconnect)
        let mut slot_for_key: Option<(String, Arc<Slot>)> = None;
        if def.mutating
            && let Some(key) = &req.idempotency_key
        {
            match self.idem_claim(def.name, key, &req.params, &req.id)? {
                Some(claim) => slot_for_key = Some((key.clone(), claim)),
                None => return Ok(()),
            }
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let pending = Arc::new(Pending {
            id: req.id.clone(),
            session: session.clone(),
            cancel: cancel.clone(),
            replied: AtomicBool::new(false),
            fin: Mutex::new(false),
            cv: Condvar::new(),
        });
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflight.insert(req.id.clone(), pending.clone());
        let last_seq = {
            let mut st = srv.state();
            if let Some(s) = st.sessions.get_mut(&session) {
                s.ids.insert(req.id.clone());
            }
            st.seq
        };
        let ctx = HandlerCtx {
            cancel,
            base_revision: req.base_revision.clone(),
            base_tree: req.base_tree.clone(),
            session_id: session,
            last_seq,
            idempotency_key: req.idempotency_key.clone(),
        };
        // the deadline
        if let Some(ms) = req.timeout_ms {
            let conn = self.clone();
            let p = pending.clone();
            let retryable = !def.mutating;
            let _ = std::thread::Builder::new().name("studio-rpc-deadline".into()).spawn(move || {
                let end = Instant::now() + Duration::from_millis(ms);
                let mut fin = p.fin.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                while !*fin {
                    let now = Instant::now();
                    if now >= end {
                        drop(fin);
                        let e = RpcError { retryable, ..RpcError::new("E_TIMEOUT", format!("deadline {ms} ms")) };
                        conn.fire(&p, Err(error_json(&e)), true);
                        return;
                    }
                    fin = p.cv.wait_timeout(fin, end - now).unwrap_or_else(std::sync::PoisonError::into_inner).0;
                }
            });
        }
        // the handler keeps running after a deadline/cancel when it can no longer stop
        let conn = self.clone();
        let p = pending.clone();
        let method_name = def.name;
        let params = req.params;
        let spawned = std::thread::Builder::new().name("studio-rpc".into()).spawn(move || {
            let engine = conn.srv.engine.clone();
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.handle(method_name, params, &ctx)));
            let outcome: Outcome = match run {
                Ok(Some(Ok(v))) => Ok(v),
                Ok(Some(Err(e))) => Err(error_json(&e)),
                Ok(None) => Err(error_json(&RpcError {
                    details: Some(json!({ "feature": feature })),
                    ..RpcError::new("E_UNSUPPORTED", format!("{method_name} is not supported by this runtime"))
                })),
                Err(_) => Err(err("E_INTERNAL", format!("{method_name}: handler panicked"))),
            };
            if let Some((key, slot)) = slot_for_key {
                slot.set(outcome.clone());
                // A retryable failure (cancelled while queued, E_BUSY, E_TIMEOUT, crashes) is NOT the outcome to replay: the
                // retry with the same key must execute. Writes that did land are caught by the base_revision / base_tree check.
                if let Err(e) = &outcome {
                    let code = e.get("code").and_then(Value::as_str).unwrap_or("");
                    if code == "E_CANCELLED" || code == "E_UNSUPPORTED" || RETRYABLE_CODES.contains(&code) {
                        let mut st = conn.srv.state();
                        if st.idem.get(&key).is_some_and(|x| Arc::ptr_eq(&x.slot, &slot)) {
                            st.idem.remove(&key);
                        }
                    }
                }
            }
            conn.fire(&p, outcome, false);
        });
        if spawned.is_err() {
            self.fire(&pending, Err(err("E_INTERNAL", "cannot start a handler thread")), false);
        }
        Ok(())
    }

    /// First use of a key: Some(slot) to fill with the outcome. A repeat: the reply is arranged and None returned.
    fn idem_claim(self: &Arc<Self>, method: &str, key: &str, params: &Value, id: &str) -> Result<Option<Arc<Slot>>, Value> {
        let fp = format!("{method}\u{0}{}", serde_json::to_string(params).unwrap_or_default());
        let mut st = self.srv.state();
        prune_idem(&mut st);
        if let Some(prior) = st.idem.get(key) {
            if prior.fp != fp {
                return Err(error_json(&RpcError {
                    fix: Some("use a fresh key per logical mutation".into()),
                    ..RpcError::new("E_BAD_REQUEST", "idempotency_key was already used for a different mutation")
                }));
            }
            let slot = prior.slot.clone();
            drop(st);
            self.replay(id.to_string(), slot);
            return Ok(None);
        }
        let slot = Arc::new(Slot { v: Mutex::new(None), cv: Condvar::new() });
        st.idem.insert(key.to_string(), IdemEntry { at: Instant::now(), fp, slot: slot.clone() });
        Ok(Some(slot))
    }

    /// Answer a request with the outcome of the first execution of its idempotency key.
    fn replay(self: &Arc<Self>, id: String, slot: Arc<Slot>) {
        let done = slot.v.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(o) = done {
            return self.reply_now(&id, o);
        }
        let conn = self.clone();
        let _ = std::thread::Builder::new().name("studio-rpc-replay".into()).spawn(move || {
            let mut g = slot.v.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            loop {
                if let Some(o) = g.clone() {
                    drop(g);
                    return conn.reply_now(&id, o);
                }
                if conn.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).detached {
                    return;
                }
                g = slot.cv.wait_timeout(g, Duration::from_millis(250)).unwrap_or_else(std::sync::PoisonError::into_inner).0;
            }
        });
    }

    /// Reply to a request once: the first of handler outcome, cancel and deadline wins. `abort` also raises the cancel flag.
    fn fire(&self, p: &Arc<Pending>, out: Outcome, abort: bool) {
        if p.replied.swap(true, Ordering::AcqRel) {
            return;
        }
        if abort {
            p.cancel.store(true, Ordering::Release);
        }
        // free the id before the client can see the reply (it may reuse it at once)
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflight.remove(&p.id);
        if let Some(s) = self.srv.state().sessions.get_mut(&p.session) {
            s.ids.remove(&p.id);
        }
        self.send(&envelope(&p.id, &out));
        *p.fin.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        p.cv.notify_all();
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    fn hello(self: &Arc<Self>, req: &Envelope) -> Result<(), Value> {
        let bad = |m: String| err("E_BAD_REQUEST", format!("session.hello: {m}"));
        let Some(p) = req.params.as_object() else { return Err(bad(format!("expected object, received {}", kind_of(Some(&req.params))))) };
        let proto = p.get("protocol").and_then(Value::as_object).ok_or_else(|| bad("protocol: expected object".into()))?;
        let pmin = proto.get("min").and_then(pos_int).ok_or_else(|| bad("protocol.min: expected positive integer".into()))?;
        let pmax = proto.get("max").and_then(pos_int).ok_or_else(|| bad("protocol.max: expected positive integer".into()))?;
        let client = p.get("client").and_then(Value::as_object).ok_or_else(|| bad("client: expected object".into()))?;
        if !client.get("name").is_some_and(Value::is_string) {
            return Err(bad("client.name: expected string".into()));
        }
        if !client.get("version").is_some_and(Value::is_string) {
            return Err(bad("client.version: expected string".into()));
        }
        let resume = match p.get("resume") {
            None => None,
            Some(r) => {
                let r = r.as_object().ok_or_else(|| bad("resume: expected object".into()))?;
                let sid = r.get("session_id").and_then(Value::as_str).ok_or_else(|| bad("resume.session_id: expected string".into()))?;
                let last = r
                    .get("last_seq")
                    .filter(|v| is_int(v))
                    .and_then(Value::as_f64)
                    .filter(|f| *f >= 0.0)
                    .ok_or_else(|| bad("resume.last_seq: expected non-negative integer".into()))?;
                Some((sid.to_string(), last as u64))
            }
        };
        // negotiate: min(client.max, server.max) when it is >= both mins
        let v = pmax.min(PROTOCOL_VERSION);
        if v < pmin || v < PROTOCOL_MIN_VERSION {
            return Err(error_json(&RpcError {
                fix: Some("upgrade the older side".into()),
                ..RpcError::new(
                    "E_PROTOCOL_VERSION",
                    format!("client speaks {pmin}..{pmax}, server {PROTOCOL_MIN_VERSION}..{PROTOCOL_VERSION}"),
                )
            }));
        }
        let caps = self.srv.engine.capabilities();
        let prev = self.session_id();
        let mut st = self.srv.state();
        if let Some(s) = prev.as_ref().and_then(|p| st.sessions.get_mut(p)) {
            s.channels.retain(|(c, _)| *c != self.id);
        }
        let mut resumed = false;
        let mut sid = String::new();
        if let Some((rid, last)) = &resume
            && st.sessions.contains_key(rid)
            && last + 1 >= st.buffer.front().map_or(st.seq + 1, |e| e.0)
        {
            sid = rid.clone();
            resumed = true;
        }
        if !resumed {
            if st.sessions.len() >= MAX_IDLE_SESSIONS {
                st.sessions.retain(|_, s| !s.channels.is_empty() || !s.ids.is_empty());
            }
            sid = format!("s-{}", uuid_v4());
            st.sessions.insert(sid.clone(), Session { channels: Vec::new(), ids: HashSet::new() });
        }
        if let Some(s) = st.sessions.get_mut(&sid) {
            s.channels.push((self.id, self.sink.clone()));
        }
        let last_seq = match (&resume, resumed) {
            (Some((_, l)), true) => *l,
            _ => st.seq,
        };
        let result = json!({ "protocol": v, "session_id": sid, "resumed": resumed, "last_seq": last_seq, "capabilities": caps });
        self.send(&envelope(&req.id, &Ok(result)));
        if resumed {
            for (seq, ev) in st.buffer.iter().filter(|e| e.0 > last_seq) {
                self.send(&json!({"v": PROTOCOL_VERSION, "seq": seq, "event": ev}).to_string());
            }
        }
        drop(st);
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).session = Some(sid);
        Ok(())
    }

    /// The transport closed: cancel what is in flight, leave the session.
    pub fn detach(&self) {
        let (pending, session) = {
            let mut s = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            s.detached = true;
            (s.inflight.values().cloned().collect::<Vec<_>>(), s.session.clone())
        };
        for p in pending {
            self.fire(&p, Err(err("E_CANCELLED", "connection closed")), true);
        }
        let mut st = self.srv.state();
        st.conns.remove(&self.id);
        if let Some(s) = session.and_then(|s| st.sessions.get_mut(&s)) {
            s.channels.retain(|(c, _)| *c != self.id);
        }
    }
}

fn prune_idem(st: &mut State) {
    let now = Instant::now();
    st.idem.retain(|_, v| now.duration_since(v.at) <= IDEM_TTL);
    while st.idem.len() > IDEM_MAX {
        let Some(oldest) = st.idem.iter().min_by_key(|(_, v)| v.at).map(|(k, _)| k.clone()) else { break };
        st.idem.remove(&oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct VecSink(Mutex<Vec<Value>>);
    impl Sink for VecSink {
        fn send(&self, t: &str) -> bool {
            self.0.lock().unwrap().push(serde_json::from_str(t).unwrap());
            true
        }
        fn close(&self) {}
    }

    struct Eng;
    impl Engine for Eng {
        fn capabilities(&self) -> Value {
            json!({"features": {"project.snapshot": {"supported": true}}})
        }
        fn handle(&self, m: &str, _p: Value, _c: &HandlerCtx) -> Option<Result<Value, RpcError>> {
            (m == "project.list").then(|| Ok(json!([])))
        }
    }

    #[test]
    fn hello_then_request_over_a_sink() {
        let srv = RpcServer::new(Arc::new(Eng));
        let sink = Arc::new(VecSink(Mutex::new(vec![])));
        let c = srv.accept(sink.clone());
        c.on_message(r#"{"v":2,"id":"a","method":"project.list","params":{}}"#);
        c.on_message(
            r#"{"v":2,"id":"h","method":"session.hello","params":{"protocol":{"min":1,"max":9},"client":{"name":"t","version":"1"}}}"#,
        );
        c.on_message(r#"{"v":2,"id":"b","method":"project.list","params":{}}"#);
        for _ in 0..100 {
            if sink.0.lock().unwrap().len() >= 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let out = sink.0.lock().unwrap().clone();
        assert_eq!(out[0]["error"]["code"], "E_BAD_REQUEST");
        assert_eq!(out[1]["result"]["protocol"], 2);
        assert_eq!(out[2]["result"], json!([]));
        c.detach();
    }
}
