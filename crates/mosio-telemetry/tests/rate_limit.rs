//! A 429 from the endpoint makes the sender go quiet: one request, a marker in the cache dir, and no network for the next
//! report. (One test per file: the reporter state and the environment are process-global.)

use mosio_telemetry::{Config, init_with, report_failure, set_command};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn rate_limited_sender_stops_hitting_the_network() {
    let home = std::env::temp_dir().join(format!("mosio-telemetry-ratelimit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: set before any other thread exists in this single-test binary.
    unsafe { std::env::set_var("MOSIO_HOME", &home) };

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let mut buf = [0u8; 65536];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 429 Too Many Requests\r\nretry-after: 120\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            let _ = tx.send(());
        }
    });

    let cfg = Config { dsn: format!("http://publickey@127.0.0.1:{port}/7"), environment: "test".into(), sample_rate: 1.0 };
    assert!(init_with(&cfg, "mosio", "0.1.0", "mosio@0.1.0").is_active());
    set_command("render");

    assert!(report_failure("E_BROWSER_CRASHED"));
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), "the first report reaches the endpoint");
    let marker = std::fs::read_to_string(home.join("telemetry-backoff")).expect("backoff marker written");
    assert!(marker.trim().parse::<u64>().is_ok(), "{marker}");

    assert!(!report_failure("E_BROWSER_CRASHED"), "skipped while backing off");
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "no second request");
    let _ = std::fs::remove_dir_all(&home);
}
