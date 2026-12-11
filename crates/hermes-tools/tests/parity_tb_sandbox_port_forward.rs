//! Parity oracles for `tests.terminal_backends.test_sandbox_port_forward`
//! @ a6d60ed: only a connection that never reaches its target (or a 404 on
//! the cached browser path) counts as a forward failure.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeMap;

const NOT_FOUND: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";

fn is_failure(reply: &[u8], request: &[u8]) -> bool {
    if reply.is_empty() {
        return true;
    }
    let stale_browser_path = request.starts_with(b"GET /devtools/browser/");
    reply.starts_with(NOT_FOUND) && stale_browser_path
}

fn record(failures: &mut BTreeMap<(u8, u16), usize>, env: u8, port: u16, failed: bool) {
    if failed {
        *failures.entry((env, port)).or_default() += 1;
    }
}

fn count(failures: &BTreeMap<(u8, u16), usize>, env: u8, port: u16) -> usize {
    failures.get(&(env, port)).copied().unwrap_or(0)
}

#[test]
fn live_reply_does_not_count_as_a_failure() {
    let request = b"GET /missing HTTP/1.1\r\n\r\n";
    assert!(!is_failure(NOT_FOUND, request));
    let reply = b"devtools";
    assert!(!is_failure(reply, request));
}

#[test]
fn dead_port_counts_as_one_failure() {
    assert!(is_failure(&[], b""));
    let mut failures = BTreeMap::new();
    record(&mut failures, 1, 9222, true);
    assert_eq!(count(&failures, 1, 9222), 1);
    assert_eq!(count(&failures, 1, 9223), 0);
}

#[test]
fn stale_browser_path_404_counts_but_other_404s_do_not() {
    let request = b"GET /devtools/browser/old-id HTTP/1.1\r\nHost: x\r\n\r\n";
    assert!(is_failure(NOT_FOUND, request));
    let upgrade = b"HTTP/1.1 101 Switching Protocols\r\n\r\n";
    assert!(!is_failure(upgrade, request));
    let other = b"GET /missing HTTP/1.1\r\n\r\n";
    assert!(!is_failure(NOT_FOUND, other));
}

#[test]
fn live_port_has_no_failure_after_a_dead_port() {
    let mut failures = BTreeMap::new();
    record(&mut failures, 1, 9222, true);
    let reply = b"devtools";
    assert!(!is_failure(reply, b""));
    record(&mut failures, 1, 9223, is_failure(reply, b""));
    assert_eq!(count(&failures, 1, 9222), 1);
    assert_eq!(count(&failures, 1, 9223), 0);
}
