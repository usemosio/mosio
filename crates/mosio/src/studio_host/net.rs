//! Remote mode networking (public-net.ts): how the Studio host, its bridges and its preview origins are reached when they
//! sit behind a TLS reverse proxy on a domain instead of loopback. Pure configuration and Host rules, plus the listener
//! that picks the first free port of the proxied range.
//!
//!   public URL         `https://studio.example.com`        the Studio page (Host and Origin checks use it, exactly)
//!   subdomain pattern  `p{port}.studio.example.com`        one name per extra server; `{port}` is the listen port
//!   port range         `4311-4330`                         the ports the extra servers may listen on (what the proxy routes)
//!   bind               `0.0.0.0`                           listen address
//!
//! Every preview origin gets `p<port>.<base>`; every scene document `p<port>-<n>.<base>` (same port, a fresh origin per
//! document), so a proxy can route both by the port in the first label.

use regex::Regex;
use std::net::TcpListener;

/// Why remote mode cannot start; the text is shown to the operator.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("{0}")]
    Config(String),
    #[error(
        "E_NO_PORT: no free port in {from}-{to} (one project uses two: bridge + preview origin); close a project or widen --port-range"
    )]
    NoPort { from: u16, to: u16 },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

fn cfg<T>(m: impl Into<String>) -> Result<T, NetError> {
    Err(NetError::Config(m.into()))
}

#[derive(Debug, Clone)]
pub struct PublicNet {
    pub https: bool,
    /// Studio page origin, no trailing slash
    pub public_origin: String,
    /// the Host header the Studio page is served on
    pub public_host: String,
    pub bind: String,
    pub port_range: (u16, u16),
    /// preview names share a registrable domain with the Studio name (heuristic: the last two labels)
    pub previews_share_site: bool,
    pre: String,
    suf: String,
    host_port: String,
    doc_re: Regex,
}

pub struct PublicNetOptions<'a> {
    pub public_url: &'a str,
    pub subdomain_pattern: &'a str,
    pub bind: Option<&'a str>,
    pub port_range: Option<&'a str>,
    pub insecure_http: bool,
}

fn host_name_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|l| {
            let b = l.as_bytes();
            !b.is_empty()
                && b.len() <= 63
                && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
                && b[0] != b'-'
                && b[b.len() - 1] != b'-'
        })
}

/// `FROM-TO` within 1024-65535
pub fn parse_port_range(v: &str) -> Result<(u16, u16), NetError> {
    let bad = || NetError::Config(format!("port range must be FROM-TO within 1024-65535, got {v:?}"));
    let (a, b) = v.trim().split_once('-').ok_or_else(bad)?;
    let (a, b): (u32, u32) = (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?);
    if a < 1024 || b > 65535 || a > b {
        return Err(bad());
    }
    Ok((u16::try_from(a).map_err(|_| bad())?, u16::try_from(b).map_err(|_| bad())?))
}

/// scheme, host (with `:port` when given) and whether the URL is a bare origin
fn split_origin(url: &str) -> Option<(bool, String, String)> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") { (true, r) } else { (false, url.strip_prefix("http://")?) };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
        return None;
    }
    let hostname = rest.rsplit_once(':').map_or(rest, |(h, _)| h);
    Some((https, rest.to_ascii_lowercase(), hostname.to_ascii_lowercase()))
}

impl PublicNet {
    pub fn new(o: &PublicNetOptions) -> Result<PublicNet, NetError> {
        let Some((https, public_host, hostname)) = split_origin(o.public_url.trim()) else {
            return cfg(if o.public_url.starts_with("http://") || o.public_url.starts_with("https://") {
                "public URL must be a bare origin (no path, query or credentials)".to_string()
            } else {
                format!("public URL is not a URL: {:?}", o.public_url)
            });
        };
        let local = hostname == "localhost" || hostname.ends_with(".localhost");
        if !https && !o.insecure_http && !local {
            return cfg(
                "public URL must be https (plain http is for tests and local names); --insecure-http overrides, localhost needs no override",
            );
        }
        if !host_name_ok(&hostname) {
            return cfg(format!("public URL host must be a DNS name, got {hostname}"));
        }
        let host_port = public_host.strip_prefix(&hostname).unwrap_or_default().to_string();
        let public_origin = format!("{}://{public_host}", if https { "https" } else { "http" });
        let pat = o.subdomain_pattern.trim().to_ascii_lowercase();
        if pat.matches("{port}").count() != 1 {
            return cfg("subdomain pattern must contain {port} exactly once, e.g. p{port}.studio.example.com");
        }
        let (pre, suf) = pat.split_once("{port}").unwrap_or_default();
        if !host_name_ok(&pat.replace("{port}", "4311")) {
            return cfg(format!("subdomain pattern is not a valid host name: {}", o.subdomain_pattern));
        }
        if !suf.is_empty() && !suf.starts_with('.') {
            return cfg("subdomain pattern: {port} must end its label (e.g. p{port}.studio.example.com)");
        }
        if !suf.contains('.') {
            return cfg("subdomain pattern needs a parent domain after the label");
        }
        let doc_re = Regex::new(&format!(
            r"^{}(\d{{1,5}})(?:-(\d{{1,9}}))?{}{}$",
            regex::escape(pre),
            regex::escape(suf),
            regex::escape(&host_port)
        ))
        .map_err(|e| NetError::Config(e.to_string()))?;
        if doc_re.is_match(&public_host) {
            return cfg("subdomain pattern also matches the public host");
        }
        let site = |h: &str| h.rsplit('.').take(2).collect::<Vec<_>>().join(".");
        let previews_share_site = site(&hostname) == site(&pat.replace("{port}", "1"));
        Ok(PublicNet {
            https,
            public_origin,
            public_host,
            bind: o.bind.unwrap_or("127.0.0.1").to_string(),
            port_range: parse_port_range(o.port_range.unwrap_or("4311-4330"))?,
            previews_share_site,
            pre: pre.to_string(),
            suf: suf.to_string(),
            host_port,
            doc_re,
        })
    }

    /// Host header value for the server on `port` (document `n` of it when given)
    pub fn host(&self, port: u16, n: Option<u64>) -> String {
        let doc = n.map_or(String::new(), |n| format!("-{n}"));
        format!("{}{port}{doc}{}{}", self.pre, self.suf, self.host_port)
    }

    pub fn origin(&self, port: u16, n: Option<u64>) -> String {
        format!("{}://{}", if self.https { "https" } else { "http" }, self.host(port, n))
    }

    pub fn ws_origin(&self, port: u16) -> String {
        format!("{}://{}", if self.https { "wss" } else { "ws" }, self.host(port, None))
    }

    pub fn studio_host_ok(&self, h: &str) -> bool {
        h.to_ascii_lowercase() == self.public_host
    }

    pub fn bridge_host_ok(&self, h: &str, port: u16) -> bool {
        h.to_ascii_lowercase() == self.host(port, None)
    }

    /// its own name or one of its per-document names (`p<port>-<n>`)
    pub fn preview_host_ok(&self, h: &str, port: u16) -> bool {
        self.doc_re.captures(&h.to_ascii_lowercase()).and_then(|m| m.get(1)).is_some_and(|p| p.as_str().parse() == Ok(port))
    }

    /// Listen on the first free port of the range (never port 0: the proxy only routes the range).
    pub fn listen(&self) -> Result<TcpListener, NetError> {
        let (from, to) = self.port_range;
        for p in from..=to {
            match TcpListener::bind((self.bind.as_str(), p)) {
                Ok(l) => return Ok(l),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(NetError::NoPort { from, to })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(url: &str, pat: &str) -> Result<PublicNet, NetError> {
        PublicNet::new(&PublicNetOptions { public_url: url, subdomain_pattern: pat, bind: None, port_range: None, insecure_http: false })
    }

    #[test]
    fn names_and_host_rules() {
        let n = net("https://studio.example.com", "p{port}.example-preview.net").unwrap();
        assert_eq!(n.public_origin, "https://studio.example.com");
        assert_eq!(n.host(4311, None), "p4311.example-preview.net");
        assert_eq!(n.origin(4312, Some(3)), "https://p4312-3.example-preview.net");
        assert_eq!(n.ws_origin(4311), "wss://p4311.example-preview.net");
        assert!(n.studio_host_ok("Studio.Example.com") && !n.studio_host_ok("127.0.0.1:4310"));
        assert!(n.bridge_host_ok("p4311.example-preview.net", 4311) && !n.bridge_host_ok("p4311.example-preview.net", 4312));
        assert!(n.preview_host_ok("p4312-7.example-preview.net", 4312) && n.preview_host_ok("p4312.example-preview.net", 4312));
        assert!(!n.preview_host_ok("p4312-7.example-preview.net", 4311) && !n.preview_host_ok("evil.example.com", 4312));
        assert!(!n.previews_share_site);
        assert_eq!(n.port_range, (4311, 4330));
    }

    #[test]
    fn local_names_with_a_port() {
        let n = net("http://studio.localhost:8443", "p{port}.studio.localhost").unwrap();
        assert_eq!(n.host(4311, None), "p4311.studio.localhost:8443");
        assert!(n.preview_host_ok("p4311-2.studio.localhost:8443", 4311));
        assert!(n.previews_share_site);
    }

    #[test]
    fn refusals() {
        assert!(net("http://studio.example.com", "p{port}.x.net").is_err());
        assert!(net("https://studio.example.com/path", "p{port}.x.net").is_err());
        assert!(net("https://studio.example.com", "p.x.net").is_err());
        assert!(net("https://studio.example.com", "p{port}x.net").is_err());
        assert!(net("https://studio.example.com", "{port}.studio.example.com").is_ok());
        assert!(parse_port_range("100-200").is_err() && parse_port_range("4330-4311").is_err());
        assert_eq!(parse_port_range("4311-4330").unwrap(), (4311, 4330));
    }
}
