//! Prerequisites some integration tests need from the host. A test that lacks one prints why and returns early
//! (`if !common::require_lock() { return; }`); nothing is asserted weaker. CI images have all of them, so the tests run
//! there. Set `MOSIO_REQUIRE_PREREQS=1` to turn a skip into a failure (CI does).
#![allow(dead_code)]

use std::path::Path;

fn skip(test_hint: &str, what: &str) -> bool {
    if std::env::var_os("MOSIO_REQUIRE_PREREQS").is_some_and(|v| v != "0" && !v.is_empty()) {
        panic!("{test_hint}: required prerequisite missing: {what}");
    }
    eprintln!("SKIP: {test_hint}: {what}");
    false
}

/// True when `name` is on PATH.
pub fn require_tool(name: &str) -> bool {
    let found = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()));
    found || skip("test", &format!("`{name}` is not on PATH"))
}

/// True when the built `mosio` finds a toolchain.lock.json next to (or above) the executable, as `find_lock` does.
pub fn require_lock() -> bool {
    let exe = Path::new(env!("CARGO_BIN_EXE_mosio"));
    let found = exe.ancestors().skip(1).any(|d| d.join("toolchain.lock.json").is_file());
    found || skip("test", "no toolchain.lock.json above the mosio executable (cargo target dir outside the checkout)")
}

/// True when the host can reach the internet.
pub fn require_network() -> bool {
    let ok = std::net::ToSocketAddrs::to_socket_addrs(&("github.com", 443))
        .ok()
        .and_then(|mut a| a.next())
        .is_some_and(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(3)).is_ok());
    ok || skip("test", "no network access")
}
