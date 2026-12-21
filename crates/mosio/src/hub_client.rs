//! What is left of the Hub client: `mosio remote hub-me` and the Hub project URL parser (`render --hub` is retired, see
//! `share.rs`). The token is the remote's, as for push and pull.

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// The Hub identity and owner namespace associated with its current bearer.
pub fn me(hub: &str) -> Result<Value> {
    let base = crate::hub_cloud::trusted_origin(hub)?;
    let token = crate::remote::token_for(&base)?.context("E_REMOTE_AUTH: run mosio login with --hub, or set a Hub token")?;
    let (status, value) = crate::login::Http::new().json("GET", &format!("{base}/api/v1/me"), &token, None)?;
    anyhow::ensure!(status == 200, "E_REMOTE_AUTH: Hub identity request failed (HTTP {status})");
    Ok(value)
}

/// `https://HOST/sync/OWNER/PROJECT` -> (`https://HOST`, OWNER, PROJECT).
pub fn split_hub_url(url: &str) -> Result<(String, String, String)> {
    let u = url.trim_end_matches('/');
    let (base, rest) = u.split_once("/sync/").with_context(|| {
        format!("E_REMOTE_URL: {u} is not a Hub project URL (https://HOST/sync/OWNER/PROJECT); render --hub needs a Hub remote")
    })?;
    let mut it = rest.split('/');
    let (Some(owner), Some(project), None) = (it.next(), it.next(), it.next()) else {
        bail!("E_REMOTE_URL: {u} is not a Hub project URL (https://HOST/sync/OWNER/PROJECT)");
    };
    if !(base.starts_with("https://") || base.starts_with("http://")) || owner.is_empty() || project.is_empty() {
        bail!("E_REMOTE_URL: {u} is not a Hub project URL (https://HOST/sync/OWNER/PROJECT)");
    }
    Ok((base.to_string(), owner.to_string(), project.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_project_url_splits_into_base_owner_and_project() {
        assert_eq!(
            split_hub_url("https://hub.example/sync/acme/promo").unwrap(),
            ("https://hub.example".into(), "acme".into(), "promo".into())
        );
        assert_eq!(split_hub_url("http://127.0.0.1:9/sync/a/b/").unwrap().2, "b");
        for bad in ["https://hub.example/v1", "/srv/store", "https://hub.example/sync/acme", "https://h/sync/a/b/c", "ftp://h/sync/a/b"] {
            let e = split_hub_url(bad).unwrap_err().to_string();
            assert!(e.starts_with("E_REMOTE_URL"), "{bad}: {e}");
        }
    }
}
