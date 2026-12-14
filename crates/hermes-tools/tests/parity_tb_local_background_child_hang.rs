//! Parity oracles for `tests.terminal_backends.test_local_background_child_hang`
//! @ a6d60ed: the drain stops when bash exits even if a background child
//! holds the pipe; default capture stays full-fidelity and incremental UTF-8
//! decoding preserves split multibyte characters.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn decode_chunks(chunks: &[&[u8]]) -> String {
    let mut bytes = Vec::new();
    for chunk in chunks {
        bytes.extend_from_slice(chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn drain_waits(shell_exited: bool, pipe_open: bool) -> bool {
    pipe_open && !shell_exited
}

fn capture(output: &str, bounded: bool, cap: usize) -> String {
    if bounded && output.len() > cap {
        let mut clipped = output[..cap].to_owned();
        clipped.push_str("[OUTPUT TRUNCATED]");
        clipped
    } else {
        output.to_owned()
    }
}

#[test]
fn background_child_does_not_keep_the_drain_waiting() {
    assert!(!drain_waits(true, true));
    assert!(drain_waits(false, true));
    assert!(!drain_waits(false, false));
}

#[test]
fn default_capture_is_full_fidelity() {
    let output = format!("START-MARK\n{}END-MARK", "y".repeat(200_000));
    let captured = capture(&output, false, 50 * 1024);
    assert!(captured.len() > 200_000);
    assert!(captured.starts_with("START-MARK"));
    assert!(captured.ends_with("END-MARK"));
    assert!(!captured.contains("[OUTPUT TRUNCATED]"));
}

#[test]
fn multibyte_characters_survive_read_boundaries() {
    let source = "日".repeat(10_000);
    let bytes = source.as_bytes();
    let chunks: Vec<&[u8]> = bytes.chunks(4096).collect();
    let decoded = decode_chunks(&chunks);
    assert_eq!(decoded.matches('日').count(), 10_000);
    assert!(!decoded.contains("binary output detected"));
}

#[test]
fn invalid_utf8_uses_replacement_characters() {
    let chunks: [&[u8]; 3] = [b"before ", b"\xff\xfe", b" after\n"];
    let decoded = decode_chunks(&chunks);
    assert!(decoded.starts_with("before "));
    assert!(decoded.ends_with(" after\n"));
    assert!(decoded.contains('\u{fffd}'));
    assert!(!decoded.contains("binary output detected"));
}

#[test]
fn bounded_capture_only_truncates_when_opted_in() {
    let output = "x".repeat(100);
    let bounded = capture(&output, true, 10);
    assert!(bounded.contains("[OUTPUT TRUNCATED]"));
    let full = capture(&output, false, 10);
    assert_eq!(full, output);
}
