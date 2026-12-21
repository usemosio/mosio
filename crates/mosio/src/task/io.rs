//! Moving the task's files: signed https URLs (three tries each) or `file://` paths (tests).

use super::Output;
use anyhow::{Context, Result, anyhow, bail};
use std::fs::File;
use std::path::Path;
use std::time::Duration;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(mosio_telemetry::net::crypto_provider()).build())
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

fn file_path(url: &str) -> Option<&Path> {
    url.strip_prefix("file://").map(Path::new)
}

fn retry<T>(what: &str, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    let mut attempt = 1;
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if attempt == 3 => return Err(e.context(what.to_string())),
            Err(_) => {
                std::thread::sleep(Duration::from_secs(attempt));
                attempt += 1;
            }
        }
    }
}

/// Downloads `url` to `dest` (parent folders are made).
pub fn fetch_to(url: &str, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(src) = file_path(url) {
        std::fs::copy(src, dest).with_context(|| format!("ambil file {}", src.display()))?;
        return Ok(());
    }
    retry("ambil file", || {
        let resp = agent().get(url).call().map_err(|e| anyhow!("{e}"))?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status().as_u16());
        }
        let mut file = File::create(dest)?;
        std::io::copy(&mut resp.into_body().into_reader(), &mut file)?;
        Ok(())
    })
}

/// Uploads `file` to the output's URL, with the headers its signature requires.
pub fn send(file: &Path, output: &Output) -> Result<()> {
    if let Some(target) = file_path(&output.url) {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(file, target)?;
        return Ok(());
    }
    retry("kirim file", || {
        let len = std::fs::metadata(file)?.len();
        let mut req = agent().put(&output.url).header("Content-Length", len.to_string());
        for (k, v) in &output.headers {
            req = req.header(k, v);
        }
        let mut f = File::open(file)?;
        let resp = req.send(ureq::SendBody::from_reader(&mut f)).map_err(|e| anyhow!("{e}"))?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status().as_u16());
        }
        Ok(())
    })
}
