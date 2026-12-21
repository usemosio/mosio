//! `SSL_CERT_FILE` is honored: the shared agent config trusts a CA that only that file provides (the TLS-intercepting
//! proxy case). Own test binary, so setting the variable before the roots are first loaded is safe.

const PROXY_CA: &str = "\
-----BEGIN CERTIFICATE-----
MIIBkzCCATmgAwIBAgIUVQVmpsEbC+VzOulJCAUzVrhvQ9MwCgYIKoZIzj0EAwIw
HjEcMBoGA1UEAwwTbW9zaW8gdGVzdCBwcm94eSBDQTAgFw0yNjEyMTEwODU4NDBa
GA8yMTI2MTExNzA4NTg0MFowHjEcMBoGA1UEAwwTbW9zaW8gdGVzdCBwcm94eSBD
QTBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABLsL7pYEDM6MSSYj5L3QfJuJiVQu
i375U9bY8sWocAGdpk6Q7yglhIW06oSW7uAC9KiI0UheP52kpgjmKcPwALSjUzBR
MB0GA1UdDgQWBBSVddSZGsx1cz5xRhEBb2QuZUdj8DAfBgNVHSMEGDAWgBSVddSZ
Gsx1cz5xRhEBb2QuZUdj8DAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0gA
MEUCIQDODVtVdhEyBrJME1BPcWquTCvTspphaXRa1/VL0LiscQIgcLlsXQObD3x3
felrdu8b0PqWYFB7/P2+9W6tAD36d5w=
-----END CERTIFICATE-----
";

#[test]
fn ssl_cert_file_ca_is_trusted() {
    let dir = std::env::temp_dir().join(format!("mosio-system-ca-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pem = dir.join("proxy-ca.pem");
    std::fs::write(&pem, PROXY_CA).unwrap();
    // SAFETY: the only test in this binary, and no other thread runs yet.
    unsafe { std::env::set_var("SSL_CERT_FILE", &pem) };
    let want = ureq::tls::Certificate::from_pem(PROXY_CA.as_bytes()).unwrap();
    let roots = mosio_telemetry::net::root_certs();
    assert!(roots.iter().any(|c| c.der() == want.der()), "the SSL_CERT_FILE CA is not among the roots");
    // the bundled Mozilla roots are still there
    assert!(roots.len() > 100);
    let _ = std::fs::remove_dir_all(&dir);
}
