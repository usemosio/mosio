//! An unreachable or unresponsive endpoint must not hang the CLI at exit: the synchronous report returns within the
//! timeout bound. (One test per file: the reporter state is process-global.)

use mosio_telemetry::{Config, FLUSH_TIMEOUT, init_with, report_failure, set_command};
use std::net::TcpListener;
use std::time::{Duration, Instant};

#[test]
fn exit_is_bounded_when_the_endpoint_never_answers() {
    // accepts connections and never replies, like a host that silently drops the request
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let held = std::thread::spawn(move || {
        let mut conns = Vec::new();
        while let Ok((s, _)) = listener.accept() {
            conns.push(s);
        }
    });

    let cfg = Config { dsn: format!("http://publickey@127.0.0.1:{port}/9"), environment: "test".into(), sample_rate: 1.0 };
    let guard = init_with(&cfg, "mosio", "1.0.0", "mosio@1.0.0");
    assert!(guard.is_active());
    set_command("render");
    let t = Instant::now();
    assert!(report_failure("E_INTERNAL"));
    let took = t.elapsed();
    assert!(took < FLUSH_TIMEOUT + Duration::from_secs(1), "exit took {took:?}");
    drop(held);
}
