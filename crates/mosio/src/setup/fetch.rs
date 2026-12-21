//! Download with a SHA-256 check, and unpacking of zip, gzip and tgz archives.

use super::error::{Result, SetupError};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

pub(crate) fn sha256_file(p: &Path) -> io::Result<String> {
    let mut h = Sha256::new();
    io::copy(&mut File::open(p)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

pub(crate) fn has_sha(p: &Path, want: &str) -> bool {
    sha256_file(p).is_ok_and(|g| g == want)
}

/// `Ok` when the file's SHA-256 is `want`; otherwise the typed mismatch error.
pub(crate) fn verify(p: &Path, want: &str, what: &str) -> Result<()> {
    let got = sha256_file(p).map_err(|e| SetupError::io(p, e))?;
    if got == want { Ok(()) } else { Err(SetupError::Checksum { what: what.into(), got, want: want.into() }) }
}

fn pid_suffixed(p: &Path, tag: &str) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(format!(".{tag}-{}", std::process::id()));
    PathBuf::from(s)
}

/// `p` with a process-unique suffix: a scratch name next to it for an atomic rename.
pub(crate) fn tmp_path(p: &Path) -> PathBuf {
    pid_suffixed(p, "tmp")
}

fn http_err(url: &str, e: impl std::fmt::Display) -> SetupError {
    SetupError::Http { url: url.into(), msg: e.to_string() }
}

/// Is an HTTP status the kind that means "this host will not serve us" (4xx other than 408 and 429, 403 and 407 from a
/// proxy included), so retrying is pointless and a mirror is the next step? Shared with the registry mirror fallback.
pub(crate) fn status_unreachable(c: u16) -> bool {
    (400..500).contains(&c) && c != 408 && c != 429
}

/// A request error: unreachable (no retry) when the host does not resolve, refuses the connection, or answers 4xx
/// other than 408 and 429 (403 and 407 from a proxy included).
fn request_err(url: &str, e: ureq::Error) -> SetupError {
    match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => SetupError::Unreachable { url: url.into(), msg: e.to_string() },
        ureq::Error::StatusCode(c) if status_unreachable(c) => SetupError::Unreachable { url: url.into(), msg: e.to_string() },
        e => http_err(url, e),
    }
}

/// Fetch `url` into `partial`, resuming with an HTTP Range request when a partial file from an earlier, interrupted run is
/// there (a server that answers 200 instead of 206 restarts the file). The hash covers the bytes kept plus the new ones and
/// is checked at the end. An interrupted transfer leaves the partial file for the next run.
fn fetch_once(url: &str, partial: &Path, sha256: Option<&str>, label: &str, on_progress: &mut dyn FnMut(u64, u64)) -> Result<u64> {
    // 15 s to connect: a firewall that drops packets fails fast enough to move on to a mirror
    let agent: ureq::Agent = mosio_telemetry::net::agent_config().timeout_connect(Some(Duration::from_secs(15))).build().into();
    let have = fs::metadata(partial).map(|m| m.len()).unwrap_or(0);
    let mut req = agent.get(url).header("user-agent", "mosio-setup");
    if have > 0 {
        req = req.header("range", format!("bytes={have}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        // 416: the partial file is not a prefix of what the server has (or is already all of it): start over
        Err(ureq::Error::StatusCode(416)) if have > 0 => {
            let _ = fs::remove_file(partial);
            return fetch_once(url, partial, sha256, label, on_progress);
        }
        Err(e) => return Err(request_err(url, e)),
    };
    let resumed = have > 0 && resp.status().as_u16() == 206;
    let total = resp.body().content_length().map(|n| if resumed { n + have } else { n }).unwrap_or(0);
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let (mut hash, mut bytes, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 * 1024]);
    let mut out = if resumed {
        let mut f = File::open(partial).map_err(|e| SetupError::io(partial, e))?;
        io::copy(&mut f, &mut hash).map_err(|e| SetupError::io(partial, e))?;
        bytes = have;
        fs::OpenOptions::new().append(true).open(partial).map_err(|e| SetupError::io(partial, e))?
    } else {
        File::create(partial).map_err(|e| SetupError::io(partial, e))?
    };
    loop {
        let n = reader.read(&mut buf).map_err(|e| http_err(url, e))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| SetupError::io(partial, e))?;
        bytes += n as u64;
        on_progress(bytes, total);
    }
    out.flush().map_err(|e| SetupError::io(partial, e))?;
    if total > 0 && bytes != total {
        return Err(http_err(url, format!("connection closed after {bytes} of {total} bytes")));
    }
    let got = format!("{:x}", hash.finalize());
    match sha256 {
        Some(want) if want != got => Err(SetupError::Checksum { what: label.into(), got, want: want.into() }),
        _ => Ok(bytes),
    }
}

/// Download `url` to `dest` through `dest.part`, which survives an interrupted run: the next call resumes it with a Range
/// request. Checks `sha256` of the whole file; 3 tries, none after a mismatch (the partial file is deleted) or an
/// unreachable host (DNS failure, 403, 404). Nothing is left at `dest` unless the hash matched. Returns the byte count.
pub(crate) fn download(url: &str, dest: &Path, sha256: Option<&str>, label: &str, on_progress: &mut dyn FnMut(u64, u64)) -> Result<u64> {
    if !url.starts_with("https://") {
        return Err(SetupError::NotHttps(url.into()));
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| SetupError::io(dir, e))?;
    }
    let mut partial = dest.as_os_str().to_os_string();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let mut last = None;
    for attempt in 1..=3u64 {
        match fetch_once(url, &partial, sha256, label, on_progress) {
            Ok(n) => {
                fs::rename(&partial, dest).map_err(|e| SetupError::io(dest, e))?;
                return Ok(n);
            }
            Err(e @ SetupError::Checksum { .. }) => {
                let _ = fs::remove_file(&partial);
                return Err(e);
            }
            Err(e @ SetupError::Unreachable { .. }) => return Err(e),
            Err(e) => {
                last = Some(e);
                if attempt < 3 {
                    std::thread::sleep(Duration::from_secs(attempt));
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| http_err(url, "no attempt was made")))
}

/// Try `url`, then each mirror in order, until one succeeds (a network error, an HTTP error or a checksum mismatch moves
/// on to the next). Returns the byte count and the source used; the last error if all fail.
pub(crate) fn download_with_mirrors(
    url: &str,
    mirrors: &[String],
    mut get: impl FnMut(&str) -> Result<u64>,
    mut on_skip: impl FnMut(&str, &SetupError),
) -> Result<(u64, String)> {
    let mut last = None;
    for u in std::iter::once(url).chain(mirrors.iter().map(String::as_str)) {
        match get(u) {
            Ok(n) => return Ok((n, u.to_string())),
            Err(e) => {
                on_skip(u, &e);
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| http_err(url, "no source")))
}

/// A relative path that stays inside its directory (no `..`, no root).
pub(crate) fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

#[cfg(unix)]
pub(crate) fn make_executable(p: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).map_err(|e| SetupError::io(p, e))
}
#[cfg(not(unix))]
pub(crate) fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

fn archive_err(p: &Path, e: impl std::fmt::Display) -> SetupError {
    SetupError::Archive(format!("{}: {e}", p.display()))
}

/// Unpack a whole zip into `dest`. Only regular files and directories are written, below `dest` (names that would
/// leave it are refused, symbolic links are skipped), and the mode is 0755 or 0644 (no setuid bits).
pub(crate) fn unzip_all(zip: &Path, dest: &Path) -> Result<()> {
    let f = File::open(zip).map_err(|e| SetupError::io(zip, e))?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| archive_err(zip, e))?;
    for i in 0..a.len() {
        let mut e = a.by_index(i).map_err(|e| archive_err(zip, e))?;
        let name = e.name().map_err(|e| archive_err(zip, e))?.replace('\\', "/");
        if !safe_rel(name.trim_end_matches('/')) {
            return Err(archive_err(zip, format!("unsafe path {name}")));
        }
        let mode = e.unix_mode().unwrap_or(0o644);
        let to = dest.join(name.trim_end_matches('/'));
        if e.is_dir() {
            fs::create_dir_all(&to).map_err(|e| SetupError::io(&to, e))?;
            continue;
        }
        if e.is_symlink() || (mode & 0o170000 != 0 && mode & 0o170000 != 0o100000) {
            continue;
        }
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).map_err(|e| SetupError::io(dir, e))?;
        }
        let mut out = File::create(&to).map_err(|e| SetupError::io(&to, e))?;
        io::copy(&mut e, &mut out).map_err(|e| archive_err(zip, e))?;
        drop(out);
        if mode & 0o111 != 0 {
            make_executable(&to)?;
        }
    }
    Ok(())
}

/// Write one member of a zip to `dest`.
pub(crate) fn unzip_member(zip: &Path, member: &str, dest: &Path) -> Result<()> {
    let f = File::open(zip).map_err(|e| SetupError::io(zip, e))?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| archive_err(zip, e))?;
    let mut m = a.by_name(member).map_err(|e| archive_err(zip, format!("{member}: {e}")))?;
    let mut out = File::create(dest).map_err(|e| SetupError::io(dest, e))?;
    io::copy(&mut m, &mut out).map_err(|e| SetupError::io(dest, e))?;
    Ok(())
}

/// Gunzip `src` to `dest`.
pub(crate) fn gunzip(src: &Path, dest: &Path) -> Result<()> {
    let mut d = flate2::read::GzDecoder::new(File::open(src).map_err(|e| SetupError::io(src, e))?);
    let mut out = File::create(dest).map_err(|e| SetupError::io(dest, e))?;
    io::copy(&mut d, &mut out).map_err(|e| archive_err(src, e))?;
    Ok(())
}

/// Walk the regular files of a .tgz; `pick` maps an entry path to where it goes below `dest` (`None`: skip it).
pub(crate) fn untar_picked(tgz: &Path, dest: &Path, pick: &dyn Fn(&str) -> Option<String>) -> Result<()> {
    let d = flate2::read::GzDecoder::new(File::open(tgz).map_err(|e| SetupError::io(tgz, e))?);
    let mut ar = tar::Archive::new(d);
    for e in ar.entries().map_err(|e| archive_err(tgz, e))? {
        let mut e = e.map_err(|e| archive_err(tgz, e))?;
        if !e.header().entry_type().is_file() {
            continue;
        }
        let path = e.path().map_err(|e| archive_err(tgz, e))?.to_string_lossy().replace('\\', "/");
        let Some(rel) = pick(&path) else { continue };
        if !safe_rel(&rel) {
            return Err(archive_err(tgz, format!("unsafe path {path}")));
        }
        let to = dest.join(&rel);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).map_err(|e| SetupError::io(dir, e))?;
        }
        e.unpack(&to).map_err(|e| archive_err(tgz, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_checksum_names_both_hashes() {
        let d = tempfile::tempdir().expect("tempdir");
        let f = d.path().join("x");
        fs::write(&f, b"hello").expect("write");
        let got = sha256_file(&f).expect("hash");
        verify(&f, &got, "x").expect("matching hash passes");
        let want = "0".repeat(64);
        let e = verify(&f, &want, "the chrome zip").expect_err("mismatch");
        assert_eq!(e.to_string(), format!("SHA-256 mismatch for the chrome zip: got {got}, the lock pins {want}"));
    }

    /// A one-file HTTP server with Range support; the first request is cut off after `cut` bytes.
    fn serve(body: Vec<u8>, cut: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader};
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}/f", l.local_addr().expect("addr"));
        let h = std::thread::spawn(move || {
            let mut ranges = vec![];
            for (i, c) in l.incoming().take(2).enumerate() {
                let mut c = c.expect("conn");
                let mut r = BufReader::new(c.try_clone().expect("clone"));
                let (mut line, mut range) = (String::new(), None);
                while r.read_line(&mut line).expect("line") > 2 {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().trim_end_matches('-').parse::<usize>().ok();
                    }
                    line.clear();
                }
                ranges.push(format!("{range:?}"));
                let from = range.unwrap_or(0);
                let rest = &body[from..];
                let head = if range.is_some() {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\n\r\n",
                        rest.len(),
                        body.len() - 1,
                        body.len()
                    )
                } else {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", rest.len())
                };
                c.write_all(head.as_bytes()).expect("head");
                c.write_all(if i == 0 { &rest[..cut] } else { rest }).expect("body");
            }
            ranges
        });
        (url, h)
    }

    #[test]
    fn an_interrupted_download_resumes_with_a_range_request_and_still_checks_the_hash() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let want = format!("{:x}", Sha256::digest(&body));
        let (url, server) = serve(body.clone(), 100_000);
        let d = tempfile::tempdir().expect("tempdir");
        let part = d.path().join("f.part");
        let first = fetch_once(&url, &part, Some(&want), "f", &mut |_, _| {});
        assert!(first.is_err(), "the cut-off transfer fails");
        assert_eq!(fs::metadata(&part).expect("kept").len(), 100_000, "the partial file stays for the next run");
        let n = fetch_once(&url, &part, Some(&want), "f", &mut |_, _| {}).expect("resumes");
        assert_eq!((n, fs::read(&part).expect("read")), (300_000, body));
        assert_eq!(server.join().expect("server"), ["None", "Some(100000)"]);
    }

    #[test]
    fn a_failing_url_falls_through_to_the_mirror_and_the_hash_still_decides() {
        let want = "a".repeat(64);
        let mut tried = vec![];
        let got = download_with_mirrors(
            "https://primary/x",
            &["https://bad/x".to_string(), "https://good/x".to_string()],
            |u| {
                tried.push(u.to_string());
                match u {
                    "https://primary/x" => Err(http_err(u, "ENOTFOUND")),
                    "https://bad/x" => Err(SetupError::Checksum { what: "x".into(), got: "b".repeat(64), want: want.clone() }),
                    _ => Ok(7),
                }
            },
            |_, _| {},
        )
        .expect("mirror used");
        assert_eq!(got, (7, "https://good/x".to_string()));
        assert_eq!(tried, ["https://primary/x", "https://bad/x", "https://good/x"]);
        let e = download_with_mirrors("https://p/x", &["https://m/x".to_string()], |u| Err(http_err(u, "down")), |_, _| {})
            .expect_err("all fail");
        assert!(e.to_string().contains("https://m/x"), "{e}");
    }

    #[test]
    fn a_blocked_host_is_not_retried_but_a_server_error_is() {
        let u = "https://example.invalid/x.zip";
        assert!(matches!(request_err(u, ureq::Error::HostNotFound), SetupError::Unreachable { .. }));
        assert!(matches!(request_err(u, ureq::Error::StatusCode(403)), SetupError::Unreachable { .. }));
        assert!(matches!(request_err(u, ureq::Error::StatusCode(429)), SetupError::Http { .. }));
        assert!(matches!(request_err(u, ureq::Error::StatusCode(503)), SetupError::Http { .. }));
    }

    #[test]
    fn plain_http_and_escaping_paths_are_refused() {
        let d = tempfile::tempdir().expect("tempdir");
        let e = download("http://example.com/x", &d.path().join("x"), None, "x", &mut |_, _| {}).expect_err("http");
        assert!(matches!(e, SetupError::NotHttps(_)));
        assert!(safe_rel("a/b.js") && !safe_rel("../a") && !safe_rel("/a") && !safe_rel(""));
    }

    fn zip_with(path: &Path, f: impl FnOnce(&mut zip::ZipWriter<File>)) {
        let mut w = zip::ZipWriter::new(File::create(path).expect("create"));
        f(&mut w);
        w.finish().expect("finish");
    }

    #[test]
    fn unzip_writes_files_only_skips_symlinks_and_refuses_escapes() {
        use std::io::Write as _;
        let d = tempfile::tempdir().expect("tempdir");
        let opts = zip::write::SimpleFileOptions::default();
        let ok = d.path().join("ok.zip");
        zip_with(&ok, |w| {
            w.start_file("dir/a.txt", opts.unix_permissions(0o4755)).expect("file");
            w.write_all(b"hi").expect("write");
            w.add_symlink("dir/link", "/etc/passwd", opts).expect("symlink");
        });
        let out = d.path().join("out");
        unzip_all(&ok, &out).expect("unzip");
        assert_eq!(fs::read(out.join("dir/a.txt")).expect("read"), b"hi");
        assert!(fs::symlink_metadata(out.join("dir/link")).is_err(), "the symlink is skipped");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(out.join("dir/a.txt")).expect("meta").permissions().mode() & 0o7777, 0o755);
        }
        let bad = d.path().join("bad.zip");
        zip_with(&bad, |w| {
            w.start_file("../evil", opts).expect("file");
            w.write_all(b"x").expect("write");
        });
        let e = unzip_all(&bad, &d.path().join("out2")).expect_err("escape");
        assert!(e.to_string().contains("unsafe path"), "{e}");
        assert!(!d.path().join("evil").exists());
    }
}
