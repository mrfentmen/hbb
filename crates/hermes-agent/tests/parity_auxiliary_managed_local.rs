//! Rust parity test for `agent/auxiliary_managed_local.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file for this module (its
//! consumers are the auxiliary-client resolution and the review-idle queue),
//! so the tests derive from the module source: the 15-second TTL, the
//! state-file parse failure modes, and the netloc comparison. The supervisor
//! state file arrives as a closure; the clock as an [`std::time::Instant`].

use hermes_agent::auxiliary_managed_local::{
    _reset_managed_local_cache_for_tests, is_managed_local_endpoint, managed_local_netloc,
    managed_local_netloc_at, parse_netloc, MANAGED_LOCAL_STATE_TTL,
};
use std::cell::Cell;
use std::time::{Duration, Instant};

fn state_file(base_url: &str) -> Option<String> {
    Some(format!(r#"{{"base_url": "{base_url}"}}"#))
}

// TIER: unit — the netloc extraction: host:port, lowercased, userinfo
// stripped, path/query dropped; no scheme means no netloc.
// PARITY: agent/auxiliary_managed_local.py lines 27, 42 (urlparse().netloc)
#[test]
fn parse_netloc_extracts_host_port_lowercased() {
    assert_eq!(parse_netloc("http://127.0.0.1:18001/v1"), "127.0.0.1:18001");
    assert_eq!(
        parse_netloc("http://User:Pass@LOCALHOST:8080/v1?x=1#f"),
        "localhost:8080"
    );
    assert_eq!(parse_netloc("localhost:8080"), "");
    assert_eq!(parse_netloc(""), "");
}

// TIER: unit — the fresh read parses the state JSON's base_url; a missing
// file, bad JSON, or a non-object document reads as "".
// PARITY: agent/auxiliary_managed_local.py lines 22-30
#[test]
fn state_read_failures_read_as_empty() {
    _reset_managed_local_cache_for_tests();
    assert_eq!(
        managed_local_netloc(|| state_file("http://127.0.0.1:18001/v1")),
        "127.0.0.1:18001"
    );
    _reset_managed_local_cache_for_tests();
    assert_eq!(managed_local_netloc(|| None), "");
    _reset_managed_local_cache_for_tests();
    assert_eq!(managed_local_netloc(|| Some("not json".to_owned())), "");
    _reset_managed_local_cache_for_tests();
    assert_eq!(managed_local_netloc(|| Some("[1,2]".to_owned())), "");
}

// TIER: unit — the TTL: a fresh cache answers without re-reading; an expired
// one re-reads. PARITY: agent/auxiliary_managed_local.py lines 18-21
#[test]
fn ttl_cache_answers_fresh_and_rereads_expired() {
    _reset_managed_local_cache_for_tests();
    let reads = Cell::new(0);
    let read = || {
        reads.set(reads.get() + 1);
        state_file("http://127.0.0.1:18001/v1")
    };
    let now = Instant::now();
    assert_eq!(managed_local_netloc_at(read, now), "127.0.0.1:18001");
    assert_eq!(reads.get(), 1);

    // Within the TTL: cached, no second read.
    let later = now + Duration::from_secs(14);
    assert_eq!(
        managed_local_netloc_at(
            || {
                reads.set(reads.get() + 1);
                None
            },
            later
        ),
        "127.0.0.1:18001"
    );
    assert_eq!(reads.get(), 1);

    // Past the TTL (15s): re-read.
    let expired = now + MANAGED_LOCAL_STATE_TTL;
    assert_eq!(managed_local_netloc_at(read, expired), "127.0.0.1:18001");
    assert_eq!(reads.get(), 2);
}

// TIER: unit — the endpoint comparison: a falsy base_url or an empty managed
// netloc is false; otherwise the parsed netlocs compare.
// PARITY: agent/auxiliary_managed_local.py lines 34-44
#[test]
fn is_managed_local_endpoint_compares_netlocs() {
    assert!(!is_managed_local_endpoint(None, "127.0.0.1:18001"));
    assert!(!is_managed_local_endpoint(Some(""), "127.0.0.1:18001"));
    assert!(!is_managed_local_endpoint(
        Some("http://127.0.0.1:18001/v1"),
        ""
    ));
    assert!(is_managed_local_endpoint(
        Some("http://127.0.0.1:18001/v1"),
        "127.0.0.1:18001"
    ));
    assert!(!is_managed_local_endpoint(
        Some("http://127.0.0.1:18002/v1"),
        "127.0.0.1:18001"
    ));
}
