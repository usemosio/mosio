//! The downloads `mosio fix` makes: the external files a scene names (Google Fonts CSS and its woff2, images, other
//! scripts) are brought into `assets/ext/<hash>.<ext>` because a render has no network. Only public http(s) hosts are
//! fetched: a scene must not make the machine read its own network (the cloud renders other people's projects). A URL that
//! cannot be fetched is `E_FETCH` naming it.

use super::rewrite::{Fetched, absolute, is_external, is_library_module, is_library_script, module_specifiers, scan};
use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::time::Duration;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// Largest file, and largest total, taken in one run.
pub(super) const MAX_FILE: usize = 20 * 1024 * 1024;
pub(super) const MAX_TOTAL: usize = 50 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// The longest one run may spend downloading, all files together (each is also bounded by [`TIMEOUT`]).
const RUN_TIMEOUT: Duration = Duration::from_secs(120);
/// Most files one run downloads (an ES module graph from esm.sh or jsDelivr `+esm` is many small files).
pub(super) const MAX_URLS: usize = 150;
/// How deep a module's own imports are followed.
const MAX_MODULE_DEPTH: usize = 16;
/// Google Fonts answers woff2 only to a browser.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

/// Why a URL could not be brought in.
pub(super) fn refused(url: &str, why: &str) -> anyhow::Error {
    anyhow::anyhow!("E_FETCH: could not download {url} ({why}); use another URL, or put the file in the project under assets/")
}

/// Whether loopback and private addresses may be fetched (tests and local development servers only).
fn local_allowed() -> bool {
    std::env::var_os("MOSIO_FETCH_LOCAL").is_some_and(|v| v == "1")
}

/// Whether an address is on the public internet.
pub(super) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..128).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (18..20).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        // Azure's host endpoint (WireServer): public-looking, answered only inside the cloud
        || ip == Ipv4Addr::new(168, 63, 129, 16)
        || a >= 224)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    let embedded = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    // NAT64 64:ff9b::/96, 6to4 2002::/16, Teredo 2001::/32 (the client address is inverted); the local-use NAT64
    // prefix 64:ff9b:1::/48 maps into a private network and is never public
    if s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1 {
        return false;
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return is_public_v4(embedded(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return is_public_v4(embedded(s[1], s[2]));
    }
    if s[0] == 0x2001 && s[1] == 0 {
        return is_public_v4(embedded(!s[6], !s[7]));
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
        || (s[0] & 0xffc0) == 0xfec0
        || (s[0] == 0x2001 && s[1] == 0x0db8)
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0])
        || s[0..6] == [0, 0, 0, 0, 0, 0])
}

/// Whether a host name or literal may be fetched from: a public address, or a name that is not local.
pub(super) fn is_public_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_public_ip(ip);
    }
    !(h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h == "metadata"
        || h == "instance-data"
        || !h.contains('.'))
}

/// The hosts of the proxies the environment names: the connection goes to them, not to the page's host (a proxy resolves
/// the host itself, so the page host is checked by name before the request).
fn proxy_hosts() -> BTreeSet<String> {
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter_map(|v| {
            let v = if v.contains("://") { v } else { format!("http://{v}") };
            v.parse::<Uri>().ok().and_then(|u| u.host().map(str::to_ascii_lowercase))
        })
        .collect()
}

/// DNS for the fetch: every answer must be public, and only the first is used, so the connection goes to the address that
/// was checked (no second lookup that could answer differently).
#[derive(Debug)]
struct PublicResolver {
    proxies: BTreeSet<String>,
}

impl Resolver for PublicResolver {
    fn resolve(&self, uri: &Uri, _config: &ureq::config::Config, _timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let host = uri.host().ok_or(ureq::Error::HostNotFound)?;
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("https") { 443 } else { 80 });
        let found: Vec<SocketAddr> = (host.trim_start_matches('[').trim_end_matches(']'), port).to_socket_addrs()?.collect();
        let checked = self.proxies.contains(&host.to_ascii_lowercase()) || local_allowed();
        if !checked && (!is_public_host(host) || found.iter().any(|a| !is_public_ip(a.ip()))) {
            return Err(ureq::Error::Io(std::io::Error::other("not a public address")));
        }
        let first = found.first().ok_or(ureq::Error::HostNotFound)?;
        let mut out = ResolvedSocketAddrs::from_fn(|_| SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0));
        out.push(*first);
        Ok(out)
    }
}

/// The one agent of a run: no redirects (each hop is checked by [`get`]), no status errors, one timeout.
pub(crate) fn agent() -> ureq::Agent {
    let config = mosio_telemetry::net::agent_config()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(TIMEOUT))
        .user_agent(USER_AGENT)
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::new(), PublicResolver { proxies: proxy_hosts() })
}

/// `rel` as seen from the URL `base`: absolute, protocol-relative, root-relative or relative to the base's folder.
pub(super) fn join_url(base: &str, rel: &str) -> Option<String> {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return Some(rel.to_string());
    }
    let b: Uri = base.parse().ok()?;
    let (scheme, auth) = (b.scheme_str()?, b.authority()?.as_str());
    if rel.starts_with("//") {
        return Some(format!("{scheme}:{rel}"));
    }
    let (rel_path, rel_tail) = rel.split_at(rel.find(['?', '#']).unwrap_or(rel.len()));
    let dir = b.path().rsplit_once('/').map_or("", |(d, _)| d);
    let joined = if rel_path.starts_with('/') { rel_path.to_string() } else { format!("{dir}/{rel_path}") };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    Some(format!("{scheme}://{auth}/{}{rel_tail}", parts.join("/")))
}

/// The extension a fetched file gets: the URL's when it is a known one, else the content type's.
fn extension(url: &str, content_type: &str) -> &'static str {
    let ct = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    if ct == "text/css" {
        return "css";
    }
    let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    let from_url = path.rsplit('.').next().unwrap_or_default();
    for known in [
        "woff2", "woff", "ttf", "otf", "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "js", "mjs", "css", "mp3", "mp4", "wav", "json",
        "ico",
    ] {
        if from_url == known {
            return known;
        }
    }
    match ct.as_str() {
        "font/woff2" => "woff2",
        "font/woff" => "woff",
        "font/ttf" => "ttf",
        "font/otf" => "otf",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/avif" => "avif",
        "text/javascript" | "application/javascript" => "js",
        "application/json" => "json",
        _ => "bin",
    }
}

/// The stem every copy of `url` has under `assets/ext/` (the same URL always has the same name, so a later run finds it).
pub(super) fn stem_of(url: &str) -> String {
    format!("assets/ext/{}.", &hex(&Sha256::digest(url.as_bytes()))[..16])
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One file, its content type and the URL it finally came from, following up to three redirects, each checked like the
/// first request (a module's relative imports are relative to where it came from: unpkg redirects a version range).
pub(crate) fn get(agent: &ureq::Agent, start: &str, budget: &mut usize) -> Result<(Vec<u8>, String, String)> {
    let mut target = start.to_string();
    for _ in 0..4 {
        let uri: Uri = target.parse().map_err(|_| refused(start, "not a valid URL"))?;
        let host = uri.host().unwrap_or_default();
        if !matches!(uri.scheme_str(), Some("http" | "https")) || (!local_allowed() && !is_public_host(host)) {
            return Err(refused(start, "not a public http(s) address"));
        }
        let res = agent.get(target.as_str()).header("Accept", "*/*").call().map_err(|e| refused(start, &e.to_string()))?;
        let status = res.status().as_u16();
        if (300..400).contains(&status) {
            let next =
                res.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(|| refused(start, "redirect without a location"))?;
            target = join_url(&target, next).ok_or_else(|| refused(start, "bad redirect"))?;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(refused(start, &format!("HTTP {status}")));
        }
        let content_type = res.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let limit = MAX_FILE.min(*budget);
        let body = res.into_body().with_config().limit(limit as u64 + 1).read_to_vec().map_err(|e| refused(start, &format!("{e}")))?;
        if body.len() > limit {
            return Err(refused(start, "larger than the limit (20 MB a file, 50 MB in all)"));
        }
        *budget -= body.len();
        return Ok((body, content_type, target));
    }
    Err(refused(start, "too many redirects"))
}

/// The external (non-library) URLs of a text, in order, and whether each is loaded as an ES module.
fn external_urls(path: &str, text: &str) -> Vec<(String, bool)> {
    super::rewrite::scan_file(path, text)
        .into_iter()
        .filter(|r| is_external(&r.url))
        .filter(|r| !(r.script.is_some() && is_library_script(&r.url)) && !(r.module && r.script.is_none() && is_library_module(&r.url)))
        .map(|r| (absolute(&r.url), r.module))
        .collect()
}

/// What a run has used of its limits.
struct Budget {
    bytes: usize,
    count: usize,
    /// when the run started ([`RUN_TIMEOUT`])
    started: std::time::Instant,
}

impl Budget {
    fn new() -> Budget {
        Budget { bytes: MAX_TOTAL, count: 0, started: std::time::Instant::now() }
    }

    fn out_of_time(&self) -> bool {
        self.started.elapsed() > RUN_TIMEOUT
    }
}

/// Brings in one file and, for a stylesheet, the files it names first (then stores it pointing at them); for an ES module,
/// every module it imports by URL or path (stored pointing at their copies, so the module graph loads offline).
fn fetch_one(agent: &ureq::Agent, url: &str, depth: usize, module: bool, out: &mut Fetched, budget: &mut Budget) -> Result<()> {
    if out.paths.contains_key(url) {
        return Ok(());
    }
    // saved before: not downloaded again
    let stem = stem_of(url);
    if let Some(have) = out.stored.iter().find(|p| p.starts_with(&stem)) {
        out.paths.insert(url.to_string(), have.clone());
        return Ok(());
    }
    budget.count += 1;
    if budget.out_of_time() {
        bail!("E_FETCH: downloading took more than {} s in all; put the files in the project under assets/", RUN_TIMEOUT.as_secs());
    }
    if budget.count > MAX_URLS {
        bail!("E_FETCH: more than {MAX_URLS} external files in one run; put them in the project under assets/");
    }
    let (mut body, content_type, from) = get(agent, url, &mut budget.bytes)?;
    let ext = extension(url, &content_type);
    let path = format!("{}{ext}", stem);
    if module && matches!(ext, "js" | "mjs") {
        // known before the imports are followed, so an import cycle ends here
        out.paths.insert(url.to_string(), path.clone());
        let mut code = String::from_utf8_lossy(&body).into_owned();
        let mut inner = Vec::new();
        for (start, end, spec) in module_specifiers(&code, true) {
            if let Some(j) = join_url(&from, &spec) {
                inner.push((start, end, j));
            }
        }
        if depth >= MAX_MODULE_DEPTH && !inner.is_empty() {
            bail!(
                "E_FETCH: the ES module {url} imports modules more than {MAX_MODULE_DEPTH} levels deep; load a bundled build of the library"
            );
        }
        for (_, _, u) in &inner {
            fetch_one(agent, u, depth + 1, true, out, budget)?;
        }
        for (start, end, u) in inner.into_iter().rev() {
            if let Some(p) = out.paths.get(&u) {
                code.replace_range(start..end, &format!("/{p}"));
            }
        }
        body = code.into_bytes();
    }
    if ext == "css" && depth < 2 {
        let mut css = String::from_utf8_lossy(&body).into_owned();
        let mut inner = Vec::new();
        for r in scan(&css) {
            let u = r.url.trim();
            if u.is_empty() || u.starts_with('#') || u.starts_with("data:") {
                continue;
            }
            if let Some(j) = join_url(url, &absolute(u)) {
                inner.push((r.start, r.end, j));
            }
        }
        for (_, _, u) in &inner {
            fetch_one(agent, u, depth + 1, false, out, budget)?;
        }
        for (start, end, u) in inner.into_iter().rev() {
            if let Some(p) = out.paths.get(&u) {
                css.replace_range(start..end, &format!("/{p}"));
            }
        }
        body = css.into_bytes();
    }
    out.paths.insert(url.to_string(), path.clone());
    out.pins.insert(url.to_string(), (path.clone(), hex(&Sha256::digest(&body)), body.len()));
    out.files.push((path, body));
    Ok(())
}

/// A font file name like `Poppins-800.woff2` or `OpenSans-Bold.ttf` as a Google Fonts family and weight.
pub(super) fn font_of(name: &str) -> Option<(String, u16)> {
    static NAME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        #[expect(clippy::expect_used, reason = "a constant pattern, proven by the tests")]
        regex::Regex::new(r"(?i)^([a-z][a-z ]*?)[-_ ]?(\d{3}|thin|extralight|light|regular|medium|semibold|bold|extrabold|black)(?:[-_ ]?italic)?\.(?:woff2|woff|ttf|otf)$")
            .expect("font name pattern")
    });
    let c = NAME.captures(name)?;
    let weight = match c.get(2)?.as_str().to_ascii_lowercase().as_str() {
        "thin" => 100,
        "extralight" => 200,
        "light" => 300,
        "regular" => 400,
        "medium" => 500,
        "semibold" => 600,
        "bold" => 700,
        "extrabold" => 800,
        "black" => 900,
        digits => digits.parse().ok()?,
    };
    // `OpenSans` is the family "Open Sans"
    let raw = c.get(1)?.as_str();
    let mut family = String::new();
    for (i, ch) in raw.chars().enumerate() {
        if i > 0 && ch.is_ascii_uppercase() && !family.ends_with(' ') {
            family.push(' ');
        }
        family.push(ch);
    }
    Some((family.trim().to_string(), weight))
}

/// For font files the texts name relatively but the project lacks: the Google Fonts copy, when Google has the family.
/// A miss is not an error here (the engine's check reports the missing file).
fn recover_fonts(agent: &ureq::Agent, texts: &[&str], have: &dyn Fn(&str) -> bool, out: &mut Fetched, budget: &mut Budget) {
    for text in texts {
        for r in scan(text) {
            let u = r.url.trim();
            let bare = u.split(['?', '#']).next().unwrap_or_default();
            if u.is_empty() || is_external(u) || u.starts_with(['/', '#']) || u.contains(':') {
                continue;
            }
            let Some(name) = bare.rsplit('/').next() else { continue };
            let key = name.to_ascii_lowercase();
            if out.fonts.contains_key(&key) || have(name) {
                continue;
            }
            let Some((family, weight)) = font_of(name) else { continue };
            if budget.out_of_time() {
                return;
            }
            // the same family and weight always land in the same file, so a later run finds it and downloads nothing
            let own = format!("assets/ext/{}.woff2", &hex(&Sha256::digest(format!("gfont|{family}|{weight}").as_bytes()))[..16]);
            if out.stored.contains(&own) {
                out.fonts.insert(key, own);
                continue;
            }
            let css_url = format!("https://fonts.googleapis.com/css2?family={}:wght@{weight}&display=swap", family.replace(' ', "+"));
            let Ok((css, _, _)) = get(agent, &css_url, &mut budget.bytes) else { continue };
            let css = String::from_utf8_lossy(&css).into_owned();
            // the latin subset when the sheet has subsets, else its only file
            let blocks: Vec<&str> = css.split("/*").collect();
            let pick = blocks.iter().find(|b| b.trim_start().starts_with("latin */")).or_else(|| blocks.last());
            let Some(file) = pick.and_then(|b| scan(b).into_iter().find(|r| is_external(&r.url)).map(|r| absolute(&r.url))) else {
                continue;
            };
            let before = out.files.len();
            if fetch_one(agent, &file, 2, false, out, budget).is_err() {
                continue;
            }
            if let Some(path) = out.paths.get(&file).cloned() {
                // kept apart, under its own name: it is stored only when a scene ends up linking it
                if out.files.len() > before
                    && let Some(i) = out.files.iter().position(|(p, _)| p == &path)
                {
                    let (_, data) = out.files.remove(i);
                    if let Some(pin) = out.pins.get_mut(&file) {
                        pin.0 = own.clone();
                    }
                    out.paths.insert(file, own.clone());
                    out.font_files.push((own.clone(), data));
                    out.fonts.insert(key, own);
                } else {
                    out.fonts.insert(key, path);
                }
            }
        }
    }
}

/// Brings in every external file the texts name (stylesheets also bring theirs), or the first error. `stored` are the
/// `assets/ext/` files the project holds; `have` tells whether a file of that name is in the project.
/// `files` are the scenes and shared files as (path, text): a shared module file is read for its imports only.
pub(super) fn prefetch(files: &[(&str, &str)], have: &dyn Fn(&str) -> bool, stored: &[String]) -> Result<Fetched> {
    let mut out = Fetched { stored: stored.iter().filter(|p| p.starts_with("assets/ext/")).cloned().collect(), ..Fetched::default() };
    let urls: Vec<(String, bool)> = files.iter().flat_map(|(p, t)| external_urls(p, t)).collect();
    let texts: Vec<&str> = files.iter().filter(|(p, _)| !super::rewrite::is_module_file(p)).map(|(_, t)| *t).collect();
    let texts = texts.as_slice();
    let wants_fonts = texts
        .iter()
        .any(|t| scan(t).iter().any(|r| !is_external(&r.url) && font_of(r.url.rsplit('/').next().unwrap_or_default()).is_some()));
    if urls.is_empty() && !wants_fonts {
        return Ok(out);
    }
    let agent = agent();
    let mut budget = Budget::new();
    for (url, module) in &urls {
        fetch_one(&agent, url, 0, *module, &mut out, &mut budget)?;
    }
    recover_fonts(&agent, texts, have, &mut out, &mut budget);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_file_names_become_google_families_and_weights() {
        assert_eq!(font_of("Poppins-800.woff2"), Some(("Poppins".into(), 800)));
        assert_eq!(font_of("OpenSans-Bold.ttf"), Some(("Open Sans".into(), 700)));
        assert_eq!(font_of("logo.png"), None);
    }

    #[test]
    fn only_public_hosts_are_fetched() {
        for h in ["8.8.8.8", "fonts.googleapis.com", "2606:4700:4700::1111", "[2606:4700:4700::1111]"] {
            assert!(is_public_host(h), "{h}");
        }
        for h in [
            "localhost",
            "127.0.0.1",
            "10.0.0.5",
            "192.168.1.1",
            "169.254.169.254",
            "metadata",
            "db.internal",
            "printer.local",
            "::1",
            "intranet",
            // cloud metadata and host endpoints (AWS/GCP IPv6 ones are unique-local, Alibaba's is in 100.64/10)
            "168.63.129.16",
            "100.100.100.200",
            "fd00:ec2::254",
            "metadata.google.internal",
            // IPv4 hidden in IPv6: mapped, compatible, NAT64 (well-known and local-use), 6to4, Teredo
            "::ffff:127.0.0.1",
            "[::ffff:169.254.169.254]",
            "::127.0.0.1",
            "64:ff9b::a00:1",
            "64:ff9b:1::808:808",
            "2002:c0a8:101::1",
            "2001:0:4136:e378:8000:63bf:f5ff:fffe",
            "0.0.0.0",
            "[::]",
            "fe80::1",
        ] {
            assert!(!is_public_host(h), "{h}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_resolves_to_a_private_address_is_refused() {
        // `0x7f.1` is not an IP literal by name, but the system resolver turns it into 127.0.0.1: the answer is checked
        let a = agent();
        let mut budget = 1000;
        let e = get(&a, "http://0x7f.1:9/x.png", &mut budget).unwrap_err().to_string();
        assert!(e.contains("not a public address"), "{e}");
    }

    #[test]
    fn a_run_stops_after_its_time_limit() {
        let a = agent();
        let mut out = Fetched::default();
        let mut budget = Budget::new();
        budget.started -= RUN_TIMEOUT + Duration::from_secs(1);
        let e = fetch_one(&a, "https://example.com/a.png", 0, false, &mut out, &mut budget).unwrap_err().to_string();
        assert!(e.starts_with("E_FETCH") && e.contains("in all"), "{e}");
    }

    #[test]
    fn urls_join_like_a_browser_does() {
        let base = "https://fonts.googleapis.com/css2?family=Poppins";
        assert_eq!(join_url(base, "https://x.test/a.woff2").as_deref(), Some("https://x.test/a.woff2"));
        assert_eq!(join_url(base, "//cdn.test/a.woff2").as_deref(), Some("https://cdn.test/a.woff2"));
        assert_eq!(join_url("https://a.test/x/y/s.css", "../f.woff2?v=1").as_deref(), Some("https://a.test/x/f.woff2?v=1"));
        assert_eq!(join_url("https://a.test/x/s.css", "/root.png").as_deref(), Some("https://a.test/root.png"));
    }

    #[test]
    fn a_private_url_is_refused_before_any_connection() {
        let a = agent();
        let mut budget = 1000;
        let e = get(&a, "http://127.0.0.1:1/x.png", &mut budget).unwrap_err().to_string();
        assert!(e.starts_with("E_FETCH:") && e.contains("127.0.0.1"), "{e}");
    }
}
