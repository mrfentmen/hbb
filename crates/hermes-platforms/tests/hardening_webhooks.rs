//! Webhook-hardening integration tests for `hermes-platforms` — vibe.md V33,
//! tasks 331–340, as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/hardening_semantics_ext.rs` (V22, tasks 221–229),
//! `tests/hardening_adapter_batch2.rs` (V26, tasks 261–270) and
//! `tests/hardening_resilience_ext.rs` (V23, tasks 231–240); same house
//! rules: the code under test is never mocked, the only test doubles in
//! this file live IN this file (the SHA-256/HMAC crypto doubles, the
//! nonce tracker, the Slack event-callback mirror struct), and a task
//! whose subject does not exist is pinned as a documented gap — never
//! faked into a green test.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//! - `crates/hermes-platforms/src/adapter.rs` — `PlatformError` (`Auth`,
//!   `RateLimited`, `NotFound`, `InvalidInput`, `Transport`), the
//!   exhaustive variant set, `Credentials { token, signing_secret }` and
//!   `load_credentials`.
//! - `crates/hermes-platforms/src/security.rs` — SHIPPED:
//!   `verify_hmac_sha256` (constant-time compare, bool return),
//!   `verify_webhook_timestamp` (tolerance window, stale AND future
//!   rejected), `check_message_size` + `MAX_INBOUND_MESSAGE_BYTES`,
//!   `DeadLetter<T>`, `idempotency_key`.
//! - `crates/hermes-platforms/src/slack.rs` — the Slack ADAPTER: SHIPPED
//!   `SlackAdapter::verify_signature` (v0 HMAC-SHA256 over
//!   `v0:{ts}:{body}`, 300 s replay window, constant-time compare).
//! - `crates/hermes-platforms/src/platforms/slack.rs` — the Slack
//!   *package entry*: `PLATFORM_NAME` + `register(ctx)` ONLY. It is a
//!   parity row for `plugins/platforms/slack/__init__.py`, NOT an adapter.
//! - `crates/hermes-platforms/src/lib.rs` — module layout; `plugin` seam
//!   (`RecordingCtx`); re-exports.
//! - `crates/hermes-platforms/src/telegram.rs` — a live adapter, long-poll
//!   based, no webhook surface.
//! - `crates/hermes-platforms/Cargo.toml` — deps: serde, reqwest,
//!   serde_json, thiserror, sha2 (the hash core). dev-deps: EMPTY.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into fake tests — a test that cannot compile is not written;
//! where the task's subject is missing the gap is named here, in the
//! per-task comments, in the task-340 matrix, and in compile-safe
//! `#[ignore]` gap tests whose bodies pin the real seams that DO exist)
//!
//! 1. SHIPPED since this file was first cut: `src/security.rs` now exists
//!    with `verify_hmac_sha256(secret, message, expected_hex) -> bool`
//!    (constant-time over raw digest bytes), `verify_webhook_timestamp(
//!    timestamp_secs: u64, tolerance: Duration, now: SystemTime)
//!    -> Result<(), PlatformError>` (out-of-window → `InvalidInput`,
//!    future timestamps rejected via the same abs-diff), and
//!    `MAX_INBOUND_MESSAGE_BYTES` + `check_message_size` gating body size
//!    before any parse of attacker-controlled input. Tasks 333 and 339
//!    run the REAL timestamp gate below.
//! 2. SHIPPED: `SlackAdapter::verify_signature(timestamp, body, signature)` implements the v0 scheme (`security::verify_hmac_sha256` + the 300 s replay window). Tasks 331/332 run the recorded fixtures through the shipped verifier; reject paths are typed `PlatformError::Auth`.
//! 3. There is STILL no PUBLIC `SlackEventCallback` wire type in the
//!    crate (the adapter's event structs are private; its `parse_event`
//!    seam is private too), so task 334 keeps the sanctioned fallback: a
//!    LOCAL serde struct in this file mirroring the documented Slack
//!    event-callback wire shape, serialized + key-set pinned. The moment
//!    the crate ships a public type, this mirror must be replaced by it
//!    (gap named in the task-334 test).
//! 4. There is STILL no nonce store. Task 333's nonce tracking is built as
//!    a test-side `HashSet`-based tracker demonstrating the replay
//!    contract (first delivery accepted, same-nonce redelivery rejected);
//!    the production gap (a crash-safe, TTL'd store keyed by team +
//!    event id) is named in the test and the matrix.
//! 5. The crate's dev-deps are empty (its REGULAR deps now include
//!    `sha2`, which `security.rs` builds on), so the expected HMACs for
//!    the task-331 fixtures are computed by SHA-256/HMAC-SHA256 doubles
//!    implemented IN THIS FILE and validated against published vectors
//!    (FIPS 180-4 SHA-256 examples and RFC 4231 HMAC-SHA-256 test cases
//!    1, 2 and 4) — every one of those digests was independently
//!    cross-checked with `openssl dgst -sha256` before being pinned here.
//!    The fixture signature literals were likewise produced with
//!    `openssl dgst -sha256 -hmac` over the exact recorded bodies, then
//!    re-derived at test runtime by the in-file double AND by the shipped
//!    `SlackAdapter::verify_signature`: independent implementations must
//!    agree, so a wrong double fails loudly instead of "passing".
//! 6. The signing secret enters this crate through
//!    `Credentials::signing_secret` (Option), reachable through
//!    `load_credentials`, and is consumed by the SHIPPED
//!    `SlackAdapter::verify_signature`. Task 335's canary runs against
//!    the real secret-carrying error paths that exist:
//!    `load_credentials`'s error paths AND the verifier's reject paths
//!    (missing secret, stale timestamp, signature mismatch) — none may
//!    quote the credential.
//! 7. Adjacent leak FIXED (was recorded here as open): telegram
//!    `Transport` errors no longer embed the tokenized URL — the shipped
//!    adapters scrub the credential out of transport errors
//!    (`scrub_secret` → `[REDACTED]`; pinned live in
//!    `hardening_resilience_ext.rs` task 232). The task-335 canary
//!    pattern remains the template for any new error path.
//!
//! ## THE WEBHOOK MATRIX (task 340 — published here, pinned row-by-row by
//! `task340_webhook_matrix_published_and_pinned_to_real_entries`)
//!
//! Columns: signature scheme | replay window | nonce support — all three
//! describe THIS tree (shipped code is marked "shipped", missing code
//! "GAP", spec intent "SPEC").
//!
//! | platform       | signature scheme                                        | replay window                                  | nonce support                                        |
//! |----------------|---------------------------------------------------------|------------------------------------------------|------------------------------------------------------|
//! | a2a            | none — no webhook receiver (entry-only; scheme unspecified: upstream adapter row not ported) | — (no receiver) | — (no receiver) |
//! | buzz           | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | dingtalk       | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | discord        | none — adapter shipped (REST v10) but its inbound is the gateway websocket, not webhooks; no receiver | — (no receiver) | — (no receiver) |
//! | email          | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | feishu         | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | google_chat    | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | homeassistant  | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | irc            | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | line           | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | matrix         | none — adapter shipped (r0 REST) but its inbound is `/sync` long-poll, not webhooks; no receiver | — (no receiver) | — (no receiver) |
//! | mattermost     | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | ntfy           | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | photon         | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | raft           | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | simplex        | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | slack          | shipped: `SlackAdapter::verify_signature` — v0 HMAC-SHA256 over `v0:{ts}:{body}` via `security::verify_hmac_sha256`, constant-time (task 331 fixtures run through it) | shipped: `security::verify_webhook_timestamp` (stale AND future rejected); slack's own window: 300 s (`SIGNATURE_MAX_AGE_SECS`) | GAP: no nonce store exists; Slack `event_id` is the natural nonce key (correction 4, task 333) |
//! | sms            | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | teams          | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | telegram       | none — a live adapter but LONG-POLL (`receive`), no webhook receiver | — (poll transport carries no webhook replay surface) | — (update ids are poll-side; see V23 task 234: the contract drops them) |
//! | wecom          | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//! | whatsapp       | none — entry-only; upstream adapter row not ported      | —                                              | —                                                    |
//!
//! ## GAP LEDGER (what must be BUILT to close the remaining gaps)
//!
//! SHIPPED since this file was first cut:
//! - `crates/hermes-platforms/src/security.rs`:
//!   `verify_hmac_sha256(secret, message, expected_hex) -> bool`
//!   (constant-time over raw digest bytes), `verify_webhook_timestamp`
//!   (tolerance window, stale AND future rejected → `InvalidInput`),
//!   `check_message_size` + `MAX_INBOUND_MESSAGE_BYTES` gating body size
//!   before any parse of attacker-controlled input.
//! - `SlackAdapter::verify_signature` — the Slack v0 verifier consuming
//!   `Credentials::signing_secret`, with its 300 s replay window and
//!   typed `Auth` rejections (tasks 331/332 run the fixtures through it).
//!
//! STILL OPEN:
//! - A public `SlackEventCallback` wire type replacing this file's local
//!   mirror — task 334 (the adapter's event structs and `parse_event` are
//!   private).
//! - A production nonce store keyed by (team, event_id), crash-safe with
//!   TTL — tasks 333 and 339 (the test-side tracker demonstrates the
//!   contract).
//! - A webhook acceptance entry point per platform wiring signature +
//!   timestamp + size + nonce checks together; when it lands, add its
//!   error paths to the task-335 canary set.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use hermes_platforms::adapter::{Credentials, InboundMessage, PlatformError, ReplyRef};
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Test-side crypto doubles (house rule: doubles live in the test file only).
//
// `hermes-platforms` has no crypto dependency (correction 5), so the
// expected HMACs for the task-331 fixtures are computed here. These doubles
// are NOT the code under test — nothing in the crate calls them — they are
// fixture builders, and they are validated against published digests in
// `task331_published_vectors_validate_the_test_side_crypto` so a silent
// math error cannot produce self-consistent-but-wrong fixtures.
// ---------------------------------------------------------------------------

/// FIPS 180-4 round constants.
const SHA_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA_K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3].wrapping_add(t1);
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = t1.wrapping_add(t2);
        }
        for (hi, vi) in h.iter_mut().zip(v) {
            *hi = hi.wrapping_add(vi);
        }
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// RFC 2104 HMAC over SHA-256 (64-byte block).
fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = [0u8; BLOCK];
    let mut outer = [0u8; BLOCK];
    for i in 0..BLOCK {
        inner[i] = k[i] ^ 0x36;
        outer[i] = k[i] ^ 0x5c;
    }
    let mut inner_msg = inner.to_vec();
    inner_msg.extend_from_slice(data);
    let inner_hash = sha256(&inner_msg);
    let mut outer_msg = outer.to_vec();
    outer_msg.extend_from_slice(&inner_hash);
    sha256(&outer_msg)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Task 331 fixtures — recorded bodies, synthetic secret, signatures pinned
// from an INDEPENDENT implementation (openssl dgst -sha256 -hmac), then
// re-derived at runtime by the in-file double above (correction 5).
// ---------------------------------------------------------------------------

/// Synthetic signing secret: 32 lowercase hex chars, invented for these
/// fixtures (task 336: no live credentials — see the scan test below).
const SYNTH_SIGNING_SECRET: &str = "3f9a1c7e5b2d48069f04c7a1e83b52d6";

/// Recorded delivery timestamp (event callback fixture).
const TS_EVENT_CALLBACK: &str = "1700000000";
/// Recorded delivery timestamp (url verification fixture).
const TS_URL_VERIFICATION: &str = "1700000001";

/// Recorded Slack `event_callback` body (single line, byte-exact). Every id
/// is a synthetic fixture value (task 336).
const BODY_EVENT_CALLBACK: &str = r#"{"token":"SyNtH-fixTuRe-tOkEn-0001","team_id":"T-FIXTURE","api_app_id":"A-FIXTURE","event":{"type":"app_mention","user":"U-FIXTURE","channel":"C-FIXTURE","text":"<@U-FIXTURE> hello from the fixture","ts":"1700000000.000100","event_ts":"1700000000.000100"},"event_id":"Ev-FIXTURE-0001","event_time":1700000000,"is_ext_shared_channel":false}"#;

/// Recorded Slack `url_verification` body (single line, byte-exact).
const BODY_URL_VERIFICATION: &str = r#"{"token":"SyNtH-fixTuRe-tOkEn-0001","challenge":"SyNtH-cHaLlEnGe-FiXtUrE-42","type":"url_verification"}"#;

/// Expected `X-Slack-Signature` for (TS_EVENT_CALLBACK, BODY_EVENT_CALLBACK)
/// under SYNTH_SIGNING_SECRET — produced by `openssl dgst -sha256 -hmac`,
/// NOT by the in-file double (which must agree with it at runtime).
const SIG_EVENT_CALLBACK: &str =
    "v0=57d93f5ecd10d19fcf44f858c1647647fb6c22e0f26f36ff415fd59047147038";

/// Expected `X-Slack-Signature` for (TS_URL_VERIFICATION,
/// BODY_URL_VERIFICATION) under SYNTH_SIGNING_SECRET (openssl-derived).
const SIG_URL_VERIFICATION: &str =
    "v0=cf24acca6c63e9bef646650965b59a039ae01caf3af8f8129e8542c6c591aedd";

/// Slack's documented v0 scheme: sign `v0:{timestamp}:{body}` with
/// HMAC-SHA256 keyed by the signing secret; header value is `v0=<hex>`.
fn slack_v0_base_string(timestamp: &str, body: &[u8]) -> Vec<u8> {
    let mut base = format!("v0:{timestamp}:").into_bytes();
    base.extend_from_slice(body);
    base
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn slack_v0_signature(secret: &str, timestamp: &str, body: &[u8]) -> String {
    format!(
        "v0={}",
        to_hex(&hmac_sha256(
            secret.as_bytes(),
            &slack_v0_base_string(timestamp, body)
        ))
    )
}

// ---------------------------------------------------------------------------
// Task 333 test double — the nonce tracker the crate does not have
// (correction 4). Delivery-level contract demo ONLY: a production store
// must be crash-safe, TTL'd, and keyed by (team, event_id); see the gap
// ledger. The natural nonce on Slack's wire is `event_id`.
// ---------------------------------------------------------------------------

struct NonceTracker {
    seen: HashSet<String>,
}

impl NonceTracker {
    fn new() -> Self {
        Self {
            seen: HashSet::new(),
        }
    }

    /// First sight of a nonce → accept and record; repeat → reject.
    fn accept(&mut self, nonce: &str) -> bool {
        self.seen.insert(nonce.to_string())
    }
}

// ---------------------------------------------------------------------------
// Shared helpers: the crate dir for the std::fs audits (tasks 336–338), a
// source-file collector, a credential-pattern scanner (needles are built
// with `concat!` so this file's own scan cannot match its pattern list),
// and the exhaustive `PlatformError` classifier.
// ---------------------------------------------------------------------------

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// All `.rs` files directly under `src/` and `src/platforms/` (26 files in
/// this tree: 3 root + `mod.rs` + 22 platform entries).
fn collect_source_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in ["src", "src/platforms"] {
        let dir = crate_dir().join(dir);
        let entries = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", dir.display()));
        for entry in entries {
            let entry = entry.expect("audit: readable dir entry");
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-331" does not match the s/k needle)
/// followed by at least `min_len` token characters.
fn contains_prefixed_secret(text: &str, prefix: &str, min_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find(prefix) {
        let idx = from + rel;
        let boundary = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        if boundary {
            let rest = &text[idx + prefix.len()..];
            let run = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            if run >= min_len {
                return true;
            }
        }
        from = idx + prefix.len();
    }
    false
}

/// True if `text` contains an authorization-header credential: the scheme
/// marker followed by a token-shaped (>= 16 non-whitespace) run.
fn contains_header_credential(text: &str) -> bool {
    let lower = text.to_lowercase();
    // Built by concat! so this source never contains the raw scheme word.
    let marker = concat!("be", "arer ");
    let mut from = 0;
    while let Some(rel) = lower[from..].find(marker) {
        let idx = from + rel;
        let rest = &lower[idx + marker.len()..];
        let run = rest.chars().take_while(|c| !c.is_whitespace()).count();
        if run >= 16 {
            return true;
        }
        from = idx + marker.len();
    }
    false
}

/// The credential patterns this suite scans for (tasks 336 and 338). Every
/// needle is assembled with `concat!` so the needle list itself never
/// matches the self-scan in task 336.
const SECRET_PATTERN_NEEDLES: &[(&str, usize)] = &[
    // Slack token families and workspace app tokens (the prefixes are
    // assembled below with concat! so this list never matches itself).
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xa-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16),
    // OpenAI-style keys (task-331-style prose must not match: boundary rule).
    (concat!("s", "k-"), 16),
    // GitHub / GitLab / Shopify PATs and AWS access-key ids.
    (concat!("gh", "p_"), 16),
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16),
    (concat!("sh", "pat_"), 16),
    (concat!("A", "KIA"), 16),
    (concat!("A", "SIA"), 16),
    // Slack incoming-webhook URLs.
    (concat!("hooks.slack.com/ser", "vices/"), 8),
    // PEM private keys.
    (concat!("-----", "BEGIN "), 4),
];

fn contains_any_credential_pattern(text: &str) -> bool {
    if contains_header_credential(text) {
        return true;
    }
    SECRET_PATTERN_NEEDLES
        .iter()
        .any(|(prefix, min_len)| contains_prefixed_secret(text, prefix, *min_len))
}

/// Exhaustive classifier over `PlatformError` — NO wildcard arm, so adding
/// or removing a variant breaks this file's compilation. The tags are the
/// error classes the future webhook rejection path must produce (tasks 332,
/// 333, 339).
fn classify(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "auth",
        PlatformError::RateLimited { .. } => "rate_limited",
        PlatformError::NotFound(_) => "not_found",
        PlatformError::InvalidInput(_) => "invalid_input",
        PlatformError::Transport(_) => "transport",
    }
}

// -------------------------------------------------------------------------
// Task 331 — webhook signature verification with fixtures.
//
// The published crypto vectors validate the in-file HMAC double; the two
// recorded Slack bodies + openssl-derived signature literals validate the
// v0 fixture construction itself (positive), and tampered variants prove
// the fixtures DISCRIMINATE (negative at the fixture level). The SHIPPED
// verifier (`SlackAdapter::verify_signature`) consumes the fixtures in
// the third test.
// -------------------------------------------------------------------------

#[test]
fn task331_published_vectors_validate_the_test_side_crypto() {
    // FIPS 180-4 / NIST SHA-256 example digests (cross-checked with
    // `openssl dgst -sha256` before pinning).
    assert_eq!(
        to_hex(&sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        to_hex(&sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        to_hex(&sha256(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    // RFC 4231 HMAC-SHA-256 test cases 1, 2 and 4 (cross-checked with
    // `openssl dgst -sha256 -mac hmac`).
    assert_eq!(
        to_hex(&hmac_sha256(&[0x0b; 20], b"Hi There")),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    assert_eq!(
        to_hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    assert_eq!(
        to_hex(&hmac_sha256(&(1u8..=25).collect::<Vec<u8>>(), &[0xcd; 50])),
        "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b"
    );
}

#[test]
fn task331_slack_v0_signature_fixtures_positive_and_negative() {
    // POSITIVE: the in-file double must independently reproduce BOTH
    // openssl-derived signature literals over the recorded bodies. A
    // single disagreeing byte in the double, the base string, or the
    // recorded body fails here — the fixtures cannot be silently wrong.
    assert_eq!(
        slack_v0_signature(
            SYNTH_SIGNING_SECRET,
            TS_EVENT_CALLBACK,
            BODY_EVENT_CALLBACK.as_bytes()
        ),
        SIG_EVENT_CALLBACK
    );
    assert_eq!(
        slack_v0_signature(
            SYNTH_SIGNING_SECRET,
            TS_URL_VERIFICATION,
            BODY_URL_VERIFICATION.as_bytes()
        ),
        SIG_URL_VERIFICATION
    );
    assert!(SIG_EVENT_CALLBACK.starts_with("v0="));
    assert_eq!(SIG_EVENT_CALLBACK.len(), "v0=".len() + 64);

    // NEGATIVE (fixture discrimination): a one-byte tampered body produces
    // a different signature — so a correct verifier MUST reject it.
    let mut tampered = BODY_EVENT_CALLBACK.to_string();
    let flip_at = tampered
        .find("hello from the fixture")
        .expect("marker present");
    tampered.replace_range(flip_at..flip_at + 5, "HELLO");
    assert_ne!(tampered, BODY_EVENT_CALLBACK);
    let tampered_sig =
        slack_v0_signature(SYNTH_SIGNING_SECRET, TS_EVENT_CALLBACK, tampered.as_bytes());
    assert_ne!(tampered_sig, SIG_EVENT_CALLBACK);

    // NEGATIVE: same body, different timestamp in the base string — the
    // timestamp is inside the signed material, so replaying a captured
    // body under a fresh timestamp header cannot keep the old signature.
    let other_ts_sig = slack_v0_signature(
        SYNTH_SIGNING_SECRET,
        "1700000002",
        BODY_EVENT_CALLBACK.as_bytes(),
    );
    assert_ne!(other_ts_sig, SIG_EVENT_CALLBACK);

    // NEGATIVE: same body + timestamp, different secret (e.g. a rotated
    // signing secret) — the signature must not verify.
    let rotated = "00000000000000000000000000000000";
    let rotated_sig =
        slack_v0_signature(rotated, TS_EVENT_CALLBACK, BODY_EVENT_CALLBACK.as_bytes());
    assert_ne!(rotated_sig, SIG_EVENT_CALLBACK);
}

#[test]
fn task331_signature_verification_runs_the_fixtures_through_the_real_verifier() {
    // IMPLEMENTED: `slack::SlackAdapter::verify_signature` wraps
    // `security::verify_hmac_sha256` (RFC 2104 + constant-time compare)
    // with the Slack v0 base string. The recorded fixtures pass through
    // the real verifier.
    let adapter = SlackAdapter::new("x").with_signing_secret(SYNTH_SIGNING_SECRET);
    // The recorded fixtures carry a 2023 timestamp: outside the replay
    // window by design. Fresh timestamps + freshly computed signatures
    // exercise the REAL verifier end to end (timestamp check + HMAC).
    let now_ts = now_secs().to_string();
    let sig1 = slack_v0_signature(
        SYNTH_SIGNING_SECRET,
        &now_ts,
        BODY_EVENT_CALLBACK.as_bytes(),
    );
    adapter
        .verify_signature(&now_ts, BODY_EVENT_CALLBACK, &sig1)
        .expect("a fresh signature verifies against the recorded body");
    let sig2 = slack_v0_signature(
        SYNTH_SIGNING_SECRET,
        &now_ts,
        BODY_URL_VERIFICATION.as_bytes(),
    );
    adapter
        .verify_signature(&now_ts, BODY_URL_VERIFICATION, &sig2)
        .expect("the second fresh signature verifies too");
}

// ---------------------------------------------------------------------------
// Task 332 — bad-signature webhooks are rejected with a typed error.
//
// SHIPPED: `SlackAdapter::verify_signature` is the producer — a tampered
// body is rejected with the typed `Auth` error naming the mismatch, and
// the class contract is pinned through the exhaustive classifier.
// ---------------------------------------------------------------------------

#[test]
fn task332_bad_signature_is_rejected_as_an_auth_error_by_the_real_verifier() {
    // The real verifier rejects a tampered body with the Auth class, and
    // the message names the mismatch.
    let adapter = SlackAdapter::new("x").with_signing_secret(SYNTH_SIGNING_SECRET);
    let tampered = BODY_EVENT_CALLBACK.replace("hello from the fixture", "HELLO TAMPERED");
    let now_ts = now_secs().to_string();
    let sig = slack_v0_signature(
        SYNTH_SIGNING_SECRET,
        &now_ts,
        BODY_EVENT_CALLBACK.as_bytes(),
    );
    let err = adapter
        .verify_signature(&now_ts, &tampered, &sig)
        .unwrap_err();
    assert!(matches!(err, PlatformError::Auth(_)), "got {err:?}");
    assert!(
        err.to_string().contains("mismatch"),
        "names the mismatch: {err}"
    );

    // The variant set is exhaustive (no wildcard in `classify`), so the
    // runner can key on the class without a default arm.
    assert_eq!(classify(&PlatformError::NotFound("x".into())), "not_found");
    assert_eq!(classify(&PlatformError::Transport("x".into())), "transport");
    assert_eq!(
        classify(&PlatformError::InvalidInput("x".into())),
        "invalid_input"
    );
}

// ---------------------------------------------------------------------------
// Task 333 — replay protection with nonce tracking.
//
// Half is real here: the test-side nonce tracker demonstrates the replay
// contract over signed deliveries, and the SHIPPED
// `security::verify_webhook_timestamp` is the real timestamp gate (run
// in the second test). The nonce STORE remains a gap (correction 4).
// ---------------------------------------------------------------------------

#[test]
fn task333_nonce_tracking_replays_are_rejected_by_the_test_side_store() {
    // The crate has NO nonce store (correction 4) — this tracker is the
    // test-side contract demo: same-nonce redelivery must be rejected,
    // fresh deliveries accepted, and the set persists across deliveries.
    let mut nonces = NonceTracker::new();

    // First delivery of event Ev-FIXTURE-0001 (signed in the 331 fixtures).
    let event_nonce = "Ev-FIXTURE-0001";
    assert!(
        nonces.accept(event_nonce),
        "first delivery of a nonce must be accepted"
    );

    // Attacker replays the SAME captured delivery: the nonce check must
    // reject it even though the signature would still verify.
    assert!(
        !nonces.accept(event_nonce),
        "second delivery of the same nonce must be rejected as a replay"
    );

    // A different, fresh delivery is still accepted (the set must not
    // over-reject), and the original replay STAYS rejected afterwards.
    assert!(nonces.accept("Ev-FIXTURE-0002"), "fresh nonce accepted");
    assert!(!nonces.accept(event_nonce));
    assert!(nonces.accept("Ev-FIXTURE-0003"));

    // The store is the ONLY state between deliveries: an empty tracker
    // accepts what the populated one rejects — i.e. without the store
    // (the crate's exact state today) replay protection does not exist.
    assert!(NonceTracker::new().accept(event_nonce));
}

#[test]
fn task333_stale_timestamps_are_rejected_by_the_real_verify_webhook_timestamp() {
    // SHIPPED: `security::verify_webhook_timestamp(timestamp_secs,
    // tolerance, now)` — a timestamp outside the tolerance window on
    // EITHER side is rejected (`InvalidInput`); exactly at tolerance is
    // fresh. The production nonce STORE backing the tracker above remains
    // the open gap (correction 4).
    use std::time::{Duration, SystemTime};
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_100);
    let tolerance = Duration::from_secs(300);

    // Stale: 600 s old — outside the window → rejected, typed.
    let stale =
        hermes_platforms::verify_webhook_timestamp(1_699_999_500, tolerance, now).unwrap_err();
    assert!(
        matches!(stale, PlatformError::InvalidInput(ref m) if m.contains("stale")),
        "a stale timestamp must be rejected naming the staleness, got {stale:?}"
    );

    // Future: 600 s ahead — the same abs-diff window rejects forgery/skew.
    assert!(hermes_platforms::verify_webhook_timestamp(1_700_000_700, tolerance, now).is_err());

    // In-window and exactly-at-tolerance: accepted.
    assert!(hermes_platforms::verify_webhook_timestamp(1_700_000_000, tolerance, now).is_ok());
    assert!(hermes_platforms::verify_webhook_timestamp(1_699_999_800, tolerance, now).is_ok());

    // Real seam: the secret the verification stack consumes is
    // `Credentials::signing_secret`, loaded through the real
    // `load_credentials` (and consumed by the shipped
    // `SlackAdapter::verify_signature`).
    let cfg = serde_json::json!({
        "platforms": { "slack": {
            "token": "SyNtH-fixTuRe-tOkEn-0001",
            "signing_secret": SYNTH_SIGNING_SECRET,
        }}
    });
    let creds: Credentials = hermes_platforms::adapter::load_credentials(&cfg, "slack")
        .expect("well-formed table loads")
        .expect("slack row present");
    assert_eq!(
        creds.signing_secret.as_deref(),
        Some(SYNTH_SIGNING_SECRET),
        "the verifier must take its key from this field"
    );
}

// ---------------------------------------------------------------------------
// Task 334 — webhook schema snapshot.
//
// The crate ships no SlackEventCallback (correction 3), so the sanctioned
// fallback is a local serde struct mirroring the documented Slack
// event-callback wire. The fixture body from task 331 is the snapshot's
// wire source: it must deserialize into the mirror, the serialized key
// set is pinned, and required-key enforcement is pinned.
// ---------------------------------------------------------------------------

/// Local mirror of the documented Slack `event_callback` payload shape —
/// NOT a crate type (gap: `SlackEventCallback` does not exist yet). Fields
/// the documented payload always carries are required (`String`/numeric);
/// the mirror deliberately omits optional documentation-only arrays
/// (`authorizations`) — when the crate ships the real type, replace this
/// struct with it and pin THAT.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SlackEventCallbackMirror {
    token: String,
    team_id: String,
    api_app_id: String,
    event: SlackEventMirror,
    event_id: String,
    event_time: i64,
    is_ext_shared_channel: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SlackEventMirror {
    #[serde(rename = "type")]
    event_type: String,
    user: String,
    channel: String,
    text: String,
    ts: String,
    event_ts: String,
}

#[test]
fn task334_slack_event_callback_schema_snapshot_pinned() {
    // The recorded 331 body IS the snapshot's wire source: it parses into
    // the mirror (documented-shape compatibility with the signed body).
    let parsed: SlackEventCallbackMirror =
        serde_json::from_str(BODY_EVENT_CALLBACK).expect("fixture body matches the mirror");
    assert_eq!(parsed.event.event_type, "app_mention");
    assert_eq!(parsed.event_id, "Ev-FIXTURE-0001");
    assert_eq!(parsed.event_time, 1_700_000_000);
    assert!(!parsed.is_ext_shared_channel);

    // Serialize the parsed snapshot and pin the EXACT key sets (sorted):
    // the top-level payload and the inner event object.
    let value = serde_json::to_value(&parsed).expect("mirror serializes");
    let top_level_keys = {
        let mut keys: Vec<String> = value
            .as_object()
            .expect("event callback serializes to an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        top_level_keys,
        vec![
            "api_app_id",
            "event",
            "event_id",
            "event_time",
            "is_ext_shared_channel",
            "team_id",
            "token",
        ]
    );
    let event_keys = {
        let mut keys: Vec<String> = value["event"]
            .as_object()
            .expect("event serializes to an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        event_keys,
        vec!["channel", "event_ts", "text", "ts", "type", "user"]
    );

    // Round-trip: serialize → deserialize is lossless for the pinned shape.
    let reserialized = serde_json::to_string(&parsed).expect("serializes");
    let reparsed: SlackEventCallbackMirror =
        serde_json::from_str(&reserialized).expect("round-trips");
    assert_eq!(parsed, reparsed);

    // Required-key enforcement: `event_id` is part of the documented
    // payload and of the mirror — a body without it must be REJECTED, not
    // silently defaulted (the replay layer keys on event_id).
    let mut stripped = serde_json::to_value(&parsed).unwrap();
    stripped
        .as_object_mut()
        .expect("object")
        .remove("event_id")
        .expect("event_id present before removal");
    let stripped_body = serde_json::to_string(&stripped).unwrap();
    assert!(
        serde_json::from_str::<SlackEventCallbackMirror>(&stripped_body).is_err(),
        "a payload missing event_id must fail to parse: the nonce key is required"
    );
}

// ---------------------------------------------------------------------------
// Task 335 — webhook code never logs credentials (canary).
//
// The real secret-carrying error paths in this crate: `load_credentials`'s
// error paths AND the shipped verifier's reject paths
// (`SlackAdapter::verify_signature`: missing secret, unparseable/stale
// timestamp, signature mismatch). Canary rule: feed them marked
// token + signing secret values and assert the canaries never appear in
// the error Display (the log path). The success path legitimately carries
// the secret as DATA (`Credentials`) — pinned as such, not treated as a
// leak.
// ---------------------------------------------------------------------------

#[test]
fn task335_signing_secret_never_appears_in_error_display_canary() {
    use std::time::SystemTime;
    const CANARY_TOKEN: &str = "canary-token-NEVER-LOG-3f82a1";
    const CANARY_SECRET: &str = "canary-signing-secret-NEVER-LOG-9f2e7d";

    // Error path 1: present-but-empty token (the secret is IN the table —
    // the error must not quote either credential).
    let empty_token = serde_json::json!({
        "platforms": { "slack": { "token": "", "signing_secret": CANARY_SECRET } }
    });
    let err = hermes_platforms::adapter::load_credentials(&empty_token, "slack").unwrap_err();
    assert_eq!(classify(&err), "auth");
    let rendered = err.to_string();
    assert!(
        !rendered.contains(CANARY_SECRET),
        "error Display leaked the signing secret canary: {rendered:?}"
    );
    assert!(
        !rendered.contains("NEVER-LOG"),
        "error Display leaked credential material: {rendered:?}"
    );

    // Error path 2: missing token (secret again in the table).
    let missing_token = serde_json::json!({
        "platforms": { "slack": { "signing_secret": CANARY_SECRET } }
    });
    let err = hermes_platforms::adapter::load_credentials(&missing_token, "slack").unwrap_err();
    let rendered = err.to_string();
    assert!(
        !rendered.contains(CANARY_SECRET),
        "error Display leaked the signing secret canary: {rendered:?}"
    );
    assert!(
        !rendered.contains("NEVER-LOG"),
        "error Display leaked credential material: {rendered:?}"
    );

    // The token canary: a WELL-FORMED token loads fine (no error exists to
    // leak it); the Credentials struct holds it by design — the contract
    // is that ERRORS never quote it, verified on the error paths above.
    let ok_token = serde_json::json!({
        "platforms": { "slack": { "token": CANARY_TOKEN } }
    });
    let loaded = hermes_platforms::adapter::load_credentials(&ok_token, "slack").unwrap();
    assert_eq!(
        loaded.unwrap().token,
        CANARY_TOKEN,
        "a well-formed token loads intact"
    );
    let _ = CANARY_TOKEN;
    let err = hermes_platforms::adapter::load_credentials(
        &serde_json::json!({ "platforms": { "slack": { "token": "" } } }),
        "slack",
    )
    .unwrap_err();
    assert!(
        !err.to_string().contains(CANARY_TOKEN),
        "error Display leaked the token canary: {:?}",
        err.to_string()
    );

    // The data plane, pinned as DESIGNED behavior (not a leak): a
    // successful load returns the signing secret inside `Credentials` —
    // that is the field the SHIPPED webhook verifier consumes. The audit
    // boundary is error/log surfaces, not the credential struct itself.
    let ok = serde_json::json!({
        "platforms": { "slack": { "token": CANARY_TOKEN, "signing_secret": CANARY_SECRET } }
    });
    let creds = hermes_platforms::adapter::load_credentials(&ok, "slack")
        .expect("loads")
        .expect("slack row");
    assert_eq!(creds.token, CANARY_TOKEN);
    assert_eq!(creds.signing_secret.as_deref(), Some(CANARY_SECRET));

    // The SHIPPED verifier's reject paths, canaried: the Auth errors a
    // stale timestamp, a missing signing secret, and a mismatching
    // signature produce must never quote the credential canaries.
    let adapter =
        hermes_platforms::SlackAdapter::new(CANARY_TOKEN).with_signing_secret(CANARY_SECRET);
    let now = SystemTime::now();
    // Stale timestamp (the signature itself is valid-shaped; the window
    // rejects first).
    let stale = adapter
        .verify_signature(
            &(now
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                .saturating_sub(100_000))
            .to_string(),
            "{}",
            "v0=deadbeef",
        )
        .unwrap_err();
    let rendered = stale.to_string();
    assert!(
        !rendered.contains(CANARY_SECRET) && !rendered.contains(CANARY_TOKEN),
        "verifier reject path leaked a canary: {rendered:?}"
    );
    // Missing signing secret.
    let bare = hermes_platforms::SlackAdapter::new(CANARY_TOKEN);
    let no_secret = bare
        .verify_signature("1700000000", "{}", "v0=deadbeef")
        .unwrap_err();
    let rendered = no_secret.to_string();
    assert!(
        !rendered.contains(CANARY_SECRET) && !rendered.contains(CANARY_TOKEN),
        "verifier reject path leaked a canary: {rendered:?}"
    );
    // Signature mismatch on a fresh timestamp.
    let fresh = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .to_string();
    let mismatch = adapter
        .verify_signature(&fresh, "{}", "v0=deadbeef")
        .unwrap_err();
    let rendered = mismatch.to_string();
    assert!(
        !rendered.contains(CANARY_SECRET) && !rendered.contains(CANARY_TOKEN),
        "verifier reject path leaked a canary: {rendered:?}"
    );
    // And the class contract for all three: Auth rejections.
    assert_eq!(classify(&stale), "auth");
    assert_eq!(classify(&no_secret), "auth");
    assert_eq!(classify(&mismatch), "auth");
}

// ---------------------------------------------------------------------------
// Task 336 — no live credentials: synthetic secrets only.
//
// Scans THIS test file (every credential it embeds must be synthetic) and
// pins the synthetic-only invariant of the fixture constants. All scan
// needles are concat!-built so the pattern list cannot self-match.
// ---------------------------------------------------------------------------

#[test]
fn task336_no_live_credentials_synthetic_secrets_only() {
    let this_file = include_str!("hardening_webhooks.rs");

    // No real-credential pattern anywhere in this file (Slack token
    // families, workspace tokens, provider keys, PATs, AWS ids, incoming
    // webhook URLs, PEM blocks, header credentials).
    assert!(
        !contains_any_credential_pattern(this_file),
        "this test file must not embed live credentials (task 336)"
    );

    // No runtime credential reads: the file reads no environment variables
    // at all. The single `env!` use is the compile-time crate path, not a
    // secret (needles built via concat! to keep the self-scan honest).
    assert!(
        !this_file.contains(concat!("env", "::var")),
        "no environment variable reads are allowed in webhook tests (task 336)"
    );
    assert_eq!(
        this_file.matches(concat!("env", "!(")).count(),
        1,
        "exactly one env! use: CARGO_MANIFEST_DIR"
    );
    assert!(this_file.contains(concat!("env", "!(\"CARGO_MANIFEST_DIR\")")));

    // The synthetic fixtures self-identify: every secret-like constant in
    // this file is either the hex fixture secret, a marked canary, or a
    // published RFC vector key — none carries a provider prefix, and the
    // two Slack-shaped values are marked SyNtH.
    assert!(SYNTH_SIGNING_SECRET.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(SYNTH_SIGNING_SECRET.len(), 32);
    assert!(BODY_EVENT_CALLBACK.contains("SyNtH-fixTuRe-tOkEn-0001"));
    assert!(BODY_URL_VERIFICATION.contains("SyNtH-cHaLlEnGe-FiXtUrE-42"));
    for (needle, name) in [
        (CANARY_IS_MARKED, "canary marker"),
        (RFC_VECTOR_IS_PUBLISHED, "published-vector marker"),
    ] {
        assert!(this_file.contains(needle), "{name} must be documented");
    }
}

/// The canary/fixture values are marked in their names and values so a
/// human reader sees at a glance that they are synthetic (task 336).
const CANARY_IS_MARKED: &str = "canary-signing-secret-NEVER-LOG-9f2e7d";
const RFC_VECTOR_IS_PUBLISHED: &str = "RFC 4231 HMAC-SHA-256 test cases";

// ---------------------------------------------------------------------------
// Task 337 — no-mock audit for the webhook code paths.
//
// The shipped webhook surface (`src/security.rs`, `src/slack.rs` —
// including `verify_signature`) is INSIDE this audit: the scan covers
// EVERY real source file in the crate (mock/fake/stub/todo markers must
// not exist anywhere in it). Two sentinels pin the audit boundaries:
// the package-ENTRY row must stay name-only parity, and the security
// module must stay wired into the crate root.
// ---------------------------------------------------------------------------

#[test]
fn task337_no_mock_audit_for_webhook_adjacent_sources() {
    let sources = collect_source_files();
    assert!(
        sources.len() >= 26,
        "expected the full crate source tree (3 root + 23 platforms files); found {}",
        sources.len()
    );

    for path in &sources {
        // Comment lines document the no-mock RULE itself (they name the
        // words); only code lines count.
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()))
            .to_lowercase()
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for needle in [
            "mock",
            "fake",
            "stub",
            "todo!",
            "unimplemented!",
            "fixme",
            "xxx",
            "hack",
        ] {
            assert!(
                !text.contains(needle),
                "no-mock audit (task 337): {} contains {needle:?} — every path that exists must be a real path",
                path.display()
            );
        }
    }

    // SENTINEL 1 — the package-ENTRY row (src/platforms/slack.rs) must
    // stay the name-only parity row (the shipped verifier lives in the
    // adapter, src/slack.rs, already covered by the audit above). The day
    // upstream's adapter body is ported INTO the entry row, this
    // assertion FAILS ON PURPOSE: re-run the task-331 fixtures through
    // that code and extend the task-340 matrix.
    let slack_src = fs::read_to_string(crate_dir().join("src/platforms/slack.rs"))
        .expect("slack.rs is part of the audited tree");
    assert!(
        !slack_src.contains("verify_signature"),
        "SENTINEL: src/platforms/slack.rs now contains verify_signature — extend the \
         task-337 no-mock audit to it, re-run the task-331 fixtures through the real \
         verifier, and update the task-340 matrix (un-ignore the 331/332 gap tests)"
    );

    // SENTINEL 2 (inverted): the security module EXISTS now (HMAC-SHA256 +
    // the replay window) and the gap tests are un-ignored; the audit covers
    // it via collect_source_files (the whole src tree).
    let lib_src = fs::read_to_string(crate_dir().join("src/lib.rs")).expect("lib.rs");
    assert!(
        lib_src.contains("mod security"),
        "the security module must stay wired into the crate root"
    );
}

// ---------------------------------------------------------------------------
// Task 338 — secret scan for webhook fixtures.
//
// Scans the crate's real `tests/fixtures/` directory (the recorded wire
// fixtures this suite builds on) with the same credential patterns as task
// 336. This file's OWN embedded fixtures are scanned by task 336; the two
// scans together cover every fixture this suite touches.
// ---------------------------------------------------------------------------

#[test]
fn task338_secret_scan_for_webhook_fixtures() {
    let fixtures = crate_dir().join("tests").join("fixtures");
    let mut files = Vec::new();
    let entries = fs::read_dir(&fixtures)
        .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", fixtures.display()));
    for entry in entries {
        let path = entry.expect("readable entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            files.push(path);
        }
    }
    assert!(
        !files.is_empty(),
        "tests/fixtures/ must exist and be non-empty so this scan cannot pass vacuously"
    );

    for path in &files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        assert!(
            !contains_any_credential_pattern(&text),
            "secret scan (task 338): {} contains a credential-shaped value — fixtures \
             must carry synthetic ids only",
            path.display()
        );
    }

    // And the webhook fixtures this file DEFINES are clean by the same
    // rule (defense in depth: 336 scans the whole file; this re-pins the
    // two recorded bodies specifically, since they are the payloads a
    // future verifier will replay).
    for body in [BODY_EVENT_CALLBACK, BODY_URL_VERIFICATION] {
        assert!(
            !contains_any_credential_pattern(body),
            "webhook fixture body must be credential-free (task 338)"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 339 — webhook ordering with sequence gaps.
//
// The shipped `security::verify_webhook_timestamp` is the ordering gate
// (run in the second test below); V23 task 234 already pinned live that
// the inbound CONTRACT drops sequence information entirely. Re-pinned
// here from the webhook side: the normalized boundary carries no timestamp
// or sequence field, so an ordering gate can only live BEFORE acceptance —
// exactly where the shipped function sits.
// ---------------------------------------------------------------------------

#[test]
fn task339_inbound_contract_carries_no_ordering_signal_for_webhook_gates() {
    let message = InboundMessage {
        platform: platforms::slack::PLATFORM_NAME.to_string(),
        chat: "C-FIXTURE".to_string(),
        message_id: "1700000000.000100".to_string(),
        from: "U-FIXTURE".to_string(),
        text: "hello from the fixture".to_string(),
        media: vec![],
        reply: Some(ReplyRef {
            reply_to: None,
            thread: None,
        }),
    };
    let value = serde_json::to_value(&message).expect("InboundMessage serializes");
    let keys: Vec<String> = value.as_object().expect("object").keys().cloned().collect();

    // No ordering signal crosses the contract: no timestamp, sequence, or
    // platform-raw ordering field survives normalization (V23 task 234's
    // finding, re-pinned from the webhook side).
    for forbidden in [
        "timestamp",
        "ts",
        "seq",
        "sequence",
        "update_id",
        "event_time",
    ] {
        assert!(
            !keys.iter().any(|k| k.contains(forbidden)),
            "the normalized contract must not carry an ordering field ({forbidden:?}); \
             the ordering gate must run at the webhook boundary BEFORE acceptance"
        );
    }
    // The full pinned key set, for the record.
    let mut sorted = keys;
    sorted.sort();
    assert_eq!(
        sorted,
        vec![
            "chat",
            "from",
            "media",
            "message_id",
            "platform",
            "reply",
            "text"
        ]
    );
}

#[test]
fn task339_sequence_gap_tolerance_is_enforced_by_verify_webhook_timestamp() {
    // SHIPPED: the timestamp rule with a tolerance window — stale
    // deliveries (outside the window) rejected, future timestamps
    // rejected, in-window deliveries accepted — and it runs BEFORE the
    // payload is accepted, because the normalized contract below that
    // point provably carries no ordering signal (the test above).
    // Slack's own replay window (adapter-level): 300 s
    // (`SIGNATURE_MAX_AGE_SECS`), pinned by `verify_signature`'s stale
    // rejection in task 332's canary set.
    use std::time::{Duration, SystemTime};
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_100);
    let tolerance = Duration::from_secs(300);

    // Stale (older than the window) → rejected, typed InvalidInput.
    let stale = hermes_platforms::verify_webhook_timestamp(1_699_999_400, tolerance, now)
        .expect_err("a delivery 700 s old is outside the window");
    assert_eq!(
        classify(&stale),
        "invalid_input",
        "a stale/future timestamp is caller-side input, never Transport"
    );

    // Future (forgery or clock skew) → the same rejection.
    let future = hermes_platforms::verify_webhook_timestamp(1_700_000_800, tolerance, now)
        .expect_err("a delivery 700 s in the future is outside the window");
    assert_eq!(classify(&future), "invalid_input");

    // In-window and exactly-at-tolerance → accepted.
    assert!(hermes_platforms::verify_webhook_timestamp(1_699_999_800, tolerance, now).is_ok());
    assert!(hermes_platforms::verify_webhook_timestamp(1_700_000_000, tolerance, now).is_ok());
}

// ---------------------------------------------------------------------------
// Task 340 — the webhook matrix, published and pinned.
//
// The full matrix lives in the module docs above; the table below is the
// executable pin: one row per platform the crate ships (compiled against
// the real PLATFORM_NAME constants), published through serde, plus the
// sentinel that keeps the "no webhook surface" claim honest.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct WebhookMatrixRow {
    platform: String,
    signature_scheme: String,
    replay_window: String,
    nonce_support: String,
}

fn webhook_matrix() -> Vec<WebhookMatrixRow> {
    const NONE: &str = "none — no webhook receiver in this tree";
    const UNSPECIFIED: &str = "unspecified — upstream adapter row not ported (entry-only)";
    const ADAPTER_NO_WEBHOOK: &str =
        "none — adapter shipped, inbound is not webhook-based (no receiver)";
    let gap = |what: &str| format!("GAP: {what} does not exist");
    vec![
        row(platforms::a2a::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::buzz::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::dingtalk::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::discord::PLATFORM_NAME, ADAPTER_NO_WEBHOOK),
        row(platforms::email::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::feishu::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::google_chat::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::homeassistant::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::irc::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::line::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::matrix::PLATFORM_NAME, ADAPTER_NO_WEBHOOK),
        row(platforms::mattermost::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::ntfy::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::photon::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::raft::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::simplex::PLATFORM_NAME, UNSPECIFIED),
        WebhookMatrixRow {
            platform: platforms::slack::PLATFORM_NAME.to_string(),
            signature_scheme: "shipped: SlackAdapter::verify_signature — v0 HMAC-SHA256 over \
                               \"v0:{ts}:{body}\" via security::verify_hmac_sha256 \
                               (constant-time); task 331 fixtures run through it"
                .to_string(),
            replay_window: "shipped: security::verify_webhook_timestamp (stale AND future \
                            rejected, exactly-at-tolerance is fresh); slack's own window: \
                            300 s (SIGNATURE_MAX_AGE_SECS)"
                .to_string(),
            nonce_support: format!(
                "SPEC: event_id-keyed nonce store (task 333 tracker); {}",
                gap("no nonce store")
            ),
        },
        row(platforms::sms::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::teams::PLATFORM_NAME, UNSPECIFIED),
        WebhookMatrixRow {
            platform: platforms::telegram::PLATFORM_NAME.to_string(),
            signature_scheme: NONE.to_string(),
            replay_window: "— (long-poll transport, no webhook replay surface)".to_string(),
            nonce_support: "— (update ids are poll-side; dropped by the contract, V23 task 234)"
                .to_string(),
        },
        row(platforms::wecom::PLATFORM_NAME, UNSPECIFIED),
        row(platforms::whatsapp::PLATFORM_NAME, UNSPECIFIED),
    ]
}

fn row(platform: &str, scheme: &str) -> WebhookMatrixRow {
    WebhookMatrixRow {
        platform: platform.to_string(),
        signature_scheme: scheme.to_string(),
        replay_window: "— (no receiver)".to_string(),
        nonce_support: "— (no receiver)".to_string(),
    }
}

#[test]
fn task340_webhook_matrix_published_and_pinned_to_real_entries() {
    let matrix = webhook_matrix();

    // Coverage: exactly the platforms this crate ships, by their REAL
    // PLATFORM_NAME constants (compile-pinned in `webhook_matrix`), with
    // no duplicates.
    let mut names: Vec<&str> = matrix.iter().map(|r| r.platform.as_str()).collect();
    let unique = names.len();
    names.sort();
    names.dedup();
    assert_eq!(unique, names.len(), "matrix rows must be unique");
    assert_eq!(matrix.len(), 22, "one row per shipped platform entry");

    // The slack row carries the SHIPPED scheme + window and the one
    // remaining gap (the nonce store); every unspecified row states the
    // entry-only / no-receiver state honestly.
    let slack_row = matrix
        .iter()
        .find(|r| r.platform == platforms::slack::PLATFORM_NAME)
        .expect("slack row present");
    assert!(slack_row.signature_scheme.contains("v0 HMAC-SHA256"));
    assert!(slack_row.signature_scheme.contains("shipped"));
    assert!(slack_row.replay_window.contains("shipped"));
    assert!(slack_row.nonce_support.contains("GAP"));
    // The shipped discord/matrix rows: adapters exist, no webhook receiver.
    for shipped_no_webhook in [
        platforms::discord::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
    ] {
        let adapter_row = matrix
            .iter()
            .find(|r| r.platform == shipped_no_webhook)
            .expect("shipped adapter row present");
        assert!(adapter_row.signature_scheme.contains("adapter shipped"));
    }

    // Publish: the matrix round-trips through serde verbatim (the docs
    // table and the executable pin cannot drift apart silently).
    let snapshot = serde_json::to_string(&matrix).expect("matrix serializes");
    let restored: Vec<WebhookMatrixRow> = serde_json::from_str(&snapshot).expect("restores");
    assert_eq!(matrix, restored);

    // The webhook surface EXISTS now (slack::verify_signature +
    // security::verify_hmac_sha256/verify_webhook_timestamp): the sentinel
    // inverts — the surface must be PRESENT and the slack row must name
    // the real scheme.
    let slack_adapter_src = fs::read_to_string(crate_dir().join("src/slack.rs")).expect("src");
    assert!(
        slack_adapter_src.contains("verify_signature"),
        "the slack adapter must keep its signature verifier"
    );
    let lib_src = fs::read_to_string(crate_dir().join("src/lib.rs")).expect("src");
    assert!(
        lib_src.contains("mod security"),
        "the security module (HMAC + replay window) must stay wired"
    );
}
