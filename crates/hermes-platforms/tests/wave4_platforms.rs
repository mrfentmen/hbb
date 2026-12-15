//! Platform hardening 4 — `hermes-platforms` (vibe.md V47, tasks 471–480),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave3_platforms.rs` (V42, tasks 421–430),
//! `tests/wave2_adapters.rs` (V37, tasks 371–380),
//! `tests/wave2_messaging.rs` (V38, tasks 381–390),
//! `tests/hardening_adapter_batch2.rs` (V26, tasks 261–270),
//! `tests/hardening_webhooks.rs` (V33, tasks 331–340) and
//! `tests/rollup_v34.rs` (V34, tasks 341–350); same house rules: the code
//! under test is never replaced by a test double — the only doubles in this
//! file are the scripted loopback listener and the scripted second adapter
//! (task 471's cohabitation double), both defined here and reachable only
//! through the real [`PlatformAdapter`] trait — and genuinely-missing
//! infrastructure is pinned as a documented `#[ignore]` gap naming exactly
//! what must be built, never invented green. No packet leaves the machine:
//! wire probes run against the unroutable loopback host or a 127.0.0.1-only
//! scripted listener. Every scan needle is assembled with `concat!` so
//! cross-file audits and the xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter` (exactly seven members: name /
//!   send / edit / delete / receive / upload_media / download_media), the
//!   five `PlatformError` variants, `AdapterRegistry` (name-keyed, keys
//!   derived from `adapter.name()`; duplicates rejected as `InvalidInput`;
//!   unknown names `NotFound("adapter: <name>")`), `Credentials` +
//!   `load_credentials`.
//! - `src/telegram.rs` — the polling adapter: blocking Bot-API client,
//!   `with_base_url` test seam, `upload_media` = the documented offline
//!   handle, no getUpdates offset (unconfirmed updates re-deliver).
//! - `src/discord.rs` — REST v10 client; `receive` and `upload_media` are
//!   named Transport blockers (the gateway-ws and multipart decisions).
//! - `src/matrix.rs` — Client-Server r0 client; `login` plus a blocking
//!   /sync long-poll receive (see SPEC CORRECTIONS 1), bearer-token auth.
//! - `src/slack.rs` — Web API client; `receive` and `upload_media` are
//!   named Transport blockers (Events API webhook endpoint / upload flow);
//!   `verify_signature` is real.
//! - `src/security.rs` and `src/metrics.rs` — LANDED since wave 3's gap
//!   ledger (`RetryPolicy`, `DeadLetter`, `idempotency_key`,
//!   `verify_hmac_sha256`, `verify_webhook_timestamp`,
//!   `check_message_size`; `DeliveryMetrics`): covered by the task-478
//!   source walk and its sentinels, not re-tested here.
//! - `src/platforms/*.rs` — 22 entry-only parity rows (`PLATFORM_NAME` +
//!   `register`); four of those names (telegram, discord, matrix, slack)
//!   now also have real adapter bodies at the crate root.
//! - `Cargo.toml` — deps: serde, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (the fs channel is the only cross-crate
//!   access).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into stand-in tests — a test that cannot compile is not written)
//!
//! 1. `src/matrix.rs`'s module header still calls `receive` a "named
//!    transport blocker"; the impl performs a REAL blocking /sync long-poll
//!    (login, bearer token, timeline parsing). Code is truth: task 473
//!    pins matrix's per-room ordering live over the loopback.
//! 2. The brief's "backup adapter (a second registration)" cannot be a
//!    second registration of the SAME adapter name: the registry derives
//!    its keys from `adapter.name()`, so a same-name backup is rejected as
//!    a duplicate (task 39). The backup is a second ADAPTER under its own
//!    name — pinned in task 472.
//! 3. `Credentials` carries no expiry metadata; expiry is observable only
//!    as the wire's `Auth` refusal. The task-474 refresh is therefore the
//!    token swap (a new adapter instance from a reloaded table), driven by
//!    the Auth class only — caller-side by design, not a missing build.
//! 4. No workspace crate depends on `hermes-platforms` yet (zero
//!    `Cargo.toml` edges; the two cross-crate references are test-side
//!    source audits). The registry and this file's caller-side patterns
//!    are the only callers — recorded under task 477 and the residual
//!    risks.
//!
//! ## THE PLATFORM-4 DECISION TABLE (task 476)
//!
//! Published here and pinned row-by-row by
//! `task476_platform4_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 471 | a second adapter behind the same trait | one name-keyed registry holds the real telegram adapter and a scripted test-file adapter; both reachable by name, both execute through the same dyn handle; duplicate names still rejected |
//! | 472 | adapter failover, typed | caller-side and keyed on the error class: try the primary, on Transport try the backup registration; every other class (Auth, RateLimited, NotFound, InvalidInput) surfaces unchanged; when the backup also fails, its typed error surfaces; the trait gains no failover member |
//! | 473 | message ordering per conversation | the adapter preserves wire order and never regroups; per-conversation order rides the platform's sequence (telegram message_id; matrix per-room timeline); the caller recovers each conversation with a (chat, seq) sort; discord and slack inbound are named blockers (the gap test) |
//! | 474 | expired credentials refresh once | expiry manifests only as the wire's Auth refusal (Credentials carry no expiry metadata); the refresh is the token swap — a NEW adapter instance from a reloaded table (private token field, no setter); exactly one refresh per expiry, Auth-driven; Transport and RateLimited consume none |
//! | 475 | adapter-4 fixtures replay | the crate's committed fixtures replay through the REAL receive parse path over the 127.0.0.1 loopback; normalized output pinned field by field; zero packets leave the machine |
//! | 476 | this table | published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams |
//! | 477 | support claims | four real adapters (telegram, discord, matrix, slack) wired and failing closed through one registry; 18 entry-only platforms refuse at the registry; no invented credential source (an empty config yields None for all 22); the impl census is pinned |
//! | 478 | the no-stand-in audit | every crate source (comments stripped) is free of stand-in markers; the security and metrics modules stay wired (the former wave-3 gaps stay landed) |
//! | 479 | the fixture secret scan | the crate's fixtures and this file are credential-free; the scanner is proven with runtime-assembled positive controls and prose negative controls; no environment reads |
//! | 480 | limits and residual risks | documented below and re-checked against the real APIs by the pinning test |
//!
//! ## GAP LEDGER (task 473)
//!
//! Task 473 — per-conversation ordering through the two blocked inbound
//! paths cannot be exercised: discord's gateway websocket (needs a ws
//! dependency; a workspace-policy decision named in discord.rs) and slack's
//! Events API receiver (needs a public webhook endpoint; named in
//! slack.rs). The gap test below is `#[ignore]`d with the exact unblock
//! conditions; the telegram poll path and the matrix sync path are pinned
//! live today.
//!
//! ## Limits (task 480)
//!
//! - Four real adapters (telegram, discord, matrix, slack) carry the
//!   crate's capability claims; the other 18 platforms are entry-only rows
//!   and refuse at the registry.
//! - Failover is caller-side (task 472): the contract gains no failover
//!   member, and the decision keys on the Transport class only.
//! - The credential refresh is the token swap (task 474): caller-owned and
//!   Auth-driven; the crate ships no refresh facility and no expiry
//!   metadata.
//! - Ordering recovery is caller-side (task 473): the contract carries no
//!   sequence field, so a caller that skips the (chat, seq) keying sees
//!   interleaving.
//! - The loopback transport is plain HTTP/1.1: no TLS, no multipart, no
//!   webhooks, no proxies; nothing egresses the machine.
//! - This file reads no environment variables (task 347 pins the
//!   cross-file env-read count at the documented guard reads in the
//!   earlier files).
//! - The crate's dev-deps are empty: no test-only crates are reachable,
//!   and cross-crate pins stay fs-channel source audits.
//! - These tests are written and statically reviewed here; running them is
//!   deferred — agent execution disabled (RULES §0.1), owned by CI
//!   (RULES §4).
//!
//! ## Residual risks (task 480)
//!
//! - Telegram re-delivers unconfirmed updates (no getUpdates offset):
//!   duplicates DO arrive on re-poll, and a caller that skips the wave-3
//!   dedup double-processes.
//! - Matrix receive, upload_media and download_media
//!   double-prefix their wire paths (`url()` already prepends the r0 root and the three call
//!   sites repeat it): a real homeserver answers M_NOT_FOUND. The parse
//!   and ordering logic is pinned over the loopback, which answers
//!   regardless of path; the fix is a source change, out of scope for a
//!   test-only wave (the wave-two 5xx precedent).
//! - Matrix cross-room order is unspecific: receive walks a HashMap of
//!   joined rooms, so only per-room order is pinned; a caller needing a
//!   global order keys on (room, event id) itself.
//! - The scripted double is in-memory only: tasks 471 and 472 prove
//!   dispatch and the caller-side pattern, not a second platform
//!   transport.
//! - The decision table is a snapshot: a row rots the moment the named
//!   surface changes; the sentinels in tasks 476 and 478 catch that.
//! - The task-473 gap test stays `#[ignore]`d, so CI stays green while the
//!   discord and slack inbound paths are unbuilt; the blocker sentinels
//!   are the tripwires.
//!
//! Task map: Task 471 — the second adapter shares the registry with
//! telegram and both execute through the dyn handle (two tests).
//! Task 472 — the typed failover pattern: Transport fails over, every
//! other class surfaces unchanged, the backup's error surfaces when it
//! also fails, and the trait gains no failover member (three tests).
//! Task 473 — interleaved conversations stay ordered per chat on the
//! telegram poll path, matrix sync preserves per-room timeline order, and
//! the two blocked inbound paths are the documented gap (three tests, one
//! ignored). Task 474 — the token swap refreshes exactly once per expiry,
//! with the wire tokens and the Auth cleanliness pinned, and no refresh on
//! Transport (two tests). Task 475 — the crate's fixtures replay through
//! the real parse path over the loopback (one test). Task 476 — the
//! decision table, published and pinned (one test). Task 477 — the
//! support-claims audit, updated to the four-adapter reality (one test).
//! Task 478 — the no-stand-in audit over the platform-4 sources (one
//! test). Task 479 — the secret scan for the platform-4 fixtures (one
//! test). Task 480 — limits and residual risks, documented and pinned
//! (one test).

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, InboundMessage, MediaId, MediaKind, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{PlatformRegistration, PluginCtx, RecordingCtx};
use serde::{Deserialize, Serialize};
use serde_json::json;

// ---------------------------------------------------------------------------
// Shared constants
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally, and
/// the real adapters map that to [`PlatformError::Transport`]. Used wherever
/// a test must prove a request was constructed and attempted without any
/// real network traffic.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-479 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "471000000:SyNtH-w4-test-only";

/// A one-shot telegram retry policy: ONE wire request per `send` call.
/// The shipped adapter retries only `RateLimited` internally under the
/// default `telegram::RetryPolicy` (2 attempts, 5s cap); the failover and
/// classification tests here need the raw per-attempt errors, so the
/// scripted-429 primary pins the one-shot policy explicitly.
fn one_shot() -> hermes_platforms::telegram::RetryPolicy {
    hermes_platforms::telegram::RetryPolicy {
        max_attempts: 1,
        max_delay_secs: 0,
    }
}

/// Task 471's second adapter name (the scripted cohabitation double) and
/// task 472's backup registration name. Both are registry keys derived from
/// `adapter.name()` — two registrations of the SAME name are impossible
/// (SPEC CORRECTIONS 2).
const SECOND_NAME: &str = "wave4-second";
const BACKUP_NAME: &str = "wave4-backup";

/// Task 473's two conversation ids (the fixture chats the polls interleave).
const CHAT_A: &str = "-1000000042";
const CHAT_B: &str = "-1000000043";

/// The needle the impl-census audit counts (kept as a const so the audit's
/// needle is written exactly once).
const IMPL_NEEDLE: &str = "impl PlatformAdapter for";

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-479 secret scan.
// ---------------------------------------------------------------------------

/// A successful `sendMessage` / `editMessageText` envelope for task 471's
/// dyn-dispatch probe: message ids 4711 and 4712 in the numeric chat.
const TG_SEND_OK: &str = r#"{"ok":true,"result":{"message_id":4711,"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000000,"text":"dyn probe"}}"#;
const TG_EDIT_OK: &str = r#"{"ok":true,"result":{"message_id":4712,"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000001,"text":"edited"}}"#;
const TG_DELETE_OK: &str = r#"{"ok":true,"result":true}"#;

/// Task 472's typed refusals: an expired-token 401 (maps to Auth) and a 429
/// with `retry_after: 0` (maps to RateLimited; 0 keeps the test fast).
const UNAUTHORIZED_BODY: &str = r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#;
const RATE_LIMITED_0S_BODY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":0}}"#;

/// Task 473's two getUpdates polls: two conversations (chats -1000000042 and
/// -1000000043) interleaved on the wire, each in ascending platform
/// sequence, and a second poll continuing both conversations.
const ORDER_POLL_1: &str = r#"{"ok":true,"result":[
    {"update_id":4731,"message":{"message_id":101,"from":{"id":473},"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000000,"text":"a-one"}},
    {"update_id":4732,"message":{"message_id":201,"from":{"id":473},"chat":{"id":-1000000043,"type":"supergroup"},"date":1700000001,"text":"b-one"}},
    {"update_id":4733,"message":{"message_id":102,"from":{"id":473},"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000002,"text":"a-two"}},
    {"update_id":4734,"message":{"message_id":202,"from":{"id":473},"chat":{"id":-1000000043,"type":"supergroup"},"date":1700000003,"text":"b-two"}},
    {"update_id":4735,"message":{"message_id":103,"from":{"id":473},"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000004,"text":"a-three"}},
    {"update_id":4736,"message":{"message_id":203,"from":{"id":473},"chat":{"id":-1000000043,"type":"supergroup"},"date":1700000005,"text":"b-three"}}]}"#;
const ORDER_POLL_2: &str = r#"{"ok":true,"result":[
    {"update_id":4737,"message":{"message_id":104,"from":{"id":473},"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000006,"text":"a-four"}},
    {"update_id":4738,"message":{"message_id":204,"from":{"id":473},"chat":{"id":-1000000043,"type":"supergroup"},"date":1700000007,"text":"b-four"}}]}"#;

/// Task 474's successful deliveries after each token swap: message ids 4741
/// and 4742.
const TG_REFRESH_1: &str = r#"{"ok":true,"result":{"message_id":4741,"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000010,"text":"first delivery"}}"#;
const TG_REFRESH_2: &str = r#"{"ok":true,"result":{"message_id":4742,"chat":{"id":-1000000042,"type":"supergroup"},"date":1700000011,"text":"second delivery"}}"#;

/// Task 474's credential rotation: the expired token and the two rotated-in
/// replacements (independent literals; the marker comments spare these lines
/// in the task-479 scan).
const TOKEN_EXPIRED_A: &str = "100000042:rot-474-token-a"; // synthetic test fixture, not a credential
const TOKEN_ROTATED_B: &str = "100000042:rot-474-token-b"; // synthetic test fixture, not a credential
const TOKEN_ROTATED_C: &str = "100000042:rot-474-token-c"; // synthetic test fixture, not a credential

/// Task 473's matrix seam: a login response and a two-room /sync body whose
/// timelines carry each conversation's events, with a redaction event that
/// must not map to an inbound message.
const MATRIX_LOGIN_BODY: &str =
    r#"{"user_id":"@wave4:example.org","access_token":"syt_wave4_473"}"#; // synthetic test fixture, not a credential
const MATRIX_SYNC_BODY: &str = r#"{"rooms":{"join":{
    "!a:example.org":{"timeline":{"events":[
        {"type":"m.room.message","event_id":"$a1:example.org","sender":"@ada:example.org","origin_server_ts":1700000000,"content":{"msgtype":"m.text","body":"a-first"}},
        {"type":"m.room.message","event_id":"$a2:example.org","sender":"@ada:example.org","origin_server_ts":1700000001,"content":{"msgtype":"m.text","body":"a-second"}},
        {"type":"m.room.message","event_id":"$a3:example.org","sender":"@ada:example.org","origin_server_ts":1700000002,"content":{"msgtype":"m.text","body":"a-third"}}]}},
    "!b:example.org":{"timeline":{"events":[
        {"type":"m.room.redaction","event_id":"$redact:example.org","sender":"@bob:example.org","origin_server_ts":1700000003,"redacts":"$gone:example.org","content":{}},
        {"type":"m.room.message","event_id":"$b1:example.org","sender":"@bob:example.org","origin_server_ts":1700000004,"content":{"msgtype":"m.text","body":"b-first"}},
        {"type":"m.room.message","event_id":"$b2:example.org","sender":"@bob:example.org","origin_server_ts":1700000005,"content":{"msgtype":"m.text","body":"b-second"}}]}}}}}"#;

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// All `.rs` files directly under `src/` and `src/platforms/` (31 files in
/// this tree: 8 root, including lib.rs, security.rs and metrics.rs, plus
/// mod.rs and the 22 platform entries).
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

/// Strip `//` line comments so the audits audit CODE, not prose. A `//`
/// preceded by `:` keeps scanning (the `https://` inside string literals);
/// the first other `//` cuts the rest of the line. Documented limitations:
/// a literal `//` inside a string would hide code after it on the same
/// line, and block comments are not stripped — a needle inside a future
/// block comment fails the audit loudly, the safe direction.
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

/// The crate's committed fixture files (sorted for determinism).
fn fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir().join("tests").join("fixtures");
    let mut files = Vec::new();
    let entries = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("fixtures: readable entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// Exhaustive classifier over `PlatformError` — NO wildcard arm, so adding
/// or removing a variant breaks this file's compilation. The tags are the
/// error classes the failover and refresh decisions key on (tasks 472, 474).
fn classify(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "auth",
        PlatformError::RateLimited { .. } => "rate_limited",
        PlatformError::NotFound(_) => "not_found",
        PlatformError::InvalidInput(_) => "invalid_input",
        PlatformError::Transport(_) => "transport",
    }
}

/// Assert one adapter operation failed with exactly the expected typed
/// class (task 477's fail-closed table).
fn expect_class<T: std::fmt::Debug>(result: Result<T, PlatformError>, class: &str, what: &str) {
    let err = result.expect_err(&format!("{what}: expected the {class} refusal, got Ok"));
    assert_eq!(classify(&err), class, "{what}: got {err:?}");
}

/// The task-473 gap sentinel: the two blocked inbound paths must still
/// refuse with their named blockers. The day either string disappears (the
/// path landed), the gap test must be un-ignored and re-pinned.
fn the_inbound_blockers_are_still_in_place() {
    let discord = fs::read_to_string(crate_dir().join("src").join("discord.rs"))
        .expect("discord.rs is part of the audited tree");
    assert!(
        discord.contains("gateway websocket"),
        "discord's named gateway blocker moved — the task-473 gap test must be re-pinned"
    );
    let slack = fs::read_to_string(crate_dir().join("src").join("slack.rs"))
        .expect("slack.rs is part of the audited tree");
    assert!(
        slack.contains("webhook endpoint"),
        "slack's named webhook blocker moved — the task-473 gap test must be re-pinned"
    );
}

// ---------------------------------------------------------------------------
// Task 479 helpers — the credential scanner (needles assembled with
// `concat!` so the pattern list can never match this file's own source)
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so `SyNtH`-style markers match too.
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "dummy", "canary", "never-log"];

fn line_is_marked_synthetic(line: &str) -> bool {
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-471" never matches the s/k needle)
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

/// True if `text` contains a header-scheme credential: the scheme marker
/// (assembled, never a literal) followed by a token-shaped (>= 16
/// non-whitespace) run.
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

/// True if `text` contains a Bot-API-shaped token: a digit run of 8+ before
/// a colon and an `AA`-prefixed 30+ character run after it (the wire shape
/// of a Telegram bot token; both halves assembled).
fn looks_like_bot_token(text: &str) -> bool {
    let aa = concat!("A", "A");
    for window in text.split(':').collect::<Vec<_>>().windows(2) {
        let head = window[0];
        let tail = window[1];
        if head.len() >= 8 && head.bytes().all(|b| b.is_ascii_digit()) {
            let trimmed = tail.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
            if trimmed.starts_with(aa)
                && trimmed
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .count()
                    >= 30
            {
                return true;
            }
        }
    }
    false
}

/// The credential patterns the scan looks for. Every needle is assembled
/// with `concat!` so the needle list never matches this file's own source
/// (the cross-file audit rule).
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
    (concat!("hooks.slack.com/ser", "vices/"), 8), // incoming-webhook URLs
    (concat!("-----", "BEGIN "), 4),               // PEM private-key blocks
];

/// Line-wise scan with the marker convention: marked-synthetic lines are
/// spared; everything else must be credential-free. Returns (line no,
/// reason) per hit.
fn scan_text(text: &str) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if line_is_marked_synthetic(line) {
            continue;
        }
        if contains_header_credential(line) {
            hits.push((idx + 1, "header-scheme credential".to_string()));
            continue;
        }
        if looks_like_bot_token(line) {
            hits.push((idx + 1, "Bot-API-shaped token".to_string()));
            continue;
        }
        for (prefix, min_len) in SECRET_NEEDLES {
            if contains_prefixed_secret(line, prefix, *min_len) {
                hits.push((
                    idx + 1,
                    format!("credential-shaped value (needle {prefix:?})"),
                ));
            }
        }
    }
    hits
}

// ---------------------------------------------------------------------------
// The scripted loopback listener (the code under test is the REAL adapter;
// the listener only replays recorded wire bodies). Binds 127.0.0.1:0 —
// host-local, ephemeral, nothing egresses. NO proxy guard: task 347 pins
// the environment-read count across the platform test files, so this file
// reads nothing from the environment; a proxied environment fails the
// probes LOUDLY at the hit-count assertions (the honest failure mode),
// never silently.
// ---------------------------------------------------------------------------

/// One scripted response: HTTP status, reason phrase, body.
struct ScriptedResponse {
    status: u16,
    reason: &'static str,
    body: String,
}

impl ScriptedResponse {
    /// A 200 OK JSON body.
    fn ok(body: &'static str) -> Self {
        Self {
            status: 200,
            reason: "OK",
            body: body.to_string(),
        }
    }
}

fn loopback_server(
    script: Vec<ScriptedResponse>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<ScriptedResponse>>> = Arc::new(Mutex::new(script.into()));
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let hits_thread = hits.clone();
    let script_thread = script.clone();
    let log_thread = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(_) => break,
            };
            hits_thread.fetch_add(1, Ordering::SeqCst);
            let response = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or_else(|| ScriptedResponse {
                    status: 500,
                    reason: "Exhausted",
                    body: r#"{"ok":false,"description":"wave4 script exhausted"}"#.to_string(),
                });
            let request = drain_request_line(&mut stream);
            log_thread.lock().expect("log lock").push(request);
            let head = format!(
                "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                response.status,
                response.reason,
                response.body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(response.body.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

/// Read the request head plus exactly `Content-Length` body bytes, and
/// return the request line — enough to prove WHICH method was called and
/// WHICH credentials authenticated it.
fn drain_request_line(stream: &mut TcpStream) -> String {
    let mut data: Vec<u8> = Vec::with_capacity(1024);
    let mut buf = [0u8; 2048];
    let head_end = loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break data.len(),
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if data.len() > 64 * 1024 {
            break data.len();
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let content_length: usize = head
        .to_ascii_lowercase()
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let mut body_read = data.len().saturating_sub(head_end);
    while body_read < content_length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                body_read += n;
            }
        }
    }
    String::from_utf8_lossy(&data)
        .lines()
        .next()
        .unwrap_or("")
        .to_string()
}

// ---------------------------------------------------------------------------
// Task 471's test double — the scripted second adapter. A REAL implementor
// of the seven-member trait (in-memory state, no wire), defined here in the
// test file and reachable only through the same registry gate as the real
// adapters. Nothing in `src/` knows it exists.
// ---------------------------------------------------------------------------

struct ScriptedAdapter {
    label: &'static str,
    calls: Arc<Mutex<Vec<String>>>,
    inbound: Mutex<VecDeque<InboundMessage>>,
    sent: AtomicU64,
    send_refusal: Option<&'static str>,
}

impl ScriptedAdapter {
    /// A scripted adapter that succeeds on every member.
    fn scripted(label: &'static str) -> Self {
        Self {
            label,
            calls: Arc::new(Mutex::new(Vec::new())),
            inbound: Mutex::new(VecDeque::new()),
            sent: AtomicU64::new(0),
            send_refusal: None,
        }
    }

    /// A handle on this adapter's call log that stays valid after the
    /// adapter has been moved into a registry (the log is shared).
    fn calls_handle(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.calls)
    }

    /// A scripted adapter whose send refuses with a typed error (task 472's
    /// backup-also-fails case).
    fn refusing(label: &'static str, reason: &'static str) -> Self {
        Self {
            send_refusal: Some(reason),
            ..Self::scripted(label)
        }
    }

    /// The recorded call log, oldest first.
    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("call log lock").clone()
    }

    /// Script one inbound message for the next `receive` (FIFO).
    fn queue_inbound(&self, message: InboundMessage) {
        self.inbound
            .lock()
            .expect("inbound lock")
            .push_back(message);
    }
}

impl PlatformAdapter for ScriptedAdapter {
    fn name(&self) -> &str {
        self.label
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        self.calls
            .lock()
            .expect("call log lock")
            .push(format!("send:{}", msg.text));
        if let Some(reason) = self.send_refusal {
            return Err(PlatformError::NotFound(reason.to_string()));
        }
        let ordinal = self.sent.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(MessageRef {
            platform: self.label.to_string(),
            chat: msg.chat.clone(),
            message_id: format!("wave4-{ordinal}"),
        })
    }

    fn edit(
        &self,
        target: &MessageRef,
        _msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("edit".to_string());
        let ordinal = self.sent.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(MessageRef {
            platform: self.label.to_string(),
            chat: target.chat.clone(),
            message_id: format!("wave4-e{ordinal}"),
        })
    }

    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError> {
        self.calls
            .lock()
            .expect("call log lock")
            .push(format!("delete:{}", target.message_id));
        Ok(())
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("receive".to_string());
        let mut queue = self.inbound.lock().expect("inbound lock");
        Ok(queue.drain(..).collect())
    }

    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("upload_media".to_string());
        Ok(MediaId(media.filename.clone()))
    }

    fn download_media(&self, _id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("download_media".to_string());
        Ok(vec![4, 7, 1])
    }
}

// ---------------------------------------------------------------------------
// Task 472 helpers — the caller-side failover pattern. The contract gains no
// failover member (pinned in the tests): the caller owns the decision, and
// the decision is TYPED — only the Transport class fails over.
// ---------------------------------------------------------------------------

/// Try the primary adapter; on the Transport class ONLY, retry through the
/// backup. Every other typed class (Auth, RateLimited, NotFound,
/// InvalidInput) surfaces unchanged.
fn deliver_with_failover(
    primary: &dyn PlatformAdapter,
    backup: &dyn PlatformAdapter,
    msg: &OutboundMessage,
) -> Result<MessageRef, PlatformError> {
    match primary.send(msg) {
        Err(PlatformError::Transport(_)) => backup.send(msg),
        other => other,
    }
}

/// The same pattern through the registry: both parties are named
/// registrations in ONE registry (a lookup failure is NotFound, which is
/// not a delivery Transport, so it surfaces too).
fn deliver_from_registry(
    registry: &AdapterRegistry,
    primary: &str,
    backup: &str,
    msg: &OutboundMessage,
) -> Result<MessageRef, PlatformError> {
    match registry.get(primary).and_then(|adapter| adapter.send(msg)) {
        Err(PlatformError::Transport(_)) => registry.get(backup).and_then(|a| a.send(msg)),
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Task 474 helper — the token-swap refresh session (caller-side). The
// adapter instance is kept between sends; an Auth refusal (the only
// observable form of expiry) triggers EXACTLY ONE refresh: the rotated
// config table is loaded through the REAL `load_credentials`, and the
// refresh itself is a NEW adapter instance (the token field is private,
// there is no setter — replacement by reconstruction, the V26 task-263
// decision). The refresh count is the session's observable.
// ---------------------------------------------------------------------------

struct SwapSession {
    /// The live config table; a rotation rewrites the token in place, the
    /// way a config reload would.
    config: serde_json::Value,
    base_url: String,
    rotations: &'static [&'static str],
    rotated: usize,
    refreshes: u32,
    adapter: Option<TelegramAdapter>,
    last_auth_message: Option<String>,
}

impl SwapSession {
    fn new(base_url: &str, initial: &str, rotations: &'static [&'static str]) -> Self {
        Self {
            config: json!({"platforms": {"telegram": {"token": initial}}}),
            base_url: base_url.to_string(),
            rotations,
            rotated: 0,
            refreshes: 0,
            adapter: None,
            last_auth_message: None,
        }
    }

    /// Build the adapter instance from the CURRENT table through the real
    /// loader.
    fn build_adapter(&self) -> Result<TelegramAdapter, PlatformError> {
        let creds = load_credentials(&self.config, platforms::telegram::PLATFORM_NAME)?
            .expect("the session's platform row is configured");
        Ok(TelegramAdapter::with_base_url(
            creds.token,
            self.base_url.as_str(),
        ))
    }

    /// Consume the next rotation: rewrite the table, count ONE refresh, and
    /// swap in a NEW adapter instance.
    fn rotate(&mut self) {
        let fresh = self
            .rotations
            .get(self.rotated)
            .copied()
            .expect("the scripted rotation table is exhausted — extend the fixtures");
        self.config["platforms"]["telegram"]["token"] = json!(fresh);
        self.rotated += 1;
        self.refreshes += 1;
        self.adapter = Some(self.build_adapter().expect("the rotated table loads"));
    }

    /// Send with the token-swap refresh: on Auth (expired credentials),
    /// rotate exactly once and retry with the new instance. Any other class
    /// surfaces unchanged and consumes no refresh.
    fn send(&mut self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        if self.adapter.is_none() {
            self.adapter = Some(self.build_adapter()?);
        }
        let outcome = {
            let adapter = self.adapter.as_ref().expect("the current instance");
            adapter.send(msg)
        };
        match outcome {
            Err(err @ PlatformError::Auth(_)) => {
                self.last_auth_message = Some(err.to_string());
                self.rotate();
                let fresh = self.adapter.as_ref().expect("the swapped-in instance");
                fresh.send(msg)
            }
            other => other,
        }
    }
}

// ---------------------------------------------------------------------------
// Task 477 helpers — the 22 platform entries (each pair taken from the SAME
// module so the pairing cannot drift; compile-pinned) and message builders.
// ---------------------------------------------------------------------------

type EntryFn = fn(&dyn PluginCtx);

const ALL_ENTRIES: &[(&str, EntryFn)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        platforms::telegram::register,
    ),
    (platforms::a2a::PLATFORM_NAME, platforms::a2a::register),
    (platforms::buzz::PLATFORM_NAME, platforms::buzz::register),
    (
        platforms::dingtalk::PLATFORM_NAME,
        platforms::dingtalk::register,
    ),
    (
        platforms::discord::PLATFORM_NAME,
        platforms::discord::register,
    ),
    (platforms::email::PLATFORM_NAME, platforms::email::register),
    (
        platforms::feishu::PLATFORM_NAME,
        platforms::feishu::register,
    ),
    (
        platforms::google_chat::PLATFORM_NAME,
        platforms::google_chat::register,
    ),
    (
        platforms::homeassistant::PLATFORM_NAME,
        platforms::homeassistant::register,
    ),
    (platforms::irc::PLATFORM_NAME, platforms::irc::register),
    (platforms::line::PLATFORM_NAME, platforms::line::register),
    (
        platforms::matrix::PLATFORM_NAME,
        platforms::matrix::register,
    ),
    (
        platforms::mattermost::PLATFORM_NAME,
        platforms::mattermost::register,
    ),
    (platforms::ntfy::PLATFORM_NAME, platforms::ntfy::register),
    (
        platforms::photon::PLATFORM_NAME,
        platforms::photon::register,
    ),
    (platforms::raft::PLATFORM_NAME, platforms::raft::register),
    (
        platforms::simplex::PLATFORM_NAME,
        platforms::simplex::register,
    ),
    (platforms::slack::PLATFORM_NAME, platforms::slack::register),
    (platforms::sms::PLATFORM_NAME, platforms::sms::register),
    (platforms::teams::PLATFORM_NAME, platforms::teams::register),
    (platforms::wecom::PLATFORM_NAME, platforms::wecom::register),
    (
        platforms::whatsapp::PLATFORM_NAME,
        platforms::whatsapp::register,
    ),
];

/// The four names that now have real adapter bodies at the crate root.
const REAL_ADAPTER_NAMES: [&str; 4] = ["telegram", "discord", "matrix", "slack"];

/// Run one platform entry against a fresh recording ctx and return its
/// single registration.
fn registered(entry: EntryFn) -> PlatformRegistration {
    let ctx = RecordingCtx::default();
    entry(&ctx);
    let regs = ctx.registrations.lock().expect("registrations lock");
    assert_eq!(regs.len(), 1, "an entry must register exactly once");
    regs[0].clone()
}

/// A minimal text-only outbound message.
fn plain_to(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// A telegram-shaped target pointing at a real-shaped (numeric) chat.
fn tg_target(message_id: &str) -> MessageRef {
    MessageRef {
        platform: platforms::telegram::PLATFORM_NAME.into(),
        chat: "-1000000042".into(),
        message_id: message_id.into(),
    }
}

// ---------------------------------------------------------------------------
// Task 476 — the platform-4 decision table (machine-readable half)
// ---------------------------------------------------------------------------

/// One row of the decision table: the task, the decision it settles, the
/// answer THIS tree gives, and the tests that pin the row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

/// The machine-readable half of the docs table (task 476). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 471,
            decision: "a second adapter behind the same trait".into(),
            answer: "one name-keyed registry holds the real telegram adapter and a scripted \
                     test-file adapter; both reachable by name, both execute through the same \
                     dyn handle; duplicate names still rejected"
                .into(),
            pinned_by: vec![
                "task471_second_adapter_shares_the_registry_with_telegram".into(),
                "task471_both_adapters_execute_through_the_dyn_handle".into(),
            ],
        },
        DecisionRow {
            task: 472,
            decision: "adapter failover, typed".into(),
            answer: "caller-side and keyed on the error class: try the primary, on Transport \
                     try the backup registration; every other class (Auth, RateLimited, \
                     NotFound, InvalidInput) surfaces unchanged; when the backup also fails, \
                     its typed error surfaces; the trait gains no failover member"
                .into(),
            pinned_by: vec![
                "task472_failover_typed_on_transport_to_the_backup_registration".into(),
                "task472_non_transport_failures_do_not_fail_over".into(),
                "task472_when_the_backup_also_fails_the_typed_error_surfaces".into(),
            ],
        },
        DecisionRow {
            task: 473,
            decision: "message ordering per conversation".into(),
            answer: "the adapter preserves wire order and never regroups; per-conversation \
                     order rides the platform's sequence (telegram message_id; matrix \
                     per-room timeline); the caller recovers each conversation with a \
                     (chat, seq) sort; discord and slack inbound are named blockers (the \
                     gap test)"
                .into(),
            pinned_by: vec![
                "task473_telegram_interleaved_conversations_stay_ordered_per_chat".into(),
                "task473_matrix_sync_preserves_per_room_timeline_order".into(),
                "task473_gap_conversation_ordering_through_discord_and_slack_is_unbuilt".into(),
            ],
        },
        DecisionRow {
            task: 474,
            decision: "expired credentials refresh once".into(),
            answer: "expiry manifests only as the wire's Auth refusal (Credentials carry no \
                     expiry metadata); the refresh is the token swap — a NEW adapter \
                     instance from a reloaded table (private token field, no setter); \
                     exactly one refresh per expiry, Auth-driven; Transport and \
                     RateLimited consume none"
                .into(),
            pinned_by: vec![
                "task474_expired_credentials_refresh_exactly_once_per_expiry".into(),
                "task474_no_refresh_storm_and_transport_consumes_none".into(),
            ],
        },
        DecisionRow {
            task: 475,
            decision: "adapter-4 fixtures replay".into(),
            answer: "the crate's committed fixtures replay through the REAL receive parse \
                     path over the 127.0.0.1 loopback; normalized output pinned field by \
                     field; zero packets leave the machine"
                .into(),
            pinned_by: vec![
                "task475_fixtures_replay_through_the_real_parse_path_without_network".into(),
            ],
        },
        DecisionRow {
            task: 476,
            decision: "the platform-4 decision table".into(),
            answer: "this table: published in the module docs, mirrored in this \
                     machine-readable half, serde-pinned, and re-checked against the real \
                     seams"
                .into(),
            pinned_by: vec!["task476_platform4_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 477,
            decision: "support claims".into(),
            answer: "four real adapters (telegram, discord, matrix, slack) wired and failing \
                     closed through one registry; 18 entry-only platforms refuse at the \
                     registry; no invented credential source (an empty config yields None \
                     for all 22); the impl census is pinned"
                .into(),
            pinned_by: vec!["task477_no_adapter_claims_support_without_a_real_caller".into()],
        },
        DecisionRow {
            task: 478,
            decision: "the no-stand-in audit".into(),
            answer: "every crate source (comments stripped) is free of stand-in markers; the \
                     security and metrics modules stay wired (the former wave-3 gaps stay \
                     landed)"
                .into(),
            pinned_by: vec!["task478_no_standin_audit_for_platform4_sources".into()],
        },
        DecisionRow {
            task: 479,
            decision: "the fixture secret scan".into(),
            answer: "the crate's fixtures and this file are credential-free; the scanner is \
                     proven with runtime-assembled positive controls and prose negative \
                     controls; no environment reads"
                .into(),
            pinned_by: vec!["task479_secret_scan_for_platform4_fixtures".into()],
        },
        DecisionRow {
            task: 480,
            decision: "limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and \
                     re-checked against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task480_limits_and_residual_risks_documented_and_pinned".into()],
        },
    ]
}

// ---------------------------------------------------------------------------
// Task 471 — a second adapter behind the same trait.
// ---------------------------------------------------------------------------

/// Task 471 (cohabitation): ONE registry holds the real telegram adapter and
/// a scripted second adapter. Both are reachable by the names their
/// `name()` implementations report (the registry derives its keys there),
/// the registry's invariants hold unchanged with two tenants (duplicates
/// rejected, unknown names NotFound), and no capacity or single-adapter
/// assumption exists anywhere on the surface.
#[test]
fn task471_second_adapter_shares_the_registry_with_telegram() {
    let mut registry = AdapterRegistry::new();
    assert!(registry.is_empty(), "a fresh registry is empty");

    // The one real adapter, pointed at the unroutable loopback host: no
    // request is made during registration or lookup.
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    registry
        .register(Box::new(telegram))
        .expect("the real adapter registers");
    // The scripted second adapter, defined in this file only.
    let second = ScriptedAdapter::scripted(SECOND_NAME);
    registry
        .register(Box::new(second))
        .expect("the second adapter registers");
    assert_eq!(registry.len(), 2, "one registry, two adapters");

    // Both reachable by name — each answers with the name it registered.
    for name in [NAME, SECOND_NAME] {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("{name}: expected to be reachable, got {e:?}"));
        assert_eq!(adapter.name(), name, "the name chain must be intact");
    }

    // Registry invariants hold with two tenants: a duplicate name is
    // rejected (the key is derived from name(), so a same-name second
    // registration cannot silently overwrite — SPEC CORRECTIONS 2), and an
    // unknown name is NotFound.
    let duplicate = Box::new(TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE));
    assert!(matches!(
        registry.register(duplicate),
        Err(PlatformError::InvalidInput(msg)) if msg.contains("duplicate")
    ));
    assert!(matches!(
        registry.get("wave4-ghost"),
        Err(PlatformError::NotFound(msg)) if msg.contains("adapter")
    ));
}

/// Task 471 (execution): both adapters execute through the SAME dyn handle
/// the registry hands out. The telegram half drives the wire (send / edit /
/// delete over the loopback); the second-adapter half drives the full
/// remaining trait surface in memory (receive / upload_media /
/// download_media). Two concrete types, one trait-object mechanism.
#[test]
fn task471_both_adapters_execute_through_the_dyn_handle() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(TG_SEND_OK),
        ScriptedResponse::ok(TG_EDIT_OK),
        ScriptedResponse::ok(TG_DELETE_OK),
    ]);
    let mut registry = AdapterRegistry::new();
    let telegram_adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    registry
        .register(Box::new(telegram_adapter))
        .expect("the real adapter registers");
    let second = ScriptedAdapter::scripted(SECOND_NAME);
    second.queue_inbound(InboundMessage {
        platform: SECOND_NAME.into(),
        chat: "c1".into(),
        message_id: "w1".into(),
        from: "u1".into(),
        text: "scripted".into(),
        media: vec![],
        reply: None,
    });
    // The log handle stays valid after the move into the registry.
    let second_log = second.calls_handle();
    registry
        .register(Box::new(second))
        .expect("the second adapter registers");

    // The telegram half: three members through the dyn handle, all reaching
    // the wire as real HTTP requests.
    let telegram = registry.get(NAME).expect("telegram reachable");
    let sent = telegram
        .send(&plain_to("-1000000042", "dyn probe"))
        .expect("send through the dyn handle");
    assert_eq!(
        sent,
        MessageRef {
            platform: NAME.into(),
            chat: "-1000000042".into(),
            message_id: "4711".into(),
        }
    );
    let edited = telegram
        .edit(&tg_target("4711"), &plain_to("-1000000042", "edited"))
        .expect("edit through the dyn handle");
    assert_eq!(edited.message_id, "4712");
    telegram
        .delete(&tg_target("4711"))
        .expect("delete through the dyn handle");

    // The second-adapter half: the remaining members through the SAME
    // mechanism, against this file's scripted state.
    let second_handle = registry.get(SECOND_NAME).expect("second reachable");
    let sent = second_handle
        .send(&plain_to("c1", "dyn probe second"))
        .expect("send through the dyn handle");
    assert_eq!(
        sent,
        MessageRef {
            platform: SECOND_NAME.into(),
            chat: "c1".into(),
            message_id: "wave4-1".into(),
        }
    );
    let inbound = second_handle
        .receive(Duration::from_secs(0))
        .expect("receive through the dyn handle");
    assert_eq!(inbound.len(), 1, "the scripted inbound drains once");
    assert_eq!(inbound[0].message_id, "w1");
    let media = second_handle
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![4, 7, 1],
            filename: "wave4.bin".into(),
        })
        .expect("upload through the dyn handle");
    assert_eq!(media, MediaId("wave4.bin".into()));
    assert_eq!(
        second_handle
            .download_media(&MediaId("wave4.bin".into()))
            .expect("download through the dyn handle"),
        vec![4, 7, 1]
    );

    // The second adapter's shared log proves the calls landed on THAT
    // object; the hit count proves the telegram calls landed on the wire.
    let calls = second_log.lock().expect("call log lock").clone();
    for op in [
        "send:dyn probe second",
        "receive",
        "upload_media",
        "download_media",
    ] {
        assert!(
            calls.iter().any(|recorded| recorded == op),
            "the scripted adapter must have handled {op:?}, saw {calls:?}"
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "telegram's three dyn calls must all have reached the wire"
    );
    for request in log.lock().expect("log lock").iter() {
        assert!(
            request.contains("sendMessage")
                || request.contains("editMessageText")
                || request.contains("deleteMessage"),
            "expected a real Bot-API method call, saw {request:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 472 — adapter failover with a typed outcome.
// ---------------------------------------------------------------------------

/// Task 472: the failover pattern, pinned as CALLER-SIDE and TYPED. The
/// primary (the real telegram adapter against the unroutable host) fails
/// with the Transport class; the caller falls over to the backup — a second
/// registration in the same registry — and the receipt proves the backup
/// answered. The trait gains no failover member (the static pin at the
/// end): the pattern lives in this file's helpers.
#[test]
fn task472_failover_typed_on_transport_to_the_backup_registration() {
    let mut registry = AdapterRegistry::new();
    let primary = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    registry
        .register(Box::new(primary))
        .expect("the primary registers");
    let backup = ScriptedAdapter::scripted(BACKUP_NAME);
    registry
        .register(Box::new(backup))
        .expect("the backup registers");
    assert_eq!(registry.len(), 2, "one registry, primary plus backup");

    // The trigger is TYPED: the primary's failure is the Transport class.
    let msg = plain_to("-1000000042", "failover probe");
    let primary_error = registry
        .get(NAME)
        .expect("primary reachable")
        .send(&msg)
        .expect_err("the primary fails against the unroutable host");
    assert_eq!(
        classify(&primary_error),
        "transport",
        "the failover trigger is the Transport class, got {primary_error:?}"
    );

    // THE PATTERN (task 472): try the primary; on Transport, try the
    // backup registration.
    let receipt = deliver_from_registry(&registry, NAME, BACKUP_NAME, &msg)
        .expect("the caller falls over to the backup");
    assert_eq!(
        receipt.platform, BACKUP_NAME,
        "the receipt must come from the backup registration"
    );

    // The same pattern with direct handles (fresh instances, the registry
    // keeps its own); the backup's log proves the failover delivery landed
    // exactly once.
    let direct_primary = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    let direct_backup = ScriptedAdapter::scripted(BACKUP_NAME);
    let receipt = deliver_with_failover(&direct_primary, &direct_backup, &msg)
        .expect("the caller falls over to the backup");
    assert_eq!(receipt.platform, BACKUP_NAME);
    assert_eq!(
        direct_backup.calls(),
        vec!["send:failover probe".to_string()],
        "exactly one delivery attempt must land on the backup"
    );

    // The trait stays minimal: no failover member exists on the contract —
    // the pattern is caller-side by design (a new member forces the
    // decision-table row to be revisited).
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        "fn failover",
        "fn fallback",
        "fn switch_to",
        "fn with_backup",
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the adapter contract grew a {needle:?} member — the task-472 failover is \
             caller-side; revisit the decision table"
        );
    }
}

/// Task 472 (the typed half): ONLY the Transport class fails over. An Auth
/// refusal (the wire's 401) and a RateLimited refusal (the wire's 429) —
/// both produced by the REAL adapter's error mapping over the loopback —
/// surface unchanged; the backup is never attempted.
#[test]
fn task472_non_transport_failures_do_not_fail_over() {
    let (url, hits, _log) = loopback_server(vec![
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
        ScriptedResponse {
            status: 429,
            reason: "Too Many Requests",
            body: RATE_LIMITED_0S_BODY.to_string(),
        },
    ]);
    let primary =
        TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str()).with_retry_policy(one_shot());
    let backup = ScriptedAdapter::scripted(BACKUP_NAME);
    let msg = plain_to("-1000000042", "typed probe");

    // Auth: surfaces, no failover.
    let err = deliver_with_failover(&primary, &backup, &msg)
        .expect_err("the Auth failure must surface, not fail over");
    assert_eq!(classify(&err), "auth", "got {err:?}");
    assert!(
        backup.calls().is_empty(),
        "the Auth class must not reach the backup"
    );

    // RateLimited: surfaces, no failover.
    let err = deliver_with_failover(&primary, &backup, &msg)
        .expect_err("the RateLimited failure must surface, not fail over");
    assert_eq!(classify(&err), "rate_limited", "got {err:?}");
    assert!(
        backup.calls().is_empty(),
        "the RateLimited class must not reach the backup"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "both attempts must have hit the primary only"
    );
}

/// Task 472 (the last-error half): when the backup ALSO fails, its typed
/// error is what surfaces — the caller sees the class of the final attempt,
/// not the primary's Transport.
#[test]
fn task472_when_the_backup_also_fails_the_typed_error_surfaces() {
    let primary = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    let backup = ScriptedAdapter::refusing(BACKUP_NAME, "wave4 backup: scripted refusal");
    let msg = plain_to("-1000000042", "double-failure probe");

    let err = deliver_with_failover(&primary, &backup, &msg)
        .expect_err("both adapters fail; the caller sees the backup's error");
    assert_eq!(
        classify(&err),
        "not_found",
        "the BACKUP's typed error must surface (the primary's was transport), got {err:?}"
    );
    assert!(matches!(
        &err,
        PlatformError::NotFound(m) if m.contains("scripted refusal")
    ));
    assert_eq!(
        backup.calls(),
        vec!["send:double-failure probe".to_string()],
        "the backup must have been genuinely attempted"
    );
}

// ---------------------------------------------------------------------------
// Task 473 — message ordering per conversation.
// ---------------------------------------------------------------------------

/// Task 473 (telegram, the poll path): two conversations interleaved on the
/// wire. The adapter preserves wire order verbatim (it never regroups), so
/// the caller recovers each conversation with a (chat, seq) sort — and the
/// per-chat wire order is ALREADY ascending by the platform's sequence
/// (message_id), the invariant the recovery relies on. The contract carries
/// no sequence field of its own (pinned live below): the seq IS the
/// platform's message id.
#[test]
fn task473_telegram_interleaved_conversations_stay_ordered_per_chat() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(ORDER_POLL_1),
        ScriptedResponse::ok(ORDER_POLL_2),
    ]);
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());

    let first_poll = adapter.receive(Duration::from_secs(0)).expect("poll 1");
    let second_poll = adapter.receive(Duration::from_secs(0)).expect("poll 2");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "two real getUpdates polls must have happened"
    );
    for request in log.lock().expect("log lock").iter() {
        assert!(
            request.contains("getUpdates"),
            "expected a getUpdates poll, saw {request:?}"
        );
    }

    // (1) No adapter-side regrouping: the two conversations arrive
    // interleaved, verbatim from the wire.
    for (index, message) in first_poll.iter().enumerate() {
        let expected = if index % 2 == 0 { CHAT_A } else { CHAT_B };
        assert_eq!(
            message.chat, expected,
            "poll 1 position {index}: the conversations must arrive interleaved"
        );
    }
    assert_eq!(second_poll.len(), 2, "poll 2 continues both conversations");

    // (2) The contract carries no sequence field: per-conversation order
    // rides the platform's message id, and the caller's recovery keys on
    // (chat, seq).
    let probe = &first_poll[0];
    assert_eq!(probe.platform, NAME);
    let value = serde_json::to_value(probe).expect("InboundMessage serializes");
    for forbidden in ["sequence", "order", "ts", "time"] {
        assert!(
            !value
                .as_object()
                .expect("InboundMessage serializes to an object")
                .keys()
                .any(|key| key.contains(forbidden)),
            "the normalized contract must not carry a {forbidden:?} field; the seq is the \
             platform's message id"
        );
    }

    // (3) Per-chat wire order is ascending by the platform seq, in BOTH
    // polls (the invariant callers rely on).
    for poll in [&first_poll, &second_poll] {
        for chat in [CHAT_A, CHAT_B] {
            let seqs: Vec<u64> = poll
                .iter()
                .filter(|m| m.chat == chat)
                .map(|m| m.message_id.parse::<u64>().expect("numeric telegram id"))
                .collect();
            let mut sorted = seqs.clone();
            sorted.sort_unstable();
            assert_eq!(
                seqs, sorted,
                "chat {chat}: wire order must be ascending by the platform seq"
            );
        }
    }

    // (4) THE PATTERN (task 473): merge the polls and sort by (chat, seq) —
    // each conversation's messages stay ordered across interleaving AND
    // across polls.
    let mut merged: Vec<InboundMessage> = Vec::new();
    merged.extend(first_poll.iter().cloned());
    merged.extend(second_poll.iter().cloned());
    merged.sort_by_key(conversation_key);
    for (chat, expected) in [
        (CHAT_A, ["101", "102", "103", "104"]),
        (CHAT_B, ["201", "202", "203", "204"]),
    ] {
        let seqs: Vec<&str> = merged
            .iter()
            .filter(|m| m.chat == chat)
            .map(|m| m.message_id.as_str())
            .collect();
        assert_eq!(
            seqs, expected,
            "chat {chat}: the conversation must stay in platform order"
        );
    }

    // (5) The sort is load-bearing: from a scrambled arrival order, the
    // same (chat, seq) keying recovers the identical conversations.
    let mut scrambled = merged.clone();
    scrambled.reverse();
    scrambled.sort_by_key(conversation_key);
    assert_eq!(
        scrambled, merged,
        "the (chat, seq) sort must recover the conversations from any arrival order"
    );
}

/// The caller-side recovery key (task 473): the conversation id and the
/// platform's per-conversation sequence (the message id — the contract
/// carries no sequence field of its own).
fn conversation_key(message: &InboundMessage) -> (String, u64) {
    let seq = message
        .message_id
        .parse::<u64>()
        .expect("numeric telegram id");
    (message.chat.clone(), seq)
}

/// Task 473 (matrix, the sync path): one /sync response carrying two rooms'
/// timelines. The adapter preserves each room's timeline order verbatim and
/// maps only m.room.message events, so per-conversation (per-room) order is
/// the platform's linearized order. Cross-room order is unspecific
/// (receive walks a HashMap of joined rooms) — only per-room order is
/// pinned. Note (SPEC CORRECTIONS 1): the module header calls receive a
/// blocker; the code performs this real long-poll — code is truth.
#[test]
fn task473_matrix_sync_preserves_per_room_timeline_order() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(MATRIX_LOGIN_BODY),
        ScriptedResponse::ok(MATRIX_SYNC_BODY),
    ]);
    let mut matrix = MatrixAdapter::new(url.as_str());
    let token = matrix
        .login("@wave4:example.org", "wave4-473-password") // synthetic test fixture, not a credential
        .expect("login over the loopback");
    assert_eq!(
        token, "syt_wave4_473",
        "the login response's access token must be stored and returned"
    );

    let inbound = matrix.receive(Duration::from_secs(0)).expect("sync");
    assert_eq!(inbound.len(), 5, "five message events across two rooms");

    // Per-room timeline order preserved verbatim.
    for (room, expected) in [
        (
            "!a:example.org",
            vec!["$a1:example.org", "$a2:example.org", "$a3:example.org"],
        ),
        ("!b:example.org", vec!["$b1:example.org", "$b2:example.org"]),
    ] {
        let ids: Vec<&str> = inbound
            .iter()
            .filter(|m| m.chat == room)
            .map(|m| m.message_id.as_str())
            .collect();
        assert_eq!(
            ids, expected,
            "room {room}: the timeline order must be preserved"
        );
    }

    // The redaction event is not an inbound message.
    assert!(
        !inbound
            .iter()
            .any(|m| m.message_id == "$redact:example.org"),
        "only m.room.message events may map to inbound messages"
    );

    // The normalized fields ride the timeline event as documented.
    let a1 = inbound
        .iter()
        .find(|m| m.message_id == "$a1:example.org")
        .expect("room a's first event");
    assert_eq!(a1.platform, "matrix");
    assert_eq!(a1.chat, "!a:example.org");
    assert_eq!(a1.from, "@ada:example.org");
    assert_eq!(a1.text, "a-first");
    assert!(a1.media.is_empty());

    // The wire: a login POST, then the sync GET (the adapter's doubled-path
    // defect on this method is documented under task 480; the path-shape
    // assertions here stay at the method level for exactly that reason).
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(
        requests[0].contains("POST") && requests[0].contains("/login"),
        "expected the login POST, saw {:?}",
        requests[0]
    );
    assert!(
        requests[1].contains("GET") && requests[1].contains("/sync"),
        "expected the sync GET, saw {:?}",
        requests[1]
    );
}

/// Task 473 (the gap): per-conversation ordering through the two blocked
/// inbound paths cannot be exercised today. The telegram poll path and the
/// matrix sync path above are the only live inbound paths; the blocker
/// sentinel keeps this gap honest until they land.
#[test]
#[ignore = "GAP (task 473): per-conversation ordering through discord and slack inbound \
           cannot be exercised: discord's gateway websocket needs a ws dependency (a \
           workspace-policy decision named in discord.rs) and slack's Events API needs a \
           public webhook endpoint receiver (named in slack.rs). When either lands, \
           un-ignore and pin that path's per-conversation ordering the way the telegram \
           and matrix tests above do — wire order preserved, per-conversation order \
           ascending by the platform's sequence, recovered by a (chat, seq) sort"]
fn task473_gap_conversation_ordering_through_discord_and_slack_is_unbuilt() {
    // What must be BUILT (gap ledger): ONE of —
    //   (a) a discord gateway websocket client behind PlatformAdapter::
    //       receive (handshake, reconnect, dispatch payloads normalized);
    //   (b) a slack Events API receiver behind PlatformAdapter::receive
    //       (public webhook endpoint + the existing verify_signature seam).
    // The contract the built path must satisfy (derived from the pinned
    // telegram and matrix behavior, not invented):
    // - one conversation's messages arrive in the platform's order
    //   (discord: gateway sequence; slack: ts ordering);
    // - the contract still carries no sequence field, so the caller-side
    //   (chat, seq) recovery is the only mechanism;
    // - no regrouping or reordering inside the adapter.
    //
    // Real seams pinned meanwhile (these run today, un-ignored, in the 476
    // test): the two named blockers are still in place, and the live paths
    // (telegram poll, matrix sync) already pin the contract.
    the_inbound_blockers_are_still_in_place();
}

// ---------------------------------------------------------------------------
// Task 474 — expired credentials refresh once.
// ---------------------------------------------------------------------------

/// Task 474: the token-swap refresh, counted. Two expiries in one session:
/// the wire answers 401 (the only observable form of expiry), the caller
/// rotates the config table and swaps in a NEW adapter instance (the token
/// field is private, there is no setter), and the retry delivers. Exactly
/// ONE refresh per expiry: two expiries, two refreshes, four wire hits —
/// no storm. The wire log proves each phase authenticated with the right
/// token: the expired token first, the rotated one after the swap, and a
/// swapped-out token never again.
#[test]
fn task474_expired_credentials_refresh_exactly_once_per_expiry() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
        ScriptedResponse::ok(TG_REFRESH_1),
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
        ScriptedResponse::ok(TG_REFRESH_2),
    ]);
    let mut session = SwapSession::new(
        url.as_str(),
        TOKEN_EXPIRED_A,
        &[TOKEN_ROTATED_B, TOKEN_ROTATED_C],
    );

    // Expiry one: 401, one refresh, the retry delivers.
    let first = session
        .send(&plain_to("-1000000042", "first delivery"))
        .expect("delivered after the first refresh");
    assert_eq!(
        first,
        MessageRef {
            platform: NAME.into(),
            chat: "-1000000042".into(),
            message_id: "4741".into(),
        }
    );
    assert_eq!(session.refreshes, 1, "one expiry, exactly one refresh");

    // Expiry two: the KEPT instance (the swapped-in one) expires later;
    // one more refresh, one retry, delivered.
    let second = session
        .send(&plain_to("-1000000042", "second delivery"))
        .expect("delivered after the second refresh");
    assert_eq!(second.message_id, "4742");
    assert_eq!(
        session.refreshes, 2,
        "exactly one refresh per expiry: two expiries, two refreshes"
    );

    // No storm: two expired attempts plus two delivered retries — nothing
    // else touched the wire.
    assert_eq!(
        hits.load(Ordering::SeqCst),
        4,
        "two expired attempts + two retries; a refresh storm would add more"
    );

    // The wire log proves the token swap: each phase authenticated with the
    // credentials of its table generation, and a swapped-out token never
    // appears again after its expiry.
    let requests = log.lock().expect("log lock").clone();
    assert!(
        requests[0].contains(&format!("/bot{TOKEN_EXPIRED_A}/sendMessage")),
        "phase 1 must authenticate with the expired token, saw {:?}",
        requests[0]
    );
    assert!(
        requests[1].contains(&format!("/bot{TOKEN_ROTATED_B}/sendMessage"))
            && !requests[1].contains(TOKEN_EXPIRED_A),
        "the retried attempt must authenticate with the rotated token only, saw {:?}",
        requests[1]
    );
    assert!(
        requests[2].contains(&format!("/bot{TOKEN_ROTATED_B}/sendMessage")),
        "between expiries the KEPT instance must reuse the rotated token, saw {:?}",
        requests[2]
    );
    assert!(
        requests[3].contains(&format!("/bot{TOKEN_ROTATED_C}/sendMessage"))
            && !requests[3].contains(TOKEN_ROTATED_B),
        "the second swap must replace the token again, saw {:?}",
        requests[3]
    );

    // The surfaced-then-swapped Auth error stayed clean: the wire's
    // description only, neither token in the message.
    let auth = session
        .last_auth_message
        .expect("the second expiry was observed and swapped");
    assert!(
        auth.contains("Unauthorized"),
        "expected the wire's Auth description, got {auth:?}"
    );
    assert!(
        !auth.contains(TOKEN_EXPIRED_A)
            && !auth.contains(TOKEN_ROTATED_B)
            && !auth.contains(TOKEN_ROTATED_C),
        "the Auth path must not echo credentials: {auth:?}"
    );
}

/// Task 474 (the discipline half): the refresh keys on the Auth class
/// ONLY. (1) A persisting expiry — the retry's 401 too — still consumed
/// exactly one refresh (no loop, no storm: one expiry event, one swap).
/// (2) A Transport failure consumes none, and the surfaced error is the
/// scrubbed transport message (the token is redacted).
#[test]
fn task474_no_refresh_storm_and_transport_consumes_none() {
    // (1) One expiry event, one refresh — even when the retry fails too.
    let (url, hits, _log) = loopback_server(vec![
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
    ]);
    let mut session = SwapSession::new(url.as_str(), TOKEN_EXPIRED_A, &[TOKEN_ROTATED_B]);
    let err = session
        .send(&plain_to("-1000000042", "persisting expiry probe"))
        .expect_err("the retry fails with the persisting expiry");
    assert_eq!(classify(&err), "auth", "got {err:?}");
    assert_eq!(
        session.refreshes, 1,
        "one expiry event must consume exactly one refresh — never a storm"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2, "one attempt, one retry");

    // (2) Transport consumes no refresh.
    let mut offline = SwapSession::new(UNROUTABLE, TOKEN_EXPIRED_A, &[]);
    let err = offline
        .send(&plain_to("-1000000042", "transport probe"))
        .expect_err("the unroutable host fails the attempt");
    assert_eq!(classify(&err), "transport", "got {err:?}");
    assert_eq!(
        offline.refreshes, 0,
        "the refresh keys on the Auth class only; Transport must consume none"
    );
    match err {
        PlatformError::Transport(message) => {
            assert!(
                message.contains("[REDACTED]") && !message.contains(TOKEN_EXPIRED_A),
                "the transport message must be scrubbed, got {message:?}"
            );
        }
        other => panic!("expected Transport, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 475 — the fixtures replay without network.
// ---------------------------------------------------------------------------

/// Task 475: the crate's committed fixtures replay through the REAL parse
/// path — each fixture file is served verbatim as a getUpdates body by the
/// loopback listener, and the actual adapter's receive parses it through
/// the actual envelope and update code. Everything is host-local
/// (127.0.0.1); no packet leaves the machine. An unknown fixture in the
/// directory fails the replay loudly, so the table cannot silently rot.
#[test]
fn task475_fixtures_replay_through_the_real_parse_path_without_network() {
    let known = [
        "telegram_update_text_message.json",
        "telegram_update_photo_message.json",
        "telegram_update_reply_to_message.json",
    ];
    let paths = fixture_paths();
    assert_eq!(
        paths.len(),
        known.len(),
        "the fixture directory changed — extend this replay table (task 475)"
    );
    for name in known {
        assert!(
            paths.iter().any(|path| path.ends_with(name)),
            "the known fixture {name} is missing from tests/fixtures/"
        );
    }

    let mut script = Vec::new();
    for name in known {
        let path = crate_dir().join("tests").join("fixtures").join(name);
        let body = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("replay: cannot read {}: {e}", path.display()));
        // The committed fixtures hold a single raw update object; the real
        // `getUpdates` parse path expects the response envelope. Wrap at
        // serve time — the fixture bytes stay untouched on disk.
        let enveloped = format!(r#"{{"ok":true,"result":[{body}]}}"#);
        script.push(ScriptedResponse {
            status: 200,
            reason: "OK",
            body: enveloped,
        });
    }
    let (url, hits, log) = loopback_server(script);
    assert!(
        url.starts_with("http://127.0.0.1:"),
        "the replay is host-local: {url}"
    );
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());

    let mut receipts = Vec::new();
    for _ in 0..known.len() {
        let inbound = adapter.receive(Duration::from_secs(0));
        receipts.push(inbound.expect("replay poll"));
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        known.len(),
        "one poll per fixture"
    );
    for request in log.lock().expect("log lock").iter() {
        assert!(
            request.contains("getUpdates"),
            "expected a getUpdates poll, saw {request:?}"
        );
    }

    // Fixture 1 (text): the plain message normalizes field by field.
    let text = &receipts[0];
    assert_eq!(text.len(), 1, "the text fixture carries one update");
    let m = &text[0];
    assert_eq!(m.platform, "telegram");
    assert_eq!(m.chat, "42");
    assert_eq!(m.message_id, "101");
    assert_eq!(m.from, "42");
    assert_eq!(m.text, "ping");
    assert!(m.media.is_empty(), "a text message carries no media");
    assert!(
        m.reply.is_none(),
        "the text fixture carries no reply anchor"
    );

    // Fixture 2 (photo): the caption becomes the text, the LARGEST photo
    // variant becomes the media ref.
    let photo = &receipts[1];
    assert_eq!(photo.len(), 1, "the photo fixture carries one update");
    let m = &photo[0];
    assert_eq!(m.chat, "42");
    assert_eq!(m.message_id, "102");
    assert_eq!(m.text, "a caption");
    assert_eq!(m.media.len(), 1);
    assert_eq!(m.media[0].kind, MediaKind::Image);
    assert_eq!(m.media[0].id, "f-large");

    // Fixture 3 (reply): the reply anchor resolves to the parent message.
    let reply = &receipts[2];
    assert_eq!(reply.len(), 1, "the reply fixture carries one update");
    let m = &reply[0];
    assert_eq!(m.chat, "42");
    assert_eq!(m.message_id, "103");
    assert_eq!(m.text, "replying to ping");
    let anchor = m
        .reply
        .as_ref()
        .expect("the reply fixture carries the anchor");
    let parent = anchor.reply_to.as_ref().expect("reply_to");
    assert_eq!(parent.message_id, "101");
    assert_eq!(parent.chat, "42");
    assert_eq!(parent.platform, "telegram");
}

// ---------------------------------------------------------------------------
// Task 476 — the platform-4 decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 476: the decision table is a real snapshot — ten rows, ids 471–480
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams (the gap row via the
/// blocker sentinel).
#[test]
fn task476_platform4_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave4_platforms.rs");

    // Shape: ten rows, ids exactly 471..=480, in order.
    assert_eq!(table.len(), 10, "platform-4 covers exactly tasks 471-480");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (471..=480).collect();
    assert_eq!(ids, expected, "the table must cover 471-480 in order");

    // Every row: non-empty cells, and every named pinning test really exists
    // in this file (the docs table and the executable pin cannot drift).
    for row in &table {
        assert!(!row.decision.is_empty(), "row {}: empty decision", row.task);
        assert!(!row.answer.is_empty(), "row {}: empty answer", row.task);
        assert!(
            !row.pinned_by.is_empty(),
            "row {}: no pinning test named",
            row.task
        );
        for test in &row.pinned_by {
            assert!(
                test.starts_with(&format!("task{}_", row.task)),
                "row {}: pinned test {test} does not name its task",
                row.task
            );
            assert!(
                this.contains(&format!("fn {test}()")),
                "row {}: pinned test {test} is missing from this file",
                row.task
            );
        }
    }

    // The module docs carry the same table (everything before the first
    // `use`): the section header and one row per task.
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE PLATFORM-4 DECISION TABLE (task 476)"),
        "the module docs must carry the decision table"
    );
    for row in &table {
        assert!(
            docs.contains(&format!("| {} |", row.task)),
            "the docs table is missing the row for task {}",
            row.task
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // Reality pins, row by row:
    //
    // - the 471 rows: two adapters cohabit one registry;
    let mut registry = AdapterRegistry::new();
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    registry
        .register(Box::new(telegram))
        .expect("the real adapter registers");
    let second = ScriptedAdapter::scripted(SECOND_NAME);
    registry
        .register(Box::new(second))
        .expect("the second adapter registers");
    assert_eq!(registry.len(), 2, "the 471 row's cohabitation moved");
    //
    // - the 472 rows: the Transport class is the typed trigger and the
    //   contract still gains no failover member;
    assert_eq!(
        classify(&PlatformError::Transport("probe".into())),
        "transport"
    );
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(
        !adapter_src.contains("fn failover") && !adapter_src.contains("fn fallback"),
        "the 472 row's no-failover-member pin moved — revisit the table"
    );
    //
    // - the 473 rows: the live poll path's name chain, plus the gap row's
    //   blockers;
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    the_inbound_blockers_are_still_in_place();
    //
    // - the 474 row: a rotated table loads through the real loader (the
    //   refresh's input seam);
    let creds = load_credentials(
        &json!({"platforms": {"telegram": {"token": "SyNtH-476-rotated"}}}),
        "telegram",
    )
    .expect("the rotated table loads")
    .expect("the telegram row is present");
    assert_eq!(creds.token, "SyNtH-476-rotated");
    //
    // - the 475 row: the replay inputs exist;
    assert!(
        !fixture_paths().is_empty(),
        "the 475 row's replay inputs vanished"
    );
    //
    // - the 477 row: the entry-only refusal and the impl census.
    match AdapterRegistry::new().get(platforms::a2a::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => assert!(
            msg.contains("a2a") && msg.contains("adapter"),
            "the refusal must name the missing adapter, got {msg:?}"
        ),
        other => panic!("a2a must stay entry-only, got {:?}", other.err()),
    }
    let impl_files = collect_source_files()
        .into_iter()
        .filter(|path| {
            fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()))
                .contains(IMPL_NEEDLE)
        })
        .count();
    assert_eq!(
        impl_files, 5,
        "the 477 row's impl census moved: adapter.rs's cfg(test) double plus the four \
         real adapters"
    );
}

// ---------------------------------------------------------------------------
// Task 477 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Task 477: every support claim routes through a real path. (0) The entry
/// claims are the registration rows, each naming its OWN module's constant.
/// (1) The 18 entry-only platforms: the ONLY reachable path is the registry
/// gate, which refuses with the named blocker — no object exists that could
/// answer a method call. (2) The four real adapters are actually wired: all
/// four cohabit ONE registry, each reachable by name, and every networked
/// operation fails closed with the typed class (Transport against the
/// unroutable host; matrix's pre-wire Auth refusals; the named blockers) —
/// the single no-network Ok path is the DOCUMENTED offline upload handle.
/// (3) No invented credential source: an empty config yields None for all
/// 22 entries. (4) STATIC: the impl census is exactly the four real
/// adapters plus the cfg(test) audit double, with the production impls
/// above their files' test gates.
#[test]
fn task477_no_adapter_claims_support_without_a_real_caller() {
    // (0) The entry claims: each entry registers exactly once and names its
    // own constant — a claim cannot drift onto another platform's name.
    for &(name, entry) in ALL_ENTRIES {
        let reg = registered(entry);
        assert_eq!(
            reg.name, name,
            "{name}: the entry must register its own constant"
        );
    }

    // (1) The entry-only platforms: refused at the only reachable gate.
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue; // the four real adapters, proven wired in (2)
        }
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "{name}: the refusal must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "{name}: must stay blocked behind the registry refusal, got {:?}",
                other.err()
            ),
        }
    }

    // (2) The four real adapters cohabit one registry, reachable by name.
    let mut registry = AdapterRegistry::new();
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    registry
        .register(Box::new(adapter))
        .expect("telegram registers");
    // The loopback seam — `new` would default to the REAL discord.com and
    // this suite must never leave 127.0.0.1.
    let adapter = DiscordAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    registry
        .register(Box::new(adapter))
        .expect("discord registers");
    let adapter = MatrixAdapter::new(UNROUTABLE);
    registry
        .register(Box::new(adapter))
        .expect("matrix registers");
    // The loopback seam — same no-live-network rule.
    let adapter = SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    registry
        .register(Box::new(adapter))
        .expect("slack registers");
    assert_eq!(registry.len(), 4, "one registry, the four real adapters");
    for name in REAL_ADAPTER_NAMES {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("{name}: expected to be reachable, got {e:?}"));
        assert_eq!(adapter.name(), name, "the name chain must be intact");
    }

    // (2a) telegram — through its REGISTERED dyn handle: every networked
    // member fails closed with Transport; upload_media REFUSES standalone
    // uploads with the typed attach-to-send error (the Bot API has no
    // standalone method; media attached to send() is the real multipart
    // path).
    let telegram = registry.get(NAME).expect("telegram reachable");
    expect_class(
        telegram.send(&plain_to("-1000000042", "task 477 probe")),
        "transport",
        "telegram send",
    );
    expect_class(
        telegram.edit(&tg_target("42"), &plain_to("-1000000042", "edited")),
        "transport",
        "telegram edit",
    );
    expect_class(
        telegram.delete(&tg_target("42")),
        "transport",
        "telegram delete",
    );
    expect_class(
        telegram.receive(Duration::from_secs(0)),
        "transport",
        "telegram receive",
    );
    expect_class(
        telegram.download_media(&MediaId("task477-file".into())),
        "transport",
        "telegram download_media",
    );
    match telegram.upload_media(&MediaUpload {
        kind: MediaKind::Document,
        data: vec![4, 7, 7],
        filename: "task477-refusal.bin".into(),
    }) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("no standalone media upload")
                    && msg.contains("attach media to send()"),
                "the typed refusal names the missing method and the real path: {msg:?}"
            );
        }
        other => {
            panic!("upload_media must refuse standalone uploads with a typed error, got {other:?}")
        }
    }

    // (2b) discord — through its registered dyn handle: the wire members
    // fail with Transport against the unroutable host; receive and
    // upload_media are the NAMED blockers (Transport before the wire — no
    // invented inbound path).
    let discord = registry.get("discord").expect("discord reachable");
    let discord_target = MessageRef {
        platform: "discord".into(),
        chat: "555".into(),
        message_id: "999".into(),
    };
    expect_class(
        discord.send(&plain_to("555", "task 477 probe")),
        "transport",
        "discord send",
    );
    expect_class(
        discord.edit(&discord_target, &plain_to("555", "edited")),
        "transport",
        "discord edit",
    );
    expect_class(
        discord.delete(&discord_target),
        "transport",
        "discord delete",
    );
    expect_class(
        discord.receive(Duration::from_secs(0)),
        "transport",
        "discord receive",
    );
    expect_class(
        discord.upload_media(&MediaUpload {
            kind: MediaKind::Image,
            data: vec![4, 7, 7],
            filename: "x.png".into(),
        }),
        "transport",
        "discord upload_media",
    );
    expect_class(
        discord.download_media(&MediaId("https://127.0.0.1:1/att".into())),
        "transport",
        "discord download_media",
    );

    // (2c) matrix — through its registered dyn handle, unauthenticated: the
    // wire members (send / edit / delete) attempt the request and fail with
    // Transport; the members that demand a bearer token first (receive /
    // upload / download) refuse with the typed Auth refusal BEFORE the wire.
    let matrix = registry.get("matrix").expect("matrix reachable");
    let matrix_target = MessageRef {
        platform: "matrix".into(),
        chat: "!room:example.org".into(),
        message_id: "$ev1:example.org".into(),
    };
    expect_class(
        matrix.send(&plain_to("!room:example.org", "task 477 probe")),
        "transport",
        "matrix send",
    );
    expect_class(
        matrix.edit(&matrix_target, &plain_to("!room:example.org", "edited")),
        "transport",
        "matrix edit",
    );
    expect_class(matrix.delete(&matrix_target), "transport", "matrix delete");
    expect_class(
        matrix.receive(Duration::from_secs(0)),
        "auth",
        "matrix receive (not logged in)",
    );
    expect_class(
        matrix.upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![4, 7, 7],
            filename: "x.bin".into(),
        }),
        "auth",
        "matrix upload_media (not logged in)",
    );
    expect_class(
        matrix.download_media(&MediaId("mxc://example.org/media".into())),
        "auth",
        "matrix download_media (not logged in)",
    );

    // (2d) slack — through its registered dyn handle: the wire members fail
    // with Transport against the unroutable host; receive and upload_media
    // are the NAMED blockers.
    let slack = registry.get("slack").expect("slack reachable");
    let slack_target = MessageRef {
        platform: "slack".into(),
        chat: "C0477".into(),
        message_id: "1700000000.000100".into(),
    };
    expect_class(
        slack.send(&plain_to("C0477", "task 477 probe")),
        "transport",
        "slack send",
    );
    expect_class(
        slack.edit(&slack_target, &plain_to("C0477", "edited")),
        "transport",
        "slack edit",
    );
    expect_class(slack.delete(&slack_target), "transport", "slack delete");
    expect_class(
        slack.receive(Duration::from_secs(0)),
        "transport",
        "slack receive",
    );
    expect_class(
        slack.upload_media(&MediaUpload {
            kind: MediaKind::Image,
            data: vec![4, 7, 7],
            filename: "x.png".into(),
        }),
        "transport",
        "slack upload_media",
    );
    expect_class(
        slack.download_media(&MediaId("https://127.0.0.1:1/file".into())),
        "transport",
        "slack download_media",
    );

    // (3) No invented credential source: an empty config yields None for
    // every platform — credentials enter only through real config tables.
    let empty = json!({});
    for &(name, _) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "{name}: no env fallback or default token may exist"
        );
    }

    // (4) STATIC: the impl census — exactly the four real adapters plus the
    // cfg(test) double in adapter.rs, and every production impl sits above
    // its file's test gate.
    let mut production: Vec<String> = Vec::new();
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        if !raw.contains(IMPL_NEEDLE) {
            continue;
        }
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if file == "adapter.rs" {
            let gate = raw
                .rfind("#[cfg(test)]")
                .expect("adapter.rs must gate its double");
            let impl_at = raw.find(IMPL_NEEDLE).expect("the cfg(test) double");
            assert!(
                impl_at > gate,
                "the only impl in adapter.rs must be the cfg(test) double"
            );
        } else {
            let gate = raw
                .rfind("#[cfg(test)]")
                .expect("a test gate on every adapter file");
            let impl_at = raw.find(IMPL_NEEDLE).expect("the production impl");
            assert!(
                impl_at < gate,
                "{file}: the impl is production code, not test-gated"
            );
            production.push(file);
        }
    }
    production.sort();
    assert_eq!(
        production,
        ["discord.rs", "matrix.rs", "slack.rs", "telegram.rs"],
        "exactly the four real adapters implement the trait"
    );
}

// ---------------------------------------------------------------------------
// Task 478 — the no-stand-in audit for platform-4 code.
// ---------------------------------------------------------------------------

/// The stand-in/deferred-work needles (assembled with `concat!` so this
/// file's own source never contains one — the cross-file audit rule).
const STANDIN_NEEDLES: &[&str] = &[
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
];

/// Task 478: every crate source (comments stripped) is free of stand-in and
/// deferred-work markers — every path that exists is a real path — the
/// stripper is proven load-bearing, and the sentinels keep the landed
/// surfaces (security, metrics — the former wave-3 gaps) wired.
#[test]
fn task478_no_standin_audit_for_platform4_sources() {
    let sources = collect_source_files();
    assert!(
        sources.len() >= 31,
        "expected the full crate source tree (8 root files + 23 platforms files); found {}",
        sources.len()
    );

    // Non-vacuous: the audit reads the REAL sources.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    assert!(adapter_src.contains("pub fn load_credentials"));
    let security_src = fs::read_to_string(crate_dir().join("src").join("security.rs"))
        .expect("security.rs is part of the audited tree");
    assert!(security_src.contains("pub fn verify_hmac_sha256"));
    let metrics_src = fs::read_to_string(crate_dir().join("src").join("metrics.rs"))
        .expect("metrics.rs is part of the audited tree");
    assert!(metrics_src.contains("pub struct DeliveryMetrics"));

    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw).to_lowercase();
        assert!(
            code.len() < raw.len(),
            "the comment stripper must drop this file's comments: {}",
            path.display()
        );
        for needle in STANDIN_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-stand-in audit (task 478): {} contains {needle:?} in non-comment code \
                 — every path that exists must be a real path",
                path.display()
            );
        }
    }

    // The stripper is load-bearing: code markers survive the strip, so the
    // audit above audits code, not prose.
    let stripped_adapter = strip_line_comments(&adapter_src);
    assert!(stripped_adapter.contains("pub trait PlatformAdapter"));
    assert!(stripped_adapter.contains("pub fn load_credentials"));

    // SENTINELS: the former wave-3 gap modules stay wired at the crate root
    // and their named surfaces stay landed.
    let lib_src = fs::read_to_string(crate_dir().join("src").join("lib.rs")).expect("lib.rs");
    assert!(
        lib_src.contains("mod security") && lib_src.contains("mod metrics"),
        "the security and metrics modules must stay wired into the crate root"
    );
    assert!(
        security_src.contains("pub fn idempotency_key")
            && security_src.contains("pub fn verify_webhook_timestamp"),
        "the landed security surfaces must stay in place"
    );
}

// ---------------------------------------------------------------------------
// Task 479 — the secret scan for platform-4 fixtures.
// ---------------------------------------------------------------------------

/// Task 479: the crate's real `tests/fixtures/`, this file's recorded wire
/// bodies, and the file itself are credential-free. Proof order: (1)
/// positive controls (runtime-assembled, so no live-shaped literal exists
/// in this file); (2) negative controls + the marker convention; (3) the
/// crate's fixtures (real JSON, scanned clean); (4) this file's recorded
/// bodies and the file itself; (5) no environment reads (task 347 pins the
/// cross-file count).
#[test]
fn task479_secret_scan_for_platform4_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled, so no live-shaped literal exists in
    // this file's source.
    let probe_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&probe_key).is_empty(),
        "the scanner must flag a credential-shaped key"
    );
    let probe_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&probe_slack).is_empty(),
        "the scanner must flag a Slack-family token"
    );
    let probe_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890");
    assert!(
        !scan_text(&probe_header).is_empty(),
        "the scanner must flag a header credential"
    );
    let aa_prefix = concat!("A", "A");
    let token_run = "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6";
    let probe_bot = format!("{}:{}{}", "12345678", aa_prefix, token_run);
    assert!(
        !scan_text(&probe_bot).is_empty(),
        "the scanner must flag a Bot-API-shaped token"
    );

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-471 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{probe_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The crate's real fixtures: enumerate, parse, scan.
    let paths = fixture_paths();
    assert!(
        !paths.is_empty(),
        "tests/fixtures/ must exist and be non-empty so this scan cannot pass vacuously"
    );
    for path in &paths {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|e| panic!("secret scan: {} must be real JSON: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 479): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) This file's recorded wire bodies and the file itself: same rule.
    for body in [
        TG_SEND_OK,
        TG_EDIT_OK,
        TG_DELETE_OK,
        UNAUTHORIZED_BODY,
        RATE_LIMITED_0S_BODY,
        ORDER_POLL_1,
        ORDER_POLL_2,
        TG_REFRESH_1,
        TG_REFRESH_2,
        MATRIX_LOGIN_BODY,
        MATRIX_SYNC_BODY,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "the recorded wire body must be credential-free (task 479)"
        );
    }
    let this = include_str!("wave4_platforms.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 479)"
    );
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count at the \
         documented guard reads in the earlier files"
    );
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one env! use: the compile-time CARGO_MANIFEST_DIR"
    );
}

// ---------------------------------------------------------------------------
// Task 480 — limits and residual risks, documented and pinned.
// ---------------------------------------------------------------------------

/// Task 480: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task480_limits_and_residual_risks_documented_and_pinned() {
    let this = include_str!("wave4_platforms.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 480)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 480)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "Four real adapters",
        "Failover is caller-side",
        "The credential refresh is the token swap",
        "Ordering recovery is caller-side",
        "The loopback transport is plain HTTP/1.1",
        "This file reads no environment variables",
        "The crate's dev-deps are empty",
        "deferred — agent execution disabled",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    // Case-insensitive: the docs prose capitalizes list items.
    let docs_lower = docs.to_lowercase();
    for anchor in [
        "re-delivers unconfirmed updates",
        "double-prefix their wire paths",
        "cross-room order is unspecific",
        "the scripted double is in-memory only",
        "the decision table is a snapshot",
        "stays `#[ignore]`d",
    ] {
        assert!(
            docs_lower.contains(&anchor.to_lowercase()),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The failover and refresh decisions stay caller-side: the contract
    // still has no failover member and no refresh or expiry surface.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        "fn failover",
        "fn fallback",
        "fn refresh",
        "expires",
        "expiry",
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the documented caller-side limit rotted: adapter.rs now has {needle:?}"
        );
    }
    //
    // (2) The four-adapter reality: the other 18 names still refuse at the
    // registry (the full walk is task 477's).
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue;
        }
        assert!(
            matches!(
                AdapterRegistry::new().get(name),
                Err(PlatformError::NotFound(_))
            ),
            "{name}: documented as entry-only; an adapter appeared without a docs update"
        );
    }
    //
    // (3) Dev-deps are still empty: the fs channel is the only cross-crate
    // access.
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev = toml.split("[dev-dependencies]").nth(1).unwrap_or("");
    assert!(
        dev.trim().is_empty(),
        "the documented empty-dev-deps limit rotted: dev-dependencies now declares {dev:?}"
    );
    //
    // (4) The gap stays open: the two blocked inbound paths still refuse
    // with their named blockers.
    the_inbound_blockers_are_still_in_place();
    //
    // (5) A rotated table still loads (the task-474 row's live half).
    let creds = load_credentials(
        &json!({"platforms": {"telegram": {"token": "SyNtH-480-rotated"}}}),
        "telegram",
    )
    .expect("a well-formed table loads")
    .expect("the telegram row is present");
    assert_eq!(creds.token, "SyNtH-480-rotated");
}
