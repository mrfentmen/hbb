//! Offline security primitives for `hermes-platforms` (vibe.md V8, tasks
//! 81–85 and 87–88).
//!
//! Pure, deterministic logic: no I/O, no network, no randomness, and no new
//! dependencies — std plus the workspace `sha2` crate only. Checks that need
//! a clock take `now` as a parameter so callers and tests stay replayable
//! offline.
//!
//! - Task 81: [`RetryPolicy`] — bounded exponential backoff for retries.
//! - Task 82: [`DeadLetter`] — bounded dead-letter store with drop accounting.
//! - Task 83: [`idempotency_key`] — stable resend-dedup keys.
//! - Tasks 84 + 88: [`verify_hmac_sha256`] — RFC 2104 HMAC-SHA-256 webhook
//!   signature verification with a hand-rolled constant-time comparison.
//! - Task 85: [`verify_webhook_timestamp`] — replay defense for signed
//!   webhook timestamps.
//! - Task 87: [`MAX_INBOUND_MESSAGE_BYTES`], [`MAX_OUTBOUND_MESSAGE_BYTES`]
//!   and [`check_message_size`] — payload size caps for both directions.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::adapter::PlatformError;

/// Bounded exponential backoff for outbound delivery retries (task 81).
///
/// `delay_for` grows the wait exponentially from `base_delay` and caps it at
/// `max_delay`; `max_attempts` is the caller's loop bound and does not
/// influence the curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    max_attempts: u32,
    base_delay: Duration,
    max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    /// Wait before retry number `attempt` (0-based): the pause after the
    /// Nth failure. Returns `base_delay * 2^attempt`, capped at `max_delay`.
    pub fn delay_for(&self, attempt: u32) -> Duration {
        // Cap the shift so it can never overflow; larger attempts land on
        // `max_delay` anyway.
        let exp = attempt.min(31);
        let factor = 1u32 << exp;
        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }

    /// Total attempts callers should make before giving up (and
    /// dead-lettering, task 82).
    pub fn max_attempts(&self) -> u32 {
        self.max_attempts
    }
}

/// Capacity bound of [`DeadLetter`]: the newest 1000 failed items are kept.
const DEAD_LETTER_MAX: usize = 1000;

/// Bounded dead-letter store for failed deliveries (task 82): each entry
/// pairs the item with its rejection reason.
///
/// Once full, pushing evicts the oldest entry and counts it, so
/// [`DeadLetter::dropped_count`] keeps overflow observable even though the
/// oldest payload is gone.
#[derive(Debug)]
pub struct DeadLetter<T> {
    items: VecDeque<(T, String)>,
    dropped: u64,
}

impl<T> DeadLetter<T> {
    /// Creates an empty dead-letter store.
    pub fn new() -> Self {
        Self {
            items: VecDeque::new(),
            dropped: 0,
        }
    }

    /// Queue a failed item with its reason. At the 1000-entry bound the
    /// oldest entry is evicted and counted as dropped.
    pub fn push(&mut self, item: T, reason: String) {
        if self.items.len() >= DEAD_LETTER_MAX {
            self.items.pop_front();
            self.dropped += 1;
        }
        self.items.push_back((item, reason));
    }

    /// Drain every queued (item, reason) pair, oldest first. Leaves the
    /// queue empty; the drop count is preserved.
    pub fn take_all(&mut self) -> Vec<(T, String)> {
        self.items.drain(..).collect()
    }

    /// Number of queued entries.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Total entries evicted by overflow since construction.
    pub fn dropped_count(&self) -> u64 {
        self.dropped
    }
}

impl<T> Default for DeadLetter<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Stable idempotency key for resend dedup (task 83): the same delivery
/// attempted twice produces the same key, so receivers can drop duplicates.
/// The 64-bit content hash renders as exactly 16 hex digits. Platform and
/// chat ids are joined verbatim and are expected to be colon-free.
pub fn idempotency_key(platform: &str, chat: &str, content_hash: u64) -> String {
    format!("{platform}:{chat}:{content_hash:016x}")
}

/// SHA-256 parameters (RFC 2104): 64-byte block, 32-byte digest.
const SHA256_BLOCK_BYTES: usize = 64;
const SHA256_DIGEST_BYTES: usize = 32;

/// RFC 2104 HMAC-SHA-256 keyed by `secret` over `message` (task 84),
/// hand-rolled on the `sha2` crate: keys longer than one block are hashed
/// first, shorter ones zero-padded, then the ipad/opad construction.
fn hmac_sha256(secret: &[u8], message: &[u8]) -> [u8; SHA256_DIGEST_BYTES] {
    let mut key = [0u8; SHA256_BLOCK_BYTES];
    if secret.len() > SHA256_BLOCK_BYTES {
        key[..SHA256_DIGEST_BYTES].copy_from_slice(&Sha256::digest(secret));
    } else {
        key[..secret.len()].copy_from_slice(secret);
    }

    let mut ipad = [0x36u8; SHA256_BLOCK_BYTES];
    let mut opad = [0x5cu8; SHA256_BLOCK_BYTES];
    for (i, byte) in key.iter().enumerate() {
        ipad[i] ^= *byte;
        opad[i] ^= *byte;
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let digest = outer.finalize();

    let mut out = [0u8; SHA256_DIGEST_BYTES];
    out.copy_from_slice(&digest);
    out
}

/// Constant-time byte equality (task 88): the XOR of the whole shared length
/// is accumulated and collapsed once at the end, so the loop's runtime does
/// not depend on where the first differing byte sits. A length mismatch
/// returns early; lengths are not secret.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Decode a hex-encoded SHA-256 digest into 32 bytes. Case-insensitive;
/// `None` on any malformed input (wrong length or non-hex digit).
fn decode_sha256_hex(hex: &str) -> Option<[u8; SHA256_DIGEST_BYTES]> {
    let bytes = hex.as_bytes();
    if bytes.len() != SHA256_DIGEST_BYTES * 2 {
        return None;
    }
    let mut out = [0u8; SHA256_DIGEST_BYTES];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_digit(bytes[2 * i])?;
        let lo = hex_digit(bytes[2 * i + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Verify a webhook's HMAC-SHA-256 signature (task 84).
///
/// `expected_hex` is the platform-supplied hex digest. Malformed hex (wrong
/// length, non-hex characters) is a verification failure rather than an
/// error, so the check stays a single boolean for callers. The comparison
/// over raw digest bytes is constant time (task 88).
pub fn verify_hmac_sha256(secret: &[u8], message: &[u8], expected_hex: &str) -> bool {
    match decode_sha256_hex(expected_hex) {
        Some(expected) => constant_time_eq(&hmac_sha256(secret, message), &expected),
        None => false,
    }
}

/// Replay defense for signed webhook timestamps (task 85): the timestamp
/// must sit within `tolerance` of `now` on either side. Older timestamps
/// are replays; newer ones are clock skew or forgery. Exactly at tolerance
/// counts as fresh.
pub fn verify_webhook_timestamp(
    timestamp_secs: u64,
    tolerance: Duration,
    now: SystemTime,
) -> Result<(), PlatformError> {
    let now_secs = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|delta| delta.as_secs())
        .unwrap_or(0);
    let skew_secs = now_secs.abs_diff(timestamp_secs);
    if Duration::from_secs(skew_secs) > tolerance {
        return Err(PlatformError::InvalidInput(
            "stale webhook timestamp".into(),
        ));
    }
    Ok(())
}

/// Largest accepted inbound payload (task 87): 1 MiB.
pub const MAX_INBOUND_MESSAGE_BYTES: usize = 1_048_576;

/// Largest accepted outbound payload (task 87): 1 MiB.
pub const MAX_OUTBOUND_MESSAGE_BYTES: usize = 1_048_576;

/// Reject payloads above the per-direction size cap (task 87). `direction`
/// must be `"inbound"` or `"outbound"`; a payload exactly at the cap is
/// accepted.
pub fn check_message_size(len: usize, direction: &str) -> Result<(), PlatformError> {
    let limit = match direction {
        "inbound" => MAX_INBOUND_MESSAGE_BYTES,
        "outbound" => MAX_OUTBOUND_MESSAGE_BYTES,
        other => {
            return Err(PlatformError::InvalidInput(format!(
                "unknown message direction: {other:?} (expected \"inbound\" or \"outbound\")"
            )))
        }
    };
    if len > limit {
        return Err(PlatformError::InvalidInput(format!(
            "{direction} message too large: {len} > {limit} bytes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Planted case: RFC 4231 test case 2 (key "Jefe").
    const TC2_KEY: &[u8] = b"Jefe";
    const TC2_MSG: &[u8] = b"what do ya want for nothing?";
    const TC2_HEX: &str = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843";

    // Tasks 84 + 88: HMAC verification.

    #[test]
    fn hmac_accepts_valid_signature() {
        assert!(verify_hmac_sha256(TC2_KEY, TC2_MSG, TC2_HEX));
    }

    #[test]
    fn hmac_accepts_rfc4231_short_key() {
        // RFC 4231 test case 1: 20-byte 0x0b key over "Hi There".
        assert!(verify_hmac_sha256(
            &[0x0b; 20],
            b"Hi There",
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        ));
    }

    #[test]
    fn hmac_hashes_keys_longer_than_one_block() {
        // RFC 4231 test case 6: 131-byte key forces the hash-the-key path.
        assert!(verify_hmac_sha256(
            &[0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First",
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        ));
    }

    #[test]
    fn hmac_accepts_uppercase_hex() {
        assert!(verify_hmac_sha256(
            TC2_KEY,
            TC2_MSG,
            &TC2_HEX.to_uppercase()
        ));
    }

    #[test]
    fn hmac_rejects_tampered_message() {
        assert!(!verify_hmac_sha256(
            TC2_KEY,
            b"what do ya WANT for nothing?",
            TC2_HEX
        ));
    }

    #[test]
    fn hmac_rejects_tampered_signature() {
        // Last hex digit flipped: 3 -> 4.
        let tampered = format!("{}4", &TC2_HEX[..TC2_HEX.len() - 1]);
        assert!(!verify_hmac_sha256(TC2_KEY, TC2_MSG, &tampered));
    }

    #[test]
    fn hmac_rejects_wrong_secret() {
        assert!(!verify_hmac_sha256(b"jefe", TC2_MSG, TC2_HEX));
    }

    #[test]
    fn hmac_rejects_malformed_hex() {
        let short = &TC2_HEX[..TC2_HEX.len() - 1]; // 63 chars
        let long = format!("{TC2_HEX}0"); // 65 chars
        let garbage = "z".repeat(64); // right length, non-hex
        for bad in ["", short, long.as_str(), garbage.as_str()] {
            assert!(!verify_hmac_sha256(TC2_KEY, TC2_MSG, bad));
        }
    }

    #[test]
    fn constant_time_eq_basics() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(constant_time_eq(b"", b""));
    }

    // Task 85: webhook timestamp replay defense.

    const BASE_SECS: u64 = 1_700_000_000;

    fn fixed_now() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(BASE_SECS)
    }

    fn tolerance() -> Duration {
        Duration::from_secs(300)
    }

    #[test]
    fn timestamp_accepts_fresh_deliveries() {
        assert!(verify_webhook_timestamp(BASE_SECS - 100, tolerance(), fixed_now()).is_ok());
        assert!(verify_webhook_timestamp(BASE_SECS + 100, tolerance(), fixed_now()).is_ok());
    }

    #[test]
    fn timestamp_boundary_is_fresh() {
        // Exactly at tolerance is inside it, not outside.
        assert!(verify_webhook_timestamp(BASE_SECS - 300, tolerance(), fixed_now()).is_ok());
        assert!(verify_webhook_timestamp(BASE_SECS + 300, tolerance(), fixed_now()).is_ok());
    }

    #[test]
    fn timestamp_rejects_stale_as_invalid_input() {
        let err = verify_webhook_timestamp(BASE_SECS - 301, tolerance(), fixed_now()).unwrap_err();
        assert!(matches!(
            err,
            PlatformError::InvalidInput(msg) if msg == "stale webhook timestamp"
        ));
    }

    #[test]
    fn timestamp_rejects_future_timestamps() {
        let err = verify_webhook_timestamp(BASE_SECS + 301, tolerance(), fixed_now()).unwrap_err();
        assert!(matches!(
            err,
            PlatformError::InvalidInput(msg) if msg == "stale webhook timestamp"
        ));
    }

    // Task 81: bounded exponential backoff.

    #[test]
    fn retry_default_curve_grows_then_caps() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.max_attempts(), 5);
        assert_eq!(policy.delay_for(0), Duration::from_secs(1));
        assert_eq!(policy.delay_for(1), Duration::from_secs(2));
        assert_eq!(policy.delay_for(2), Duration::from_secs(4));
        assert_eq!(policy.delay_for(5), Duration::from_secs(32));
        // 2^6 s = 64 s exceeds the 60 s cap.
        assert_eq!(policy.delay_for(6), Duration::from_secs(60));
        assert_eq!(policy.delay_for(100), Duration::from_secs(60));
    }

    #[test]
    fn retry_delay_is_monotone_and_bounded() {
        let policy = RetryPolicy::default();
        let cap = Duration::from_secs(60);
        let mut previous = Duration::ZERO;
        for attempt in 0..=255u32 {
            let delay = policy.delay_for(attempt);
            assert!(delay >= previous);
            assert!(delay <= cap);
            previous = delay;
        }
    }

    // Task 82: bounded dead-letter store.

    #[test]
    fn dead_letter_evicts_oldest_and_counts_drops() {
        let mut dl = DeadLetter::new();
        for i in 0..DEAD_LETTER_MAX {
            dl.push(i.to_string(), format!("reason-{i}"));
        }
        assert_eq!(dl.len(), DEAD_LETTER_MAX);
        assert_eq!(dl.dropped_count(), 0);

        dl.push("overflow".to_string(), "queue full".to_string());
        assert_eq!(dl.len(), DEAD_LETTER_MAX);
        assert_eq!(dl.dropped_count(), 1);
    }

    #[test]
    fn dead_letter_take_all_returns_oldest_first_after_overflow() {
        let mut dl = DeadLetter::new();
        for i in 0..(DEAD_LETTER_MAX + 1) {
            dl.push(i.to_string(), "boom".to_string());
        }
        let taken = dl.take_all();
        assert_eq!(taken.len(), DEAD_LETTER_MAX);
        assert_eq!(taken[0].0, "1"); // "0" was evicted as oldest
        assert_eq!(taken[DEAD_LETTER_MAX - 1].0, "1000");
        assert_eq!(dl.dropped_count(), 1);
        assert!(dl.is_empty());
    }

    #[test]
    fn dead_letter_take_all_drains_but_keeps_drop_count() {
        let mut dl = DeadLetter::new();
        dl.push("a", "boom".to_string());
        dl.push("b", "boom".to_string());

        let taken = dl.take_all();
        assert_eq!(taken.len(), 2);
        assert_eq!(taken[0], ("a", "boom".to_string()));
        assert_eq!(taken[1], ("b", "boom".to_string()));
        assert!(dl.is_empty());

        dl.push("c", "boom".to_string());
        assert_eq!(dl.len(), 1);
        assert_eq!(dl.dropped_count(), 0);
    }

    // Task 83: idempotency keys.

    #[test]
    fn idempotency_key_is_stable_and_fixed_width() {
        let key = idempotency_key("telegram", "chat-42", 0xdead_beef);
        assert_eq!(key, "telegram:chat-42:00000000deadbeef");
        assert_eq!(key, idempotency_key("telegram", "chat-42", 0xdead_beef));
        assert_ne!(key, idempotency_key("telegram", "chat-42", 0xdead_beef + 1));
        assert_ne!(key, idempotency_key("telegram", "chat-43", 0xdead_beef));
        assert_ne!(key, idempotency_key("slack", "chat-42", 0xdead_beef));
        // Full-width u64 renders as exactly 16 hex digits.
        assert_eq!(
            idempotency_key("slack", "c1", u64::MAX),
            "slack:c1:ffffffffffffffff"
        );
    }

    // Task 87: payload size caps.

    #[test]
    fn size_caps_are_one_mib() {
        assert_eq!(MAX_INBOUND_MESSAGE_BYTES, 1_048_576);
        assert_eq!(MAX_OUTBOUND_MESSAGE_BYTES, 1_048_576);
    }

    #[test]
    fn size_caps_accept_at_limit_and_reject_over() {
        assert!(check_message_size(MAX_INBOUND_MESSAGE_BYTES, "inbound").is_ok());
        assert!(check_message_size(MAX_OUTBOUND_MESSAGE_BYTES, "outbound").is_ok());

        let err = check_message_size(MAX_INBOUND_MESSAGE_BYTES + 1, "inbound").unwrap_err();
        assert!(matches!(err, PlatformError::InvalidInput(msg) if msg.contains("inbound")));
        let err = check_message_size(MAX_OUTBOUND_MESSAGE_BYTES + 1, "outbound").unwrap_err();
        assert!(matches!(err, PlatformError::InvalidInput(msg) if msg.contains("outbound")));
    }

    #[test]
    fn size_caps_reject_unknown_direction() {
        assert!(matches!(
            check_message_size(10, "sideways"),
            Err(PlatformError::InvalidInput(msg)) if msg.contains("direction")
        ));
    }
}
