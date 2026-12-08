//! Rust parity test for `agent/redact_partial_keys.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (its only consumer
//! is `agent/redact.py` line 1029, gated on `"PRIVATE KEY-----" in text`), so
//! the tests below derive from the module source: the line-walk over armor
//! lines, the pure-hex digest exclusion, the padded-trailer rules, and the
//! CRLF handling. The marker and the armor regexes are quoted verbatim.

use hermes_agent::redact_partial_keys::redact_partial_private_keys;

const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
const END: &str = "-----END PRIVATE KEY-----";
const REDACTED: &str = "[REDACTED PRIVATE KEY]";

// TIER: unit — a `head` print (BEGIN + body): the armor line is replaced in
// place, the body run is dropped, a trailing non-body line survives.
// PARITY: agent/redact_partial_keys.py lines 20-39 (forward walk)
#[test]
fn head_print_keeps_the_trailer_line_and_drops_the_body() {
    let text = format!("{BEGIN}\nQUJDREVGY2hlZXNlYnVyZ2Vy\nZm9vYmFyYmF6cXV1eGZvbw==\ndone");
    let out = redact_partial_private_keys(&text);
    assert_eq!(out, format!("{REDACTED}\ndone"));
}

// TIER: unit — a `tail` print (body + END): walking back from END consumes
// the body run; the END line itself is replaced.
// PARITY: agent/redact_partial_keys.py lines 26-39 (backward walk)
#[test]
fn tail_print_replaces_the_end_line_and_drops_the_body() {
    let text = "QUJDREVGY2hlZXNlYnVyZ2Vy\nZm9vYmFyYmF6cXV1eGZvbw==\n-----END PRIVATE KEY-----";
    let out = redact_partial_private_keys(text);
    assert_eq!(out, REDACTED);
}

// TIER: unit — a pure-hex line is a digest in docs, not key material: the
// body walk stops on it, so a lone BEGIN above it is not even redacted.
// PARITY: agent/redact_partial_keys.py line 9 (the lookahead) and line 38
#[test]
fn pure_hex_line_is_a_digest_not_key_material() {
    let text = format!("{BEGIN}\nabcdef0123456789\ndone");
    assert_eq!(redact_partial_private_keys(&text), text);
}

// TIER: unit — ed25519 keys can end on a short padded line: the forward
// padded-trailer rule drops it after the body run.
// PARITY: agent/redact_partial_keys.py lines 34-37
#[test]
fn padded_trailer_after_the_run_is_dropped() {
    let text = format!("{BEGIN}\nQUJDREVGY2hlZXNlYnVyZ2Vy\nQFBgc=\ndone");
    let out = redact_partial_private_keys(&text);
    assert_eq!(out, format!("{REDACTED}\ndone"));
}

// TIER: unit — an unpadded short word after the run is output (`echo $?`,
// `done`): the forward trailer rule demands a trailing `=`.
// PARITY: agent/redact_partial_keys.py line 34 (comment)
#[test]
fn unpadded_short_word_after_the_run_survives() {
    let text = format!("{BEGIN}\nQUJDREVGY2hlZXNlYnVyZ2Vy\ndone");
    let out = redact_partial_private_keys(&text);
    assert_eq!(out, format!("{REDACTED}\ndone"));
}

// TIER: unit — a lone armor line with no body run stays untouched: the walk
// never moves (j == i + step), so no replacement happens.
// PARITY: agent/redact_partial_keys.py line 38
#[test]
fn lone_armor_line_is_left_alone() {
    let text = format!("{BEGIN}\ndone");
    assert_eq!(redact_partial_private_keys(&text), text);
}

// TIER: unit — no armor line at all: the text is returned unchanged (the
// early return keeps the input untouched).
// PARITY: agent/redact_partial_keys.py lines 40-41
#[test]
fn no_armor_is_an_identity() {
    let text = "QUJDREVGY2hlZXNlYnVyZ2Vy\ndone";
    assert_eq!(redact_partial_private_keys(text), text);
}

// TIER: unit — CRLF input: the `\r` is stripped before the body/trailer
// matchers run, so a Windows-style key file is redacted the same way.
// PARITY: agent/redact_partial_keys.py lines 28-31 (rstrip("\r"))
#[test]
fn crlf_lines_are_matched_after_stripping_the_carriage_return() {
    let text = format!("{BEGIN}\r\nQUJDREVGY2hlZXNlYnVyZ2Vy\r\ndone");
    let out = redact_partial_private_keys(&text);
    assert_eq!(out, format!("{REDACTED}\ndone"));
}

// TIER: unit — a full key block: the forward walk consumes the body; the END
// line is not itself a body line, so it stays (the full-block pattern in
// agent/redact.py handles that case before this module runs).
// PARITY: agent/redact.py lines 1027-1029 (the full-block pattern runs first)
#[test]
fn full_block_keeps_the_end_line() {
    let text = format!("{BEGIN}\nQUJDREVGY2hlZXNlYnVyZ2Vy\n{END}\ntail");
    let out = redact_partial_private_keys(&text);
    assert_eq!(out, format!("{REDACTED}\n{END}\ntail"));
}
