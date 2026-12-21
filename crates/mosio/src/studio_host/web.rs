//! The web layer of the Studio host on axum + tokio: one shared runtime, loopback listeners with graceful shutdown, JSON
//! answers, the Host/Origin guard and file serving with validators and Range (streamed, never loaded whole).
//! Engine work is blocking (it spawns `mosio`): call it with `spawn_blocking` (see [`blocking`]).

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Response, StatusCode, header};
use axum::middleware::Next;
use axum::serve::ListenerExt;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::runtime::Runtime;
use tokio::sync::oneshot;

/// Largest request body any route accepts (uploads are not served here; JSON calls are far smaller).
const MAX_REQUEST_BODY: usize = 8 * 1024 * 1024;
/// Longest time to produce the response head of one request (the slowest Core call is 300 s).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(330);

/// The runtime every listener of the host runs on.
pub fn runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_name("studio-web").enable_all().build().expect("tokio runtime")
    })
}

/// Run blocking engine work off the async workers.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

/// A running listener; dropping it (or `stop`) shuts it down gracefully.
pub struct Server {
    pub port: u16,
    shutdown: Option<oneshot::Sender<()>>,
    done: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    /// Listen on `bind:port` (0 = any) and serve `app`. The socket is bound before this returns, so a busy port is an error here.
    pub fn start(bind: &str, port: u16, app: Router) -> std::io::Result<Server> {
        Server::start_on(TcpListener::bind((bind, port))?, app)
    }

    /// Serve `app` on a socket that is already bound (remote mode picks its port from the proxied range).
    pub fn start_on(std_listener: TcpListener, app: Router) -> std::io::Result<Server> {
        std_listener.set_nonblocking(true)?;
        let port = std_listener.local_addr()?.port();
        let (tx, rx) = oneshot::channel::<()>();
        let (fin_tx, fin_rx) = std::sync::mpsc::channel::<()>();
        runtime().spawn(async move {
            if let Ok(l) = tokio::net::TcpListener::from_std(std_listener) {
                // backstops for every route: handlers set tighter limits of their own
                let app = app
                    .layer(tower_http::limit::RequestBodyLimitLayer::new(MAX_REQUEST_BODY))
                    .layer(tower_http::timeout::TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, REQUEST_TIMEOUT));
                let _ = axum::serve(
                    l.tap_io(|tcp| {
                        let _ = tcp.set_nodelay(true);
                    }),
                    app,
                )
                .with_graceful_shutdown(async move {
                    let _ = rx.await;
                })
                .await;
            }
            let _ = fin_tx.send(());
        });
        let done = std::thread::spawn(move || {
            let _ = fin_rx.recv();
        });
        Ok(Server { port, shutdown: Some(tx), done: Some(done) })
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(d) = self.done.take() {
            let _ = d.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// An empty answer with a status.
pub fn status(code: u16) -> Response<Body> {
    let mut r = Response::new(Body::empty());
    *r.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    r
}

/// Bytes with headers.
pub fn bytes(code: u16, headers: &[(&str, String)], body: Vec<u8>) -> Response<Body> {
    let mut r = Response::new(Body::from(body));
    *r.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    add_headers(r.headers_mut(), headers);
    r
}

fn add_headers(h: &mut HeaderMap, headers: &[(&str, String)]) {
    for (k, v) in headers {
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
            h.insert(k, v);
        }
    }
}

/// DNS-rebinding guard: the Host header must be one of `allowed` (`127.0.0.1:port`, `localhost:port`).
/// Decides whether a request's Host header names this server (DNS-rebinding guard).
pub type HostCheck = Arc<dyn Fn(&HeaderMap) -> bool + Send + Sync>;

/// The one Host check of every router of the host: 421 (with `body`) before any route runs.
pub fn with_host_guard(app: Router, check: HostCheck, body: &'static str) -> Router {
    app.layer(axum::middleware::from_fn_with_state((check, body), host_guard))
}

async fn host_guard(State((check, body)): State<(HostCheck, &'static str)>, req: Request, next: Next) -> Response<Body> {
    if check(req.headers()) { next.run(req).await } else { bytes(421, &[], body.as_bytes().to_vec()) }
}

pub fn host_allowed(headers: &HeaderMap, allowed: &[String]) -> bool {
    headers.get(header::HOST).and_then(|v| v.to_str().ok()).is_some_and(|h| allowed.iter().any(|a| a == h))
}

pub fn header_str<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn query_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let dec = |s: &str| percent_decode(&s.replace('+', " "));
            Some((dec(k)?, dec(v)?))
        })
        .collect()
}

pub fn mime_of(path: &str) -> &'static str {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "webm" => "video/webm",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

#[derive(Default, Clone)]
pub struct SendFileOpts {
    /// longest body of an open-ended range (`bytes=N-`)
    pub open_range_cap: Option<u64>,
    pub etag: Option<String>,
    pub mtime_s: Option<i64>,
    pub mime: Option<String>,
}

fn http_date(secs: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)],
        d,
        MONTHS[usize::try_from(m - 1).unwrap_or(0)],
        y,
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn none_match(header: &str, etag: &str) -> bool {
    if header.trim() == "*" {
        return true;
    }
    let strip = |t: &str| t.trim().trim_start_matches("W/").to_string();
    header.split(',').any(|t| strip(t) == etag)
}

/// Serve a regular file with validators (strong `ETag`, Last-Modified, 304) and HTTP Range, streamed from disk. `headers` are added last.
pub async fn send_file(method: &Method, req: &HeaderMap, path: &Path, headers: &[(&str, String)], opts: &SendFileOpts) -> Response<Body> {
    let miss = || bytes(404, headers, b"not found".to_vec());
    let Ok(f) = tokio::fs::File::open(path).await else { return miss() };
    let Ok(md) = f.metadata().await else { return miss() };
    if !md.is_file() {
        return miss();
    }
    let size = md.len();
    #[cfg(unix)]
    let (mtime_ns, ctime_ns, ino) = {
        use std::os::unix::fs::MetadataExt;
        (
            i128::from(md.mtime()) * 1_000_000_000 + i128::from(md.mtime_nsec()),
            i128::from(md.ctime()) * 1_000_000_000 + i128::from(md.ctime_nsec()),
            md.ino(),
        )
    };
    #[cfg(not(unix))]
    let (mtime_ns, ctime_ns, ino) = {
        let t = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128);
        (t, t, 0u64)
    };
    let etag = opts.etag.clone().unwrap_or_else(|| format!("\"{size:x}-{mtime_ns:x}-{ctime_ns:x}-{ino:x}\""));
    let mtime_s = opts.mtime_s.unwrap_or_else(|| i64::try_from(mtime_ns / 1_000_000_000).unwrap_or(0));
    let mime = opts.mime.clone().unwrap_or_else(|| mime_of(&path.to_string_lossy()).to_string());
    let mut base: Vec<(&str, String)> = vec![
        ("Content-Type", mime),
        ("Accept-Ranges", "bytes".into()),
        ("Cache-Control", "no-cache".into()),
        ("X-Content-Type-Options", "nosniff".into()),
        ("ETag", etag.clone()),
        ("Last-Modified", http_date(mtime_s)),
    ];
    for (k, v) in headers {
        base.retain(|(bk, _)| !bk.eq_ignore_ascii_case(k));
        base.push((*k, v.clone()));
    }
    let ims = header_str(req, "if-modified-since").and_then(parse_http_date);
    let not_modified = match header_str(req, "if-none-match") {
        Some(inm) => none_match(inm, &etag),
        None => ims.is_some_and(|t| mtime_s <= t),
    };
    if not_modified {
        return bytes(304, &base, Vec::new());
    }
    let range_ok = match header_str(req, "if-range") {
        None => true,
        Some(r) if r.starts_with('"') => r == etag,
        Some(r) => parse_http_date(r) == Some(mtime_s),
    };
    let range = if range_ok { header_str(req, "range").and_then(parse_range) } else { None };
    let (code, start, end) = match range {
        Some((a, b)) => {
            let start = match a {
                Some(a) => a,
                None => size.saturating_sub(b.unwrap_or(0)),
            };
            let mut end = if a.is_some() { b.unwrap_or(size.saturating_sub(1)) } else { size.saturating_sub(1) };
            end = end.min(size.saturating_sub(1));
            if let (Some(cap), Some(_), None) = (opts.open_range_cap, a, b) {
                end = end.min(start + cap - 1);
            }
            if size == 0 || start > end {
                base.push(("Content-Range", format!("bytes */{size}")));
                return bytes(416, &base, Vec::new());
            }
            base.push(("Content-Range", format!("bytes {start}-{end}/{size}")));
            (206, start, end)
        }
        None => (200, 0, size.saturating_sub(1)),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    base.push(("Content-Length", len.to_string()));
    let body = if *method == Method::HEAD || len == 0 {
        Body::empty()
    } else {
        let mut tf = f;
        if tf.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return miss();
        }
        Body::from_stream(tokio_util::io::ReaderStream::with_capacity(tf.take(len), 64 * 1024))
    };
    let mut r = Response::new(body);
    *r.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    add_headers(r.headers_mut(), &base);
    r
}

fn parse_range(v: &str) -> Option<(Option<u64>, Option<u64>)> {
    let r = v.strip_prefix("bytes=")?;
    let (a, b) = r.split_once('-')?;
    let a = if a.is_empty() { None } else { Some(a.parse().ok()?) };
    let b = if b.is_empty() { None } else { Some(b.parse().ok()?) };
    if a.is_none() && b.is_none() {
        return None;
    }
    Some((a, b))
}

/// IMF-fixdate to Unix seconds ("Sun, 06 Nov 1994 08:49:37 GMT"); other formats are not dates here
fn parse_http_date(v: &str) -> Option<i64> {
    let p: Vec<&str> = v.split_whitespace().collect();
    if p.len() != 6 || p[5] != "GMT" {
        return None;
    }
    let d: i64 = p[1].parse().ok()?;
    let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter()
        .position(|x| *x == p[2])
        .and_then(|i| i64::try_from(i).ok())?
        + 1;
    let y: i64 = p[3].parse().ok()?;
    let t: Vec<i64> = p[4].split(':').filter_map(|x| x.parse().ok()).collect();
    if t.len() != 3 {
        return None;
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86400 + t[0] * 3600 + t[1] * 60 + t[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_dates_round_trip() {
        assert_eq!(http_date(784_111_777), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=2-5"), Some((Some(2), Some(5))));
        assert_eq!(parse_range("bytes=2-"), Some((Some(2), None)));
        assert_eq!(parse_range("bytes=-3"), Some((None, Some(3))));
        assert_eq!(parse_range("bytes=-"), None);
    }

    #[test]
    fn percent_and_query() {
        assert_eq!(percent_decode("a%2Fb%20c").as_deref(), Some("a/b c"));
        assert_eq!(query_pairs("a=1&b=x%20y&c"), vec![("a".into(), "1".into()), ("b".into(), "x y".into()), ("c".into(), String::new())]);
    }
}
