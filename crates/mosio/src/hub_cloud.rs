//! The Hub asks its configured Cloud issuer for the workspace behind a bearer. Cached grants never outlive the token.

use crate::login::Http;
use crate::remote::sync_err;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ureq::http::Uri;

const CACHE_TTL: Duration = Duration::from_secs(60);
const CACHE_LIMIT: usize = 4096;

pub(crate) fn origin(url: &str) -> Option<String> {
    let uri: Uri = url.parse().ok()?;
    let authority = uri.authority()?.as_str();
    let scheme = uri.scheme_str()?;
    if authority.contains('@') || !matches!(scheme, "http" | "https") {
        return None;
    }
    Some(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

pub(crate) fn trusted_origin(url: &str) -> Result<String> {
    let base = origin(url).context("E_LOGIN_METADATA: --hub must be an HTTPS origin")?;
    crate::login::check_url(url, "the Hub URL")?;
    ensure!(url.trim_end_matches('/').eq_ignore_ascii_case(&base), "E_LOGIN_METADATA: --hub takes an origin without a project path");
    Ok(base)
}

#[derive(Clone)]
pub(crate) struct Workspace {
    pub(crate) owner: String,
    pub(crate) subject: String,
    pub(crate) write: bool,
}

#[derive(Deserialize)]
struct Verified {
    workspace_id: String,
    subject: String,
    write: bool,
    expires_at: u64,
}

pub(crate) struct CloudAccess {
    issuer: String,
    http: Http,
    cache: Mutex<HashMap<String, (Instant, Workspace)>>,
}

impl CloudAccess {
    pub(crate) fn new(issuer: &str) -> Result<Self> {
        let issuer = issuer.trim().trim_end_matches('/');
        let uri: Uri = issuer.parse().context("E_HUB_CONFIG: invalid Cloud issuer")?;
        ensure!(origin(issuer).is_some() && uri.query().is_none(), "E_HUB_CONFIG: invalid Cloud issuer");
        ensure!(
            uri.scheme_str() == Some("https") || matches!(uri.host(), Some("localhost" | "127.0.0.1")),
            "E_HUB_CONFIG: the Cloud issuer must use HTTPS (HTTP only for localhost and 127.0.0.1)"
        );
        Ok(Self { issuer: issuer.into(), http: Http::with_timeout(Duration::from_secs(4)), cache: Mutex::new(HashMap::new()) })
    }

    pub(crate) fn workspace(&self, token: &str, hash: &str) -> Result<Option<Workspace>> {
        if token.split('.').count() != 3 {
            return Ok(None);
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((until, workspace)) = cache.get(hash)
            && Instant::now() < *until
        {
            return Ok(Some(workspace.clone()));
        }
        cache.remove(hash);
        drop(cache);

        let unavailable = || sync_err("E_REMOTE_UNREACHABLE", "Cloud workspace authorization is unavailable");
        let url = format!("{}/hub-access", self.issuer);
        let (status, body) = self.http.json("GET", &url, token, None).map_err(|_| unavailable())?;
        if matches!(status, 401 | 403) {
            return Ok(None);
        }
        if status != 200 {
            return Err(unavailable());
        }
        let grant: Verified = serde_json::from_value(body).map_err(|_| unavailable())?;
        if grant.workspace_id.is_empty() || grant.subject.is_empty() {
            return Err(unavailable());
        }
        let expiry = UNIX_EPOCH.checked_add(Duration::from_secs(grant.expires_at)).ok_or_else(unavailable)?;
        let Ok(lifetime) = expiry.duration_since(SystemTime::now()) else {
            return Ok(None);
        };
        let digest = blake3::hash(format!("{}\0{}", self.issuer, grant.workspace_id).as_bytes()).to_hex();
        let workspace = Workspace { owner: format!("cloud-{}", &digest.as_str()[..32]), subject: grant.subject, write: grant.write };
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= CACHE_LIMIT {
            cache.retain(|_, (until, _)| Instant::now() < *until);
        }
        if cache.len() < CACHE_LIMIT {
            cache.insert(hash.into(), (Instant::now() + CACHE_TTL.min(lifetime), workspace.clone()));
        }
        Ok(Some(workspace))
    }
}

#[cfg(test)]
mod tests {
    use super::CloudAccess;

    #[test]
    fn cloud_bearers_require_https_outside_ipv4_loopback() {
        for issuer in ["https://cloud.example/api/auth", "http://localhost:7878/api/auth", "http://127.0.0.1:7878/api/auth"] {
            assert!(CloudAccess::new(issuer).is_ok(), "{issuer}");
        }
        for issuer in [
            "http://cloud.example/api/auth",
            "http://localhost.example/api/auth",
            "http://[::1]/api/auth",
            "http://localhost@cloud.example/api/auth",
            "https://cloud.example/api/auth?redirect=external",
        ] {
            assert!(CloudAccess::new(issuer).is_err(), "{issuer}");
        }
    }
}
