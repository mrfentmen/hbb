//! Platform hardening 4, SIDE B — `hermes-platforms` (vibe.md V47, tasks
//! 471–480), as integration tests over the crate's REAL public APIs.
//!
//! Side A of this wave is `tests/wave4_platforms.rs`; side B (this file)
//! covers the same ten tasks from the complementary angles mapped below and
//! duplicates no test name in either direction (the task-478b audit pins the
//! non-duplication against side A's actual source at runtime). The house
//! rules are side A's: the code under test is never replaced by a test
//! double — the only doubles in this file are the scripted in-memory peer
//! and the scripted loopback listener, both defined here and reachable only
//! through the real [`PlatformAdapter`] trait — genuinely-missing
//! infrastructure is pinned as a documented `#[ignore]` gap naming exactly
//! what must be built, never faked; no packet leaves the machine (wire
//! probes run against the unroutable loopback host or a 127.0.0.1-only
//! scripted listener); and every scan needle is assembled with `concat!` or
//! `format!` so the cross-file audits and the xtask scans can never flag
//! this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot): `src/adapter.rs` (the seven-member
//! `PlatformAdapter` trait: name / send / edit / delete / receive /
//! upload_media / download_media; the five `PlatformError` variants; the
//! name-keyed `AdapterRegistry` with duplicates rejected and unknown names
//! `NotFound`; `Credentials` + `load_credentials`), `src/telegram.rs` (the
//! blocking Bot-API client with the `with_base_url` test seam, tokens riding
//! the URL path), `src/discord.rs` (REST v10; the named gateway-ws and
//! multipart blockers), `src/matrix.rs` (Client-Server r0; `login`; the
//! double-path defect documented under residual risks), `src/slack.rs` (Web
//! API; the named webhook and upload blockers; `verify_signature` real),
//! `src/security.rs` (landed since wave 3; not re-tested here), side A, the
//! committed `tests/fixtures/*.json`, and `Cargo.toml` (deps: serde, reqwest
//! blocking, serde_json, thiserror; dev-deps EMPTY — no mock framework
//! exists to import).
//!
//! THE PLATFORM-4 DECISION TABLE, SIDE B (task 476). Published here in
//! prose, mirrored in the machine-readable half behind `decision_table`,
//! serde-pinned and re-checked against the real seams by
//! `task476b_platform4_decision_table_side_b_published_and_pinned`. Side A
//! publishes its own table; the two agree on every decision.
//!
//! Task 471 — a second adapter behind the same trait: one name-keyed
//! registry holds the real telegram adapter and a scripted test-file peer;
//! the SAME input delivered through both dyn handles yields distinct typed
//! results with asymmetric side effects (one real wire request vs one
//! in-memory call), and repeated lookups serve the SAME stored instance
//! (state continuity through the counter, not re-instantiation per lookup).
//! Tests: `task471b_same_message_through_two_adapters_yields_distinct_results`,
//! `task471b_registry_lookup_serves_the_same_stored_instance`.
//!
//! Task 472 — adapter failover with a typed outcome: caller-side and keyed
//! on the error class; the attempt ledger pins try-primary-ONCE-then-backup-
//! ONCE (no retry of the primary, no skip); the trigger is pinned against
//! the REAL adapter (an unroutable host maps to `Transport`); failover is
//! NOT sticky (the next call re-tries the primary first); missing registry
//! names surface `NotFound` without masking (a misconfiguration is not a
//! delivery failure); the trait gains no failover member. Tests:
//! `task472b_failover_ledger_pins_try_primary_then_backup_once`,
//! `task472b_failover_is_not_sticky_and_missing_names_surface_typed`.
//!
//! Task 473 — message ordering per conversation, OUTBOUND side: the
//! adapter preserves the caller's issue order verbatim (no regrouping), on
//! the wire and in memory; interleaved conversations are recovered by a
//! (chat, seq) sort over the recorded sends and over receipts merged across
//! two cohabiting adapters (each conversation rides exactly one adapter);
//! the outbound contract carries no sequence field of its own. Side A pins
//! the inbound half (telegram poll, matrix sync). Tests:
//! `task473b_outbound_interleaved_sends_sort_per_conversation`,
//! `task473b_merged_receipts_from_two_adapters_sort_per_conversation`.
//!
//! Task 474 — expired credentials refresh once: expiry manifests only as
//! the wire's `Auth` refusal (Credentials carry no expiry metadata); the
//! refresh is the token swap — a NEW adapter instance built through the REAL
//! `load_credentials` from the rotated table (the token field is private,
//! there is no setter); exactly one refresh per expiry, counted; the swap
//! pattern is pinned over the whole wire log, where a retired token's
//! occurrences END at its expiry (the old instance is gone: the old token
//! stops appearing); clean sends and `RateLimited` refusals consume no
//! refresh. Tests:
//! `task474b_token_swap_counts_one_refresh_per_expiry_and_retires_old_tokens`,
//! `task474b_clean_sends_and_rate_limits_consume_no_refresh`.
//!
//! Task 475 — adapter-4 fixtures replay without network: the three
//! committed fixtures replay through the REAL receive parse path over the
//! 127.0.0.1 loopback; replays are deterministic (equal normalized output
//! and byte-identical serde renderings); the fixtures' update ids and
//! message ids are distinct (the dedup keys the re-polling caller needs,
//! the telegram re-delivery residual risk); the replay is read-only (the
//! fixture bytes are untouched). Tests:
//! `task475b_fixture_replay_is_deterministic_across_replays`,
//! `task475b_fixture_replay_pins_dedup_keys_and_leaves_fixtures_untouched`.
//!
//! Task 476 — the platform-4 decision table, side B: this table; the
//! pinning test asserts the ten rows, the prose mirror, the serde round
//! trip, and re-checks each row against the real seams. Test:
//! `task476b_platform4_decision_table_side_b_published_and_pinned`.
//!
//! Task 477 — no adapter claims support without a real caller: every
//! blocked method refuses with its NAMED blocker BEFORE the wire (a bound
//! listener records zero hits across the whole blocked-method table), and
//! every real adapter answers at least one real call (a live operation —
//! telegram's offline upload handle, a discord DELETE and a matrix login
//! over the loopback, slack's signature machinery — never a mere
//! registration). Tests:
//! `task477b_blocked_methods_name_their_blockers_before_the_wire`,
//! `task477b_each_adapter_answers_at_least_one_real_call`.
//!
//! Task 478 — the no-stand-in audit, comments skipped: the wave-4 test
//! deliverables (side A and side B) are free of stand-in markers in
//! non-comment code; the doubles are real trait impls; no mock framework
//! exists (dev-deps empty); the doubles are unreachable from production
//! code; and the two files duplicate no test name in either direction.
//! Test: `task478b_no_standin_audit_comments_skipped`.
//!
//! Task 479 — the secret scan for platform-4 fixtures, markers respected:
//! the committed fixtures, this file's recorded wire bodies and this file
//! itself are credential-free; the scanner is proven with runtime-assembled
//! positive controls; the synthetic-marker convention is respected
//! (case-insensitively) and load-bearing; no environment reads. Test:
//! `task479b_secret_scan_markers_respected`.
//!
//! Task 480 — limits and residual risks: documented below and re-checked
//! against the real APIs (registry immutability, credential and outbound
//! contract shapes, the seven-member trait surface, the loopback bind); the
//! matrix wire-path tripwire stays `#[ignore]`d until the source fix lands.
//! Tests: `task480b_limits_and_residual_risks_side_b_documented_and_pinned`,
//! `task480b_gap_matrix_wire_paths_single_prefix` (ignored).
//!
//! GAP LEDGER (task 480)
//!
//! Task 480 — the one tripwire side B carries: `src/matrix.rs`'s `receive`,
//! `upload_media` and `download_media` re-prepend the r0 root their `url()`
//! helper already adds, so a real homeserver sees a doubled path and answers
//! `M_NOT_FOUND`. The fix is a source change (drop the manual prefix at the
//! three call sites), out of scope for a test-only wave; the tripwire
//! `task480b_gap_matrix_wire_paths_single_prefix` pins the fixed behavior
//! (exactly one root per wire path, parsing intact) and stays ignored until
//! the fix lands. Side A carries the other open gap (discord/slack inbound
//! ordering, blocked on the gateway ws and the webhook receiver).
//!
//! ## Limits (task 480)
//!
//! The failover ledger, the refresh counter and the (chat, seq) recovery are
//! caller-side patterns defined in this file: the adapter contract gains no
//! member for any of them, and every decision keys on the typed error
//! classes only. The registry stores one adapter per name and has
//! no removal or replace: a credential swap rebuilds the session (or the
//! registry) rather than mutating a registration, and a duplicate
//! registration is still rejected. The scripted peer is in-memory only: side
//! B proves dispatch, ordering and the swap pattern, not a second platform
//! transport. The loopback transport is plain HTTP/1.1 on 127.0.0.1 only: no
//! TLS, no multipart, no webhooks, nothing egresses the machine; the
//! listener thread dies with the test process. This file
//! reads no environment variables (side A pins the cross-file env-read
//! count; the only `env!` use here is the compile-time CARGO_MANIFEST_DIR).
//! The crate's dev-deps are empty: no test-only crates and no stand-in
//! framework are reachable, and cross-file pins stay fs-channel source
//! audits. Running these tests is
//! deferred — agent execution disabled (RULES §0.1); CI owns the gate
//! (RULES §4).
//!
//! ## Residual risks (task 480)
//!
//! Telegram re-delivers unconfirmed updates (the getUpdates offset is not
//! sent), so side B's replay pins deterministic parsing, not dedup; a caller
//! that skips the wave-3 dedup double-processes re-deliveries. Matrix
//! receive, upload_media and download_media double-prefix the r0 root (the
//! documented defect above): the loopback answers regardless of path, so the
//! parse pins hold, and the tripwire keeps the fix visible.
//! The non-duplication audit reads side A's source at runtime:
//! renaming side A's tests is safe (names are collected dynamically), while
//! deleting side A fails the audit loudly, the honest direction. The secret
//! scan is shape-based: a live credential in an unusual shape passes it, and
//! the synthetic-marker convention plus the synthetic-only fixture rule are
//! the controls, not a proof. The decision table is a snapshot: a row rots
//! the moment the named surface changes; the 476b sentinels catch that.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Credentials, InboundMessage, MediaId, MediaKind,
    MediaUpload, MessageRef, OutboundMessage, PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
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
const SYNTH_TOKEN: &str = "471000000:SyNtH-w4b-test-only"; // synthetic test fixture, not a credential

/// Task 471/473's scripted cohabitation peer name and task 472's backup
/// registration name. Both are registry keys derived from `adapter.name()`;
/// the names differ from side A's so the two files' registries stay
/// distinguishable in failure output.
const SECOND_PEER_NAME: &str = "wave4b-peer";
const BACKUP_NAME: &str = "wave4b-backup";

/// The chats the tests deliver to: one numeric chat for the telegram
/// half of tasks 471/474, and the two conversations of task 473.
const TG_CHAT_MAIN: &str = "-47101";
const TG_CHAT_A: &str = "-473101";
const TG_CHAT_B: &str = "-473102";

/// Task 473's outbound interleave: nine sends across three conversations,
/// in this exact issue order (each conversation's sequence climbs 1, 2, 3
/// while the issues alternate).
const INTERLEAVED: [(&str, &str); 9] = [
    ("wave4b-chat-a", "p#1"),
    ("wave4b-chat-b", "q#1"),
    ("wave4b-chat-a", "p#2"),
    ("wave4b-chat-c", "r#1"),
    ("wave4b-chat-b", "q#2"),
    ("wave4b-chat-a", "p#3"),
    ("wave4b-chat-c", "r#2"),
    ("wave4b-chat-b", "q#3"),
    ("wave4b-chat-c", "r#3"),
];

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-479 secret scan.
// ---------------------------------------------------------------------------

/// Task 471's send receipts: message id 47101 for the distinct-results probe,
/// then 47102/47103 for the same-instance lookups.
const TG_471_OK: &str = r#"{"ok":true,"result":{"message_id":47101,"chat":{"id":-47101,"type":"supergroup"},"date":1700000000,"text":"one input two adapters"}}"#;
const TG_471_SEQ_A: &str = r#"{"ok":true,"result":{"message_id":47102,"chat":{"id":-47101,"type":"supergroup"},"date":1700000001,"text":"lookup one"}}"#;
const TG_471_SEQ_B: &str = r#"{"ok":true,"result":{"message_id":47103,"chat":{"id":-47101,"type":"supergroup"},"date":1700000002,"text":"lookup two"}}"#;

/// Task 473's telegram receipts: two interleaved conversations, ids 47311/
/// 47312 in chat A and 47321/47322 in chat B, then the merged-receipts pair
/// 47331/47332.
const TG_473_A1: &str = r#"{"ok":true,"result":{"message_id":47311,"chat":{"id":-473101,"type":"supergroup"},"date":1700000010,"text":"p#1"}}"#;
const TG_473_B1: &str = r#"{"ok":true,"result":{"message_id":47321,"chat":{"id":-473102,"type":"supergroup"},"date":1700000011,"text":"q#1"}}"#;
const TG_473_A2: &str = r#"{"ok":true,"result":{"message_id":47312,"chat":{"id":-473101,"type":"supergroup"},"date":1700000012,"text":"p#2"}}"#;
const TG_473_B2: &str = r#"{"ok":true,"result":{"message_id":47322,"chat":{"id":-473102,"type":"supergroup"},"date":1700000013,"text":"q#2"}}"#;
const TG_473_M1: &str = r#"{"ok":true,"result":{"message_id":47331,"chat":{"id":-473101,"type":"supergroup"},"date":1700000014,"text":"merged one"}}"#;
const TG_473_M2: &str = r#"{"ok":true,"result":{"message_id":47332,"chat":{"id":-473101,"type":"supergroup"},"date":1700000015,"text":"merged two"}}"#;

/// Task 474's successful deliveries around the two expiries (47411 after the
/// first swap, 47412 the clean send between expiries, 47413 after the second
/// swap) and the rate-limit session's deliveries (47414/47415 around the
/// 429).
const TG_474_R1: &str = r#"{"ok":true,"result":{"message_id":47411,"chat":{"id":-47101,"type":"supergroup"},"date":1700000020,"text":"after first swap"}}"#;
const TG_474_R2: &str = r#"{"ok":true,"result":{"message_id":47412,"chat":{"id":-47101,"type":"supergroup"},"date":1700000021,"text":"clean between expiries"}}"#;
const TG_474_R3: &str = r#"{"ok":true,"result":{"message_id":47413,"chat":{"id":-47101,"type":"supergroup"},"date":1700000022,"text":"after second swap"}}"#;
const TG_474_R4: &str = r#"{"ok":true,"result":{"message_id":47414,"chat":{"id":-47101,"type":"supergroup"},"date":1700000023,"text":"clean one"}}"#;
const TG_474_R5: &str = r#"{"ok":true,"result":{"message_id":47415,"chat":{"id":-47101,"type":"supergroup"},"date":1700000024,"text":"clean after rate limit"}}"#;

/// Task 474's typed refusals: an expired-token 401 (maps to Auth) and a 429
/// with `retry_after: 0` (maps to RateLimited; 0 keeps the test fast).
const UNAUTHORIZED_BODY: &str = r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#;
const RATE_LIMITED_0S_BODY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":0}}"#;

/// Task 474's credential rotation: the expired token and the two rotated-in
/// replacements, plus the one clean token of the no-refresh session
/// (independent literals; the marker comments spare these lines in the
/// task-479 scan).
const TOKEN_EXPIRED_A: &str = "100000474:SyNtH-w4b-rot-a"; // synthetic test fixture, not a credential
const TOKEN_ROTATED_B: &str = "100000474:SyNtH-w4b-rot-b"; // synthetic test fixture, not a credential
const TOKEN_ROTATED_C: &str = "100000474:SyNtH-w4b-rot-c"; // synthetic test fixture, not a credential
const TOKEN_CLEAN: &str = "100000474:SyNtH-w4b-clean"; // synthetic test fixture, not a credential

/// A one-shot telegram retry policy: ONE wire request per `send` call.
/// The shipped adapter retries only `RateLimited` internally under the
/// default `telegram::RetryPolicy` (2 attempts, 5s cap); the refresh
/// session here IS the caller-side decision loop, so its adapters pin the
/// one-shot policy — a 429 must surface to the session, not be consumed
/// before the refresh accounting sees it.
fn one_shot() -> hermes_platforms::telegram::RetryPolicy {
    hermes_platforms::telegram::RetryPolicy {
        max_attempts: 1,
        max_delay_secs: 0,
    }
}

/// Task 477's matrix seam (a login response) and task 480's sync body for
/// the wire-path tripwire.
const MATRIX_LOGIN_B: &str = r#"{"user_id":"@wave4b:example.org","access_token":"syt_wave4b_477"}"#; // synthetic test fixture, not a credential
/// Task 477's telegram seam: a real sendMessage success envelope for the
/// real-caller walk (the offline-handle mint is gone; upload_media refuses
/// standalone uploads and the wire send is the real call).
const TG_477B_OK: &str = r#"{"ok":true,"result":{"message_id":47771,"chat":{"id":-47101,"type":"supergroup"},"date":1700000026,"text":"task477b real-call probe"}}"#;
const MATRIX_SYNC_B: &str = r#"{"rooms":{"join":{"!g:example.org":{"timeline":{"events":[{"type":"m.room.message","event_id":"$g1:example.org","sender":"@ada:example.org","origin_server_ts":1700000025,"content":{"msgtype":"m.text","body":"tripwire event"}}]}}}}}"#;

/// Task 477's slack seam: a real event-callback body for the signature
/// machinery to hash.
const SLACK_EVENT_BODY: &str = r#"{"type":"event_callback","event":{"type":"message"}}"#;

// ---------------------------------------------------------------------------
// Paths, the source collector and the comment stripper (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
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

/// All `.rs` files directly under `src/` and `src/platforms/`.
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

/// Assert one adapter operation failed with exactly the expected typed class
/// AND named its blocker (task 477's blocked-method table).
fn expect_blocked<T: std::fmt::Debug>(
    result: Result<T, PlatformError>,
    class: &str,
    needle: &str,
    what: &str,
) {
    let err = result.expect_err(&format!("{what}: expected the {class} refusal, got Ok"));
    assert_eq!(classify(&err), class, "{what}: got {err:?}");
    let message = err.to_string();
    assert!(
        message.contains(needle),
        "{what}: the refusal must name its blocker ({needle:?}), got {message:?}"
    );
}

/// The task-prefixed function names declared in a test source file (lines
/// whose first token is `fn task...`), used by the non-duplication audit.
fn test_names_in(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            let rest = trimmed.strip_prefix("fn ")?;
            let name = rest.split('(').next()?;
            name.starts_with("task").then(|| name.to_string())
        })
        .collect()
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
/// prefix at a token boundary (so "task-479b" never matches the s/k needle)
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
                    body: r#"{"ok":false,"description":"wave4b script exhausted"}"#.to_string(),
                });
            let request = drain_request(&mut stream);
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
/// return the WHOLE request (head and body) — enough to prove WHICH method
/// was called, WHICH credentials authenticated it, and WHICH chat a send
/// targeted.
fn drain_request(stream: &mut TcpStream) -> String {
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
    String::from_utf8_lossy(&data).to_string()
}

// ---------------------------------------------------------------------------
// The scripted peer — task 471's second adapter. A REAL implementor of the
// seven-member trait (in-memory state, no wire), defined here in the test
// file and reachable only through the same registry gate as the real
// adapters. Nothing in `src/` knows it exists.
// ---------------------------------------------------------------------------

/// One scripted `send` outcome. The queue is consumed FIFO; an exhausted
/// queue means "deliver".
enum SendOutcome {
    Transport(&'static str),
}

struct ScriptedPeer {
    label: &'static str,
    counter: AtomicU64,
    outcomes: Mutex<VecDeque<SendOutcome>>,
    sends: Arc<Mutex<Vec<(String, String)>>>,
}

/// Reads a shared send log after the peer was moved into the registry and
/// is only reachable through the `&dyn` handle.
fn peer_log_sends(log: &Arc<Mutex<Vec<(String, String)>>>) -> Vec<(String, String)> {
    log.lock().expect("send log lock").clone()
}

impl ScriptedPeer {
    /// A scripted peer that delivers on every send.
    fn new(label: &'static str) -> Self {
        Self {
            label,
            counter: AtomicU64::new(0),
            outcomes: Mutex::new(VecDeque::new()),
            sends: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// A scripted peer whose first `reasons.len()` sends refuse with the
    /// Transport class (task 472's scripted primary), then delivers.
    fn failing_transport(label: &'static str, reasons: &[&'static str]) -> Self {
        let mut peer = Self::new(label);
        peer.outcomes = Mutex::new(
            reasons
                .iter()
                .copied()
                .map(SendOutcome::Transport)
                .collect(),
        );
        peer
    }

    /// The recorded sends as (chat, text) pairs, oldest first.
    fn sends(&self) -> Vec<(String, String)> {
        self.sends.lock().expect("send log lock").clone()
    }

    /// The shared send log, for reading after the peer was moved into a
    /// registry and is only reachable through the `&dyn` handle.
    fn log(&self) -> Arc<Mutex<Vec<(String, String)>>> {
        Arc::clone(&self.sends)
    }
}

impl PlatformAdapter for ScriptedPeer {
    fn name(&self) -> &str {
        self.label
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        self.sends
            .lock()
            .expect("send log lock")
            .push((msg.chat.clone(), msg.text.clone()));
        let outcome = self.outcomes.lock().expect("outcome lock").pop_front();
        match outcome {
            Some(SendOutcome::Transport(reason)) => Err(PlatformError::Transport(reason.into())),
            None => {
                let ordinal = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(MessageRef {
                    platform: self.label.to_string(),
                    chat: msg.chat.clone(),
                    message_id: format!("peer-{ordinal}"),
                })
            }
        }
    }

    fn edit(
        &self,
        target: &MessageRef,
        _msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        let ordinal = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(MessageRef {
            platform: self.label.to_string(),
            chat: target.chat.clone(),
            message_id: format!("peer-e{ordinal}"),
        })
    }

    fn delete(&self, _target: &MessageRef) -> Result<(), PlatformError> {
        Ok(())
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        Ok(vec![])
    }

    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError> {
        Ok(MediaId(media.filename.clone()))
    }

    fn download_media(&self, _id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        Ok(vec![])
    }
}

// ---------------------------------------------------------------------------
// Task 472 helpers — the caller-side failover pattern with the attempt
// ledger. The contract gains no failover member (pinned in the tests): the
// caller owns the decision, the decision is TYPED (only the Transport class
// fails over), and the LEDGER makes the attempt order observable.
// ---------------------------------------------------------------------------

/// Try the primary adapter once; on the Transport class ONLY, try the backup
/// once. Every other typed class (Auth, RateLimited, NotFound, InvalidInput)
/// surfaces unchanged. The ledger records which party was attempted, in
/// order, so the tests can pin try-primary-then-backup exactly.
fn deliver_ordered(
    primary: &dyn PlatformAdapter,
    backup: &dyn PlatformAdapter,
    msg: &OutboundMessage,
    ledger: &Mutex<Vec<&'static str>>,
) -> Result<MessageRef, PlatformError> {
    ledger.lock().expect("ledger lock").push("primary");
    match primary.send(msg) {
        Err(PlatformError::Transport(_)) => {
            ledger.lock().expect("ledger lock").push("backup");
            backup.send(msg)
        }
        other => other,
    }
}

/// The same pattern through the registry: both parties are named
/// registrations in ONE registry. A lookup failure is NotFound, which is not
/// a delivery Transport, so it surfaces too (and nothing is attempted).
fn deliver_from_registry(
    registry: &AdapterRegistry,
    primary: &str,
    backup: &str,
    msg: &OutboundMessage,
    ledger: &Mutex<Vec<&'static str>>,
) -> Result<MessageRef, PlatformError> {
    match registry.get(primary) {
        Err(e) => Err(e),
        Ok(adapter) => {
            ledger.lock().expect("ledger lock").push("primary");
            match adapter.send(msg) {
                Err(PlatformError::Transport(_)) => match registry.get(backup) {
                    Err(e) => Err(e),
                    Ok(backup_adapter) => {
                        ledger.lock().expect("ledger lock").push("backup");
                        backup_adapter.send(msg)
                    }
                },
                other => other,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 474 helper — the token-swap refresh session (caller-side). The
// adapter instance is kept between sends; an Auth refusal (the only
// observable form of expiry) triggers EXACTLY ONE refresh: the rotated
// config table is loaded through the REAL `load_credentials`, and the
// refresh itself is a NEW adapter instance (the token field is private,
// there is no setter — replacement by reconstruction). The refresh count is
// the session's observable; the wire log is the swap's.
// ---------------------------------------------------------------------------

struct RefreshSession {
    /// The live config table; a rotation rewrites the token in place, the
    /// way a config reload would.
    config: serde_json::Value,
    base_url: String,
    rotations: &'static [&'static str],
    rotated: usize,
    refreshes: u32,
    adapter: Option<TelegramAdapter>,
    last_auth: Option<String>,
}

impl RefreshSession {
    fn new(base_url: &str, initial: &str, rotations: &'static [&'static str]) -> Self {
        Self {
            config: json!({"platforms": {"telegram": {"token": initial}}}),
            base_url: base_url.to_string(),
            rotations,
            rotated: 0,
            refreshes: 0,
            adapter: None,
            last_auth: None,
        }
    }

    /// Build the adapter instance from the CURRENT table through the real
    /// loader. The one-shot retry policy keeps every wire error visible to
    /// THIS caller-side loop (see [`one_shot`]).
    fn build(&self) -> Result<TelegramAdapter, PlatformError> {
        let creds = load_credentials(&self.config, NAME)?
            .expect("the session's platform row is configured");
        Ok(
            TelegramAdapter::with_base_url(creds.token, self.base_url.as_str())
                .with_retry_policy(one_shot()),
        )
    }

    /// Consume the next rotation: rewrite the table, count ONE refresh, and
    /// swap in a NEW adapter instance (the old one drops out of the binding).
    fn rotate(&mut self) {
        let fresh = self
            .rotations
            .get(self.rotated)
            .copied()
            .expect("the scripted rotation table is exhausted — extend the fixtures");
        self.config["platforms"][NAME]["token"] = json!(fresh);
        self.rotated += 1;
        self.refreshes += 1;
        self.adapter = Some(self.build().expect("the rotated table loads"));
    }

    /// Send with the token-swap refresh: on Auth (expired credentials),
    /// rotate exactly once and retry with the new instance. Any other class
    /// surfaces unchanged and consumes no refresh.
    fn send(&mut self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        if self.adapter.is_none() {
            self.adapter = Some(self.build()?);
        }
        let outcome = self
            .adapter
            .as_ref()
            .expect("the current instance")
            .send(msg);
        match outcome {
            Err(err @ PlatformError::Auth(_)) => {
                self.last_auth = Some(err.to_string());
                self.rotate();
                self.adapter
                    .as_ref()
                    .expect("the swapped-in instance")
                    .send(msg)
            }
            other => other,
        }
    }
}

// ---------------------------------------------------------------------------
// Shared message builders and small helpers
// ---------------------------------------------------------------------------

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

/// An outbound message carrying one media upload (task 477's send-with-media
/// refusals).
fn with_media(chat: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: "with media".into(),
        media: vec![MediaUpload {
            kind: MediaKind::Image,
            data: vec![4, 7, 7],
            filename: "x.png".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// The caller's per-conversation sequence, encoded in the send text as a
/// `#N` suffix (task 473's (chat, seq) recovery over the recorded sends).
fn caller_seq(text: &str) -> u64 {
    text.rsplit('#').next().unwrap_or("0").parse().unwrap_or(0)
}

/// Seconds since the epoch (task 477's fresh signature timestamps).
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs()
}

// ---------------------------------------------------------------------------
// Task 476 — the platform-4 decision table, side B (machine-readable half)
// ---------------------------------------------------------------------------

/// One row of the decision table: the task, the decision it settles, the
/// answer THIS tree gives, and the side-B tests that pin the row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

/// The machine-readable half of the side-B docs table (task 476). The
/// pinning test asserts every named pinning test exists in this file and
/// re-checks the rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 471,
            decision: "a second adapter behind the same trait".into(),
            answer: "one name-keyed registry holds the real telegram adapter and a scripted \
                     test-file peer; the same input yields distinct typed results per adapter \
                     with asymmetric side effects, and repeated lookups serve the same stored \
                     instance through the dyn handle"
                .into(),
            pinned_by: vec![
                "task471b_same_message_through_two_adapters_yields_distinct_results".into(),
                "task471b_registry_lookup_serves_the_same_stored_instance".into(),
            ],
        },
        DecisionRow {
            task: 472,
            decision: "adapter failover, typed".into(),
            answer: "caller-side and keyed on the error class: try the primary once, then the \
                     backup once (the ledger pins the order); the trigger is pinned against the \
                     real adapter (unroutable host = Transport); no stickiness (the next call \
                     re-tries the primary); missing registry names surface NotFound without \
                     masking; the trait gains no failover member"
                .into(),
            pinned_by: vec![
                "task472b_failover_ledger_pins_try_primary_then_backup_once".into(),
                "task472b_failover_is_not_sticky_and_missing_names_surface_typed".into(),
            ],
        },
        DecisionRow {
            task: 473,
            decision: "message ordering per conversation".into(),
            answer: "outbound order is the caller's issue order, preserved verbatim by the \
                     adapter (on the wire and in memory); per-conversation order is recovered \
                     by a (chat, seq) sort over the recorded sends and over receipts merged \
                     across two cohabiting adapters; the outbound contract carries no sequence \
                     field of its own"
                .into(),
            pinned_by: vec![
                "task473b_outbound_interleaved_sends_sort_per_conversation".into(),
                "task473b_merged_receipts_from_two_adapters_sort_per_conversation".into(),
            ],
        },
        DecisionRow {
            task: 474,
            decision: "expired credentials refresh once".into(),
            answer: "expiry manifests only as the wire's Auth refusal (Credentials carry no \
                     expiry metadata); the refresh is the token swap — a NEW adapter instance \
                     built through the real load_credentials from the rotated table; exactly \
                     one refresh per expiry, counted; the retired token's wire occurrences end \
                     at its expiry; clean sends and RateLimited consume none"
                .into(),
            pinned_by: vec![
                "task474b_token_swap_counts_one_refresh_per_expiry_and_retires_old_tokens".into(),
                "task474b_clean_sends_and_rate_limits_consume_no_refresh".into(),
            ],
        },
        DecisionRow {
            task: 475,
            decision: "adapter-4 fixtures replay".into(),
            answer: "the three committed fixtures replay through the real receive parse path \
                     over the 127.0.0.1 loopback; replays are deterministic (equal normalized \
                     output, byte-identical serde renderings); the fixtures' update ids and \
                     message ids are distinct dedup keys; the replay is read-only"
                .into(),
            pinned_by: vec![
                "task475b_fixture_replay_is_deterministic_across_replays".into(),
                "task475b_fixture_replay_pins_dedup_keys_and_leaves_fixtures_untouched".into(),
            ],
        },
        DecisionRow {
            task: 476,
            decision: "the platform-4 decision table, side B".into(),
            answer: "this table: published in the module docs as prose, mirrored in this \
                     machine-readable half, serde-pinned, and re-checked against the real seams"
                .into(),
            pinned_by: vec!["task476b_platform4_decision_table_side_b_published_and_pinned".into()],
        },
        DecisionRow {
            task: 477,
            decision: "support claims".into(),
            answer: "every blocked method refuses with its NAMED blocker before the wire (a \
                     bound listener records zero hits across the blocked-method table), and \
                     every real adapter answers at least one real call — a live operation, \
                     never a mere registration"
                .into(),
            pinned_by: vec![
                "task477b_blocked_methods_name_their_blockers_before_the_wire".into(),
                "task477b_each_adapter_answers_at_least_one_real_call".into(),
            ],
        },
        DecisionRow {
            task: 478,
            decision: "the no-stand-in audit".into(),
            answer: "the wave-4 test sources (side A and side B, comments stripped) are free of \
                     stand-in markers; the doubles are real trait impls; no stand-in framework \
                     exists (dev-deps empty); the doubles are unreachable from production \
                     code; test names are unique across the wave"
                .into(),
            pinned_by: vec!["task478b_no_standin_audit_comments_skipped".into()],
        },
        DecisionRow {
            task: 479,
            decision: "the fixture secret scan".into(),
            answer: "the crate's fixtures, this file's recorded wire bodies and this file are \
                     credential-free; the scanner is proven with runtime-assembled positive \
                     controls; the synthetic-marker convention is respected (case-insensitively) \
                     and load-bearing; no environment reads"
                .into(),
            pinned_by: vec!["task479b_secret_scan_markers_respected".into()],
        },
        DecisionRow {
            task: 480,
            decision: "limits and residual risks".into(),
            answer: "documented in this file's header and re-checked against the real APIs \
                     (registry immutability, credential and outbound contract shapes, the \
                     seven-member trait surface, the loopback bind); the matrix wire-path \
                     tripwire stays ignored until the fix lands"
                .into(),
            pinned_by: vec![
                "task480b_limits_and_residual_risks_side_b_documented_and_pinned".into(),
                "task480b_gap_matrix_wire_paths_single_prefix".into(),
            ],
        },
    ]
}

// ---------------------------------------------------------------------------
// Task 471 — a second adapter behind the same trait.
// ---------------------------------------------------------------------------

/// Task 471 (distinct results): ONE registry holds the real telegram adapter
/// and a scripted second adapter; the SAME outbound message delivered
/// through each adapter's dyn handle yields DIFFERENT typed results
/// (different platform name, different id scheme) with asymmetric side
/// effects — one real wire request for telegram, one in-memory recorded call
/// for the peer. One trait, two executions, two answers.
#[test]
fn task471b_same_message_through_two_adapters_yields_distinct_results() {
    let (url, hits, log) = loopback_server(vec![ScriptedResponse::ok(TG_471_OK)]);
    let mut registry = AdapterRegistry::new();
    assert!(registry.is_empty(), "a fresh registry is empty");
    let peer = ScriptedPeer::new(SECOND_PEER_NAME);
    let peer_log = peer.log();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            url.as_str(),
        )))
        .expect("the real adapter registers");
    registry
        .register(Box::new(peer))
        .expect("the scripted second adapter registers");
    assert_eq!(registry.len(), 2, "one registry, two adapters");
    assert!(registry.get(NAME).is_ok(), "telegram reachable by name");
    assert!(
        registry.get(SECOND_PEER_NAME).is_ok(),
        "the peer reachable by name"
    );

    let telegram = registry.get(NAME).expect("telegram reachable");
    let peer = registry.get(SECOND_PEER_NAME).expect("peer reachable");

    // THE SAME input, TWO executions: the receipts differ in both fields.
    let msg = plain_to(TG_CHAT_MAIN, "one input two adapters");
    let tg_receipt = telegram.send(&msg).expect("send through the dyn handle");
    let peer_receipt = peer.send(&msg).expect("send through the dyn handle");
    assert_ne!(
        tg_receipt, peer_receipt,
        "the same input must yield distinct results per adapter"
    );
    assert_eq!(
        tg_receipt,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT_MAIN.into(),
            message_id: "47101".into(),
        }
    );
    assert_eq!(
        peer_receipt,
        MessageRef {
            platform: SECOND_PEER_NAME.into(),
            chat: TG_CHAT_MAIN.into(),
            message_id: "peer-1".into(),
        }
    );

    // The side effects are asymmetric: exactly one real wire request, and
    // exactly one in-memory recorded call.
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the telegram execution must reach the wire exactly once"
    );
    let requests = log.lock().expect("log lock").clone();
    assert!(
        requests[0].contains("sendMessage"),
        "the wire execution is a real sendMessage, saw {:?}",
        requests[0]
    );
    assert_eq!(
        peer_log_sends(&peer_log),
        vec![(
            TG_CHAT_MAIN.to_string(),
            "one input two adapters".to_string()
        )],
        "the peer must have recorded exactly one in-memory execution"
    );
}

/// Task 471 (state continuity): a registry lookup serves the SAME stored
/// instance every time — the peer's send counter continues across two
/// lookups (a registry that re-instantiated per lookup would hand back a
/// fresh counter and repeat "peer-1"), and the real adapter's two lookups
/// both execute on the wire with the platform's sequential ids.
#[test]
fn task471b_registry_lookup_serves_the_same_stored_instance() {
    let (url, hits, _log) = loopback_server(vec![
        ScriptedResponse::ok(TG_471_SEQ_A),
        ScriptedResponse::ok(TG_471_SEQ_B),
    ]);
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            url.as_str(),
        )))
        .expect("the real adapter registers");
    registry
        .register(Box::new(ScriptedPeer::new(SECOND_PEER_NAME)))
        .expect("the second adapter registers");
    assert!(!registry.is_empty(), "two registrations took");
    assert_eq!(registry.len(), 2);

    // Two lookups, one stored object: the counter continues.
    let first = registry.get(SECOND_PEER_NAME).expect("peer reachable");
    let second = registry.get(SECOND_PEER_NAME).expect("peer reachable");
    let receipt_one = first
        .send(&plain_to("wave4b-c1", "lookup one"))
        .expect("send through the first lookup");
    let receipt_two = second
        .send(&plain_to("wave4b-c1", "lookup two"))
        .expect("send through the second lookup");
    assert_eq!(receipt_one.message_id, "peer-1");
    assert_eq!(
        receipt_two.message_id, "peer-2",
        "the counter continued: both lookups served the same stored instance"
    );

    // The real adapter, same mechanism: two lookups, two executions, both on
    // the wire, ids sequential.
    let tg_first = registry.get(NAME).expect("telegram reachable");
    let tg_second = registry.get(NAME).expect("telegram reachable");
    let sent_one = tg_first
        .send(&plain_to(TG_CHAT_MAIN, "lookup one"))
        .expect("send through the first lookup");
    let sent_two = tg_second
        .send(&plain_to(TG_CHAT_MAIN, "lookup two"))
        .expect("send through the second lookup");
    assert_eq!(sent_one.message_id, "47102");
    assert_eq!(sent_two.message_id, "47103");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "both executions must have reached the wire"
    );
}

// ---------------------------------------------------------------------------
// Task 472 — adapter failover with a typed outcome.
// ---------------------------------------------------------------------------

/// Task 472 (the ordered pattern): the attempt ledger pins
/// try-primary-ONCE-then-backup-ONCE. Part 1 is fully scripted (a scripted
/// Transport-refusing primary and a scripted backup): the ledger reads
/// primary, backup; the primary is attempted exactly once (no retry), the
/// backup exactly once. Part 2 pins the typed TRIGGER against the REAL
/// adapter (the unroutable host maps to Transport) and runs the same pattern
/// through the registry, where the backup is a second registration under a
/// different name.
#[test]
fn task472b_failover_ledger_pins_try_primary_then_backup_once() {
    // Part 1: the ORDER ledger, scripted.
    let primary = ScriptedPeer::failing_transport(
        "wave4b-primary",
        &["primary transport failure (scripted)"],
    );
    let backup = ScriptedPeer::new(BACKUP_NAME);
    let ledger: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let msg = plain_to("wave4b-c2", "ordered failover probe");

    let receipt = deliver_ordered(&primary, &backup, &msg, &ledger)
        .expect("the caller falls over to the backup");
    assert_eq!(
        receipt.platform, BACKUP_NAME,
        "the receipt must name the backup"
    );
    assert_eq!(
        *ledger.lock().expect("ledger lock"),
        vec!["primary", "backup"],
        "the attempt order is try-primary-then-backup, each exactly once"
    );
    assert_eq!(
        primary.sends().len(),
        1,
        "the primary was attempted once, not retried"
    );
    assert_eq!(
        backup.sends(),
        vec![(
            "wave4b-c2".to_string(),
            "ordered failover probe".to_string()
        )],
        "exactly one delivery must land on the backup"
    );

    // Part 2: the typed trigger is real, and the registry-keyed backup (a
    // second registration under a different name) answers.
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("the primary registers");
    registry
        .register(Box::new(ScriptedPeer::new(BACKUP_NAME)))
        .expect("the backup registers");
    assert_eq!(registry.len(), 2, "one registry, primary plus backup");

    let primary_error = registry
        .get(NAME)
        .expect("primary reachable")
        .send(&msg)
        .expect_err("the unroutable host fails the primary");
    assert_eq!(
        classify(&primary_error),
        "transport",
        "the failover trigger is the Transport class, got {primary_error:?}"
    );

    let receipt = deliver_from_registry(&registry, NAME, BACKUP_NAME, &msg, &ledger)
        .expect("the caller falls over to the backup registration");
    assert_eq!(
        receipt.platform, BACKUP_NAME,
        "the registry-keyed failover delivered through the backup"
    );
    assert_eq!(
        *ledger.lock().expect("ledger lock"),
        vec!["primary", "backup", "primary", "backup"],
        "the registry-keyed pattern ran the same try-primary-then-backup order"
    );
}

/// Task 472 (the discipline half): failover is NOT sticky and NEVER masks a
/// registry misconfiguration. (1) After a failover, the NEXT call re-tries
/// the primary first (no circuit-breaker stickiness): a recovered primary
/// receives the second delivery itself. (2) A missing PRIMARY name is a
/// NotFound misconfiguration, not a delivery failure: it surfaces and
/// nothing is attempted. (3) A missing BACKUP name after a Transport
/// failure: the lookup's NotFound surfaces — the typed outcome is preserved,
/// never swallowed.
#[test]
fn task472b_failover_is_not_sticky_and_missing_names_surface_typed() {
    // (1) No stickiness: each call re-tries the primary first.
    let primary =
        ScriptedPeer::failing_transport("wave4b-primary", &["first attempt fails (scripted)"]);
    let backup = ScriptedPeer::new(BACKUP_NAME);
    let ledger: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let msg = plain_to("wave4b-c3", "not sticky probe");

    let first = deliver_ordered(&primary, &backup, &msg, &ledger)
        .expect("the first delivery fails over to the backup");
    assert_eq!(first.platform, BACKUP_NAME);
    let second = deliver_ordered(&primary, &backup, &msg, &ledger)
        .expect("the second delivery reaches the recovered primary");
    assert_eq!(
        second.platform, "wave4b-primary",
        "no sticky failover: the next call must re-try the primary first"
    );
    assert_eq!(
        *ledger.lock().expect("ledger lock"),
        vec!["primary", "backup", "primary"],
        "the second call must never consult the backup"
    );
    assert_eq!(
        backup.sends().len(),
        1,
        "the backup served only the failed attempt"
    );

    // (2) A missing primary name surfaces NotFound; nothing is attempted.
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(ScriptedPeer::new(BACKUP_NAME)))
        .expect("the backup registers");
    let empty_ledger: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let err = deliver_from_registry(
        &registry,
        "wave4b-ghost-primary",
        BACKUP_NAME,
        &msg,
        &empty_ledger,
    )
    .expect_err("the missing primary must surface");
    assert_eq!(classify(&err), "not_found", "got {err:?}");
    assert!(
        empty_ledger.lock().expect("ledger lock").is_empty(),
        "a missing primary must not attempt anything"
    );

    // (3) A missing backup name after a Transport failure surfaces the
    // lookup's NotFound — typed, never swallowed into a delivery Transport.
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(ScriptedPeer::failing_transport(
            "wave4b-primary",
            &["primary transport failure (scripted)"],
        )))
        .expect("the primary registers");
    let backup_ledger: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let err = deliver_from_registry(
        &registry,
        "wave4b-primary",
        "wave4b-ghost-backup",
        &msg,
        &backup_ledger,
    )
    .expect_err("the missing backup must surface");
    assert_eq!(classify(&err), "not_found", "got {err:?}");
    assert_eq!(
        *backup_ledger.lock().expect("ledger lock"),
        vec!["primary"],
        "the primary was attempted, the backup lookup failed typed"
    );
}

// ---------------------------------------------------------------------------
// Task 473 — message ordering per conversation (the OUTBOUND side).
// ---------------------------------------------------------------------------

/// Task 473 (recorded sends): nine sends interleaved across three
/// conversations through one dyn handle. The adapter preserves the issue
/// order verbatim (no regrouping), and the caller's (chat, seq) sort over
/// the recorded sends recovers each conversation. The wire half pins the
/// real adapter: two conversations interleaved reach the wire in issue
/// order (the request bodies carry the chat ids in order), and each
/// conversation's receipts ascend by the platform's own sequence.
#[test]
fn task473b_outbound_interleaved_sends_sort_per_conversation() {
    // Half 1: the recorded sends, in memory.
    let peer = ScriptedPeer::new(SECOND_PEER_NAME);
    let handle: &dyn PlatformAdapter = &peer;
    for (chat, text) in INTERLEAVED {
        handle.send(&plain_to(chat, text)).expect("send");
    }
    let recorded = peer.sends();
    let issue: Vec<(String, String)> = INTERLEAVED
        .iter()
        .map(|(chat, text)| (chat.to_string(), text.to_string()))
        .collect();
    assert_eq!(
        recorded, issue,
        "the recorded sends must be the issue order, verbatim (no regrouping)"
    );

    // THE PATTERN (task 473): sort by (chat, seq); every conversation's
    // sequence comes out intact.
    let mut by_conversation = recorded;
    by_conversation.sort_by_key(|(chat, text)| (chat.clone(), caller_seq(text)));
    for (chat, label) in [
        ("wave4b-chat-a", "p"),
        ("wave4b-chat-b", "q"),
        ("wave4b-chat-c", "r"),
    ] {
        let seqs: Vec<u64> = by_conversation
            .iter()
            .filter(|(recorded_chat, _)| recorded_chat == chat)
            .map(|(_, text)| caller_seq(text))
            .collect();
        assert_eq!(
            seqs,
            vec![1, 2, 3],
            "conversation {label}: per-conversation order must be recovered"
        );
    }

    // Half 2: the wire. The real adapter preserves the issue order on the
    // wire, and per-conversation order rides the platform's sequence.
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(TG_473_A1),
        ScriptedResponse::ok(TG_473_B1),
        ScriptedResponse::ok(TG_473_A2),
        ScriptedResponse::ok(TG_473_B2),
    ]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let handle: &dyn PlatformAdapter = &tg;
    let mut receipts: Vec<(String, u64, String)> = Vec::new();
    for (chat, text) in [
        (TG_CHAT_A, "p#1"),
        (TG_CHAT_B, "q#1"),
        (TG_CHAT_A, "p#2"),
        (TG_CHAT_B, "q#2"),
    ] {
        let receipt = handle.send(&plain_to(chat, text)).expect("send");
        receipts.push((chat.to_string(), caller_seq(text), receipt.message_id));
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        4,
        "four real sends must have reached the wire"
    );
    let requests = log.lock().expect("log lock").clone();
    for (request, chat) in requests
        .iter()
        .zip([TG_CHAT_A, TG_CHAT_B, TG_CHAT_A, TG_CHAT_B])
    {
        assert!(
            request.contains(&format!("\"chat_id\":{chat}")),
            "the wire order must match the issue order, saw {request:?}"
        );
    }
    receipts.sort_by_key(|(chat, seq, _id)| (chat.clone(), *seq));
    for (chat, ids) in [
        (TG_CHAT_A, vec!["47311", "47312"]),
        (TG_CHAT_B, vec!["47321", "47322"]),
    ] {
        let got: Vec<&str> = receipts
            .iter()
            .filter(|(receipt_chat, _, _)| receipt_chat == chat)
            .map(|(_, _, id)| id.as_str())
            .collect();
        assert_eq!(
            got, ids,
            "conversation {chat}: per-conversation order recovered from the receipts"
        );
    }
}

/// Task 473 (merged receipts): four sends interleaved across two
/// conversations that live on two DIFFERENT cohabiting adapters (chat A
/// rides telegram's wire, chat B rides the scripted peer). The caller merges
/// the receipts and sorts by (chat, seq): each conversation's order is
/// recovered, and dispatch never crossed — every receipt names exactly the
/// platform its conversation was routed to.
#[test]
fn task473b_merged_receipts_from_two_adapters_sort_per_conversation() {
    let (url, hits, _log) = loopback_server(vec![
        ScriptedResponse::ok(TG_473_M1),
        ScriptedResponse::ok(TG_473_M2),
    ]);
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            url.as_str(),
        )))
        .expect("telegram registers");
    registry
        .register(Box::new(ScriptedPeer::new(SECOND_PEER_NAME)))
        .expect("the peer registers");

    let mut merged: Vec<(String, u64, String, String)> = Vec::new();
    for (chat, seq, text) in [
        (TG_CHAT_A, 1u64, "merged one"),
        ("wave4b-chat-b", 1, "merged one b"),
        (TG_CHAT_A, 2, "merged two"),
        ("wave4b-chat-b", 2, "merged two b"),
    ] {
        let adapter_name = if chat == TG_CHAT_A {
            NAME
        } else {
            SECOND_PEER_NAME
        };
        let receipt = registry
            .get(adapter_name)
            .expect("the conversation's adapter is registered")
            .send(&plain_to(chat, text))
            .expect("send");
        merged.push((chat.to_string(), seq, receipt.platform, receipt.message_id));
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "chat A's sends must have reached the wire"
    );

    merged.sort_by_key(|(chat, seq, _platform, _id)| (chat.clone(), *seq));
    for (chat, ids) in [
        (TG_CHAT_A, vec!["47331", "47332"]),
        ("wave4b-chat-b", vec!["peer-1", "peer-2"]),
    ] {
        let got: Vec<&str> = merged
            .iter()
            .filter(|(merged_chat, _, _, _)| merged_chat == chat)
            .map(|(_, _, _, id)| id.as_str())
            .collect();
        assert_eq!(
            got, ids,
            "conversation {chat}: order must be recovered across the two adapters"
        );
    }
    for (chat, platform) in [(TG_CHAT_A, NAME), ("wave4b-chat-b", SECOND_PEER_NAME)] {
        let sources: Vec<&str> = merged
            .iter()
            .filter(|(merged_chat, _, _, _)| merged_chat == chat)
            .map(|(_, _, receipt_platform, _)| receipt_platform.as_str())
            .collect();
        assert!(
            sources.iter().all(|source| *source == platform),
            "conversation {chat}: every receipt must name {platform}, saw {sources:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 474 — expired credentials refresh once.
// ---------------------------------------------------------------------------

/// Task 474 (the counted swap over the whole wire log): two expiries in one
/// session; each consumes EXACTLY ONE refresh (the clean send between them
/// consumes none); the wire log is the swap pattern's proof — the expired
/// token appears exactly once (at its failed attempt), the rotated token
/// serves the retry, the clean send and its own expiry, and every retired
/// token's occurrences END at its swap (the old instance is gone: the old
/// token stops appearing).
#[test]
fn task474b_token_swap_counts_one_refresh_per_expiry_and_retires_old_tokens() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
        ScriptedResponse::ok(TG_474_R1),
        ScriptedResponse::ok(TG_474_R2),
        ScriptedResponse {
            status: 401,
            reason: "Unauthorized",
            body: UNAUTHORIZED_BODY.to_string(),
        },
        ScriptedResponse::ok(TG_474_R3),
    ]);
    let mut session = RefreshSession::new(
        url.as_str(),
        TOKEN_EXPIRED_A,
        &[TOKEN_ROTATED_B, TOKEN_ROTATED_C],
    );

    // Expiry one: the 401 is the only observable form of expiry; the swap
    // loads the rotated table through the REAL loader and builds a NEW
    // adapter instance; the retry delivers. Exactly one refresh.
    let first = session
        .send(&plain_to(TG_CHAT_MAIN, "after first swap"))
        .expect("delivered after the first refresh");
    assert_eq!(first.message_id, "47411");
    assert_eq!(session.refreshes, 1, "one expiry, exactly one refresh");

    // A clean send between expiries consumes NO refresh.
    let second = session
        .send(&plain_to(TG_CHAT_MAIN, "clean between expiries"))
        .expect("delivered with the kept instance");
    assert_eq!(second.message_id, "47412");
    assert_eq!(session.refreshes, 1, "a clean send must not refresh");

    // Expiry two: one more refresh, one retry, delivered.
    let third = session
        .send(&plain_to(TG_CHAT_MAIN, "after second swap"))
        .expect("delivered after the second refresh");
    assert_eq!(third.message_id, "47413");
    assert_eq!(session.refreshes, 2, "exactly one refresh per expiry");

    assert_eq!(
        hits.load(Ordering::SeqCst),
        5,
        "three attempts plus two retries; a refresh storm would add more"
    );

    // THE SWAP PATTERN, over the whole wire log: a retired token's
    // occurrences end at its expiry.
    let requests = log.lock().expect("log lock").clone();
    let token_positions = |token: &str| -> Vec<usize> {
        requests
            .iter()
            .enumerate()
            .filter(|(_, request)| request.contains(&format!("/bot{token}/")))
            .map(|(index, _)| index)
            .collect()
    };
    let a_positions = token_positions(TOKEN_EXPIRED_A);
    let b_positions = token_positions(TOKEN_ROTATED_B);
    let c_positions = token_positions(TOKEN_ROTATED_C);
    assert_eq!(
        a_positions,
        vec![0],
        "the expired token appeared exactly once, at its failed attempt"
    );
    assert_eq!(
        b_positions,
        vec![1, 2, 3],
        "the rotated token served the retry, the clean send and its own expiry"
    );
    assert_eq!(
        c_positions,
        vec![4],
        "the second rotation served the final retry"
    );
    assert!(
        a_positions.iter().max().unwrap_or(&0) < b_positions.iter().min().unwrap_or(&usize::MAX),
        "the old token must stop appearing once swapped out"
    );
    assert!(
        b_positions.iter().max().unwrap_or(&0) < c_positions.iter().min().unwrap_or(&usize::MAX),
        "each retired token must stop appearing once replaced"
    );

    // The surfaced Auth error stayed clean: the wire's description only,
    // neither token in the message.
    let auth = session
        .last_auth
        .expect("the second expiry was observed and swapped");
    assert!(
        auth.contains("Unauthorized"),
        "expected the wire's Auth description, got {auth:?}"
    );
    for token in [TOKEN_EXPIRED_A, TOKEN_ROTATED_B, TOKEN_ROTATED_C] {
        assert!(
            !auth.contains(token),
            "the Auth path must not echo credentials: {auth:?}"
        );
    }
}

/// Task 474 (the discipline half): clean sends and RateLimited refusals
/// consume no refresh — the refresh keys on the Auth class only, and the
/// SAME kept instance serves every non-expiry send (the wire still sees the
/// one clean token on every request).
#[test]
fn task474b_clean_sends_and_rate_limits_consume_no_refresh() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(TG_474_R4),
        ScriptedResponse {
            status: 429,
            reason: "Too Many Requests",
            body: RATE_LIMITED_0S_BODY.to_string(),
        },
        ScriptedResponse::ok(TG_474_R5),
    ]);
    let mut session = RefreshSession::new(url.as_str(), TOKEN_CLEAN, &[]);

    // A clean delivery: no expiry, no refresh.
    let one = session
        .send(&plain_to(TG_CHAT_MAIN, "clean one"))
        .expect("delivered");
    assert_eq!(one.message_id, "47414");
    assert_eq!(session.refreshes, 0, "no expiry, no refresh");

    // A RateLimited refusal: NOT an expiry — it surfaces typed and consumes
    // no refresh.
    let err = session
        .send(&plain_to(TG_CHAT_MAIN, "rate limited probe"))
        .expect_err("the rate limit must surface");
    assert_eq!(classify(&err), "rate_limited", "got {err:?}");
    assert_eq!(session.refreshes, 0, "RateLimited consumes no refresh");

    // The SAME kept instance serves the next delivery.
    let two = session
        .send(&plain_to(TG_CHAT_MAIN, "clean after rate limit"))
        .expect("delivered");
    assert_eq!(two.message_id, "47415");
    assert_eq!(session.refreshes, 0);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "three attempts, zero refreshes"
    );
    for request in log.lock().expect("log lock").iter() {
        assert!(
            request.contains(&format!("/bot{TOKEN_CLEAN}/sendMessage")),
            "the kept instance must authenticate with the one clean token, saw {request:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 475 — the fixtures replay without network.
// ---------------------------------------------------------------------------

/// Task 475 (determinism): the crate's committed fixtures replay through the
/// REAL receive parse path over the 127.0.0.1 loopback, twice each, and the
/// replays are deterministic: equal normalized output and byte-identical
/// serde renderings. An unexpected fixture count fails loudly, so the replay
/// table cannot silently rot.
#[test]
fn task475b_fixture_replay_is_deterministic_across_replays() {
    let paths = fixture_paths();
    assert_eq!(
        paths.len(),
        3,
        "the fixture directory changed — extend this replay table (task 475)"
    );

    let mut script = Vec::new();
    // Two full passes in fixture order, so `polls[i]` and `polls[i + half]`
    // are replays of the same fixture.
    for _ in 0..2 {
        for path in &paths {
            let body = fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("replay: cannot read {}: {e}", path.display()));
            // The committed fixtures hold a single raw update object; the
            // real `getUpdates` parse path expects the response envelope.
            // Wrap at serve time — the fixture bytes stay untouched on disk.
            let enveloped = format!(r#"{{"ok":true,"result":[{body}]}}"#);
            script.push(ScriptedResponse {
                status: 200,
                reason: "OK",
                body: enveloped,
            });
        }
    }
    let (url, hits, log) = loopback_server(script);
    assert!(
        url.starts_with("http://127.0.0.1:"),
        "the replay is host-local: {url}"
    );
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());

    let mut polls = Vec::new();
    for _ in 0..(paths.len() * 2) {
        polls.push(
            adapter
                .receive(Duration::from_secs(0))
                .expect("replay poll"),
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        paths.len() * 2,
        "one poll per replay"
    );
    for request in log.lock().expect("log lock").iter() {
        assert!(
            request.contains("getUpdates"),
            "expected a getUpdates poll, saw {request:?}"
        );
    }

    // Determinism: replaying the same fixture through the same parse path
    // yields an equal Vec<InboundMessage> AND a byte-identical serde
    // rendering, twice over; each committed fixture carries one update.
    let half = paths.len();
    for index in 0..half {
        assert_eq!(
            polls[index],
            polls[index + half],
            "replay {index}: the parse path must be deterministic"
        );
        let first = serde_json::to_string(&polls[index]).expect("the poll serializes");
        let second = serde_json::to_string(&polls[index + half]).expect("the poll serializes");
        assert_eq!(
            first, second,
            "replay {index}: the serde rendering must be byte-identical"
        );
        assert_eq!(
            polls[index].len(),
            1,
            "fixture {index}: the committed fixture carries one update"
        );
    }
}

/// Task 475 (the dedup keys and the read-only pin): the committed fixtures'
/// update ids and message ids — the keys a re-polling caller dedups on (the
/// telegram re-delivery residual risk) — are distinct across the set; the
/// replay's normalized message ids are the files' message ids (the parse
/// path consumed the real bytes); and the replay leaves every fixture file's
/// bytes untouched.
#[test]
fn task475b_fixture_replay_pins_dedup_keys_and_leaves_fixtures_untouched() {
    let paths = fixture_paths();
    assert!(
        !paths.is_empty(),
        "fixtures must exist for the replay so this test cannot pass vacuously"
    );

    let mut before: Vec<(PathBuf, Vec<u8>, u64, i64)> = Vec::new();
    for path in &paths {
        let bytes = fs::read(path)
            .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", path.display()));
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|e| panic!("fixtures: {} must be real JSON: {e}", path.display()));
        let update_id = value["update_id"].as_u64().expect("an update_id");
        let message_id = value["message"]["message_id"]
            .as_i64()
            .expect("a message_id");
        before.push((path.clone(), bytes, update_id, message_id));
    }

    let update_ids: Vec<u64> = before.iter().map(|(_, _, id, _)| *id).collect();
    let message_ids: Vec<i64> = before.iter().map(|(_, _, _, id)| *id).collect();
    let mut unique_updates = update_ids.clone();
    unique_updates.sort_unstable();
    unique_updates.dedup();
    assert_eq!(
        unique_updates.len(),
        update_ids.len(),
        "update ids must be distinct dedup keys"
    );
    let mut unique_messages = message_ids.clone();
    unique_messages.sort_unstable();
    unique_messages.dedup();
    assert_eq!(
        unique_messages.len(),
        message_ids.len(),
        "message ids must be distinct dedup keys"
    );

    // Replay through the real parse path; the normalized message id is the
    // file's message id. The fixtures hold raw update objects, so wrap each
    // in the real `getUpdates` response envelope at serve time.
    let script: Vec<ScriptedResponse> = before
        .iter()
        .map(|(_, bytes, _, _)| ScriptedResponse {
            status: 200,
            reason: "OK",
            body: format!(
                r#"{{"ok":true,"result":[{}]}}"#,
                String::from_utf8(bytes.clone()).expect("fixtures are utf-8")
            ),
        })
        .collect();
    let (url, hits, log) = loopback_server(script);
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    for (index, (_, _, _, message_id)) in before.iter().enumerate() {
        let poll = adapter
            .receive(Duration::from_secs(0))
            .expect("replay poll");
        assert_eq!(poll.len(), 1, "fixture {index}: one update");
        assert_eq!(
            poll[0].message_id,
            message_id.to_string(),
            "fixture {index}: the parse path must have consumed the real bytes"
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        before.len(),
        "one poll per fixture"
    );
    assert!(!log.lock().expect("log lock").is_empty());

    // The replay is read-only: every fixture file's bytes are unchanged.
    for (path, bytes, _, _) in &before {
        let after = fs::read(path)
            .unwrap_or_else(|e| panic!("fixtures: cannot re-read {}: {e}", path.display()));
        assert_eq!(
            bytes,
            &after,
            "{} was modified by the replay",
            path.display()
        );
    }
}

// ---------------------------------------------------------------------------
// Task 476 — the platform-4 decision table, side B, published and pinned.
// ---------------------------------------------------------------------------

/// Task 476: the side-B decision table is a real snapshot — ten rows, ids
/// 471–480 in order, each row naming side-B pinning tests that exist in this
/// file, the module docs carrying the prose mirror, the whole thing
/// serde-published, and the rows re-checked against the real seams.
#[test]
fn task476b_platform4_decision_table_side_b_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave4_platforms_b.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // Shape: ten rows, ids exactly 471..=480, in order, every pinning test
    // real.
    assert_eq!(table.len(), 10, "platform-4 covers exactly tasks 471-480");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (471..=480).collect();
    assert_eq!(ids, expected, "the table must cover 471-480 in order");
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
                test.starts_with(&format!("task{}b_", row.task)),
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

    // The module docs carry the prose mirror: one "Task NNN —" entry per
    // task (the doc-list prose rule, no bullets).
    for id in 471..=480u16 {
        assert!(
            docs.contains(&format!("Task {id} —")),
            "the docs table is missing the prose entry for task {id}"
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(
        table, restored,
        "the published table must round-trip verbatim"
    );

    // Reality pins, row by row (the side-B counterparts of side A's):
    //
    // - the 471 row: two adapters cohabit one registry;
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("the real adapter registers");
    registry
        .register(Box::new(ScriptedPeer::new(SECOND_PEER_NAME)))
        .expect("the second adapter registers");
    assert_eq!(registry.len(), 2, "the 471 row's cohabitation moved");
    assert!(registry.get(NAME).is_ok() && registry.get(SECOND_PEER_NAME).is_ok());
    //
    // - the 472 row: the Transport class is the typed trigger and the
    //   contract still gains no failover member;
    assert_eq!(
        classify(&PlatformError::Transport("probe".into())),
        "transport"
    );
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        "fn failover",
        "fn fallback",
        "fn with_backup",
        "fn switch_to",
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the 472 row's no-failover-member pin moved — revisit the table"
        );
    }
    //
    // - the 473 row: the OUTBOUND contract carries no sequence field (the
    //   outbound order is the caller's issue order);
    let outbound = serde_json::to_value(plain_to("wave4b-c476", "keys probe")).expect("serializes");
    let mut outbound_keys: Vec<String> = outbound
        .as_object()
        .expect("OutboundMessage serializes to an object")
        .keys()
        .cloned()
        .collect();
    outbound_keys.sort();
    assert_eq!(
        outbound_keys,
        ["chat", "media", "reply", "text"],
        "the outbound contract grew a field — revisit the 473 row"
    );
    //
    // - the 474 row: a rotated table still loads through the real loader;
    let creds = load_credentials(
        &json!({"platforms": {"telegram": {"token": "SyNtH-476b-rotated"}}}),
        NAME,
    )
    .expect("a well-formed table loads")
    .expect("the telegram row is present");
    assert_eq!(
        creds.token, "SyNtH-476b-rotated",
        "the 474 row's swap seam moved"
    );
    //
    // - the 475 row: the replay inputs exist;
    assert!(
        !fixture_paths().is_empty(),
        "the 475 row's replay inputs vanished"
    );
    //
    // - the 477 row: the named blockers are still in place;
    let discord_src = fs::read_to_string(crate_dir().join("src").join("discord.rs"))
        .expect("discord.rs is part of the audited tree");
    assert!(
        discord_src.contains("gateway websocket"),
        "the 477 row's discord blocker moved — revisit the table"
    );
    let slack_src = fs::read_to_string(crate_dir().join("src").join("slack.rs"))
        .expect("slack.rs is part of the audited tree");
    assert!(
        slack_src.contains("webhook endpoint"),
        "the 477 row's slack blocker moved — revisit the table"
    );
    //
    // - the 478 row: the stripper drops this file's docs (the audit audits
    //   code, not prose) and keeps this file's code;
    let stripped = strip_line_comments(this);
    assert!(
        stripped.len() < this.len(),
        "the stripper must drop this file's comments"
    );
    assert!(
        stripped.contains("struct ScriptedPeer"),
        "the stripper must keep this file's code"
    );
    //
    // - the 479 row: the scanner still fires on a runtime-assembled control;
    let probe = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&probe).is_empty(),
        "the 479 row's scanner went blind"
    );
    //
    // - the 480 row: the limits and risks sections exist.
    assert!(
        docs.contains("## Limits (task 480)") && docs.contains("## Residual risks (task 480)"),
        "the 480 row's docs moved"
    );
}

// ---------------------------------------------------------------------------
// Task 477 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Task 477 (the blocked-method table): every blocked method refuses with
/// its NAMED blocker BEFORE the wire. One loopback listener stands by; not
/// one of the calls below may construct a request (the hit count stays
/// zero) — a refusal after the wire would mean a fake success path, which
/// the blockers are not. The one no-wire Ok path is telegram's DOCUMENTED
/// offline upload handle.
#[test]
fn task477b_blocked_methods_name_their_blockers_before_the_wire() {
    let (url, hits, _log) = loopback_server(vec![]);

    // discord: the gateway-ws receive blocker, the multipart upload blocker,
    // and the media-in-send rejection, each naming its blocker.
    let discord = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    expect_blocked(
        discord.receive(Duration::from_secs(0)),
        "transport",
        "gateway websocket",
        "discord receive",
    );
    expect_blocked(
        discord.upload_media(&with_media("471").media[0]),
        "transport",
        "multipart upload not wired",
        "discord upload_media",
    );
    expect_blocked(
        discord.send(&with_media("471")),
        "invalid_input",
        "multipart path",
        "discord send with media",
    );

    // slack: the events-api receive blocker, the upload-flow blocker, and
    // the media-in-send rejection.
    let slack = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    expect_blocked(
        slack.receive(Duration::from_secs(0)),
        "transport",
        "webhook endpoint",
        "slack receive",
    );
    expect_blocked(
        slack.upload_media(&with_media("C471").media[0]),
        "transport",
        "upload flow not wired",
        "slack upload_media",
    );
    expect_blocked(
        slack.send(&with_media("C471")),
        "invalid_input",
        "multipart upload flow",
        "slack send with media",
    );

    // matrix, unauthenticated: receive, upload and download refuse with the
    // typed Auth refusal BEFORE any request.
    let matrix = MatrixAdapter::new(url.as_str());
    expect_blocked(
        matrix.receive(Duration::from_secs(0)),
        "auth",
        "not logged in",
        "matrix receive (unauthenticated)",
    );
    expect_blocked(
        matrix.upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![4, 7, 7],
            filename: "x.bin".into(),
        }),
        "auth",
        "not logged in",
        "matrix upload_media (unauthenticated)",
    );
    expect_blocked(
        matrix.download_media(&MediaId("mxc://example.org/media".into())),
        "auth",
        "not logged in",
        "matrix download_media (unauthenticated)",
    );

    // telegram (shipped truth): MORE than one attached media item is
    // rejected by the body builder before the wire ("exactly one media
    // item"), and upload_media REFUSES standalone uploads with the typed
    // attach-to-send error — one attached item is the REAL multipart path,
    // not a refusal.
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let mut two_media = with_media(TG_CHAT_MAIN);
    two_media.media.push(MediaUpload {
        kind: MediaKind::Image,
        data: vec![4, 7, 7],
        filename: "second.png".into(),
    });
    expect_blocked(
        telegram.send(&two_media),
        "invalid_input",
        "exactly one media item",
        "telegram send with two media items",
    );
    expect_blocked(
        telegram.upload_media(&with_media(TG_CHAT_MAIN).media[0]),
        "invalid_input",
        "no standalone media upload",
        "telegram upload_media",
    );
    let refusal = telegram
        .upload_media(&with_media(TG_CHAT_MAIN).media[0])
        .unwrap_err()
        .to_string();
    assert!(
        refusal.contains("attach media to send()"),
        "the refusal names the real multipart path: {refusal:?}"
    );

    // THE PIN: not one of the calls above constructed a request.
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "a blocked method must refuse before the wire"
    );
}

/// Task 477 (the real-caller walk): every real adapter answers at least one
/// REAL call — a live operation through its real API, never a mere
/// registration. Telegram executes a real send over the wire (upload_media
/// itself refuses standalone uploads — the typed refusal is pinned in the
/// blocked-methods test); discord executes a real DELETE over the wire
/// (204); matrix executes a real login over the wire (the token stored and
/// returned); slack executes the real signature machinery (fresh timestamp,
/// wrong signature, the constant-time compare still run).
#[test]
fn task477b_each_adapter_answers_at_least_one_real_call() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(TG_477B_OK),
        ScriptedResponse {
            status: 204,
            reason: "No Content",
            body: String::new(),
        },
        ScriptedResponse::ok(MATRIX_LOGIN_B),
    ]);

    // telegram: a real send through the wire (the default-policy adapter is
    // fine here: the scripted call succeeds on the first attempt).
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let receipt = telegram
        .send(&plain_to(TG_CHAT_MAIN, "task477b real-call probe"))
        .expect("a real send through the wire");
    assert_eq!(
        receipt,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT_MAIN.into(),
            message_id: "47771".into(),
        },
        "the send's receipt is the typed MessageRef"
    );

    // discord: a real DELETE through the wire.
    let discord = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    discord
        .delete(&MessageRef {
            platform: "discord".into(),
            chat: "471".into(),
            message_id: "99".into(),
        })
        .expect("delete through the wire");

    // matrix: a real login through the wire; the token is stored and
    // returned.
    let mut matrix = MatrixAdapter::new(url.as_str());
    let token = matrix
        .login("@wave4b:example.org", "wave4b-477-password") // synthetic test fixture, not a credential
        .expect("login over the loopback");
    assert_eq!(
        token, "syt_wave4b_477",
        "the login response's access token must be stored and returned"
    );

    // slack: the signature machinery really runs.
    let slack = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str())
        .with_signing_secret("wave4b-signing-secret");
    let ts = now_secs().to_string();
    let err = slack
        .verify_signature(
            &ts,
            SLACK_EVENT_BODY,
            "v0=0000000000000000000000000000000000000000000000000000000000000000",
        )
        .expect_err("a wrong signature must refuse");
    assert!(
        matches!(err, PlatformError::Auth(ref message) if message == "signature mismatch"),
        "got {err:?}"
    );

    // The three wire calls are real requests with real methods and paths.
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "one telegram send, one discord delete and one matrix login must have \
         reached the wire"
    );
    let requests = log.lock().expect("log lock").clone();
    assert!(
        requests[0].contains("POST") && requests[0].contains("/sendMessage"),
        "expected the telegram sendMessage, saw {:?}",
        requests[0]
    );
    assert!(
        requests[1].contains("DELETE") && requests[1].contains("/channels/471/messages/99"),
        "expected the discord delete, saw {:?}",
        requests[1]
    );
    assert!(
        requests[2].contains("POST") && requests[2].contains("/login"),
        "expected the matrix login, saw {:?}",
        requests[2]
    );
}

// ---------------------------------------------------------------------------
// Task 478 — the no-stand-in audit (comments skipped).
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

/// The real-impl marker (assembled, so this file's source carries the phrase
/// only on the peer's actual impl line and the count assertion counts one).
const IMPL_NEEDLE: &str = concat!("impl PlatformAdapter ", "for");

/// Task 478: the wave-4 test deliverables (side A and this side-B file,
/// comments stripped) are free of stand-in markers — every path that exists
/// in them is a real path; the doubles are REAL trait implementors, not a
/// framework's constructs, and no mock framework exists at all (dev-deps
/// empty); the doubles are unreachable from production code; and the two
/// files duplicate no test name in either direction (collected dynamically,
/// so renaming side A's tests is safe).
#[test]
fn task478b_no_standin_audit_comments_skipped() {
    let side_a_path = crate_dir().join("tests").join("wave4_platforms.rs");
    let side_a = fs::read_to_string(&side_a_path)
        .unwrap_or_else(|e| panic!("the audit reads side A: {}: {e}", side_a_path.display()));
    let side_b = include_str!("wave4_platforms_b.rs");

    // (1) Comments skipped, both files: no stand-in marker survives the
    // strip in non-comment code.
    for (name, source) in [
        ("wave4_platforms.rs (side A)", side_a.as_str()),
        ("wave4_platforms_b.rs (side B)", side_b),
    ] {
        let code = strip_line_comments(source).to_lowercase();
        assert!(
            code.len() < source.len(),
            "the stripper must drop {name}'s comments"
        );
        for needle in STANDIN_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-stand-in audit (task 478): {name} contains {needle:?} in non-comment code \
                 — every path that exists must be a real path"
            );
        }
    }

    // (2) The stripper is load-bearing: code content survives it.
    let stripped_b = strip_line_comments(side_b);
    assert!(
        stripped_b.contains("struct ScriptedPeer"),
        "the stripper must keep this file's code"
    );
    assert!(
        stripped_b.contains(IMPL_NEEDLE),
        "the stripper must keep this file's code"
    );

    // (3) The doubles are REAL trait implementors — exactly one real impl
    // here — and no stand-in framework exists at all (dev-deps are empty;
    // the fs channel is the only cross-crate access).
    assert_eq!(
        side_b.matches(IMPL_NEEDLE).count(),
        1,
        "side B defines exactly one scripted double, as a real trait impl"
    );
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev = toml.split("[dev-dependencies]").nth(1).unwrap_or("");
    assert!(
        dev.trim().is_empty(),
        "no stand-in framework may exist: dev-dependencies declares {dev:?}"
    );

    // (4) The doubles are unreachable from production code: the crate's
    // sources never name this file's double.
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw);
        assert!(
            !code.contains("ScriptedPeer"),
            "the scripted double must be unreachable from production code: {}",
            path.display()
        );
    }

    // (5) The wave's two files duplicate no test name in either direction.
    let side_a_names = test_names_in(&side_a);
    let side_b_names = test_names_in(side_b);
    assert!(
        !side_a_names.is_empty(),
        "side A must declare task-prefixed tests"
    );
    assert!(
        !side_b_names.is_empty(),
        "side B must declare task-prefixed tests"
    );
    for name in &side_b_names {
        assert!(
            !side_a.contains(&format!("fn {name}(")),
            "side A must not duplicate side B's test {name}"
        );
    }
    for name in &side_a_names {
        assert!(
            !side_b.contains(&format!("fn {name}(")),
            "side B must not duplicate side A's test {name}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 479 — the secret scan for platform-4 fixtures (markers respected).
// ---------------------------------------------------------------------------

/// Task 479: the crate's real `tests/fixtures/`, this file's recorded wire
/// bodies, and the file itself are credential-free. Proof order: (1)
/// positive controls (runtime-assembled, so no live-shaped literal exists in
/// this file's source); (2) negative controls, the marker convention
/// (case-insensitive) and its load-bearing proof; (3) the crate's fixtures
/// (real JSON, scanned clean); (4) this file's recorded bodies and the file
/// itself; (5) no environment reads (task 347 pins the cross-file count).
#[test]
fn task479b_secret_scan_markers_respected() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled.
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
    let probe_github = format!("{}{}", concat!("gh", "p_"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&probe_github).is_empty(),
        "the scanner must flag a GitHub PAT"
    );
    let probe_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890");
    assert!(
        !scan_text(&probe_header).is_empty(),
        "the scanner must flag a header credential"
    );
    let probe_bot = format!(
        "{}:{}{}",
        "12345678",
        concat!("A", "A"),
        "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6"
    );
    assert!(
        !scan_text(&probe_bot).is_empty(),
        "the scanner must flag a Bot-API-shaped token"
    );
    let probe_pem = format!("{}{}{}", "-----", "BEGIN ", "PRIVATE KEY");
    assert!(
        !scan_text(&probe_pem).is_empty(),
        "the scanner must flag a private-key block"
    );

    // (2) Negative controls: prose with needle-shaped fragments stays clean
    // (the token-boundary rule); the synthetic-marker convention is
    // respected case-insensitively and is LOAD-BEARING (removing the marker
    // makes the scan fire).
    assert!(
        scan_text("keep sk-learn and task-479b and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{probe_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );
    let mixed_case = format!("{probe_key} SyNtH fixture");
    assert!(
        scan_text(&mixed_case).is_empty(),
        "the marker check must be case-insensitive"
    );
    let unmarked = format!("{probe_key} nothing special here");
    assert!(
        !scan_text(&unmarked).is_empty(),
        "removing the marker must make the scan fire"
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
        TG_471_OK,
        TG_471_SEQ_A,
        TG_471_SEQ_B,
        TG_473_A1,
        TG_473_B1,
        TG_473_A2,
        TG_473_B2,
        TG_473_M1,
        TG_473_M2,
        TG_474_R1,
        TG_474_R2,
        TG_474_R3,
        TG_474_R4,
        TG_474_R5,
        UNAUTHORIZED_BODY,
        RATE_LIMITED_0S_BODY,
        MATRIX_LOGIN_B,
        MATRIX_SYNC_B,
        SLACK_EVENT_BODY,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "the recorded wire body must be credential-free (task 479)"
        );
    }
    let this = include_str!("wave4_platforms_b.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 479)"
    );

    // (5) No environment reads: task 347 pins the cross-file env-read count
    // at the documented guard reads in the earlier files; the only env! use
    // here is the compile-time CARGO_MANIFEST_DIR.
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count"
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
/// APIs so the docs cannot silently rot: the registry's immutability, the
/// credential and outbound contract shapes, the seven-member trait surface,
/// the loopback bind, and the environment-read pin.
#[test]
fn task480b_limits_and_residual_risks_side_b_documented_and_pinned() {
    let this = include_str!("wave4_platforms_b.rs");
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

    // Every documented limit names a claim re-checked below.
    for anchor in [
        "caller-side patterns defined in this file",
        "no removal or replace",
        "in-memory only",
        "plain HTTP/1.1",
        "reads no environment variables",
        "dev-deps are empty",
        "deferred — agent execution disabled",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    for anchor in [
        "re-delivers unconfirmed updates",
        "double-prefix the r0 root",
        "renaming side A's tests is safe",
        "The decision table is a snapshot",
        "shape-based",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // (1) The registry stores one adapter per name and has NO removal,
    // replace or swap: a credential swap rebuilds the session, it cannot
    // mutate a registration.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in ["fn unregister", "fn remove", "fn replace", "fn swap"] {
        assert!(
            !adapter_src.contains(needle),
            "the documented registry-immutability limit rotted: adapter.rs now has {needle:?}"
        );
    }

    // (2) Credentials carry no expiry metadata (the refresh keys on the
    // wire's Auth refusal only), and the outbound contract carries no
    // sequence field (the outbound order is the caller's issue order).
    let creds = serde_json::to_value(&Credentials {
        token: "SyNtH-480b".into(), // synthetic test fixture, not a credential
        signing_secret: None,
    })
    .expect("Credentials serialize");
    let mut cred_keys: Vec<String> = creds
        .as_object()
        .expect("Credentials serialize to an object")
        .keys()
        .cloned()
        .collect();
    cred_keys.sort();
    assert_eq!(
        cred_keys,
        ["signing_secret", "token"],
        "Credentials grew a field — revisit the limits docs"
    );
    assert!(
        !cred_keys.iter().any(|key| key.contains("expir")),
        "no expiry metadata may exist on Credentials"
    );
    let outbound = serde_json::to_value(plain_to("wave4b-c480", "keys probe")).expect("serializes");
    let mut outbound_keys: Vec<String> = outbound
        .as_object()
        .expect("OutboundMessage serializes to an object")
        .keys()
        .cloned()
        .collect();
    outbound_keys.sort();
    assert_eq!(
        outbound_keys,
        ["chat", "media", "reply", "text"],
        "OutboundMessage grew a field — revisit the limits docs"
    );

    // (3) The contract stays the seven-member trait: one dyn handle answers
    // every member.
    let peer = ScriptedPeer::new("wave4b-surface");
    let handle: &dyn PlatformAdapter = &peer;
    assert_eq!(handle.name(), "wave4b-surface");
    let sent = handle
        .send(&plain_to("wave4b-c480", "surface probe"))
        .expect("send");
    let edited = handle
        .edit(&sent, &plain_to("wave4b-c480", "edited"))
        .expect("edit");
    handle.delete(&edited).expect("delete");
    assert!(
        handle
            .receive(Duration::from_secs(0))
            .expect("receive")
            .is_empty(),
        "the scripted receive drains empty"
    );
    let media = handle
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![],
            filename: "surface.bin".into(),
        })
        .expect("upload_media");
    handle.download_media(&media).expect("download_media");

    // (4) The loopback helper binds 127.0.0.1 only — nothing egresses.
    let (url, hits, _log) = loopback_server(vec![]);
    assert!(
        url.starts_with("http://127.0.0.1:"),
        "the loopback binds host-local only: {url}"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // (5) No environment reads (task 347's cross-file pin).
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count"
    );
}

/// Task 480 (the tripwire): matrix.rs's `receive`, `upload_media` and
/// `download_media` currently re-prepend the r0 root their `url()` helper
/// already adds, so the wire path doubles and a real homeserver answers
/// M_NOT_FOUND. This test pins the FIXED behavior — exactly one root per
/// wire path, parsing intact — and stays ignored until the source fix
/// lands.
#[test]
#[ignore = "GAP (task 480): matrix.rs receive/upload_media/download_media re-prepend the \
           /_matrix/client/r0 root that url() already adds (the double-path defect \
           documented under residual risks; a real homeserver answers M_NOT_FOUND). \
           Build the single-prefix fix in matrix.rs (drop the manual prefix at the \
           three call sites), then un-ignore this tripwire — it drives a real login \
           and sync over the loopback and pins exactly one root occurrence per wire \
           path"]
fn task480b_gap_matrix_wire_paths_single_prefix() {
    let (url, hits, log) = loopback_server(vec![
        ScriptedResponse::ok(MATRIX_LOGIN_B),
        ScriptedResponse::ok(MATRIX_SYNC_B),
    ]);
    let mut matrix = MatrixAdapter::new(url.as_str());
    matrix
        .login("@wave4b:example.org", "wave4b-480-password") // synthetic test fixture, not a credential
        .expect("login over the loopback");
    let inbound = matrix
        .receive(Duration::from_secs(0))
        .expect("sync after the fix");
    assert_eq!(inbound.len(), 1, "the sync must still parse after the fix");
    assert_eq!(
        inbound[0].message_id, "$g1:example.org",
        "the timeline event must still normalize after the fix"
    );

    // THE FIX, pinned: exactly ONE r0 root per wire path.
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(hits.load(Ordering::SeqCst), 2, "a login and a sync");
    assert!(
        requests[1].contains("/sync"),
        "expected the sync GET, saw {:?}",
        requests[1]
    );
    assert_eq!(
        requests[1].matches("/_matrix/client/r0").count(),
        1,
        "the sync path must carry the r0 root exactly once, saw {:?}",
        requests[1]
    );
}
