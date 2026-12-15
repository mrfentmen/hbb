//! Parity oracles for `terminal_backends.pty_query_responder` @ a6d60ed.
//!
//! Mirrors `tests/terminal_backends/test_pty_query_responder.py`.
//!
//! DEFERRED: `test_live_pty_subprocess_unblocked_by_cursor_report` needs a
//! real POSIX PTY host (ptyprocess). The Rust module owns the byte scanner
//! only; the PTY host writes the replies back to the child.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::terminal::PtyQueryResponder;

#[test]
fn plain_output_passes_through() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"hello world\n");
    assert_eq!(out, b"hello world\n");
    assert!(resp.is_empty());
}

#[test]
fn device_status_report_answered_and_stripped() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"before\x1b[5nafter");
    assert_eq!(out, b"beforeafter");
    assert_eq!(resp, b"\x1b[0n");
}

#[test]
fn window_size_query_reports_spawn_dimensions() {
    let mut r = PtyQueryResponder::new(30, 120);
    let (out, resp) = r.process(b"\x1b[18t");
    assert!(out.is_empty());
    assert_eq!(resp, b"\x1b[8;30;120t");
}

#[test]
fn cursor_position_report() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"\x1b[6n");
    assert!(out.is_empty());
    assert_eq!(resp, b"\x1b[1;1R");
}

#[test]
fn dec_private_mode_query_reported_unrecognized() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"\x1b[?1049$p");
    assert!(out.is_empty());
    assert_eq!(resp, b"\x1b[?1049;0$y");
}

#[test]
fn combined_stream_matches_codex_fixture() {
    let mut r = PtyQueryResponder::default();
    let (out1, resp1) = r.process(b"before\x1b[");
    let (out2, resp2) = r.process(b"5n\x1b[18t\x1b[6n\x1b[?1049$p\x1b[31mafter");
    let mut resp = resp1;
    resp.extend_from_slice(&resp2);
    assert_eq!(resp, b"\x1b[0n\x1b[8;24;80t\x1b[1;1R\x1b[?1049;0$y");

    let mut out = out1;
    out.extend_from_slice(&out2);
    out.extend_from_slice(&r.flush());
    assert_eq!(out, b"before\x1b[31mafter");
}

#[test]
fn query_split_across_many_chunks() {
    let mut r = PtyQueryResponder::default();
    let mut out = Vec::new();
    let mut resp = Vec::new();
    let chunks: [&[u8]; 4] = [b"\x1b", b"[", b"6", b"n"];
    for chunk in chunks {
        let (o, p) = r.process(chunk);
        out.extend_from_slice(&o);
        resp.extend_from_slice(&p);
    }
    assert!(out.is_empty());
    assert_eq!(resp, b"\x1b[1;1R");
}

#[test]
fn unhandled_csi_sequence_passes_through() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"\x1b[31mred\x1b[0m");
    assert_eq!(out, b"\x1b[31mred\x1b[0m");
    assert!(resp.is_empty());
}

#[test]
fn non_csi_escape_passes_through() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"\x1bMreverse");
    assert_eq!(out, b"\x1bMreverse");
    assert!(resp.is_empty());
}

#[test]
fn fresh_esc_aborts_partial_sequence() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"\x1b[6\x1b[5n");
    assert_eq!(out, b"\x1b[6");
    assert_eq!(resp, b"\x1b[0n");
}

#[test]
fn oversized_mode_query_passes_through() {
    let mut r = PtyQueryResponder::default();
    let seq = b"\x1b[?12345678901$p"; // 11 digits > MAX_MODE_DIGITS
    let (out, resp) = r.process(seq);
    assert!(resp.is_empty());
    let mut all = out;
    all.extend_from_slice(&r.flush());
    assert_eq!(all, seq);
}

#[test]
fn flush_returns_incomplete_tail() {
    let mut r = PtyQueryResponder::default();
    let (out, resp) = r.process(b"text\x1b[1");
    assert_eq!(out, b"text");
    assert!(resp.is_empty());
    assert_eq!(r.flush(), b"\x1b[1");
    // flush is destructive
    assert!(r.flush().is_empty());
}

#[test]
fn dec_mode_non_digit_passes_through() {
    let mut r = PtyQueryResponder::default();
    let seq = b"\x1b[?10a9$p";
    let (out, resp) = r.process(seq);
    assert!(resp.is_empty());
    let mut all = out;
    all.extend_from_slice(&r.flush());
    assert_eq!(all, seq);
}
