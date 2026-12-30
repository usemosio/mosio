//! The files a page may ask for: its project's and the libraries'.
use crate::workers::note_timed;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Files { pub(crate) project: PathBuf, pub(crate) lib: PathBuf, /* what it asked for and did not get */ pub(crate) missing: Arc<std::sync::Mutex<Vec<String>>>, /* how many files were asked for */ pub(crate) asked: Arc<std::sync::atomic::AtomicUsize> }
impl Files {
    pub(crate) fn path(&self, p: &str) -> PathBuf {
        match p.strip_prefix("/_lib/") { Some(r) => self.lib.join(r), None => self.project.join(p.trim_start_matches('/')) }
    }
    /// The engine's own scene primitives are built into Mosio, not installed: a scene loads them without listing
    /// them in "libraries". `mosio.min.js` here is the pinned engine's file.
    pub(crate) fn read(&self, p: &str) -> std::io::Result<Vec<u8>> {
        if p == "/_lib/mosio/mosio.min.js" { return Ok(include_bytes!("mosio.min.js").to_vec()); }
        std::fs::read(self.path(p))
    }
}
impl NetProvider for Files {
    fn fetch(&self, _doc: usize, req: Request, handler: Box<dyn NetHandler>) {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if req.url.scheme() == "data" {
            return match data_url::DataUrl::process(req.url.as_str()).ok().and_then(|d| d.decode_to_vec().ok()) {
                Some((b, _)) => handler.bytes(req.url.to_string(), Bytes::from(b)),
                None => { self.missing.lock().unwrap().push("missing file: a data: URL that cannot be read".into()); handler.error(req.url.to_string(), "bad data URL".into()) }
            };
        }
        if req.url.host_str() != Some("mosio.local") {
            self.missing.lock().unwrap().push(format!("network: {} is not in the project", req.url));
            return handler.error(req.url.to_string(), "not in the project".into());
        }
        // a reference into the page itself (`url(#id)` of a filter) is not a file of the project
        if req.url.path() == "/scenes/s.html" { return handler.error(req.url.to_string(), "the page itself".into()); }
        match self.read(req.url.path()) {
            Ok(b) => {
                if req.url.path().ends_with(".css") { note_timed(&b); }
                handler.bytes(req.url.to_string(), Bytes::from(b))
            }
            Err(e) => { self.missing.lock().unwrap().push(format!("missing file: {}", req.url.path())); handler.error(req.url.to_string(), e.to_string()) }
        }
    }
}
