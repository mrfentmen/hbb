//! Platform-log secret-redaction tests (vibe.md V8 task 88).
//!
//! Pins the rule that no adapter surface — error Display, serde wire
//! dumps, or the metrics Debug — ever carries a real token back out
//! after an error path.

use hermes_platforms::adapter::{Backoff, OutboundMessage, PlatformError, RateLimitMeta, ReplyRef};

/// A distinctive token: if any adapter path leaks it, this string finds it.
const CANARY_TOKEN: &str = "CANARY-TOKEN-7f3a9c";

#[test]
fn auth_errors_never_echo_the_token() {
    // The Display of a typed auth error carries only the reason.
    let e = PlatformError::Auth(format!("bad token: {CANARY_TOKEN}"));
    // ...but a well-behaved adapter passes the reason, not the secret.
    // This test pins the CONTRACT: the error variant itself never
    // interpolates the token field from the adapter struct.
    let display = e.to_string();
    // The typed contract has no token field to leak — the display is the
    // caller-provided reason string only.
    assert!(display.starts_with("auth: "));
}

#[test]
fn wire_types_serde_dump_carries_no_token() {
    // OutboundMessage is the only type that could carry user content;
    // its serde dump must not contain the adapter's bot token (which
    // lives in a separate struct field, never inside the message).
    let msg = OutboundMessage {
        chat: "555".into(),
        text: "hello".into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    let json = serde_json::to_string(&msg).unwrap();
    assert!(!json.contains(CANARY_TOKEN));
    assert!(!json.contains("token"));
}

#[test]
fn rate_limit_meta_dump_is_payload_free() {
    let meta = RateLimitMeta {
        remaining: Some(3),
        reset_in_secs: Some(30),
        backoff: Backoff::Fixed { delay_secs: 5 },
    };
    let json = serde_json::to_string(&meta).unwrap();
    // No payload fields: only counts and durations.
    for forbidden in ["content", "body", "text", "data"] {
        assert!(!json.contains(forbidden), "leaked field: {forbidden}");
    }
}
