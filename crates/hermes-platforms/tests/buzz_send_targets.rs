//! Buzz send-target parser parity tests.
//!
//! Oracle: `plugins/platforms/buzz/send_targets.py` @ a6d60ed and
//! `tests/gateway/outbound/test_send_message_target_parse.py::test_buzz_uuid_target_is_explicit`.

use hermes_platforms::platforms::buzz_send_targets::parse_send_target;

const UUID: &str = "31b543d5-80d4-4df5-8a5c-cefca1a58fdd";

/// Oracle: `test_buzz_uuid_target_is_explicit` — native UUID claimed as `(chat_id, None)`.
#[test]
fn buzz_uuid_target_is_explicit() {
    assert_eq!(parse_send_target(UUID), Some((UUID, None)));
}

/// Upstream regex is IGNORECASE and returns the stripped ref verbatim, not folded.
#[test]
fn uppercase_uuid_is_explicit_and_returned_verbatim() {
    let upper = "31B543D5-80D4-4DF5-8A5C-CEFCA1A58FDD";
    assert_eq!(parse_send_target(upper), Some((upper, None)));
}

/// Upstream regex allows leading/trailing `\s`; the parser returns `ref.strip()`.
#[test]
fn surrounding_whitespace_is_stripped() {
    let padded = format!(" \t{UUID}\r\n");
    assert_eq!(parse_send_target(&padded), Some((UUID, None)));

    // Python's \s and str.strip() also treat U+001C..U+001F as whitespace.
    let py_space = format!("\u{001c}{UUID}\u{001f}");
    assert_eq!(parse_send_target(&py_space), Some((UUID, None)));
}

/// Anything the full-match UUID regex rejects is not explicit; generic rules apply.
#[test]
fn non_uuid_targets_are_not_explicit() {
    for bad in [
        "",
        " \t\n",
        "31b543d580d44df58a5ccefca1a58fdd",
        "31b543d5-80d4-4df5-8a5c-cefca1a58fd",
        "31b543d5-80d4-4df5-8a5c-cefca1a58fdd0",
        "31b543d5-80d4-4df5-8a5c-cefca1a58fdg",
        "31b543d5-80d4-4df5-8a5c-cefca1a58fdd:thread",
        "31b543d5-80d4-4df5-8a5c-cefca1a58fdd-extra",
        "31b543d5 -80d4-4df5-8a5c-cefca1a58fdd",
        "{31b543d5-80d4-4df5-8a5c-cefca1a58fdd}",
        "31b543d5_80d4_4df5_8a5c_cefca1a58fdd",
        "home-channel",
    ] {
        assert_eq!(parse_send_target(bad), None, "{bad:?}");
    }
}
