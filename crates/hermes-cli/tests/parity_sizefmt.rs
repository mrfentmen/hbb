//! PARITY: `tests/hermes_cli/test_sizefmt.py` @ a6d60ed.

use hermes_cli::sizefmt::{format_bytes, SizeInput};

#[test]
fn format_bytes_tiers() {
    let kib = 1024f64;
    let cases: &[(SizeInput<'_>, &str)] = &[
        (SizeInput::Number(0.0), "0 B"),
        (SizeInput::Number(1.0), "1 B"),
        (SizeInput::Number(512.0), "512 B"),
        (SizeInput::Number(1023.0), "1023 B"),
        (SizeInput::Number(kib), "1.0 KB"),
        (SizeInput::Number(1536.0), "1.5 KB"),
        (SizeInput::Number(kib.powi(2)), "1.0 MB"),
        (SizeInput::Number(1_234_567.0), "1.2 MB"),
        (SizeInput::Number(kib.powi(3)), "1.0 GB"),
        (SizeInput::Number(kib.powi(4)), "1.0 TB"),
        (SizeInput::Number(2.0 * kib.powi(4)), "2.0 TB"),
    ];
    for (n, expected) in cases {
        assert_eq!(format_bytes(*n), *expected, "n={n:?}");
    }
}

#[test]
fn format_bytes_tb_tier_not_gb_overflow() {
    let rendered = format_bytes(1024f64.powi(4));
    assert!(rendered.contains("TB"), "rendered={rendered}");
    assert!(!rendered.contains("1024"), "rendered={rendered}");
}

#[test]
fn format_bytes_never_raises() {
    assert_eq!(format_bytes(SizeInput::Empty), "?");
    assert_eq!(format_bytes("garbage"), "?");
    // numeric strings accepted (upstream `float("2048")`)
    assert_eq!(format_bytes("2048"), "2.0 KB");
}
