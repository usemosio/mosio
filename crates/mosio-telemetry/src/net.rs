//! The one HTTP client configuration every Mosio binary builds its `ureq` agents from.
//!
//! TLS trust is the operating system's certificate store (on Linux `SSL_CERT_FILE` / `SSL_CERT_DIR` and the
//! distribution bundle) plus the bundled Mozilla roots, so a TLS-intercepting proxy (corporate proxies, the Claude.ai
//! code sandbox) whose CA is installed on the machine is trusted, and a machine without a usable store still works.
//! The proxy itself comes from `HTTPS_PROXY` / `ALL_PROXY` / `NO_PROXY`, which ureq reads by default.

use std::sync::{Arc, OnceLock};

use ureq::config::ConfigBuilder;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::typestate::AgentScope;

/// System roots followed by the bundled Mozilla roots.
pub fn root_certs() -> Arc<Vec<Certificate<'static>>> {
    static ROOTS: OnceLock<Arc<Vec<Certificate<'static>>>> = OnceLock::new();
    ROOTS.get_or_init(|| Arc::new(load_roots())).clone()
}

fn load_roots() -> Vec<Certificate<'static>> {
    let native = rustls_native_certs::load_native_certs();
    let mut roots: Vec<Certificate<'static>> = native.certs.iter().map(|c| Certificate::from_der(c.as_ref()).to_owned()).collect();
    roots.extend(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().map(|c| Certificate::from_der(c.as_ref()).to_owned()));
    roots
}

/// The rustls crypto provider every agent uses: ring (ureq is built with `rustls-no-provider`, so an agent without it
/// panics on its first https request).
#[expect(deprecated, reason = "rustls deprecates ring for lacking post-quantum key exchange; ureq 3.5 used ring the same way")]
pub fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    static PROVIDER: OnceLock<Arc<rustls::crypto::CryptoProvider>> = OnceLock::new();
    PROVIDER.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())).clone()
}

/// A `ureq` config builder with Mosio's TLS trust set; add timeouts and the like, then `.build()`.
pub fn agent_config() -> ConfigBuilder<AgentScope> {
    ureq::Agent::config_builder().tls_config(
        TlsConfig::builder().root_certs(RootCerts::Specific(root_certs())).unversioned_rustls_crypto_provider(crypto_provider()).build(),
    )
}
