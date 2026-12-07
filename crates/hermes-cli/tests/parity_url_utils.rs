//! Rust parity tests for `hermes_cli.url_utils` @ a6d60ed.
//!
//! // PARITY: hermes_cli/url_utils.py @ a6d60ed
//! // PARITY: tests/hermes_cli/test_ipv6_url_authorities.py::TestFormatUrlHost @ a6d60ed

use hermes_cli::format_url_host;

// TIER: unit — IPv6 literals need brackets in an HTTP authority.
#[test]
fn unit_brackets_ipv6_literals() {
    assert_eq!(format_url_host("::1"), "[::1]");
    assert_eq!(format_url_host("fe80::1"), "[fe80::1]");
}

// TIER: unit — IPv4 literals and names pass through unchanged.
#[test]
fn unit_preserves_ipv4_and_names() {
    assert_eq!(format_url_host("127.0.0.1"), "127.0.0.1");
    assert_eq!(format_url_host("localhost"), "localhost");
}

// TIER: unit — already-bracketed hosts are not double-bracketed.
#[test]
fn unit_preserves_brackets() {
    assert_eq!(format_url_host("[::1]"), "[::1]");
    assert_eq!(format_url_host(" [::1] "), "[::1]");
}

// TIER: unit — zone identifiers must be percent-escaped exactly once.
#[test]
fn unit_escapes_zone_identifier_once() {
    assert_eq!(format_url_host("fe80::1%eth0"), "[fe80::1%25eth0]");
    assert_eq!(format_url_host("[fe80::1%eth0]"), "[fe80::1%25eth0]");
    assert_eq!(format_url_host(" [fe80::1%eth0] "), "[fe80::1%25eth0]");
}
