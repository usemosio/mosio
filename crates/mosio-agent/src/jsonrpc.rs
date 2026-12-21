//! Newline-delimited JSON-RPC 2.0 over any async byte stream (ACP stdio transport: one UTF-8 JSON message per line,
//! no embedded newlines). Used by the ACP client (host side) and by the deterministic mock agent (agent side).
//!
//! The transport is symmetric: both sides can send requests and notifications. Incoming requests and notifications
//! are delivered on an mpsc channel; the consumer answers requests with [`Peer::respond`].

use crate::error::{AResult, AgentError, E_PROVIDER_ERROR, E_PROVIDER_EXITED, E_PROVIDER_PROTOCOL, E_TIMEOUT};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, mpsc, oneshot};

/// Largest accepted line. Agents can send large tool outputs; anything bigger is a protocol error.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// The stream ended (process exit or EOF). `reason` is human readable.
    Closed {
        reason: String,
    },
}

/// Direction-tagged copy of every message, for the protocol inspector. Already parsed; redaction is the sink's job.
#[derive(Debug, Clone)]
pub struct Traffic {
    pub outbound: bool,
    pub message: Value,
}

#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError { code, message: message.into(), data: None }
    }
    pub fn method_not_found(m: &str) -> Self {
        RpcError::new(-32601, format!("method not found: {m}"))
    }
    pub fn invalid_params(msg: impl Into<String>) -> Self {
        RpcError::new(-32602, msg)
    }
    pub fn to_json(&self) -> Value {
        let mut e = json!({ "code": self.code, "message": self.message });
        if let Some(d) = &self.data {
            e["data"] = d.clone();
        }
        e
    }
}

type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, RpcError>>>>>;

#[derive(Clone)]
pub struct Peer {
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    next_id: Arc<AtomicI64>,
    traffic: Option<mpsc::UnboundedSender<Traffic>>,
    closed: Arc<tokio::sync::watch::Receiver<bool>>,
    /// Requests and notifications queued on the incoming channel so far. A response is routed only after every
    /// message read before it was queued, so a consumer that has handled this many has seen all of them.
    queued: Arc<AtomicU64>,
}

impl Peer {
    /// Start reader and writer tasks. Returns the peer handle and the channel of incoming requests/notifications.
    pub fn start<R, W>(reader: R, writer: W, traffic: Option<mpsc::UnboundedSender<Traffic>>) -> (Peer, mpsc::UnboundedReceiver<Incoming>)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (in_tx, in_rx) = mpsc::unbounded_channel::<Incoming>();
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let (closed_tx, closed_rx) = tokio::sync::watch::channel(false);

        tokio::spawn(async move {
            let mut w = writer;
            while let Some(line) = out_rx.recv().await {
                if w.write_all(line.as_bytes()).await.is_err() || w.write_all(b"\n").await.is_err() || w.flush().await.is_err() {
                    break;
                }
            }
            let _ = w.shutdown().await;
        });

        let queued = Arc::new(AtomicU64::new(0));
        let q2 = queued.clone();
        let p2 = pending.clone();
        let tr2 = traffic.clone();
        let out2 = out_tx.clone();
        tokio::spawn(async move {
            let mut r = BufReader::with_capacity(64 * 1024, reader);
            let mut buf = Vec::new();
            let reason = loop {
                buf.clear();
                match read_line_limited(&mut r, &mut buf).await {
                    Ok(0) => break "stream closed".to_string(),
                    Ok(_) => {}
                    Err(e) => break e,
                }
                let text = String::from_utf8_lossy(&buf);
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                let msg: Value = match serde_json::from_str(text) {
                    Ok(v) => v,
                    Err(e) => {
                        // Not JSON-RPC: per the transport rules agents must not do this; report and keep reading.
                        let _ = out2.send(
                            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {e}")}}).to_string(),
                        );
                        continue;
                    }
                };
                if let Some(t) = &tr2 {
                    let _ = t.send(Traffic { outbound: false, message: msg.clone() });
                }
                let method = msg.get("method").and_then(Value::as_str).map(str::to_string);
                let id = msg.get("id").cloned().filter(|v| !v.is_null());
                match (method, id) {
                    (Some(method), Some(id)) => {
                        let params = msg.get("params").cloned().unwrap_or(Value::Null);
                        q2.fetch_add(1, Ordering::SeqCst);
                        let _ = in_tx.send(Incoming::Request { id, method, params });
                    }
                    (Some(method), None) => {
                        let params = msg.get("params").cloned().unwrap_or(Value::Null);
                        q2.fetch_add(1, Ordering::SeqCst);
                        let _ = in_tx.send(Incoming::Notification { method, params });
                    }
                    (None, Some(id)) => {
                        let Some(n) = id.as_i64() else { continue };
                        if let Some(tx) = p2.lock().await.remove(&n) {
                            let r = match msg.get("error") {
                                Some(e) if !e.is_null() => Err(RpcError {
                                    code: e.get("code").and_then(Value::as_i64).unwrap_or(-32603),
                                    message: e.get("message").and_then(Value::as_str).unwrap_or("error").to_string(),
                                    data: e.get("data").cloned(),
                                }),
                                _ => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                            };
                            let _ = tx.send(r);
                        }
                    }
                    (None, None) => {}
                }
            };
            let _ = closed_tx.send(true);
            for (_, tx) in p2.lock().await.drain() {
                let _ = tx.send(Err(RpcError::new(-32000, format!("connection closed: {reason}"))));
            }
            let _ = in_tx.send(Incoming::Closed { reason });
        });

        (Peer { out: out_tx, pending, next_id: Arc::new(AtomicI64::new(0)), traffic, closed: Arc::new(closed_rx), queued }, in_rx)
    }

    /// Incoming requests and notifications queued so far (see the field).
    pub fn queued(&self) -> u64 {
        self.queued.load(Ordering::SeqCst)
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    fn send_raw(&self, v: Value) -> AResult<()> {
        if let Some(t) = &self.traffic {
            let _ = t.send(Traffic { outbound: true, message: v.clone() });
        }
        self.out.send(v.to_string()).map_err(|_| AgentError::new(E_PROVIDER_EXITED, "agent connection is closed").retryable())
    }

    pub fn notify(&self, method: &str, params: Value) -> AResult<()> {
        self.send_raw(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    pub fn respond(&self, id: Value, result: Result<Value, RpcError>) -> AResult<()> {
        match result {
            Ok(r) => self.send_raw(json!({ "jsonrpc": "2.0", "id": id, "result": r })),
            Err(e) => self.send_raw(json!({ "jsonrpc": "2.0", "id": id, "error": e.to_json() })),
        }
    }

    /// Send a request and wait for its response. `timeout = None` waits until the connection closes.
    pub async fn request(&self, method: &str, params: Value, timeout: Option<Duration>) -> AResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        if let Err(e) = self.send_raw(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })) {
            self.pending.lock().await.remove(&id);
            return Err(e);
        }
        let res = match timeout {
            Some(t) => match tokio::time::timeout(t, rx).await {
                Ok(r) => r,
                Err(_) => {
                    self.pending.lock().await.remove(&id);
                    return Err(AgentError::new(E_TIMEOUT, format!("{method} timed out after {} ms", t.as_millis())).retryable());
                }
            },
            None => rx.await,
        };
        match res {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) if e.code == -32000 && e.message.starts_with("connection closed") => {
                Err(AgentError::new(E_PROVIDER_EXITED, e.message).retryable())
            }
            Ok(Err(e)) => Err(AgentError::new(E_PROVIDER_ERROR, format!("{method}: {} (code {})", e.message, e.code))
                .details(json!({ "rpc_code": e.code, "data": e.data }))),
            Err(_) => Err(AgentError::new(E_PROVIDER_EXITED, "agent connection is closed").retryable()),
        }
    }
}

async fn read_line_limited<R: AsyncRead + Unpin>(r: &mut BufReader<R>, buf: &mut Vec<u8>) -> Result<usize, String> {
    loop {
        let available = r.fill_buf().await.map_err(|e| format!("read error: {e}"))?;
        if available.is_empty() {
            return Ok(buf.len());
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            buf.extend_from_slice(&available[..=pos]);
            r.consume(pos + 1);
            return Ok(buf.len());
        }
        let n = available.len();
        buf.extend_from_slice(available);
        r.consume(n);
        if buf.len() > MAX_LINE {
            return Err(format!("{E_PROVIDER_PROTOCOL}: message larger than {MAX_LINE} bytes"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn request_response_and_notifications_roundtrip() {
        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let (client, _cin) = Peer::start(ar, aw, None);
        let (server, mut sin) = Peer::start(br, bw, None);
        tokio::spawn(async move {
            while let Some(m) = sin.recv().await {
                if let Incoming::Request { id, method, params } = m {
                    server.notify("progress", json!({"for": method})).unwrap();
                    server.respond(id, Ok(json!({"echo": params}))).unwrap();
                }
            }
        });
        let r = client.request("ping", json!({"x": 1}), Some(Duration::from_secs(2))).await.unwrap();
        assert_eq!(r["echo"]["x"], 1);
    }

    #[tokio::test]
    async fn pending_requests_fail_when_stream_closes() {
        let (a, b) = tokio::io::duplex(1024);
        let (ar, aw) = tokio::io::split(a);
        let (client, _cin) = Peer::start(ar, aw, None);
        let h = tokio::spawn(async move { client.request("never", Value::Null, None).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(b);
        let e = h.await.unwrap().unwrap_err();
        assert_eq!(e.code, E_PROVIDER_EXITED);
    }
}
