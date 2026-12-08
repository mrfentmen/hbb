//! Rust parity tests for `hermes_cli.sizefmt` @ a6d60ed.
//!
//! // PARITY: hermes_cli/sizefmt.py @ a6d60ed
//! // PARITY: tests/hermes_cli/test_sizefmt.py @ a6d60ed

use hermes_cli::format_bytes;

// TIER: unit — every size tier, from bytes to tebibytes.
#[test]
fn unit_format_bytes_tiers() {
    for (bytes, expected) in [
        ("0", "0 B"),
        ("1", "1 B"),
        ("512", "512 B"),
        ("1023", "1023 B"),
        ("1024", "1.0 KB"),
        ("1536", "1.5 KB"),
        ("1048576", "1.0 MB"),
        ("1234567", "1.2 MB"),
        ("1073741824", "1.0 GB"),
        ("1099511627776", "1.0 TB"),
        ("2199023255552", "2.0 TB"),
    ] {
        assert_eq!(format_bytes(Some(bytes)), expected, "{bytes}");
    }
}

// TIER: unit — the TB tier does not overflow into "1024.0 GB".
#[test]
fn unit_tb_tier_not_gb_overflow() {
    let text = format_bytes(Some("1099511627776"));
    assert!(text.contains("TB"), "{text}");
    assert!(!text.contains("1024"), "{text}");
}

// TIER: unit — None, garbage and numeric strings never raise.
#[test]
fn unit_format_bytes_never_raises() {
    assert_eq!(format_bytes(None), "?");
    assert_eq!(format_bytes(Some("garbage")), "?");
    assert_eq!(format_bytes(Some("2048")), "2.0 KB");
    assert_eq!(format_bytes(Some(" 2048 ")), "2.0 KB");
}
