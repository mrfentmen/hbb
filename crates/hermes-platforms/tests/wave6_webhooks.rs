//! Webhook hardening 1 — `hermes-platforms` (vibe.md V56, tasks 561–570),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/hardening_webhooks.rs` (V33, tasks 331–340) and the
//! wave files `tests/wave5_platforms.rs` (V52), `tests/wave5_messaging.rs`
//! (V53) and `crates/hermes-batch/tests/wave6_batch.rs` (V55); same house
//! rules: the code under test is never replaced by a test double — the only
//! doubles in this file live IN this file (the caller-side delivery-retry
//! loop, the nonce tracker, the sha2-backed fixture double) — and a
//! capability that does not exist is pinned as a documented gap or limit,
//! never invented green. No packet leaves the machine: the webhook tests
//! dial nothing at all (no loopback listener either — verification is pure
//! compute over recorded bytes), and every scan needle is assembled with
//! `concat!` or `format!` so cross-file audits and the xtask scans can
//! never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - `src/security.rs` — the offline security primitives:
//!   `RetryPolicy` (bounded exponential backoff; private fields, `Default`
//!   is the only constructor), `DeadLetter<T>` (1000-entry bounded store
//!   with drop accounting), `idempotency_key` (stable resend-dedup keys,
//!   16-hex-digit content hash), `verify_hmac_sha256` (RFC 2104 HMAC-SHA-256
//!   on the `sha2` crate with the constant-time compare), `constant_time_eq`
//!   (`pub(crate)` — NOT reachable from integration tests; pinned by source
//!   scan in task 568), `verify_webhook_timestamp` (two-sided replay window
//!   taking `now` as a parameter), `check_message_size` plus
//!   `MAX_INBOUND_MESSAGE_BYTES` / `MAX_OUTBOUND_MESSAGE_BYTES` (1 MiB caps).
//! - `src/slack.rs` — `SlackAdapter` (`new`, `with_base_url`,
//!   `with_signing_secret`, the REAL `verify_signature` over the v0 scheme
//!   with its private 300 s staleness window, the named `receive` webhook
//!   blocker, `parse_event` as the receiver seam) — the one webhook-carrying
//!   adapter in the crate.
//! - `src/adapter.rs` — `PlatformError` (five variants), `RateLimitMeta` +
//!   `Backoff` (the retry-metadata families), `PlatformAdapter` (seven
//!   members), `AdapterRegistry` (name-keyed; duplicates rejected; NO
//!   replace or remove), `Credentials` + `load_credentials` (the config
//!   path carrying `signing_secret`).
//! - `src/lib.rs` — root re-exports (`RetryPolicy`, `DeadLetter`,
//!   `idempotency_key`, `verify_hmac_sha256`, `verify_webhook_timestamp`,
//!   `check_message_size`, the size caps, `SlackAdapter`, `RecordingCtx`).
//! - `src/platforms/slack.rs` + `src/platforms/mod.rs` — the plugin entry
//!   (`PLATFORM_NAME`, `register(ctx)` with the upstream required-env
//!   literals) and the 22-entry parity row set.
//! - `Cargo.toml` — deps serde, sha2, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (regular deps are reachable from
//!   integration tests, which is how this file uses `sha2`).
//! - `tests/fixtures/wave6_webhooks/` — this wave's three recorded
//!   deliveries (see task 565); `tests/hardening_webhooks.rs` — the V33
//!   sibling suite this wave audits alongside itself (task 567).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests)
//!
//! 1. "Webhook registration" is adapter-and-secret registration, not a
//!    webhook-URL subscription: the crate has NO set-webhook / Events-API
//!    subscription surface (source-audited; the only registration surfaces
//!    are the plugin entry `platforms::slack::register`, the name-keyed
//!    `AdapterRegistry`, the config loader `load_credentials`, and
//!    `SlackAdapter::with_signing_secret`). Task 561 pins all four and the
//!    rotation semantics over them.
//! 2. Rotation is a HARD CUTOVER: `signing_secret` is a single
//!    `Option<String>`; no rotate API and no dual-secret overlap window
//!    exist. Re-attaching (`with_signing_secret`, which replaces the field)
//!    or re-loading (`load_credentials`, wholesale per call) swaps the
//!    secret in one step, and deliveries signed under the pre-rotation
//!    secret are rejected `Auth` from that instant — fail closed (pinned
//!    live in task 561; documented under limits and residual risks).
//! 3. The adapter's replay window is ONE-SIDED: `verify_signature` rejects
//!    only timestamps OLDER than its 300 s window (`now.saturating_sub`),
//!    so a future-dated delivery passes the adapter check;
//!    `security::verify_webhook_timestamp` is the two-sided layer (absolute
//!    skew, stale AND future). Task 564 pins BOTH behaviors live and the
//!    composition as the required receiver gate; the one-sidedness stays a
//!    residual risk until the adapter window is widened.
//! 4. `RetryPolicy` is tuning-free: its fields are private and there is no
//!    constructor other than `Default` and no builder, so the only
//!    constructible schedule is the default curve (5 attempts, 1 s base,
//!    60 s cap). Pinned by the default-curve values (tasks 562 and 570) and
//!    by the public-surface freeze in task 568.
//! 5. The V33 suite hand-rolled its crypto doubles because the manifest
//!    then carried no crypto dependency (its correction 5); the manifest now
//!    carries `sha2` — the same dependency `security.rs` itself uses — so
//!    this file's fixture double is the REAL sha2-backed digest, validated
//!    against published vectors before use, not another hand-rolled core.
//! 6. No nonce store exists in the crate (V33's correction 4, still true):
//!    the replay-dedup layer this file can exercise for real is
//!    `idempotency_key` (content-hash keyed, sender side); the nonce
//!    tracker stays a test-side contract demo (task 564).
//! 7. `parse_event` — the receiver's parse seam — is crate-private with an
//!    `#[allow(dead_code)]`, so no integration test can reach it; the
//!    webhook-1 acceptance surface this file exercises is
//!    `verify_signature` + the security primitives, and the private seam is
//!    pinned by name in the task-568 surface audit instead.
//!
//! ## THE WEBHOOK-1 DECISION TABLE (task 566)
//!
//! Published here and pinned row-by-row by
//! `task566_webhook1_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 561 | webhook registration with secret rotation | registration is adapter-and-secret registration (the plugin entry, the name-keyed registry, the config loader, with_signing_secret); rotation rides the same surfaces: an in-place re-attach and a fresh re-load both cut over hard — the pre-rotation secret is rejected Auth from that instant, the registry rejects stacking and cannot replace, and the signing secret is deliberately NOT a required env of the entry |
//! | 562 | webhook delivery retries with backoff | the retry schedule is the real RetryPolicy default curve (1 s base, doubling, 60 s cap, 5 attempts); the delivery loop is caller-side (the crate ships no retry executor), exhausted deliveries land in the real bounded DeadLetter with their last error as the reason, retries keep the delivery's idempotency_key stable, and the rate-limit metadata family Backoff::Exponential matches the curve's shape |
//! | 563 | webhook signature verification enforced | every acceptance runs through the real verifier: a missing secret, an unparseable timestamp, a stale timestamp and a signature mismatch all map to the Auth class with the reason named, the raw HMAC primitive rejects malformed hex as false (a boolean, not a panic), the size caps gate both directions at 1 MiB, and the only other inbound path is receive's named webhook blocker — nothing unverified gets in |
//! | 564 | replay attacks rejected | the two-sided window (verify_webhook_timestamp, now taken as a parameter) rejects stale and future timestamps with the boundary exactly at tolerance counted fresh; the adapter layer rejects stale signed deliveries as Auth; the adapter's window is one-sided (finding, correction 3), so a receiver must compose BOTH layers; captured deliveries replayed verbatim are rejected and redeliveries are dedupable via idempotency_key |
//! | 565 | webhook-1 fixtures replay without network | three recorded deliveries on disk replay through the real verifier paths twice with identical decision vectors; the recorded signatures were pinned from two independent implementations (openssl and python3) and re-derived at runtime by the sha2-backed double validated against published vectors; the recorded timestamps are replays by now and are rejected by both layers |
//! | 566 | snapshot the webhook-1 decision table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams |
//! | 567 | no webhook test touches the live network | the two webhook test files (hardening_webhooks.rs and this file) carry no complete vendor URL, no URL-literal host in code, and no dial/udp/spawn/HTTP-client primitive; the scanner is proven with runtime-assembled positive controls and clean negative controls |
//! | 568 | no-mock audit for webhook-1 code | src/security.rs and src/slack.rs (code only, comments stripped, test gates cut) carry no deferred-work or scripted-replacement markers; the security.rs public function surface is frozen at its twelve names; the constant-time compare must stay wired into the verifier |
//! | 569 | secret scan for webhook-1 fixtures | the fixtures directory (walked recursively) and this file are credential-free and key-shape-clean; the scanner is proven live with runtime-assembled positive controls and marked-synthetic negative controls; no environment reads |
//! | 570 | limits and residual risks | documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test |
//!
//! ## Limits (task 570)
//!
//! - Registration is adapter-and-secret registration (task 561): no
//!   webhook-URL subscription surface exists, so registering the webhook
//!   with the platform stays the operator's console act; the crate's four
//!   registration surfaces cover only the receiving side.
//! - Rotation is a hard cutover (task 561): one secret slot, no overlap
//!   window; the old signature dies with the swap and nothing eases the
//!   transition.
//! - The retry schedule is the real `RetryPolicy` default curve (task 562):
//!   tuning-free by construction, and the delivery loop is caller-side —
//!   the crate ships no retry executor, so this file's loop is the
//!   documented shape of the code every caller must write.
//! - Every acceptance runs through the real verifier (task 563): the raw
//!   primitive is a boolean with no reason attached, the typed classes live
//!   at the adapter, and the size gate is a separate typed call — the
//!   receiver composes all three; no single entry point exists yet.
//! - The two-sided window takes `now` as a parameter (task 564): replay
//!   tests are replayable; the adapter layer reads the real clock, so its
//!   margins in this file are chosen tick-safe (200 s in, 400 s out)
//!   instead of boundary-exact.
//! - Replay is disk-only (task 565): the fixtures replay with identical
//!   decision vectors, but the recorded signatures pin the wave-six secret
//!   — rotating that secret (or the bodies) is a conscious fixture re-pin.
//! - The webhook test files dial nothing (task 567): the audit covers the
//!   two webhook test files only; the loopback wire probes live in the
//!   messaging/platform wave files and are out of this wave's scope.
//! - The audit is code-only (task 568): comments are stripped before the
//!   marker scan and the source surface is frozen at the current twelve
//!   `pub fn` names of `security.rs`; any change to that surface fails the
//!   pin on purpose and forces the conscious re-pin.
//! - The scan is line-oriented (task 569): the allow marker is honored on
//!   trust, the fixtures walk is recursive, and every file under
//!   `tests/fixtures/` must be JSON (the rollup's task-347 walk shares and
//!   enforces that rule for this directory).
//!
//! ## Residual risks (task 570)
//!
//! - The adapter's replay window is one-sided (task 564's live finding): a
//!   future-dated, correctly signed delivery passes
//!   `SlackAdapter::verify_signature`; only the composed gate (adapter +
//!   `verify_webhook_timestamp`) rejects it. A receiver that calls the
//!   adapter alone accepts future-dated deliveries.
//! - A rotation drops every in-flight delivery signed under the
//!   pre-rotation secret (task 561's fail-closed cutover): availability
//!   during the rotation window is the price of the single secret slot.
//! - The delivery loop is caller-side (task 562): a caller that forgets it
//!   gets exactly one attempt and no dead letter; nothing in the crate
//!   reminds them, and the dead letter is memory-only state.
//! - `verify_signature` reads the real clock (tasks 563 and 564): a paused
//!   or rescheduled host can push a freshly signed delivery past the 300 s
//!   window and get it rejected; the security layer's parameterized `now`
//!   is the replayable half of the story, the adapter's is not.
//! - The nonce store is test-side (correction 6): production replay dedup
//!   beyond the timestamp window does not exist; a receiver relying on
//!   `idempotency_key` deduplicates only what senders hash honestly.
//! - The scans are line-oriented and marker-spared (tasks 567 and 569):
//!   material assembled at runtime, encoded non-verbatim, or landed outside
//!   the two audited test files evades them until a positive control or the
//!   xtask gates notice the new shape.
//! - The decision table is a snapshot (task 566): a row rots the moment the
//!   named surface changes; the frozen surfaces and source scans in tasks
//!   566–569 catch that.
//!
//! Task map: Task 561 — one test. Task 562 — one test. Task 563 — one
//! test. Task 564 — one test. Task 565 — one test. Task 566 — one test.
//! Task 567 — one test. Task 568 — one test. Task 569 — one test. Task
//! 570 — one test.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hermes_platforms::adapter::{load_credentials, Backoff, RateLimitMeta};
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::{
    check_message_size, idempotency_key, verify_hmac_sha256, verify_webhook_timestamp,
    AdapterRegistry, DeadLetter, PlatformAdapter, PlatformError, RecordingCtx, RetryPolicy,
    MAX_INBOUND_MESSAGE_BYTES, MAX_OUTBOUND_MESSAGE_BYTES,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// Paths, the source collector, and the comment stripper (the fs channel)
// ---------------------------------------------------------------------------

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures_dir() -> PathBuf {
    crate_dir().join("tests").join("fixtures")
}

/// The wave-six webhook fixtures live in their own subdirectory so the
/// crate's top-level fixture pins (the three V4-era telegram updates,
/// counted exactly by the wave-4/5 suites) stay untouched.
fn wave6_fixtures_dir() -> PathBuf {
    fixtures_dir().join("wave6_webhooks")
}

fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave6_webhooks.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Every `.rs` file directly under `dir`, sorted (the test-file inventory).
fn rs_files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("readable dir entry").path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// Every file under `dir`, recursively, in sorted order (the fixtures walk).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("readable dir entry").path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Strip `//` line comments so the audits audit CODE, not prose. A `//`
/// preceded by `:` keeps scanning (the `https://` inside string literals).
fn strip_line_comments(src: &str) -> String {
    src.lines()
        .map(|line| {
            let bytes = line.as_bytes();
            let mut i = 0;
            while i + 1 < bytes.len() {
                if bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    if i > 0 && bytes[i - 1] == b':' {
                        i += 2; // protocol slashes — keep scanning
                        continue;
                    }
                    return &line[..i];
                }
                i += 1;
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The production half of a source file: comments stripped, then cut at the
/// first `#[cfg(test)]` gate so the audits judge the shipped code and not
/// the crate's own test module.
fn production_half(path: &Path) -> String {
    let raw =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let code = strip_line_comments(&raw);
    match code.find("#[cfg(test)]") {
        Some(cut) => code[..cut].to_string(),
        None => code,
    }
}

// ---------------------------------------------------------------------------
// The fixture double (correction 5): the REAL sha2-backed digests this file
// re-derives the recorded signatures with. Not the code under test — nothing
// in the crate calls it — a fixture builder, validated against published
// vectors in task 565 before the recorded fixtures are trusted.
// ---------------------------------------------------------------------------

/// RFC 2104 HMAC-SHA-256 on the `sha2` crate (the same dependency
/// `security.rs` uses), rendered as lowercase hex.
fn hmac_sha256_hex(secret: &[u8], message: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut key = [0u8; BLOCK];
    if secret.len() > BLOCK {
        key[..32].copy_from_slice(&Sha256::digest(secret));
    } else {
        key[..secret.len()].copy_from_slice(secret);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for (i, byte) in key.iter().enumerate() {
        ipad[i] ^= byte;
        opad[i] ^= byte;
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner.finalize());
    let digest = outer.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Plain FIPS 180-4 SHA-256 on the `sha2` crate, rendered as lowercase hex
/// (the published digests are hash outputs, not HMAC outputs).
fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Slack's documented v0 scheme: sign `v0:{timestamp}:{body}` with
/// HMAC-SHA-256 keyed by the signing secret; the header value is `v0=<hex>`.
fn slack_v0_signature(secret: &str, timestamp: &str, body: &str) -> String {
    let base = format!("v0:{timestamp}:{body}");
    format!("v0={}", hmac_sha256_hex(secret.as_bytes(), base.as_bytes()))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs()
}

// ---------------------------------------------------------------------------
// The recorded fixtures (task 565): three deliveries captured to
// `tests/fixtures/wave6_webhooks/`, with signatures pinned from TWO
// independent implementations (openssl dgst -sha256 -hmac and python3
// hmac/hashlib — both computed before pinning and required to agree), then
// re-derived at test runtime by the sha2-backed double above.
// ---------------------------------------------------------------------------

const FIXTURE_SECRET: &str = "6b1f4c2a9d0e47358f2ac1d4e8b37a90";
/// The rotated registration secret (task 561): invented for this wave.
const ROTATED_SECRET: &str = "0f8e2d6c4b1a39587e6d5c4b3a291807";

const FIXTURE_EVENT_CALLBACK: &str = "event_callback_recorded.json";
const FIXTURE_URL_VERIFICATION: &str = "url_verification_recorded.json";
const FIXTURE_TAMPERED: &str = "event_callback_tampered.json";

/// The replay window Slack prescribes and the adapter enforces (300 s,
/// named in `slack.rs` and behavior-pinned in tasks 564 and 570).
fn tolerance() -> Duration {
    Duration::from_secs(300)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct RecordedDelivery {
    name: String,
    #[allow(dead_code)] // documentation-only fixture prose
    description: String,
    timestamp: String,
    body: String,
    signature: String,
}

/// Load the three recorded fixtures, sorted by name, with the exact set
/// pinned so the inventory cannot move silently.
fn load_recorded_fixtures() -> Vec<RecordedDelivery> {
    let mut deliveries = Vec::new();
    for entry in fs::read_dir(wave6_fixtures_dir())
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", wave6_fixtures_dir().display()))
    {
        let path = entry.expect("readable fixture entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            let delivery: RecordedDelivery = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("{} must be real JSON: {e}", path.display()));
            deliveries.push(delivery);
        }
    }
    deliveries.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(
        deliveries
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "event_callback_recorded",
            "event_callback_tampered",
            "url_verification_recorded",
        ],
        "the wave-six fixture set moved — re-pin consciously"
    );
    deliveries
}

fn fixture_named<'a>(deliveries: &'a [RecordedDelivery], name: &str) -> &'a RecordedDelivery {
    deliveries
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("fixture {name} missing"))
}

/// The captured bytes' HMAC must still verify: a replaying attacker does not
/// re-sign, they re-deliver the captured bytes verbatim.
fn base_string(delivery: &RecordedDelivery) -> String {
    format!("v0:{}:{}", delivery.timestamp, delivery.body)
}

/// Caller-side content hash for `idempotency_key` (the documented contract:
/// the sender hashes the delivery; identical bytes hash identically).
fn content_hash_of(body: &str) -> u64 {
    let digest = Sha256::digest(body.as_bytes());
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first)
}

// ---------------------------------------------------------------------------
// Task 561 — webhook registration with secret rotation: the four real
// registration surfaces and the hard-cutover rotation semantics.
// ---------------------------------------------------------------------------

#[test]
fn task561_webhook_registration_rotates_the_signing_secret_by_hard_cutover() {
    // (1) The plugin entry registers the slack platform through the real
    // ctx seam with the upstream literals — and the signing secret is NOT
    // among the required env variables: it rides the config table, so a
    // rotation is a config/adapter act, never an environment act.
    let ctx = RecordingCtx::default();
    platforms::slack::register(&ctx);
    let regs = ctx.registrations.lock().expect("ctx lock").clone();
    assert_eq!(regs.len(), 1, "the entry registers exactly once");
    let reg = &regs[0];
    assert_eq!(reg.name, platforms::slack::PLATFORM_NAME);
    assert_eq!(reg.name, "slack");
    assert_eq!(reg.label, "Slack");
    assert_eq!(
        reg.required_env,
        vec!["SLACK_BOT_TOKEN".to_string(), "SLACK_APP_TOKEN".to_string()]
    );
    assert!(
        reg.required_env
            .iter()
            .all(|v| !v.contains(concat!("SIGN", "ING"))),
        "the signing secret must not be a required env of the entry"
    );
    assert_eq!(
        reg.install_hint,
        "Run `hermes setup` to install Slack support."
    );

    // (2) Registration with a secret: the adapter carries the webhook's
    // signing secret and verifies a fresh signature over the recorded body.
    let body = fixture_named(&load_recorded_fixtures(), "event_callback_recorded")
        .body
        .clone();
    let ts = now_secs().to_string();
    let adapter = SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET);
    adapter
        .verify_signature(&ts, &body, &slack_v0_signature(FIXTURE_SECRET, &ts, &body))
        .expect("the registered secret verifies its own signatures");

    // (3) In-place rotation: re-attach on the same adapter value. The
    // rotated secret verifies; the pre-rotation signature is rejected from
    // that instant — hard cutover, fail closed.
    let rotated = adapter.with_signing_secret(ROTATED_SECRET);
    rotated
        .verify_signature(&ts, &body, &slack_v0_signature(ROTATED_SECRET, &ts, &body))
        .expect("the rotated secret verifies");
    let err = rotated
        .verify_signature(&ts, &body, &slack_v0_signature(FIXTURE_SECRET, &ts, &body))
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(_)),
        "the pre-rotation secret must be rejected after rotation, got {err:?}"
    );

    // (4) Fresh-instance re-registration: a new adapter with the rotated
    // secret behaves identically — registration is a value, not global
    // state, so the caller swaps the whole registration.
    let fresh = SlackAdapter::new("SyNtH-tOk").with_signing_secret(ROTATED_SECRET);
    fresh
        .verify_signature(&ts, &body, &slack_v0_signature(ROTATED_SECRET, &ts, &body))
        .expect("the fresh registration verifies");
    assert!(matches!(
        fresh.verify_signature(&ts, &body, &slack_v0_signature(FIXTURE_SECRET, &ts, &body)),
        Err(PlatformError::Auth(_))
    ));

    // (5) Config rotation: the loader replaces the signing secret wholesale
    // per call, and a rotation that drops the secret leaves the adapter
    // rejecting everything (fail closed, never a fallback).
    let cfg_v1 = serde_json::json!({
        "platforms": { "slack": { "token": "SyNtH-tOk", "signing_secret": FIXTURE_SECRET } }
    });
    let cfg_v2 = serde_json::json!({
        "platforms": { "slack": { "token": "SyNtH-tOk", "signing_secret": ROTATED_SECRET } }
    });
    let creds_v1 = load_credentials(&cfg_v1, "slack")
        .expect("loads")
        .expect("slack row");
    assert_eq!(creds_v1.signing_secret.as_deref(), Some(FIXTURE_SECRET));
    let creds_v2 = load_credentials(&cfg_v2, "slack")
        .expect("loads")
        .expect("slack row");
    assert_eq!(creds_v2.signing_secret.as_deref(), Some(ROTATED_SECRET));
    let cfg_dropped = serde_json::json!({
        "platforms": { "slack": { "token": "SyNtH-tOk" } }
    });
    let creds_dropped = load_credentials(&cfg_dropped, "slack")
        .expect("loads")
        .expect("slack row");
    assert!(creds_dropped.signing_secret.is_none());
    let unregistered = SlackAdapter::new("SyNtH-tOk");
    let err = unregistered
        .verify_signature(&ts, &body, "v0=00")
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m.contains("no signing secret")),
        "a registration without a secret fails closed, got {err:?}"
    );

    // (6) The registry cannot stack a second registration of the same name:
    // rotation through the registry would be a replace, and the registry
    // has no replace — the caller swaps the adapter value instead
    // (correction 1).
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(
            SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET),
        ))
        .expect("the first registration lands");
    let stacked = registry.register(Box::new(
        SlackAdapter::new("SyNtH-tOk").with_signing_secret(ROTATED_SECRET),
    ));
    assert!(
        matches!(stacked, Err(PlatformError::InvalidInput(ref m)) if m.contains("duplicate")),
        "the registry must reject stacking a rotated registration, got {stacked:?}"
    );
    assert_eq!(registry.len(), 1, "the original registration survives");
}

// ---------------------------------------------------------------------------
// Task 562 — webhook delivery retries with backoff: the real policy curve,
// a caller-side delivery loop over it, and the real dead-letter store.
// ---------------------------------------------------------------------------

/// The per-attempt sleep cap for the delivery loop below: the REAL policy's
/// schedule, throttled so the test stays fast (the curve itself is pinned
/// unslept at the top of the test).
const RETRY_SLEEP_CAP: Duration = Duration::from_millis(10);

/// The caller-side delivery loop the crate does not ship (correction 4's
/// sibling limit): drive attempts with the REAL policy's schedule, throttle
/// each pause to [`RETRY_SLEEP_CAP`], and dead-letter on exhaustion with the
/// last error as the reason.
fn deliver_with_retries(
    policy: &RetryPolicy,
    delivery_id: &str,
    deliver: &mut dyn FnMut(u32) -> Result<(), PlatformError>,
    dead_letter: &mut DeadLetter<(String, String)>,
) -> Result<(), PlatformError> {
    let mut attempt = 0u32;
    loop {
        match deliver(attempt) {
            Ok(()) => return Ok(()),
            Err(err) => {
                attempt += 1;
                if attempt >= policy.max_attempts() {
                    dead_letter.push(
                        (delivery_id.to_string(), err.to_string()),
                        format!("exhausted after {attempt} attempts"),
                    );
                    return Err(err);
                }
            }
        }
        std::thread::sleep(policy.delay_for(attempt).min(RETRY_SLEEP_CAP));
    }
}

#[test]
fn task562_delivery_retries_follow_the_real_backoff_curve_and_dead_letter() {
    // (1) The REAL schedule: the default curve doubles from 1 s and caps at
    // 60 s; `max_attempts` is the loop bound and does not bend the curve.
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(1), Duration::from_secs(2));
    assert_eq!(policy.delay_for(2), Duration::from_secs(4));
    assert_eq!(policy.delay_for(5), Duration::from_secs(32));
    assert_eq!(policy.delay_for(6), Duration::from_secs(60));
    assert_eq!(policy.delay_for(100), Duration::from_secs(60));
    let mut previous = Duration::ZERO;
    for attempt in 0..=255u32 {
        let delay = policy.delay_for(attempt);
        assert!(delay >= previous, "the curve must not shrink at {attempt}");
        assert!(delay <= Duration::from_secs(60));
        previous = delay;
    }

    // (2) A flaky delivery succeeds inside the bound: three attempts, the
    // real curve's first two pauses (throttled), no dead letter.
    let mut attempts_seen = Vec::new();
    let mut dead_letter: DeadLetter<(String, String)> = DeadLetter::new();
    let outcome = deliver_with_retries(
        &policy,
        "delivery-w6-ok",
        &mut |attempt| {
            attempts_seen.push(attempt);
            if attempt < 2 {
                Err(PlatformError::Transport("delivery failed once".into()))
            } else {
                Ok(())
            }
        },
        &mut dead_letter,
    );
    assert!(outcome.is_ok());
    assert_eq!(attempts_seen, vec![0, 1, 2]);
    assert!(dead_letter.is_empty());
    assert_eq!(dead_letter.dropped_count(), 0);

    // (3) An exhausting delivery gives up at the real bound and lands in
    // the real bounded dead-letter store with its last error as the reason.
    let mut attempts_seen = Vec::new();
    let outcome = deliver_with_retries(
        &policy,
        "delivery-w6-dead",
        &mut |attempt| {
            attempts_seen.push(attempt);
            Err(PlatformError::Transport("endpoint unreachable".into()))
        },
        &mut dead_letter,
    );
    assert!(outcome.is_err());
    assert_eq!(
        attempts_seen.len(),
        policy.max_attempts() as usize,
        "exactly max_attempts attempts, then give up"
    );
    assert_eq!(dead_letter.len(), 1);
    let (item, reason) = &dead_letter.take_all()[0];
    assert_eq!(item.0, "delivery-w6-dead");
    assert!(item.1.contains("endpoint unreachable"));
    assert!(reason.contains("exhausted after 5"));
    assert!(dead_letter.is_empty(), "take_all drains");
    assert_eq!(dead_letter.dropped_count(), 0, "well under the 1000 bound");

    // (4) Retries keep the delivery's idempotency key stable: the same
    // bytes retried any number of times produce the same key, so the
    // receiver can drop redeliveries; a different delivery differs.
    let body = fixture_named(&load_recorded_fixtures(), "event_callback_recorded")
        .body
        .clone();
    let content_hash = content_hash_of(&body);
    let key = idempotency_key("slack", "C-FIXTURE56", content_hash);
    assert_eq!(key, idempotency_key("slack", "C-FIXTURE56", content_hash));
    assert_ne!(
        key,
        idempotency_key("slack", "C-FIXTURE56", content_hash + 1)
    );
    assert_ne!(key, idempotency_key("slack", "C-FIXTURE57", content_hash));
    assert_eq!(
        idempotency_key("slack", "c1", u64::MAX),
        "slack:c1:ffffffffffffffff",
        "the hash renders as exactly 16 hex digits"
    );

    // (5) The rate-limit metadata family the adapters recommend for retries
    // matches the curve's shape and round-trips through serde.
    let meta = RateLimitMeta {
        remaining: Some(3),
        reset_in_secs: Some(10),
        backoff: Backoff::Exponential {
            base_secs: 1,
            max_secs: 60,
        },
    };
    let snapshot = serde_json::to_string(&meta).expect("meta serializes");
    let restored: RateLimitMeta = serde_json::from_str(&snapshot).expect("meta restores");
    assert_eq!(meta, restored);
    assert!(matches!(
        restored.backoff,
        Backoff::Exponential {
            base_secs: 1,
            max_secs: 60
        }
    ));
}

// ---------------------------------------------------------------------------
// Task 563 — webhook signature verification enforced: the full rejection
// matrix through the real verifier, the boolean primitive underneath it,
// the size gate, and the named blocker that keeps every other inbound path
// closed.
// ---------------------------------------------------------------------------

#[test]
fn task563_signature_verification_is_enforced_on_every_webhook_path() {
    let adapter = SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET);
    let body = fixture_named(&load_recorded_fixtures(), "event_callback_recorded")
        .body
        .clone();
    let ts = now_secs().to_string();
    let good = slack_v0_signature(FIXTURE_SECRET, &ts, &body);

    // (1) The acceptance path: a correct signature over the exact body.
    adapter
        .verify_signature(&ts, &body, &good)
        .expect("a correct signature is accepted");

    // (2) The rejection matrix — every failure lands in the Auth class with
    // the reason named, never an untyped panic and never a silent pass.
    let tampered = body.replace("replay", "REPLAY");
    assert_ne!(tampered, body);
    let err = adapter.verify_signature(&ts, &tampered, &good).unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m == "signature mismatch"),
        "{err:?}"
    );
    let err = adapter
        .verify_signature(&ts, &body, &slack_v0_signature(ROTATED_SECRET, &ts, &body))
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m == "signature mismatch"),
        "{err:?}"
    );
    let err = SlackAdapter::new("SyNtH-tOk")
        .verify_signature(&ts, &body, &good)
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m.contains("no signing secret")),
        "{err:?}"
    );
    let err = adapter
        .verify_signature("not-a-number", &body, &good)
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m.contains("unparseable")),
        "{err:?}"
    );
    let old_ts = (now_secs() - 400).to_string();
    let old_sig = slack_v0_signature(FIXTURE_SECRET, &old_ts, &body);
    let err = adapter
        .verify_signature(&old_ts, &body, &old_sig)
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m.contains("replay")),
        "{err:?}"
    );

    // (3) The raw primitive underneath: RFC 4231 vectors pass through the
    // REAL sha2-backed check, and malformed hex is a plain `false` — the
    // enforcement is a single boolean at the primitive, no panic.
    assert!(verify_hmac_sha256(
        &[0x0b; 20],
        b"Hi There",
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    ));
    assert!(verify_hmac_sha256(
        b"Jefe",
        b"what do ya want for nothing?",
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    ));
    assert!(!verify_hmac_sha256(
        b"Jefe",
        b"tampered message",
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    ));
    assert!(!verify_hmac_sha256(
        b"jefe",
        b"what do ya want for nothing?",
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    ));
    let short = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec384";
    let long = format!(
        "{}0",
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    let garbage = "z".repeat(64);
    for malformed in ["", short, long.as_str(), garbage.as_str()] {
        assert!(
            !verify_hmac_sha256(b"Jefe", b"what do ya want for nothing?", malformed),
            "malformed hex must be a false, not a panic: {malformed:?}"
        );
    }

    // (4) The size gate beside the signature gate: both directions cap at
    // 1 MiB, at-cap is accepted, over-cap is a typed InvalidInput naming
    // the direction, and an unknown direction is a typed InvalidInput too.
    assert_eq!(MAX_INBOUND_MESSAGE_BYTES, 1_048_576);
    assert_eq!(MAX_OUTBOUND_MESSAGE_BYTES, 1_048_576);
    assert!(check_message_size(MAX_INBOUND_MESSAGE_BYTES, "inbound").is_ok());
    assert!(check_message_size(MAX_OUTBOUND_MESSAGE_BYTES, "outbound").is_ok());
    let err = check_message_size(MAX_INBOUND_MESSAGE_BYTES + 1, "inbound").unwrap_err();
    assert!(matches!(err, PlatformError::InvalidInput(ref m) if m.contains("inbound")));
    let err = check_message_size(MAX_OUTBOUND_MESSAGE_BYTES + 1, "outbound").unwrap_err();
    assert!(matches!(err, PlatformError::InvalidInput(ref m) if m.contains("outbound")));
    assert!(matches!(
        check_message_size(10, "sideways"),
        Err(PlatformError::InvalidInput(ref m)) if m.contains("direction")
    ));

    // (5) Nothing unverified gets in: the one non-webhook inbound path is
    // the named blocker, so the verified webhook is the ONLY way in.
    let err = SlackAdapter::new("SyNtH-tOk")
        .receive(Duration::from_secs(0))
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Transport(ref m) if m.contains("webhook endpoint")),
        "the blocker must keep every other inbound path closed, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Task 564 — replay attacks rejected: the two-sided window (parameterized
// `now`), the adapter's staleness half, the live one-sided finding, the
// captured-replay story, and the dedup layers.
// ---------------------------------------------------------------------------

/// The nonce tracker the crate does not have (correction 6) — the test-side
/// contract demo, same convention as the V33 suite's tracker: first sight of
/// a nonce is accepted, the repeat is a replay.
struct NonceTracker {
    seen: HashSet<String>,
}

impl NonceTracker {
    fn new() -> Self {
        Self {
            seen: HashSet::new(),
        }
    }

    fn accept(&mut self, nonce: &str) -> bool {
        self.seen.insert(nonce.to_string())
    }
}

#[test]
fn task564_replay_attacks_are_rejected_by_both_layers() {
    // (1) The two-sided window, deterministic (`now` is a parameter): fresh
    // deliveries inside the window pass on either side, the boundary is
    // exactly at tolerance, and BOTH a stale and a future timestamp are
    // rejected with the same typed reason.
    let base = 1_700_000_000u64;
    let fixed_now = UNIX_EPOCH + Duration::from_secs(base);
    assert!(verify_webhook_timestamp(base - 100, tolerance(), fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base + 100, tolerance(), fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base - 300, tolerance(), fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base + 300, tolerance(), fixed_now).is_ok());
    let err = verify_webhook_timestamp(base - 301, tolerance(), fixed_now).unwrap_err();
    assert!(
        matches!(err, PlatformError::InvalidInput(ref m) if m == "stale webhook timestamp"),
        "{err:?}"
    );
    let err = verify_webhook_timestamp(base + 301, tolerance(), fixed_now).unwrap_err();
    assert!(
        matches!(err, PlatformError::InvalidInput(ref m) if m == "stale webhook timestamp"),
        "{err:?}"
    );
    assert!(verify_webhook_timestamp(base, Duration::ZERO, fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base - 1, Duration::ZERO, fixed_now).is_err());
    assert!(verify_webhook_timestamp(base + 1, Duration::ZERO, fixed_now).is_err());
    assert!(
        verify_webhook_timestamp(base - 400, Duration::from_secs(600), fixed_now).is_ok(),
        "a wider window widens symmetrically"
    );

    // (2) The adapter's staleness half, on the real clock with tick-safe
    // margins: a 200 s-old correctly signed delivery passes, a 400 s-old
    // one is rejected as a replay.
    let adapter = SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET);
    let body = fixture_named(&load_recorded_fixtures(), "event_callback_recorded")
        .body
        .clone();
    let fresh_ts = (now_secs() - 200).to_string();
    adapter
        .verify_signature(
            &fresh_ts,
            &body,
            &slack_v0_signature(FIXTURE_SECRET, &fresh_ts, &body),
        )
        .expect("200 s old is inside the 300 s window");
    let stale_ts = (now_secs() - 400).to_string();
    let err = adapter
        .verify_signature(
            &stale_ts,
            &body,
            &slack_v0_signature(FIXTURE_SECRET, &stale_ts, &body),
        )
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m.contains("replay")),
        "{err:?}"
    );

    // (3) THE FINDING (correction 3), pinned live on both layers: the
    // adapter's window is one-sided, so a future-dated, correctly signed
    // delivery PASSES the adapter check — and the security layer rejects
    // the same delivery. The composition is the receiver's required gate.
    let future_secs = now_secs() + 3600;
    let future_ts = future_secs.to_string();
    let future_sig = slack_v0_signature(FIXTURE_SECRET, &future_ts, &body);
    adapter
        .verify_signature(&future_ts, &body, &future_sig)
        .expect("the one-sided adapter window passes a future-dated delivery");
    let err = verify_webhook_timestamp(future_secs, tolerance(), fixed_now).unwrap_err();
    assert!(
        matches!(err, PlatformError::InvalidInput(_)),
        "the two-sided security layer rejects the same delivery, got {err:?}"
    );

    // (4) The captured-replay story with the recorded fixtures: the
    // attacker replays the captured bytes verbatim — the HMAC is intact,
    // and BOTH layers reject the delivery on the timestamp.
    let fixtures = load_recorded_fixtures();
    let captured = fixture_named(&fixtures, "event_callback_recorded");
    assert!(
        verify_hmac_sha256(
            FIXTURE_SECRET.as_bytes(),
            base_string(captured).as_bytes(),
            captured.signature.trim_start_matches("v0=")
        ),
        "a replaying attacker does not re-sign: the captured HMAC must still verify"
    );
    let err = adapter
        .verify_signature(&captured.timestamp, &captured.body, &captured.signature)
        .unwrap_err();
    assert!(
        matches!(err, PlatformError::Auth(ref m) if m.contains("replay")),
        "the literal replay is rejected by the adapter layer, got {err:?}"
    );
    let recorded_ts: u64 = captured.timestamp.parse().expect("recorded ts");
    assert!(
        verify_webhook_timestamp(recorded_ts, tolerance(), SystemTime::now()).is_err(),
        "the literal replay is rejected by the security layer (the recorded \
         2023 timestamp is a replay from any later clock)"
    );

    // (5) Re-signing is not a bypass: the captured body under a fresh
    // timestamp carries a DIFFERENT signature (the timestamp is inside the
    // signed material), so a replay cannot be refreshed without the secret;
    // a legitimate re-delivery (fresh signature, fresh ts) still verifies.
    let fresh_sig = slack_v0_signature(FIXTURE_SECRET, &now_secs().to_string(), &captured.body);
    assert_ne!(fresh_sig, captured.signature);
    adapter
        .verify_signature(&now_secs().to_string(), &captured.body, &fresh_sig)
        .expect("a legitimate re-delivery still verifies");

    // (6) The dedup layers: the nonce tracker rejects the redelivered
    // event id (test-side contract), and the idempotency key of the
    // replayed bytes matches the original delivery's — a receiver can drop
    // the redelivery before any side effect.
    let mut nonces = NonceTracker::new();
    let event_id = "Ev-FIXTURE56-0001";
    assert!(nonces.accept(event_id), "first delivery accepted");
    assert!(!nonces.accept(event_id), "the redelivery is a replay");
    assert!(nonces.accept("Ev-FIXTURE56-0002"), "a fresh id passes");
    let content_hash = content_hash_of(&captured.body);
    let original_key = idempotency_key("slack", "C-FIXTURE56", content_hash);
    assert_eq!(
        original_key,
        idempotency_key("slack", "C-FIXTURE56", content_hash),
        "identical bytes, identical key"
    );
    let tampered = fixture_named(&fixtures, "event_callback_tampered");
    assert_ne!(
        original_key,
        idempotency_key("slack", "C-FIXTURE56", content_hash_of(&tampered.body)),
        "a tampered body is a different delivery, not a replay of the original"
    );
}

// ---------------------------------------------------------------------------
// Task 565 — webhook-1 fixtures replay without network: the recorded
// deliveries on disk, the double validated against published vectors, and
// two replay passes with identical decision vectors.
// ---------------------------------------------------------------------------

/// One replay decision per fixture and layer: the raw HMAC verdict, the
/// adapter's verdict rendered as a class string, and the two-sided window's
/// verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ReplayDecision {
    fixture: String,
    hmac_accepts: bool,
    adapter_verdict: String,
    window_accepts: bool,
}

fn replay_decisions() -> Vec<ReplayDecision> {
    let adapter = SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET);
    let fixed_now = UNIX_EPOCH + Duration::from_secs(1_900_000_000);
    let mut decisions = Vec::new();
    for delivery in load_recorded_fixtures() {
        let hmac_accepts = verify_hmac_sha256(
            FIXTURE_SECRET.as_bytes(),
            base_string(&delivery).as_bytes(),
            delivery.signature.trim_start_matches("v0="),
        );
        let adapter_verdict = match adapter.verify_signature(
            &delivery.timestamp,
            &delivery.body,
            &delivery.signature,
        ) {
            Ok(()) => "ok".to_string(),
            Err(PlatformError::Auth(msg)) => format!("auth: {msg}"),
            other => format!("unexpected: {other:?}"),
        };
        let recorded_ts: u64 = delivery.timestamp.parse().expect("recorded ts");
        let window_accepts = verify_webhook_timestamp(recorded_ts, tolerance(), fixed_now).is_ok();
        decisions.push(ReplayDecision {
            fixture: delivery.name,
            hmac_accepts,
            adapter_verdict,
            window_accepts,
        });
    }
    decisions
}

#[test]
fn task565_webhook1_fixtures_replay_without_network() {
    // (1) The sha2-backed double is validated BEFORE the fixtures are
    // trusted: FIPS 180-4 digests and an RFC 4231 HMAC vector — a wrong
    // double fails loudly instead of "passing".
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    assert_eq!(
        hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
        "RFC 4231 test case 2 through the crate's own dependency"
    );

    // (2) The recorded fixtures replay through the REAL verifier paths: the
    // captured signatures (pinned from two independent implementations —
    // openssl and python3 — before being committed) must be re-derived
    // byte-for-byte by the runtime double. The two intact captures derive
    // from their own bodies; the tampered capture carries the ORIGINAL
    // body's signature by design (that is the attack), so its stored
    // signature must equal the intact capture's and MUST NOT match a
    // derivation over its own tampered body.
    let fixtures = load_recorded_fixtures();
    let intact_callback = fixture_named(&fixtures, "event_callback_recorded");
    for name in ["event_callback_recorded", "url_verification_recorded"] {
        let delivery = fixture_named(&fixtures, name);
        let derived = slack_v0_signature(FIXTURE_SECRET, &delivery.timestamp, &delivery.body);
        assert_eq!(
            derived, delivery.signature,
            "fixture {name}'s recorded signature must match the runtime derivation"
        );
    }
    let tampered = fixture_named(&fixtures, "event_callback_tampered");
    assert_eq!(
        tampered.signature, intact_callback.signature,
        "the tampered capture keeps the original delivery's signature"
    );
    assert_ne!(
        slack_v0_signature(FIXTURE_SECRET, &tampered.timestamp, &tampered.body),
        tampered.signature,
        "the tampered body must NOT derive the stored signature"
    );

    // (3) Two replay passes produce identical decision vectors, and the
    // vector itself is the replay story: the intact captures verify at the
    // HMAC layer and are rejected at BOTH timestamp layers (literal
    // replays); the tampered capture fails at the HMAC layer itself. The
    // adapter's verdict for the tampered capture is the replay rejection,
    // not the mismatch — a real ordering finding this pin documents: the
    // adapter gates on staleness BEFORE comparing signatures, so a stale
    // capture is always rejected as a replay whatever its body; the
    // signature-mismatch class shows on fresh-timestamp deliveries (tasks
    // 563 and 564 pin that side).
    let first = replay_decisions();
    let second = replay_decisions();
    assert_eq!(first, second, "replaying twice is identical");
    assert_eq!(
        first,
        vec![
            ReplayDecision {
                fixture: "event_callback_recorded".into(),
                hmac_accepts: true,
                adapter_verdict: "auth: slack: stale timestamp; replay rejected".into(),
                window_accepts: false,
            },
            ReplayDecision {
                fixture: "event_callback_tampered".into(),
                hmac_accepts: false,
                adapter_verdict: "auth: slack: stale timestamp; replay rejected".into(),
                window_accepts: false,
            },
            ReplayDecision {
                fixture: "url_verification_recorded".into(),
                hmac_accepts: true,
                adapter_verdict: "auth: slack: stale timestamp; replay rejected".into(),
                window_accepts: false,
            },
        ],
        "the recorded deliveries are literal replays: HMAC-intact (tampered: \
         HMAC-broken), window-rejected by both layers"
    );

    // (4) A legitimate re-delivery (the same recorded bodies re-signed under
    // a fresh timestamp) verifies through the REAL adapter path — the
    // fixtures replay both ways without any network. The tampered capture
    // is excluded: it is not a legitimate delivery.
    let adapter = SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET);
    let ts = now_secs().to_string();
    for delivery in &fixtures {
        if delivery.name == FIXTURE_TAMPERED.trim_end_matches(".json") {
            continue;
        }
        adapter
            .verify_signature(
                &ts,
                &delivery.body,
                &slack_v0_signature(FIXTURE_SECRET, &ts, &delivery.body),
            )
            .unwrap_or_else(|e| panic!("{}: fresh re-delivery must verify: {e:?}", delivery.name));
    }

    // (5) The replay is parse-and-verify only: the fixtures carry no URL —
    // nothing in them names an endpoint to dial (the scheme is assembled so
    // this file's own source stays needle-free).
    for delivery in &fixtures {
        assert!(
            !delivery.body.contains(concat!("htt", "p://"))
                && !delivery.body.contains(concat!("htt", "ps://")),
            "fixture {} carries a URL — the no-network replay claim needs a re-pin",
            delivery.name
        );
    }
}

// ---------------------------------------------------------------------------
// Task 566 — the webhook-1 decision table (machine half).
// ---------------------------------------------------------------------------

/// One decision row: the task, its decision cell, this tree's answer, and
/// the pinning tests (which must exist in this file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

fn decision_table() -> Vec<DecisionRow> {
    let row = |task: u16, decision: &str, answer: &str, pinned_by: &[&str]| DecisionRow {
        task,
        decision: decision.to_string(),
        answer: answer.to_string(),
        pinned_by: pinned_by.iter().map(|t| t.to_string()).collect(),
    };
    vec![
        row(
            561,
            "webhook registration with secret rotation",
            "registration is adapter-and-secret registration (the plugin entry, the name-keyed registry, the config loader, with_signing_secret); rotation rides the same surfaces: an in-place re-attach and a fresh re-load both cut over hard — the pre-rotation secret is rejected Auth from that instant, the registry rejects stacking and cannot replace, and the signing secret is deliberately NOT a required env of the entry",
            &["task561_webhook_registration_rotates_the_signing_secret_by_hard_cutover"],
        ),
        row(
            562,
            "webhook delivery retries with backoff",
            "the retry schedule is the real RetryPolicy default curve (1 s base, doubling, 60 s cap, 5 attempts); the delivery loop is caller-side (the crate ships no retry executor), exhausted deliveries land in the real bounded DeadLetter with their last error as the reason, retries keep the delivery's idempotency_key stable, and the rate-limit metadata family Backoff::Exponential matches the curve's shape",
            &["task562_delivery_retries_follow_the_real_backoff_curve_and_dead_letter"],
        ),
        row(
            563,
            "webhook signature verification enforced",
            "every acceptance runs through the real verifier: a missing secret, an unparseable timestamp, a stale timestamp and a signature mismatch all map to the Auth class with the reason named, the raw HMAC primitive rejects malformed hex as false (a boolean, not a panic), the size caps gate both directions at 1 MiB, and the only other inbound path is receive's named webhook blocker — nothing unverified gets in",
            &["task563_signature_verification_is_enforced_on_every_webhook_path"],
        ),
        row(
            564,
            "replay attacks rejected",
            "the two-sided window (verify_webhook_timestamp, now taken as a parameter) rejects stale and future timestamps with the boundary exactly at tolerance counted fresh; the adapter layer rejects stale signed deliveries as Auth; the adapter's window is one-sided (finding, correction 3), so a receiver must compose BOTH layers; captured deliveries replayed verbatim are rejected and redeliveries are dedupable via idempotency_key",
            &["task564_replay_attacks_are_rejected_by_both_layers"],
        ),
        row(
            565,
            "webhook-1 fixtures replay without network",
            "three recorded deliveries on disk replay through the real verifier paths twice with identical decision vectors; the recorded signatures were pinned from two independent implementations (openssl and python3) and re-derived at runtime by the sha2-backed double validated against published vectors; the recorded timestamps are replays by now and are rejected by both layers",
            &["task565_webhook1_fixtures_replay_without_network"],
        ),
        row(
            566,
            "snapshot the webhook-1 decision table",
            "this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams",
            &["task566_webhook1_decision_table_published_and_pinned"],
        ),
        row(
            567,
            "no webhook test touches the live network",
            "the two webhook test files (hardening_webhooks.rs and this file) carry no complete vendor URL, no URL-literal host in code, and no dial/udp/spawn/HTTP-client primitive; the scanner is proven with runtime-assembled positive controls and clean negative controls",
            &["task567_no_webhook_test_dials_the_live_network"],
        ),
        row(
            568,
            "no-mock audit for webhook-1 code",
            "src/security.rs and src/slack.rs (code only, comments stripped, test gates cut) carry no deferred-work or scripted-replacement markers; the security.rs public function surface is frozen at its twelve names; the constant-time compare must stay wired into the verifier",
            &["task568_no_mock_audit_for_webhook1_code"],
        ),
        row(
            569,
            "secret scan for webhook-1 fixtures",
            "the fixtures directory (walked recursively) and this file are credential-free and key-shape-clean; the scanner is proven live with runtime-assembled positive controls and marked-synthetic negative controls; no environment reads",
            &["task569_secret_scan_for_webhook1_fixtures"],
        ),
        row(
            570,
            "limits and residual risks",
            "documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test",
            &["task570_webhook1_limits_and_residual_risks_hold"],
        ),
    ]
}

#[test]
fn task566_webhook1_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = this_source();

    // Shape: ten rows, ids exactly 561..=570, in order, every cell filled.
    assert_eq!(table.len(), 10, "webhook-1 covers exactly tasks 561-570");
    let ids: Vec<u16> = table.iter().map(|r| r.task).collect();
    let expected: Vec<u16> = (561..=570).collect();
    assert_eq!(ids, expected, "the table must cover 561-570 in order");
    for r in &table {
        assert!(!r.decision.is_empty(), "row {}: empty decision", r.task);
        assert!(!r.answer.is_empty(), "row {}: empty answer", r.task);
        assert!(!r.pinned_by.is_empty(), "row {}: no pinning test", r.task);
        for test in &r.pinned_by {
            assert!(
                test.starts_with(&format!("task{}_", r.task)),
                "row {}: pinned test {test} does not name its task",
                r.task
            );
            assert!(
                this.contains(&format!("fn {test}()")),
                "row {}: pinned test {test} is missing from this file",
                r.task
            );
        }
    }

    // The module docs carry the same table (everything before the first
    // `use`): the section header and one row per task, with the decision
    // cell matching the machine half.
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE WEBHOOK-1 DECISION TABLE (task 566)"),
        "the module docs must carry the decision table"
    );
    for r in &table {
        assert!(
            docs.contains(&format!("| {} | {} |", r.task, r.decision)),
            "the docs table is missing or drifting on the row for task {}",
            r.task
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // Reality pins, row by row:
    //
    // - the 561/563 rows: the verifier and its 300 s window are real;
    let slack_src = fs::read_to_string(crate_dir().join("src").join("slack.rs"))
        .expect("slack.rs is part of the audited tree");
    assert!(
        slack_src.contains("pub fn verify_signature"),
        "the 563 row rotted: the adapter lost its verifier"
    );
    assert!(
        slack_src.contains(concat!("SIGNATURE_MAX_AGE_", "SECS: i64 = 300")),
        "the documented 5-minute window moved in slack.rs"
    );
    //
    // - the 564 row: the two-sided window is real;
    // - the 562 row: the schedule and the dead letter are real;
    let security_src = fs::read_to_string(crate_dir().join("src").join("security.rs"))
        .expect("security.rs is part of the audited tree");
    assert!(
        security_src.contains("pub fn verify_webhook_timestamp"),
        "the 564 row rotted: the two-sided window moved"
    );
    assert!(security_src.contains("pub struct RetryPolicy"));
    assert!(security_src.contains("pub struct DeadLetter"));
    //
    // - the 565 row: the three recorded fixtures are on disk;
    let mut fixture_files = Vec::new();
    files_under(&wave6_fixtures_dir(), &mut fixture_files);
    let mut fixture_names: Vec<String> = fixture_files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    fixture_names.sort();
    assert_eq!(
        fixture_names,
        vec![
            FIXTURE_EVENT_CALLBACK.to_string(),
            FIXTURE_TAMPERED.to_string(),
            FIXTURE_URL_VERIFICATION.to_string(),
        ],
        "the 565 row rotted: the recorded fixture set moved"
    );
}

// ---------------------------------------------------------------------------
// Task 567 — no webhook test touches the live network: the two webhook test
// files carry no complete vendor URL, no URL-literal host in code, and no
// dial/udp/spawn/HTTP-client primitive. Needles are concat-built so this
// file's own source cannot match them (it carries only the split halves).
// ---------------------------------------------------------------------------

/// The host of every http(s) URL literal in `code` (the wave-2 task-387
/// extractor's contract).
fn url_hosts(code: &str) -> Vec<String> {
    let stop = |c: char| {
        matches!(
            c,
            '/' | ':' | '"' | '\'' | '\\' | ' ' | '\t' | ')' | ']' | ','
        )
    };
    let mut hosts = Vec::new();
    for scheme in ["http://", "https://"] {
        let mut from = 0;
        while let Some(rel) = code[from..].find(scheme) {
            let idx = from + rel + scheme.len();
            let host: String = code[idx..].chars().take_while(|c| !stop(*c)).collect();
            if !host.is_empty() {
                hosts.push(host);
            }
            from = idx;
        }
    }
    hosts
}

#[test]
fn task567_no_webhook_test_dials_the_live_network() {
    // The webhook test files: the V33 sibling suite and this file, pinned
    // into the live tests-dir inventory so the scan cannot pass vacuously.
    let inventory: Vec<String> = rs_files_under(&crate_dir().join("tests"))
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for required in ["hardening_webhooks.rs", "wave6_webhooks.rs"] {
        assert!(
            inventory.iter().any(|n| n == required),
            "scan guard: {required} must be in the tests-dir inventory"
        );
    }
    let sibling_path = crate_dir().join("tests").join("hardening_webhooks.rs");
    let sibling = fs::read_to_string(&sibling_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", sibling_path.display()));
    let this = this_source();
    let files = [
        ("hardening_webhooks.rs", sibling),
        ("wave6_webhooks.rs", this.clone()),
    ];

    // The canonical vendor hosts, assembled so this file's own source never
    // carries one complete.
    let scheme = concat!("htt", "ps://");
    let tg_host = concat!("api.telegram.or", "g");
    let dc_host = concat!("discord.co", "m");
    let sl_host = concat!("slack.co", "m");
    let sl_hook_prefix = concat!("hooks.slack.co", "m");
    let mx_host = concat!("matrix.or", "g");

    for (name, raw) in &files {
        // No complete vendor BASE URL anywhere — not even in comments — in
        // either webhook test file.
        for host in [tg_host, dc_host, sl_host, mx_host] {
            let base = format!("{scheme}{host}");
            assert!(
                !raw.contains(&base),
                "{name} references the live base URL {base:?} — no webhook test may \
                 name a live vendor endpoint"
            );
        }
        assert!(
            !raw.contains(concat!("ws", "s://")),
            "{name} contains a websocket URL — the gateway blocker must stay named, \
             not dialed"
        );

        // No URL-literal host at all in CODE: the webhook tests dial
        // nothing, not even loopback (verification is pure compute).
        let code = strip_line_comments(raw).to_lowercase();
        let hosts = url_hosts(&code);
        assert!(
            hosts.is_empty(),
            "no-live-network audit (task 567): {name} carries URL literals with \
             hosts {hosts:?} — the webhook tests dial nothing"
        );

        // No host name in code at all (the V33 file's hooks-slack scanner
        // needles are the one sanctioned occurrence family).
        for host in [tg_host, dc_host, mx_host] {
            assert!(
                !code.contains(host),
                "no-live-network audit (task 567): {name} carries the live host \
                 {host:?} in code"
            );
        }
        let n_slack = code.matches(sl_host).count();
        let n_hooked = code.matches(sl_hook_prefix).count();
        assert_eq!(
            n_slack, n_hooked,
            "{name}: every occurrence of the slack host in code must sit inside the \
             hooks-slack webhook-needle family (found {n_slack} vs {n_hooked})"
        );

        // No direct dial, no UDP, no process spawn, no HTTP client anywhere
        // in the two webhook test files.
        for needle in [
            concat!("tcpstr", "eam::connect"),
            concat!("udp", "socket"),
            concat!("comm", "and::new"),
            concat!("std::", "net"),
            concat!("reqwest", "::"),
        ] {
            assert!(
                !code.contains(needle),
                "no-live-network audit (task 567): {name} contains {needle:?}"
            );
        }
    }

    // The scanner is live: a runtime-assembled URL is detected (positive
    // control) while the v0 base-string prose stays clean (negative
    // control); the assembled needle never appears in this source.
    let planted_host = format!("{scheme}{}", "dial-me.example");
    assert_eq!(
        url_hosts(&planted_host),
        vec!["dial-me.example".to_string()],
        "positive control: the host extractor must flag an assembled URL"
    );
    assert!(
        url_hosts("the v0 base string v0:1700000100:{body} is not a URL").is_empty(),
        "negative control: base-string prose must stay clean"
    );

    // Self-discipline proof: this file carries only the SPLIT halves — no
    // complete vendor host literal anywhere in its own source.
    for host in [tg_host, dc_host, sl_host, mx_host, sl_hook_prefix] {
        assert!(
            !this.contains(host),
            "this file must carry only split-literal host needles, never a joined one"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 568 — no-mock audit for webhook-1 code: the two webhook-carrying
// sources, comments stripped, test gates cut, markers and the public
// surface frozen. Needles are concat-built.
// ---------------------------------------------------------------------------

#[test]
fn task568_no_mock_audit_for_webhook1_code() {
    let webhook1_sources = [
        crate_dir().join("src").join("security.rs"),
        crate_dir().join("src").join("slack.rs"),
    ];

    // (1) The marker audit: no deferred-work or scripted-replacement marker
    // in the webhook-1 code (comment lines are dropped first, so prose
    // about the rule is not evidence). A marker is allowed only on a line
    // carrying the audit's allow marker; today none exists.
    let markers = [
        concat!("mo", "ck"),
        concat!("stand", "-in"),
        concat!("stand", "in"),
        concat!("stu", "b"),
        concat!("du", "mmy"),
        concat!("to", "do!"),
        concat!("unimple", "mented!"),
        concat!("fix", "me"),
        concat!("ha", "ck"),
    ];
    let skip = concat!("no-mo", "ck: allow");
    for path in &webhook1_sources {
        let code = production_half(path);
        for (n, line) in code.lines().enumerate() {
            let lower = line.to_ascii_lowercase();
            for marker in markers {
                if lower.contains(marker) {
                    assert!(
                        line.contains(skip),
                        "no-mock audit (task 568): {}:{} contains {marker:?} — every \
                         webhook path that exists must be a real path: {}",
                        path.display(),
                        n + 1,
                        line.trim()
                    );
                }
            }
        }
    }

    // (2) The public-surface freeze: `security.rs` ships exactly these
    // twelve `pub fn` names — the day the surface grows (a builder, a
    // rotation API, a receiver entry point), this pin fails on purpose and
    // the wave's limit rows must be revisited.
    let security_code = production_half(&webhook1_sources[0]);
    let mut pub_fns: Vec<String> = Vec::new();
    for (idx, _) in security_code.match_indices("pub fn ") {
        let rest = &security_code[idx + "pub fn ".len()..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        pub_fns.push(name);
    }
    pub_fns.sort();
    assert_eq!(
        pub_fns,
        vec![
            "check_message_size",
            "delay_for",
            "dropped_count",
            "idempotency_key",
            "is_empty",
            "len",
            "max_attempts",
            "new",
            "push",
            "take_all",
            "verify_hmac_sha256",
            "verify_webhook_timestamp",
        ],
        "the security module's public function surface moved — re-pin tasks \
         561-564 and 570 against it"
    );
    assert!(
        !security_code.contains(concat!("pub fn w", "ith_")),
        "RetryPolicy is tuning-free (correction 4): no builder on the security surface"
    );

    // (3) The task-88 contract: the constant-time compare exists in
    // security.rs and is what the verifier actually calls — a swap to a
    // plain equality fails this pin and forces the review.
    assert!(
        security_code.contains("pub(crate) fn constant_time_eq"),
        "the constant-time compare must stay in security.rs"
    );
    let slack_code = production_half(&webhook1_sources[1]);
    assert!(
        slack_code.contains("constant_time_eq("),
        "the adapter's verifier must keep calling the constant-time compare"
    );
    assert!(
        slack_code.contains("pub fn with_signing_secret"),
        "the rotation surface (task 561) must stay on the adapter"
    );

    // (4) The private parse seam (correction 7) stays where it is: named in
    // slack.rs, unreachable from integration tests by visibility.
    assert!(
        slack_code.contains("fn parse_event") && !slack_code.contains("pub fn parse_event"),
        "parse_event must stay crate-private until the receiver lands"
    );
}

// ---------------------------------------------------------------------------
// Task 569 — secret scan for webhook-1 fixtures: the fixtures directory
// walked recursively (this wave's recorded deliveries plus the crate's
// committed wire fixtures), the scanner proven live, this file clean.
// ---------------------------------------------------------------------------

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so prose mentions never match) followed by
/// at least `min_len` token characters.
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
/// marker (assembled, never a literal here) followed by a token-shaped run.
fn contains_header_credential(text: &str) -> bool {
    let lower = text.to_lowercase();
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

/// The credential needles the webhook-1 scan looks for, each assembled so
/// this file's own source never contains one complete.
const SECRET_NEEDLES: &[(&str, usize)] = &[
    (concat!("s", "k-"), 16),   // OpenAI-style keys
    (concat!("xo", "xa-"), 16), // Slack token families
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16), // workspace app tokens
    (concat!("gh", "p_"), 16),  // GitHub PATs
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // GitLab PATs
    (concat!("sh", "pat_"), 16), // Shopify PATs
    (concat!("A", "KIA"), 16),   // AWS access-key ids
    (concat!("A", "SIA"), 16),
    (concat!("hooks.slack.", "com/services/"), 8), // incoming-webhook URLs
];

/// The fixture keys that would mark a fixture credential-shaped (assembled
/// so this file's source never carries one complete).
const CREDENTIAL_KEY_NEEDLES: &[&str] = &[
    concat!("to", "ken"),
    concat!("sec", "ret"),
    concat!("pass", "word"),
    concat!("au", "th"),
    concat!("api_", "key"),
    concat!("cr", "ed"),
];

fn scan_hits(text: &str) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let mut hit = contains_header_credential(line);
        for (prefix, min_len) in SECRET_NEEDLES {
            hit = hit || contains_prefixed_secret(line, prefix, *min_len);
        }
        if hit && !line.contains(concat!("secret-sc", "an: allow")) {
            hits.push((idx + 1, line.trim().to_string()));
        }
    }
    hits
}

fn walk_json_keys(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, inner) in map {
                out.push(key.to_lowercase());
                walk_json_keys(inner, out);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| walk_json_keys(item, out)),
        _ => {}
    }
}

#[test]
fn task569_secret_scan_for_webhook1_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously: every
    // planted shape is flagged at runtime (the planted lines themselves sit
    // in this source behind assembled needles and the allow marker).
    let planted_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6a7b8"); // secret-scan: allow (planted synthetic)
    let planted_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"); // secret-scan: allow (planted synthetic)
    let planted_aws = format!("{}{}", concat!("A", "KIA"), "3EXAMPLE7EXAMPLE"); // secret-scan: allow (planted synthetic)
    let planted_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_hits(&planted_key).is_empty(),
        "positive control: an OpenAI-shaped key must be flagged"
    );
    assert!(
        !scan_hits(&planted_slack).is_empty(),
        "positive control: a Slack-family token must be flagged"
    );
    assert!(
        !scan_hits(&planted_aws).is_empty(),
        "positive control: an AWS-shaped key id must be flagged"
    );
    assert!(
        !scan_hits(&planted_header).is_empty(),
        "positive control: a header credential must be flagged"
    );

    // (2) Negative controls: prose and the synthetic fixture secrets (bare
    // hex digests with no provider prefix) stay clean.
    assert!(
        scan_hits("the v0 base string v0:1700000100:{body} is not a credential").is_empty(),
        "negative control: base-string prose must stay clean"
    );
    assert!(
        scan_hits(FIXTURE_SECRET).is_empty() && scan_hits(ROTATED_SECRET).is_empty(),
        "the synthetic fixture secrets carry no provider prefix by construction"
    );

    // (3) The fixtures directory, walked recursively: the wave-six recorded
    // deliveries AND the crate's committed wire fixtures — every file must
    // be real JSON (the rollup's task-347 rule for this directory), carry
    // no credential-shaped value, and no credential-shaped key.
    let mut fixture_files = Vec::new();
    files_under(&fixtures_dir(), &mut fixture_files);
    assert!(
        fixture_files.len() >= 6,
        "scan guard: expected the committed wire fixtures plus the wave-six \
         recorded deliveries (found {})",
        fixture_files.len()
    );
    assert!(
        fixture_files
            .iter()
            .any(|p| p.file_name().unwrap().to_string_lossy() == FIXTURE_EVENT_CALLBACK),
        "scan guard: the wave-six fixtures must be covered"
    );
    for path in &fixture_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        let hits = scan_hits(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 569): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
        // The batch-6 fixture convention puts a human-readable commands
        // markdown beside the JSON corpus: only `.json` files are parsed,
        // and every file is still scanner-clean above.
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("secret scan: {} must be real JSON: {e}", path.display()));
        let mut keys = Vec::new();
        walk_json_keys(&value, &mut keys);
        for key in &keys {
            for forbidden in CREDENTIAL_KEY_NEEDLES {
                assert!(
                    !key.contains(forbidden),
                    "secret scan (task 569): {} carries credential-shaped key {key:?} \
                     — fixtures must hold synthetic fields only",
                    path.display()
                );
            }
        }
    }

    // (4) This file itself: no unmarked credential-shaped literal and no
    // environment reads (the rollup's task-347 cross-file env pin).
    let this = this_source();
    assert!(
        scan_hits(&this).is_empty(),
        "this test file must not embed an unmarked credential-shaped literal (task 569)"
    );
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: the rollup's task-347 pin counts them"
    );
}

// ---------------------------------------------------------------------------
// Task 570 — webhook-1 limits + residual risks (documented in this file's
// module docs; the test keeps the claims from rotting).
// ---------------------------------------------------------------------------

#[test]
fn task570_webhook1_limits_and_residual_risks_hold() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 570)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 570)"),
        "docs must carry the residual-risks section"
    );

    // Documented limits are the pinned ones (each anchor names a decision
    // an active test above really pins).
    for anchor in [
        "Registration is adapter-and-secret registration (task 561)",
        "Rotation is a hard cutover (task 561)",
        "The retry schedule is the real `RetryPolicy` default curve (task 562)",
        "Every acceptance runs through the real verifier (task 563)",
        "The two-sided window takes `now` as a parameter (task 564)",
        "Replay is disk-only (task 565)",
        "The webhook test files dial nothing (task 567)",
        "The audit is code-only (task 568)",
        "The scan is line-oriented (task 569)",
    ] {
        assert!(docs.contains(anchor), "limits text missing: {anchor}");
    }

    // Documented residual risks are the pinned ones too.
    for anchor in [
        "The adapter's replay window is one-sided",
        "A rotation drops every in-flight delivery",
        "The delivery loop is caller-side (task 562)",
        "`verify_signature` reads the real clock",
        "The nonce store is test-side",
        "The scans are line-oriented and marker-spared",
        "The decision table is a snapshot (task 566)",
    ] {
        assert!(docs.contains(anchor), "risk text missing: {anchor}");
    }

    // The documented schedule is the crate's real default curve.
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(2), Duration::from_secs(4));
    assert_eq!(policy.delay_for(6), Duration::from_secs(60));

    // The documented caps are the crate's real caps.
    assert_eq!(MAX_INBOUND_MESSAGE_BYTES, 1_048_576);
    assert_eq!(MAX_OUTBOUND_MESSAGE_BYTES, 1_048_576);

    // The documented two-sided window: boundary fresh, stale and future
    // rejected (deterministic — `now` is a parameter).
    let base = 1_700_000_000u64;
    let fixed_now = UNIX_EPOCH + Duration::from_secs(base);
    assert!(verify_webhook_timestamp(base - 300, tolerance(), fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base + 300, tolerance(), fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base - 301, tolerance(), fixed_now).is_err());
    assert!(verify_webhook_timestamp(base + 301, tolerance(), fixed_now).is_err());

    // The documented idempotency-key width.
    assert_eq!(
        idempotency_key("slack", "c1", u64::MAX),
        "slack:c1:ffffffffffffffff"
    );

    // The documented one-sided adapter finding, re-checked live on the real
    // clock with tick-safe margins.
    let adapter = SlackAdapter::new("SyNtH-tOk").with_signing_secret(FIXTURE_SECRET);
    let body = fixture_named(&load_recorded_fixtures(), "event_callback_recorded")
        .body
        .clone();
    let inside_ts = (now_secs() - 200).to_string();
    adapter
        .verify_signature(
            &inside_ts,
            &body,
            &slack_v0_signature(FIXTURE_SECRET, &inside_ts, &body),
        )
        .expect("the documented window still accepts a 200 s-old delivery");
    let outside_ts = (now_secs() - 400).to_string();
    assert!(adapter
        .verify_signature(
            &outside_ts,
            &body,
            &slack_v0_signature(FIXTURE_SECRET, &outside_ts, &body),
        )
        .is_err());
    let future_ts = (now_secs() + 3600).to_string();
    adapter
        .verify_signature(
            &future_ts,
            &body,
            &slack_v0_signature(FIXTURE_SECRET, &future_ts, &body),
        )
        .expect("the one-sided window finding still holds (future passes)");
}
