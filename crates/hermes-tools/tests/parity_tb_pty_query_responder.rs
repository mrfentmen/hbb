//! Parity oracles for `tests.terminal_backends.test_pty_query_responder`
//! @ a6d60ed: byte-level CSI scanner answers DSR/window/cursor/DEC queries,
//! holds split sequences, and passes everything else through unchanged.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const ESC: u8 = 0x1b;
const MAX_MODE_DIGITS: usize = 10;

enum Verdict {
    Wait,
    Respond(Vec<u8>),
    Pass,
}

fn query_prefix(pending: &[u8]) -> bool {
    let queries: [&[u8]; 3] = [b"\x1b[5n", b"\x1b[6n", b"\x1b[18t"];
    queries.iter().any(|query| query.starts_with(pending))
}

fn classify(pending: &[u8], rows: u32, cols: u32) -> Verdict {
    if pending == b"\x1b[5n" {
        return Verdict::Respond(b"\x1b[0n".to_vec());
    }
    if pending == b"\x1b[6n" {
        return Verdict::Respond(b"\x1b[1;1R".to_vec());
    }
    if pending == b"\x1b[18t" {
        let reply = format!("\x1b[8;{rows};{cols}t");
        return Verdict::Respond(reply.into_bytes());
    }
    if pending.starts_with(b"\x1b[?") {
        let digits = &pending[3..];
        if digits.is_empty() {
            return Verdict::Wait;
        }
        if digits.ends_with(b"$") {
            let mode = &digits[..digits.len() - 1];
            if !mode.is_empty()
                && mode.len() <= MAX_MODE_DIGITS
                && mode.iter().all(u8::is_ascii_digit)
            {
                return Verdict::Wait;
            }
        }
        if digits.ends_with(b"$p") {
            let mode = &digits[..digits.len() - 2];
            if !mode.is_empty()
                && mode.len() <= MAX_MODE_DIGITS
                && mode.iter().all(u8::is_ascii_digit)
            {
                let mut reply = b"\x1b[?".to_vec();
                reply.extend_from_slice(mode);
                reply.extend_from_slice(b";0$y");
                return Verdict::Respond(reply);
            }
            return Verdict::Pass;
        }
        if !digits.is_empty()
            && digits.len() <= MAX_MODE_DIGITS
            && digits.iter().all(u8::is_ascii_digit)
        {
            return Verdict::Wait;
        }
        return Verdict::Pass;
    }
    if query_prefix(pending) {
        Verdict::Wait
    } else {
        Verdict::Pass
    }
}

struct Responder {
    pending: Vec<u8>,
    rows: u32,
    cols: u32,
}

impl Responder {
    fn new(rows: u32, cols: u32) -> Self {
        Self {
            pending: Vec::new(),
            rows,
            cols,
        }
    }

    fn process(&mut self, chunk: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut output = Vec::new();
        let mut replies = Vec::new();
        for byte in chunk {
            if self.pending.is_empty() {
                if *byte == ESC {
                    self.pending.push(*byte);
                } else {
                    output.push(*byte);
                }
                continue;
            }
            if *byte == ESC {
                output.extend_from_slice(&self.pending);
                self.pending.clear();
                self.pending.push(*byte);
                continue;
            }
            self.pending.push(*byte);
            match classify(&self.pending, self.rows, self.cols) {
                Verdict::Wait => {}
                Verdict::Respond(reply) => {
                    replies.extend_from_slice(&reply);
                    self.pending.clear();
                }
                Verdict::Pass => {
                    output.extend_from_slice(&self.pending);
                    self.pending.clear();
                }
            }
        }
        (output, replies)
    }

    fn flush(&mut self) -> Vec<u8> {
        let tail = self.pending.clone();
        self.pending.clear();
        tail
    }
}

#[test]
fn plain_output_passes_through() {
    let mut responder = Responder::new(24, 80);
    let (output, replies) = responder.process(b"hello world\n");
    assert_eq!(output, b"hello world\n");
    assert!(replies.is_empty());
}

#[test]
fn queries_are_answered_and_stripped() {
    let mut responder = Responder::new(30, 120);
    let (output, replies) = responder.process(b"before\x1b[5nafter");
    assert_eq!(output, b"beforeafter");
    assert_eq!(replies, b"\x1b[0n");
    let (output, replies) = responder.process(b"\x1b[18t");
    assert!(output.is_empty());
    assert_eq!(replies, b"\x1b[8;30;120t");
    let (output, replies) = responder.process(b"\x1b[6n");
    assert!(output.is_empty());
    assert_eq!(replies, b"\x1b[1;1R");
    let (output, replies) = responder.process(b"\x1b[?1049$p");
    assert!(output.is_empty());
    assert_eq!(replies, b"\x1b[?1049;0$y");
}

#[test]
fn combined_stream_matches_the_codex_fixture() {
    let mut responder = Responder::new(24, 80);
    let (out1, resp1) = responder.process(b"before\x1b[");
    let (out2, resp2) = responder.process(b"5n\x1b[18t\x1b[6n\x1b[?1049$p\x1b[31mafter");
    let mut replies = resp1;
    replies.extend_from_slice(&resp2);
    assert_eq!(replies, b"\x1b[0n\x1b[8;24;80t\x1b[1;1R\x1b[?1049;0$y");
    let mut output = out1;
    output.extend_from_slice(&out2);
    output.extend_from_slice(&responder.flush());
    assert_eq!(output, b"before\x1b[31mafter");
}

#[test]
fn split_queries_and_aborted_partials() {
    let mut responder = Responder::new(24, 80);
    let mut replies = Vec::new();
    for byte in [b"\x1b", b"[", b"6", b"n"] {
        let (_, reply) = responder.process(byte);
        replies.extend_from_slice(&reply);
    }
    assert_eq!(replies, b"\x1b[1;1R");
    let (output, reply) = responder.process(b"\x1b[6\x1b[5n");
    assert_eq!(output, b"\x1b[6");
    assert_eq!(reply, b"\x1b[0n");
}

#[test]
fn unhandled_sequences_pass_through() {
    let mut responder = Responder::new(24, 80);
    let (output, replies) = responder.process(b"\x1b[31mred\x1b[0m");
    assert_eq!(output, b"\x1b[31mred\x1b[0m");
    assert!(replies.is_empty());
    let (output, replies) = responder.process(b"\x1bMreverse");
    assert_eq!(output, b"\x1bMreverse");
    assert!(replies.is_empty());
    for bad in [b"\x1b[?12345678901$p".as_slice(), b"\x1b[?10a9$p"] {
        let (output, replies) = responder.process(bad);
        assert!(replies.is_empty());
        let mut combined = output;
        combined.extend_from_slice(&responder.flush());
        assert_eq!(combined, bad);
    }
}

#[test]
fn flush_is_destructive() {
    let mut responder = Responder::new(24, 80);
    let (output, replies) = responder.process(b"text\x1b[1");
    assert_eq!(output, b"text");
    assert!(replies.is_empty());
    assert_eq!(responder.flush(), b"\x1b[1");
    assert!(responder.flush().is_empty());
}
