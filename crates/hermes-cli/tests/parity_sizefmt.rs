//! Rust parity tests for `hermes_cli/sizefmt.py` @ a6d60ed, mirroring
//! `tests/hermes_cli/test_sizefmt.py`.

use hermes_cli::sizefmt::format_bytes;
use serde_json::json;

#[test]
fn format_bytes_tiers_match_the_upstream_table() {
    let cases = [
        (json!(0), "0 B"),
        (json!(1), "1 B"),
        (json!(512), "512 B"),
        (json!(1023), "1023 B"),
        (json!(1024), "1.0 KB"),
        (json!(1536), "1.5 KB"),
        (json!(1024_i64.pow(2)), "1.0 MB"),
        (json!(1234567), "1.2 MB"),
        (json!(1024_i64.pow(3)), "1.0 GB"),
        (json!(1024_i64.pow(4)), "1.0 TB"),
        (json!(2 * 1024_i64.pow(4)), "2.0 TB"),
    ];
    for (value, expected) in cases {
        assert_eq!(format_bytes(&value), expected, "input {value}");
    }
}

#[test]
fn terabytes_do_not_overflow_into_gigabytes() {
    let rendered = format_bytes(&json!(1024_i64.pow(4)));
    assert!(rendered.contains("TB"), "{rendered}");
    assert!(!rendered.contains("1024"), "{rendered}");
}

#[test]
fn unparseable_values_fail_open_to_a_question_mark() {
    assert_eq!(format_bytes(&json!(null)), "?");
    assert_eq!(format_bytes(&json!("garbage")), "?");
    assert_eq!(format_bytes(&json!("2048")), "2.0 KB");
    assert_eq!(format_bytes(&json!([1, 2])), "?");
}
