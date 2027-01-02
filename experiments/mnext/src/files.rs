//! The files a page may ask for: its project's and the libraries'.
use crate::scripts::module_path;
use crate::workers::note_timed;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Files { /* the paths the page may read (one ending in a slash is a folder); None: every file of the project */ pub(crate) reads: Option<Vec<String>>, pub(crate) project: PathBuf, pub(crate) lib: PathBuf, /* what it asked for and did not get */ pub(crate) missing: Arc<std::sync::Mutex<Vec<String>>>, /* how many files were asked for */ pub(crate) asked: Arc<std::sync::atomic::AtomicUsize> }
impl Files {
    /// Whether the page may read `p`: never a private name or a path that climbs, and with a list of reads
    /// (`--reads`, the one Mosio holds Chromium's pages to) only what is on it.
    pub(crate) fn may_read(&self, p: &str) -> bool {
        let p = format!("/{}", p.trim_start_matches('/'));
        if p.split(['/', '\\']).any(|x| x == ".." || private_name(x)) { return false; }
        match &self.reads {
            None => true,
            Some(a) => p == "/_lib/mosio/mosio.min.js" || a.iter().any(|x| *x == p || (x.ends_with('/') && p.starts_with(x.as_str()))),
        }
    }
    /// The file `p` names. One the page may not read is recorded, and named as a file that is not there: so is a link,
    /// and a file that is not inside the project or the libraries once every link on the way is followed.
    pub(crate) fn path(&self, p: &str) -> PathBuf {
        let denied = |why: &str| { self.missing.lock().unwrap().push(format!("{why}: {p}")); PathBuf::from("/nonexistent/mnext/not-readable") };
        if !self.may_read(p) { return denied("undeclared read"); }
        let (root, file) = match p.strip_prefix("/_lib/") { Some(r) => (&self.lib, self.lib.join(r)), None => (&self.project, self.project.join(p.trim_start_matches('/'))) };
        if std::fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) { return denied("a link is not read"); }
        match (std::fs::canonicalize(&file), std::fs::canonicalize(root)) {
            (Ok(real), Ok(root)) if !real.starts_with(&root) => denied("outside the project"),
            (Ok(real), Ok(_)) => real,
            _ => file,
        }
    }
    /// The pictures the page will probably ask for, by what its text looks like: names with the ending of one. Where some
    /// of them are put together by the script, the pictures in the folders the page names come after those, and with a
    /// list of reads the ones on it. Nothing is noted of a file that is not there: the page may never ask for it.
    pub(crate) fn pictures(&self, html: &str) -> Vec<PathBuf> {
        const ENDS: [&str; 4] = [".webp", ".png", ".jpg", ".jpeg"];
        let quiet = Files { missing: Default::default(), ..self.clone() };
        let mut all = vec![];
        let mut add = |p: PathBuf| { let there = p.is_file(); if there && !all.contains(&p) && all.len() < 256 { all.push(p); } there };
        let (mut folders, mut made) = (std::collections::BTreeSet::new(), false);
        for word in html.split(|c: char| c.is_whitespace() || "\"'`(){}$,;=<>".contains(c)).filter(|w| (1..512).contains(&w.len())) {
            let word = word.strip_prefix("http://mosio.local").unwrap_or(word);
            if ENDS.iter().any(|e| word.ends_with(e)) { made |= !add(quiet.path(&module_path("/scenes/s.html", word))); }
            else if let Some(i) = word.rfind('/').filter(|_| !word.contains("//") && !word.contains("_lib/")) { if folders.len() < 256 { folders.insert(module_path("/scenes/s.html", &word[..i])); } }
        }
        if !made { return all; }
        if let Some(reads) = &self.reads {
            for p in reads.iter().filter(|p| ENDS.iter().any(|e| p.ends_with(e))) { add(quiet.path(p)); }
            return all;
        }
        for f in folders.iter().filter(|f| f.len() > 1) {
            let Ok(files) = std::fs::read_dir(quiet.path(f)) else { continue };
            let mut files: Vec<String> = files.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| ENDS.iter().any(|e| n.ends_with(e))).collect();
            files.sort();
            for n in files { add(quiet.path(&format!("{f}/{n}"))); }
        }
        all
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

/// A name a page never reads: Mosio's own folder, version control's, and `.env` files, under any spelling a
/// case-insensitive filesystem takes for the same entry (trailing dots and spaces, an NTFS stream suffix, characters
/// HFS+ ignores). The same names Mosio's asset server keeps from Chromium's pages.
fn private_name(name: &str) -> bool {
    let base: String = name.split(':').next().unwrap_or("").chars()
        .filter(|c| !matches!(*c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')).collect();
    let n = base.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    matches!(n.as_str(), ".mosio" | ".git" | ".hg" | ".svn" | "git~1") || n.starts_with(".env")
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A still WebP is read by another library than the `image` crate, with the same pixels.
    #[test]
    fn a_webp_has_the_same_pixels() {
        let mut seen = 0;
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/blobs")).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "webp")) {
            let bytes = std::fs::read(f.path()).unwrap();
            let own = image::load_from_memory(&bytes).unwrap().into_rgba8();
            let (w, h, px) = blitz_dom::util::decode_picture(&bytes).unwrap();
            assert!((w, h) == own.dimensions() && *px == own.into_raw(), "{}", f.path().display());
            seen += 1;
        }
        assert!(seen > 3);
    }
    /// The pictures a page names, and those of the folders it names where the script puts a name together. What was
    /// decoded early is what is decoded when asked for, and what nobody asked for is not kept.
    #[test]
    fn pictures_are_found_and_decoded_early() {
        let dir = std::env::temp_dir().join(format!("mnext-pictures-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets/more")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        for (i, p) in ["assets/a.png", "assets/more/b1.png", "assets/more/b2.png", "other/c.png"].iter().enumerate() {
            image::RgbaImage::from_pixel(3, 2, image::Rgba([i as u8, 2, 3, 200])).save(dir.join(p)).unwrap();
        }
        let files = |reads: Option<Vec<String>>| Files { reads, project: dir.clone(), lib: dir.clone(), missing: Default::default(), asked: Default::default() };
        let names = |f: &Files, html: &str| f.pictures(html).iter().map(|p| p.strip_prefix(dir.canonicalize().unwrap()).unwrap().to_str().unwrap().replace('\\', "/")).collect::<Vec<_>>();
        let all = files(None);
        assert_eq!(names(&all, r#"<img src="../assets/a.png"><img src="../assets/gone.png?">"#), ["assets/a.png"]);
        let made = "load(`../assets/more/${name}.png`); a = '/assets/a.png'";
        assert_eq!(names(&all, made), ["assets/a.png", "assets/more/b1.png", "assets/more/b2.png"]);
        assert_eq!(names(&files(Some(vec!["/assets/more/b2.png".into()])), made), ["assets/more/b2.png"]);
        assert!(all.missing.lock().unwrap().is_empty());
        let early = blitz_dom::util::Early::start(all.pictures(made));
        for (p, first) in [("assets/a.png", 0), ("assets/more/b2.png", 2), ("other/c.png", 3)] {
            let (w, h, px) = blitz_dom::util::decode_picture(&std::fs::read(dir.join(p)).unwrap()).unwrap();
            assert_eq!((w, h, &px[..4]), (3, 2, &[first, 2, 3, 200][..]));
        }
        early.end();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
