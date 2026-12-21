//! End to end against a local mock endpoint: with a DSN, one envelope per allow-listed failure arrives, carries the
//! required tags, and holds nothing private. (One test per file: the reporter state is process-global.)

use mosio_telemetry::{Config, init_with, report_failure, set_command};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

fn read_request(mut s: TcpStream) -> Option<String> {
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, want) = loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i]).to_ascii_lowercase();
            let len =
                head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            break (i + 4, len);
        }
    };
    while buf.len() < head_end + want {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
    Some(String::from_utf8_lossy(&buf[head_end..]).into_owned())
}

#[test]
fn allow_listed_failure_arrives_scrubbed_and_others_do_not() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Some(body) = read_request(stream) {
                let _ = tx.send(body);
            }
        }
    });

    let cfg = Config { dsn: format!("http://publickey@127.0.0.1:{port}/7"), environment: "test".into(), sample_rate: 1.0 };
    let guard = init_with(&cfg, "mosio", "0.1.0", "mosio@0.1.0+abc1234");
    assert!(guard.is_active());
    set_command("render");

    // not on the allow-list: nothing is queued
    assert!(!report_failure("E_NOT_A_PROJECT"));
    assert!(!report_failure("W_TREE_CHANGED_DURING_RENDER"));
    // on it: queued
    assert!(report_failure("E_BROWSER_CRASHED"));
    // a panic message that slipped private text in is scrubbed before it is sent
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    mosio_telemetry::report_panic_message(&format!(
        "boom {home}/client-acme/scene-launch.html token=supersecretvalue1 \"my private caption\""
    ));

    let mut bodies = Vec::new();
    while let Ok(b) = rx.recv_timeout(Duration::from_secs(5)) {
        bodies.push(b);
        if bodies.len() == 2 {
            break;
        }
    }
    assert_eq!(bodies.len(), 2, "one envelope per captured event: {bodies:?}");
    let failure = bodies.iter().find(|b| b.contains("E_BROWSER_CRASHED")).expect("failure envelope");
    for want in [
        "\"error_code\":\"E_BROWSER_CRASHED\"",
        "\"command\":\"render\"",
        "\"mosio_version\":\"0.1.0\"",
        "\"os\":",
        "mosio@0.1.0+abc1234",
        "\"environment\":\"test\"",
    ] {
        assert!(failure.contains(want), "missing {want}: {failure}");
    }
    assert!(!failure.contains("E_NOT_A_PROJECT") && !failure.contains("W_TREE"));
    let all = bodies.join("\n");
    for leak in ["client-acme", "scene-launch", "supersecretvalue1", "private caption", "\"server_name\""] {
        assert!(!all.contains(leak), "leaked {leak}: {all}");
    }
    if home.len() > 1 {
        assert!(!all.contains(&home), "leaked the home directory: {all}");
    }
}
