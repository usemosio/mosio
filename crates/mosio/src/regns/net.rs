//! Network access for registries: the SSRF guard and DNS pinning, fetching and caching item files.

use super::*;

/// Does the host of an `https://` URL name this machine or a private/link-local/loopback network (blind SSRF)?
/// Literal IPs and the usual local names are refused; a DNS name that resolves inward cannot be seen here.
pub(super) fn internal_host(url: &str) -> bool {
    use std::net::IpAddr;
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    if auth.contains('@') {
        return true; // userinfo hides the real host from a reader; never needed
    }
    let host = match auth.strip_prefix('[') {
        Some(r) => r.split(']').next().unwrap_or(""),
        None => auth.rsplit_once(':').map_or(auth, |(h, _)| h),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") {
        return true;
    }
    let all_num = !host.is_empty() && host.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'x' || b.is_ascii_hexdigit());
    match host.parse::<IpAddr>() {
        Ok(ip) => ip_internal(ip),
        // `2130706433`, `0x7f.1`, `0177.0.0.1`: numeric forms curl accepts that `parse` does not
        Err(_) => all_num && host.bytes().any(|b| b.is_ascii_digit()),
    }
}

/// Is this address on this machine or a non-public network (loopback, private, link-local, CGNAT, unspecified, multicast,
/// benchmarking, IETF-reserved, NAT64, or an IPv4-mapped IPv6 address)?
pub(super) fn ip_internal(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_multicast()
                || o[0] == 0
                || o[0] >= 240
                || o[0] == 100 && (o[1] & 0xc0) == 64
                || o[..3] == [192, 0, 0]
                || o[0] == 198 && (o[1] & 0xfe) == 18
        }
        IpAddr::V6(a) => {
            a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (a.segments()[0] & 0xfe00) == 0xfc00
                || (a.segments()[0] & 0xffc0) == 0xfe80
                || a.to_ipv4_mapped().is_some()
                || a.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0]
        }
    }
}

/// Host and port of an `https://` URL (443 by default).
pub(super) fn host_port(url: &str) -> (String, u16) {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = match auth.strip_prefix('[') {
        Some(r) => {
            let (h, tail) = r.split_once(']').unwrap_or((r, ""));
            (h, tail.strip_prefix(':'))
        }
        None => match auth.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (auth, None),
        },
    };
    (host.trim_end_matches('.').to_ascii_lowercase(), port.and_then(|p| p.parse().ok()).unwrap_or(443))
}

pub(super) type Resolver<'a> = &'a dyn Fn(&str, u16) -> std::io::Result<Vec<std::net::IpAddr>>;

/// Resolve the host of `url` now, refuse it if ANY address is non-public, and return the curl arguments that pin the
/// connection to exactly those vetted addresses (`--resolve host:port:addr,...`; the Host header and TLS SNI stay the host
/// name), so a DNS answer that changes between this check and the connection cannot redirect the request. A literal IP
/// has nothing to resolve. Redirects are never followed (a 3xx is an error), so there is no second hop to vet.
pub(super) fn pin_with(url: &str, resolve: Resolver) -> Result<Vec<String>> {
    ensure!(!internal_host(url), "E_REGISTRY_CONFIG: {url} points at a local or private address");
    let (host, port) = host_port(url);
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Ok(vec![]);
    }
    let addrs = resolve(&host, port).map_err(|e| anyhow::anyhow!("E_REGISTRY_OFFLINE: cannot resolve {host}: {e}"))?;
    ensure!(!addrs.is_empty(), "E_REGISTRY_OFFLINE: {host} has no address");
    if let Some(bad) = addrs.iter().find(|a| ip_internal(**a)) {
        bail!("E_REGISTRY_CONFIG: {host} resolves to a local or private address ({bad}); refused");
    }
    let list: Vec<String> = addrs.iter().map(|a| if a.is_ipv6() { format!("[{a}]") } else { a.to_string() }).collect();
    Ok(vec!["--resolve".into(), format!("{host}:{port}:{}", list.join(","))])
}

pub(super) fn pin_args(url: &str) -> Result<Vec<String>> {
    use std::net::ToSocketAddrs;
    let env = |k: &str| std::env::var(k).ok();
    if proxied(&host_port(url).0, &env) {
        // curl hands the request to the proxy, which resolves the name; local DNS may not exist at all (agent sandboxes),
        // and `--resolve` would not apply to a proxied connection anyway. The literal-host SSRF check above still runs.
        ensure!(!internal_host(url), "E_REGISTRY_CONFIG: {url} points at a local or private address");
        return Ok(vec![]);
    }
    pin_with(url, &|h, p| Ok((h, p).to_socket_addrs()?.map(|s| s.ip()).collect()))
}

/// Will curl send a request for `host` through a proxy (`https_proxy`/`HTTPS_PROXY`/`all_proxy`/`ALL_PROXY`, minus
/// `no_proxy`/`NO_PROXY`, curl's rules: `*` or a comma list of host suffixes)?
pub(super) fn proxied(host: &str, env: &dyn Fn(&str) -> Option<String>) -> bool {
    let set = |ks: &[&str]| ks.iter().find_map(|k| env(k).filter(|v| !v.trim().is_empty()));
    if set(&["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]).is_none() {
        return false;
    }
    let no = set(&["no_proxy", "NO_PROXY"]).unwrap_or_default();
    !no.split(',')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .any(|s| s == "*" || host == s || host.ends_with(&format!(".{s}")))
}

pub(super) fn fetch_text(ns: &Ns, name: &str) -> Result<String> {
    let url = ns.template.replace("{name}", name);
    let mirror = ns.mirror.as_ref().map(|m| m.replace("{name}", name));
    mirror::with_mirror(&mirror::STATE, &url, mirror.as_deref(), |u| fetch_url_text(ns, u))
}

/// One read of `url`; retries and the mirror are `with_mirror`'s business.
fn fetch_url_text(ns: &Ns, url: &str) -> Result<String> {
    if let Some(p) = url.strip_prefix("file://") {
        ensure!(ns.allow_file, "E_REGISTRY_CONFIG: file:// is not allowed here");
        let b = std::fs::read(p).with_context(|| format!("E_REGISTRY_OFFLINE: reading {p}"))?;
        ensure!(b.len() <= MAX_BYTES, "E_REGISTRY_FORMAT: {url} is larger than {MAX_BYTES} bytes");
        return String::from_utf8(b).with_context(|| format!("E_REGISTRY_FORMAT: {url} is not UTF-8"));
    }
    ensure!(url.starts_with("https://"), "E_REGISTRY_CONFIG: only https:// registries are read");
    let mut cmd = Command::new("curl");
    // no redirects: custom headers would follow them to another host
    cmd.args([
        "-fsS",
        "--proto",
        "=https",
        "--tlsv1.2",
        "--connect-timeout",
        if ns.quick { "5" } else { "15" },
        "--max-time",
        if ns.quick { "15" } else { "60" },
    ])
    .args(["--max-filesize", &MAX_BYTES.to_string()]);
    if ns.vet_dns {
        // a namespace a project (or an owner/repo id) named: its host may not resolve into this machine or its network
        cmd.args(pin_args(url)?);
    }
    // headers go in a private file, not on the command line (where `ps` would show them)
    let hdr_file = if ns.headers.is_empty() {
        None
    } else {
        let mut f = tempfile::NamedTempFile::new()?;
        use std::io::Write;
        for (k, v) in &ns.headers {
            writeln!(f, "{k}: {v}")?;
        }
        cmd.arg("-H").arg(format!("@{}", f.path().display()));
        Some(f)
    };
    cmd.arg(url);
    let o = crate::lifecycle::output(&mut cmd, "curl", crate::lifecycle::global()).context("E_REGISTRY_OFFLINE: cannot run curl")?;
    drop(hdr_file);
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(mirror::curl_failure(
            o.status.code(),
            &err,
            format!("E_REGISTRY_OFFLINE: reading {url} failed ({}); offline use needs an earlier read of this item", err.trim()),
        ));
    }
    String::from_utf8(o.stdout).with_context(|| format!("E_REGISTRY_FORMAT: {url} is not UTF-8"))
}

pub(super) fn registry_home() -> PathBuf {
    let home = std::env::var_os("MOSIO_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::platform::user_home().map(|h| h.join(".mosio")))
        .unwrap_or_else(|| PathBuf::from(".mosio-home"));
    home.join("registry")
}

pub(super) fn cache_dir(ns: &Ns) -> PathBuf {
    registry_home().join(ns.cache_key())
}

/// `curl` to a temporary file: the given protocol only, no redirects (a 3xx is refused), HTTP 200 required, at most `cap`
/// bytes. Typed `E_REGISTRY_FETCH` errors. The file is on disk, never in memory.
pub(crate) fn curl_to_temp(url: &str, proto: &str, cap: usize, dir: Option<&Path>) -> Result<tempfile::NamedTempFile> {
    let out = match dir {
        Some(d) => tempfile::NamedTempFile::new_in(d),
        None => tempfile::NamedTempFile::new(),
    }
    .context("E_REGISTRY_FETCH: no temporary file")?;
    let mut cmd = Command::new("curl");
    if url.starts_with("https://") {
        cmd.args(pin_args(url)?);
    }
    cmd.args(["-sS", "--globoff", "--proto", proto, "--tlsv1.2", "--connect-timeout", "15", "--max-time", "600"])
        .args(["--max-filesize", &cap.to_string(), "-o"])
        .arg(out.path())
        .args(["-w", "%{http_code}"])
        .arg(url);
    let o = crate::lifecycle::output(&mut cmd, "curl", crate::lifecycle::global()).context("E_REGISTRY_FETCH: cannot run curl")?;
    let code = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        if let Some(r) = mirror::curl_unreachable(o.status.code(), &err) {
            return Err(
                anyhow::Error::new(mirror::Unreachable(r)).context(format!("E_REGISTRY_FETCH: downloading {url} failed ({})", err.trim()))
            );
        }
        let big = o.status.code() == Some(63);
        bail!(
            "E_REGISTRY_FETCH: downloading {url} failed ({}); offline use needs an earlier download of this file",
            if big { format!("larger than {cap} bytes") } else { String::from_utf8_lossy(&o.stderr).trim().to_string() }
        );
    }
    ensure!(!code.starts_with('3'), "E_REGISTRY_FETCH: {url} answered HTTP {code}; redirects are not followed");
    if let Ok(c) = code.parse::<u16>()
        && crate::setup::status_unreachable(c)
    {
        return Err(anyhow::Error::new(mirror::Unreachable(format!("HTTP {code}")))
            .context(format!("E_REGISTRY_FETCH: {url} answered HTTP {code}")));
    }
    ensure!(code == "200", "E_REGISTRY_FETCH: {url} answered HTTP {code}");
    let len = out.as_file().metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    ensure!(len <= cap as u64, "E_REGISTRY_FETCH: {url} is larger than {cap} bytes");
    Ok(out)
}

pub(crate) fn curl_get(url: &str, proto: &str, cap: usize) -> Result<Vec<u8>> {
    let out = curl_to_temp(url, proto, cap, None)?;
    std::fs::read(out.path()).context("E_REGISTRY_FETCH: reading the download")
}

/// SHA-256 and size of a file, read in blocks.
pub(crate) fn hash_file(path: &Path) -> Result<(String, u64, Vec<u8>)> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).with_context(|| format!("E_REGISTRY_FETCH: reading {}", path.display()))?;
    let (mut h, mut n, mut head, mut buf) = (Sha256::new(), 0u64, Vec::new(), vec![0u8; 1 << 16]);
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        if head.len() < 1024 {
            head.extend(&buf[..k.min(1024 - head.len())]);
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((h.finalize().iter().map(|x| format!("{x:02x}")).collect(), n, head))
}

/// A URL file of an item as a verified file in the blob cache (`<home>/registry/blobs/<sha256>`), never held in memory:
/// found in the cache (and hashed again), or downloaded to disk, checked (size, sha256, no native program or archive,
/// the font rule) and moved into the cache atomically. Returns the cache path and the first bytes of the file.
pub(crate) fn file_cached(ns: &Ns, f: &Value) -> Result<(PathBuf, Vec<u8>)> {
    ensure!(is_url_file(f), "E_REGISTRY_FETCH: a file with its bytes inline is not cached");
    let (p, url, want, size) = (
        f["path"].as_str().unwrap_or(""),
        f["url"].as_str().unwrap_or(""),
        f["sha256"].as_str().unwrap_or(""),
        f["size"].as_u64().unwrap_or(0),
    );
    face_url_ok(ns, url)?;
    ensure!(
        want.len() == 64 && want.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "E_REGISTRY_HASH: bad sha256 for {p}"
    );
    let dir = registry_home().join("blobs");
    let blob = dir.join(want);
    let check = |path: &Path| -> Result<Vec<u8>> {
        let (got, n, head) = hash_file(path)?;
        ensure!(n == size, "E_REGISTRY_HASH: {url} is {n} bytes, the item says {size}; nothing was written");
        ensure!(got == want, "E_REGISTRY_HASH: {url} has sha256 {got}, the item says {want}; nothing was written");
        if p.ends_with(".ttf") || p.ends_with(".otf") {
            ensure!(
                head.starts_with(&[0, 1, 0, 0]) || head.starts_with(b"true") || head.starts_with(b"OTTO"),
                "E_REGISTRY_FORMAT: {p} is not a TrueType or OpenType font file"
            );
        }
        Ok(head)
    };
    if blob.is_file()
        && let Ok(head) = check(&blob)
    {
        return Ok((blob, head));
    }
    std::fs::create_dir_all(&dir).context("E_REGISTRY_FETCH: cannot create the blob cache")?;
    let tmp = match url.strip_prefix("file://") {
        Some(path) => {
            let m = std::fs::metadata(path).with_context(|| format!("E_REGISTRY_FETCH: reading {path}"))?;
            ensure!(m.is_file() && m.len() <= MAX_URL_FILE as u64, "E_REGISTRY_FETCH: {url} is not a file of at most {MAX_URL_FILE} bytes");
            let mut t = tempfile::NamedTempFile::new_in(&dir)?;
            std::io::copy(&mut std::fs::File::open(path)?, &mut t)?;
            t
        }
        None => curl_to_temp(url, "=https", MAX_URL_FILE, Some(&dir))?,
    };
    let head = check(tmp.path())?;
    if let Some(why) = crate::regskill::native_or_archive(&head) {
        bail!("E_REGISTRY_UNSAFE_FILE: {p} is {why}; nothing was written");
    }
    tmp.persist(&blob).map_err(|e| anyhow::anyhow!("E_REGISTRY_FETCH: cannot store the download: {e}"))?;
    Ok((blob, head))
}

/// The bytes of one file of an item: decoded when inline, else read from the blob cache (`<home>/registry/blobs/<sha256>`,
/// re-verified on every read) or downloaded: the url must pass `face_url_ok`, the size and sha256 must match what the
/// item says (`E_REGISTRY_HASH`), and a font file must start like a TrueType or OpenType file. Nothing is written
/// anywhere until all of that has held; the cache entry is itself written atomically.
pub(crate) fn file_bytes(ns: &Ns, f: &Value) -> Result<Vec<u8>> {
    if !is_url_file(f) {
        let c = f["content"].as_str().unwrap_or("");
        return if f["encoding"] == "base64" { decode_file(c) } else { Ok(c.as_bytes().to_vec()) };
    }
    let (p, url, want, size) = (
        f["path"].as_str().unwrap_or(""),
        f["url"].as_str().unwrap_or(""),
        f["sha256"].as_str().unwrap_or(""),
        f["size"].as_u64().unwrap_or(0),
    );
    face_url_ok(ns, url)?;
    let blob = registry_home().join("blobs").join(want);
    let check = |b: &[u8]| -> Result<()> {
        ensure!(b.len() as u64 == size, "E_REGISTRY_HASH: {url} is {} bytes, the item says {size}; nothing was written", b.len());
        let got: String = Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect();
        ensure!(got == want, "E_REGISTRY_HASH: {url} has sha256 {got}, the item says {want}; nothing was written");
        if p.ends_with(".ttf") || p.ends_with(".otf") {
            ensure!(
                b.starts_with(&[0, 1, 0, 0]) || b.starts_with(b"true") || b.starts_with(b"OTTO"),
                "E_REGISTRY_FORMAT: {p} is not a TrueType or OpenType font file"
            );
        }
        Ok(())
    };
    if let Ok(b) = std::fs::read(&blob)
        && check(&b).is_ok()
    {
        return Ok(b);
    }
    let bytes = match url.strip_prefix("file://") {
        Some(path) => {
            let m = std::fs::metadata(path).with_context(|| format!("E_REGISTRY_FETCH: reading {path}"))?;
            ensure!(m.len() <= MAX_URL_FILE_MEM as u64, "E_REGISTRY_FETCH: {url} is larger than {MAX_URL_FILE_MEM} bytes");
            std::fs::read(path).with_context(|| format!("E_REGISTRY_FETCH: reading {path}"))?
        }
        None => curl_get(url, "=https", MAX_URL_FILE_MEM)?,
    };
    check(&bytes)?;
    if let Some(dir) = blob.parent()
        && std::fs::create_dir_all(dir).is_ok()
        && let Ok(mut t) = tempfile::NamedTempFile::new_in(dir)
    {
        use std::io::Write;
        if t.write_all(&bytes).is_ok() {
            let _ = t.persist(&blob);
        }
    }
    Ok(bytes)
}
