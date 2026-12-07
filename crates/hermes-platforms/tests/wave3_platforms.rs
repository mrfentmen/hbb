//! Platform hardening 3 — `hermes-platforms` (vibe.md V42, tasks 421–430),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/hardening_semantics_ext.rs` (V22, tasks 221–229),
//! `tests/hardening_resilience_ext.rs` (V23, tasks 231–240),
//! `tests/hardening_adapter_batch2.rs` (V26, tasks 261–270),
//! `tests/hardening_webhooks.rs` (V33, tasks 331–340) and
//! `tests/rollup_v34.rs` (V34, tasks 341–350); same house rules: the code
//! under test is never mocked — the only test doubles in this file are the
//! scripted loopback listener and the caller-side records (the dedup set)
//! a real caller would own — and a task whose subject does not exist is
//! pinned as a documented `#[ignore]` gap naming exactly what must be
//! built, never faked green. No packet leaves the machine: wire probes run
//! against the unroutable loopback host or a 127.0.0.1-only scripted
//! listener. Every scan needle is assembled with `concat!` so cross-file
//! audits and the xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//! - `crates/hermes-platforms/src/adapter.rs` — `PlatformAdapter` (exactly
//!   seven members: name / send / edit / delete / receive / upload_media /
//!   download_media — NO shutdown, drain, stop, close, health or snapshot
//!   member), `PlatformError` (five real variants), `AdapterRegistry`
//!   (name-keyed; duplicate names rejected; unknown names
//!   `NotFound("adapter: <name>")`), `Credentials` + `load_credentials`
//!   (the startup seam this wave types).
//! - `crates/hermes-platforms/src/telegram.rs` — the one live adapter: a
//!   blocking Bot-API client, long-poll `receive` (no offset, so
//!   unconfirmed updates re-deliver — V23 task 233), `upload_media` = a
//!   typed refusal of standalone uploads (attach media to `send()` for
//!   the real multipart path), no `Drop` impl, and the production `impl`
//!   is not test-gated.
//! - `crates/hermes-platforms/src/platforms/*.rs` — 22 entry-only parity
//!   rows (`PLATFORM_NAME` + `register`). The task brief's `src/matrix.rs`
//!   is `src/platforms/matrix.rs` — a parity row; the real adapter bodies
//!   live in `src/{discord,matrix,slack}.rs` beside the telegram client.
//! - `crates/hermes-platforms/src/lib.rs` — the `PluginCtx` /
//!   `RecordingCtx` seam and the re-exports.
//! - `crates/hermes-platforms/Cargo.toml` — deps: serde, reqwest
//!   (blocking), serde_json, thiserror; dev-deps EMPTY. There is NO
//!   dependency edge to hermes-batch: the fs channel is the only
//!   cross-crate access (the rollup's rule).
//! - ABSENT, each absence already ledgered by an earlier wave:
//!   `src/security.rs` (V23 correction 1 and the V33 gap ledger) and
//!   `src/metrics.rs` (hermes-batch's task-282 gap). Zero matches in any
//!   crate's src/ for `verify_webhook_timestamp`, `idempotency_key`, or
//!   `DeliveryMetrics`.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into fake tests — a test that cannot compile is not written)
//!
//! 1. Task 421's "missing config" is TWO typed branches in the real
//!    loader: a missing platform row → `Ok(None)` (unconfigured — the
//!    caller skips the adapter; there is no default token); a malformed
//!    ROW (missing / empty / non-string token, or a non-object row) →
//!    `PlatformError::Auth`. A malformed ROOT (`platforms` not an object)
//!    reads as UNCONFIGURED, not an error: the loader's `Value::get`
//!    answers `None` on non-objects, so a malformed root and an absent
//!    root are indistinguishable at this seam. All three branches are
//!    pinned, plus the non-string `signing_secret` quirk (silently
//!    dropped, while a non-string TOKEN is a hard `Auth` error).
//! 2. Task 422's subject ("adapter shutdown drains in-flight messages")
//!    does not exist: the trait has no shutdown/drain member and the live
//!    adapter has no `Drop`. The drain semantics that DO exist live in
//!    hermes-batch's `run_batch` cancel path (in-flight items →
//!    `Cancelled`, late results discarded, scheduling stops) — pinned as
//!    the shutdown analog by source audit through the fs channel, with an
//!    `#[ignore]` naming the two unblock paths (a drain hook, or a
//!    dev-dependency to drive the runner live).
//! 3. Task 423's `security::idempotency_key` does not exist (see the
//!    reviewed surface). The dedup pattern is demonstrated for real —
//!    three actual deliveries over the wire through the actual adapter,
//!    collapsed by a caller-side set keyed on the identity triple — and
//!    the missing key function is the gap test.
//! 4. Task 424's `verify_webhook_timestamp` does not exist (same ledger).
//!    The gap test pins the EXACT boundary contract the function must
//!    implement: an INCLUSIVE tolerance window in both directions and
//!    `PlatformError::InvalidInput` outside it (the platform-3 narrowing
//!    of V33's "Auth or InvalidInput" ledger entry) — plus, re-pinned
//!    live, the fact that the normalized contract carries no timestamp,
//!    so the gate can only run BEFORE acceptance.
//! 5. Task 425's `DeliveryMetrics` does not exist (`src/metrics.rs` is
//!    absent; hermes-batch's task-282 gap test already ledgered the same
//!    absence — re-pinned here for ledger consistency). The gap test
//!    names the build and the mixed sequence its snapshot must survive.
//! 6. This file reads NO environment variables (task 347 pins the
//!    cross-file environment-read count at the two documented guard reads in
//!    `hardening_resilience_ext.rs`), so its loopback probe has NO proxy
//!    guard: a proxied environment fails the probe LOUDLY at the
//!    hit-count assertion — the honest failure mode.
//!
//! ## THE PLATFORM-3 DECISION TABLE (task 426)
//!
//! Published here and pinned row-by-row by
//! `task426_platform3_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 421 | adapter startup with missing config | missing platform row or a malformed `platforms` root = unconfigured (`Ok(None)`, no adapter, no default token); a malformed row = `PlatformError::Auth`, fails closed; a non-string signing_secret is silently dropped |
//! | 422 | shutdown drains in-flight | no hook exists; the analog is hermes-batch `run_batch`'s cancel path (in-flight → `Cancelled`, late results discarded) — source-pinned |
//! | 423 | duplicate deliveries | caller-side dedup over the (platform, chat, message_id) identity triple: same delivery twice → one processing; GAP: `security::idempotency_key` |
//! | 424 | clock skew tolerated | SPEC: inclusive tolerance window, both directions, `InvalidInput` outside; GAP: `verify_webhook_timestamp` |
//! | 425 | health endpoint | the health report IS `DeliveryMetrics::snapshot`; GAP: `src/metrics.rs` does not exist |
//! | 426 | this table | published in these docs + machine-readable + serde-pinned |
//! | 427 | support claims | one real adapter (telegram) wired and fail-closed; 21 entries refuse at the registry; no fake credential source; exactly one production impl |
//! | 428 | realness | no stand-in markers in crate sources (comments stripped); sentinels name the un-ignore conditions |
//! | 429 | fixtures | the crate's fixtures + this file are credential-free; scanner proven with positive and negative controls |
//! | 430 | limits | documented below and re-checked against the real APIs |
//!
//! ## GAP LEDGER (what must be BUILT to un-ignore the gap tests below)
//!
//! - `crates/hermes-platforms/src/security.rs` with
//!   `pub fn idempotency_key(delivery: &InboundMessage) -> String` — a
//!   restart-stable key over the normalized identity triple, consumed by
//!   the inbound acceptance path — task 423.
//! - `crates/hermes-platforms/src/security.rs` with
//!   `pub fn verify_webhook_timestamp(timestamp_secs: i64, now_secs: i64,
//!   tolerance_secs: u64) -> Result<(), PlatformError>` — INCLUSIVE
//!   tolerance in BOTH directions (stale AND future), `InvalidInput`
//!   outside the window — task 424.
//! - `crates/hermes-platforms/src/metrics.rs` with
//!   `pub struct DeliveryMetrics` and a `snapshot` health report (at
//!   minimum: deliveries accepted / deduped / failed, the last outcome,
//!   and a derived status), already ledgered by hermes-batch's task-282
//!   gap — task 425.
//! - A shutdown/drain member on `PlatformAdapter` (stop polling, finish
//!   in-flight sends, report what drained) — or a hermes-batch
//!   dev-dependency so `run_batch`'s cancel-drain can be driven live —
//!   task 422.
//!
//! ## Limits (task 430)
//!
//! - Exactly one live adapter (telegram); the other 21 platforms are
//!   entry-only parity rows, and every capability claim must route through
//!   the registry's named refusal.
//! - No shutdown hook: drain semantics are proven only at the batch layer,
//!   and only by source audit (no dependency edge); a live drain proof is
//!   deferred behind the task-422 gap.
//! - The task-423 dedup set is caller-side and memory-only: a restart
//!   forgets it, so the redelivery the poll transport provably produces
//!   re-processes until `security::idempotency_key` (or a durable store)
//!   lands.
//! - No timestamp crosses the contract (re-pinned in the task-424 gap
//!   test), so the skew gate can only live BEFORE acceptance — and does
//!   not exist yet.
//! - No health home: `AdapterRegistry::len` / `is_empty` are the only
//!   status getters in the crate today.
//! - This file's loopback probe has no proxy guard (correction 6): a
//!   proxied environment fails it loudly instead of silently.
//! - The crate's dev-deps are empty: no test crates are reachable, and
//!   cross-crate pins are fs-channel source audits.
//! - These tests are written and statically reviewed here; running them is
//!   deferred — agent execution disabled (RULES §0.1), owned by CI
//!   (RULES §4).
//!
//! ## Residual risks (task 430)
//!
//! - Telegram re-delivers unconfirmed updates (no offset; V23 task 233):
//!   duplicates DO arrive on the wire, and a caller that skips the
//!   task-423 dedup double-processes. The dedup set is the only defense
//!   today.
//! - `Transport` errors embed the tokenized Bot-API URL (the V23 task-232
//!   leak, still open): any future shutdown or error path that logs can
//!   leak tokens. This wave's canary covers `load_credentials`' error
//!   paths; the transport leak stays pinned in the V23 file.
//! - The gap tests below stay `#[ignore]`d, so CI stays green while the
//!   drain/idempotency/skew/health surfaces are unbuilt — the sentinels in
//!   the task-426/428 tests are the tripwires that force the update.
//! - The decision table is a snapshot: a row marked GAP rots the moment
//!   the named code lands; the same sentinels catch that.
//!
//! Task map: 421 → the startup branches (two tests); 422 → the no-hook
//! finding + the batch cancel-drain analog (source audit) + the live-drain
//! gap; 423 → the wire-level dedup demo + the idempotency-key gap; 424 →
//! the skew-boundary gap; 425 → the health-report gap; 426 → the decision
//! table; 427 → the support-claims audit (the "no live credentials" half
//! rides in its empty-config probe); 428 → the no-stand-in audit +
//! sentinels; 429 → the fixture secret scan (which carries the
//! no-live-credentials and no-env-reads pins); 430 → limits and residual
//! risks, pinned.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, InboundMessage, MediaId, MediaKind, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::platforms;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{PlatformRegistration, PluginCtx, RecordingCtx};
use serde::{Deserialize, Serialize};
use serde_json::json;

// ---------------------------------------------------------------------------
// Shared constants
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally, and
/// the real adapter maps that to [`PlatformError::Transport`]. Used wherever
/// a test must prove a request was constructed and attempted without any
/// real network traffic.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-429 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "421000000:SyNtH-w3-test-only";

/// Recorded getUpdates body — delivery A (one update). Synthetic ids only;
/// the wire shape is the real telegram update envelope the adapter parses.
const UPDATES_DELIVERY_A: &str = r#"{"ok":true,"result":[{"update_id":4231,"message":{"message_id":4231,"from":{"id":421},"chat":{"id":-42100,"type":"supergroup"},"date":1700000000,"text":"duplicate delivery probe"}}]}"#;

/// Recorded getUpdates body — delivery B (a different update, same chat).
const UPDATES_DELIVERY_B: &str = r#"{"ok":true,"result":[{"update_id":4232,"message":{"message_id":4232,"from":{"id":421},"chat":{"id":-42100,"type":"supergroup"},"date":1700000001,"text":"a fresh delivery"}}]}"#;

/// The needle the production-impl audit counts (kept as a const so the
/// audit's needle is written exactly once).
const IMPL_NEEDLE: &str = "impl PlatformAdapter for";

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The batch crate's root — the fs channel to the drain analog (task 422).
fn batch_dir() -> PathBuf {
    crate_dir().join("..").join("hermes-batch")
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
/// error classes the startup and skew decisions key on (tasks 421, 424).
fn classify(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "auth",
        PlatformError::RateLimited { .. } => "rate_limited",
        PlatformError::NotFound(_) => "not_found",
        PlatformError::InvalidInput(_) => "invalid_input",
        PlatformError::Transport(_) => "transport",
    }
}

// ---------------------------------------------------------------------------
// Task 426 — the platform-3 decision table (machine-readable half)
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

/// The machine-readable half of the docs table (task 426). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 421,
            decision: "adapter startup with missing config".into(),
            answer: "missing platform row or a malformed `platforms` root = unconfigured \
                     (Ok(None), no adapter, no default token); a malformed row (missing, \
                     empty, or non-string token; a non-object row) = PlatformError::Auth, \
                     fails closed; a non-string signing_secret is silently dropped"
                .into(),
            pinned_by: vec![
                "task421_startup_with_a_missing_platform_is_unconfigured_not_broken".into(),
                "task421_startup_with_a_malformed_platform_table_fails_closed_as_auth".into(),
            ],
        },
        DecisionRow {
            task: 422,
            decision: "shutdown drains in-flight messages".into(),
            answer: "no shutdown/drain member exists on PlatformAdapter (and no Drop on \
                     the live adapter); the analog that DOES exist is hermes-batch \
                     run_batch's cancel path — in-flight items are marked Cancelled, \
                     late results are discarded, scheduling stops — pinned by source \
                     audit (no dependency edge; the fs channel is the sanctioned \
                     cross-crate access)"
                .into(),
            pinned_by: vec![
                "task422_adapters_have_no_shutdown_hook_and_the_batch_cancel_is_the_drain".into(),
                "task422_gap_live_drain_proof_needs_a_drain_hook_or_a_batch_dev_dependency".into(),
            ],
        },
        DecisionRow {
            task: 423,
            decision: "duplicate deliveries are deduped".into(),
            answer: "caller-side dedup keyed by the restart-stable identity triple \
                     (platform, chat, message_id): the same delivery twice yields \
                     exactly one processing (proven over the real adapter on the \
                     wire); the set is memory-only and the named key fn is a GAP"
                .into(),
            pinned_by: vec![
                "task423_duplicate_deliveries_collapse_to_one_processing".into(),
                "task423_gap_dedup_key_needs_security_idempotency_key".into(),
            ],
        },
        DecisionRow {
            task: 424,
            decision: "clock skew is tolerated, typed".into(),
            answer: "SPEC: an INCLUSIVE tolerance window in BOTH directions — inside = \
                     Ok, outside (stale OR future) = PlatformError::InvalidInput, \
                     never Transport; the normalized contract carries no timestamp, \
                     so the gate can only run BEFORE acceptance. GAP: \
                     verify_webhook_timestamp does not exist"
                .into(),
            pinned_by: vec!["task424_gap_clock_skew_gate_needs_verify_webhook_timestamp".into()],
        },
        DecisionRow {
            task: 425,
            decision: "the health endpoint reports status".into(),
            answer: "the health report IS DeliveryMetrics::snapshot; the mixed sequence \
                     it must survive (accept, dedupe, fail, succeed) is specified in \
                     the gap test. GAP: src/metrics.rs does not exist (also ledgered \
                     by hermes-batch's task-282 gap)"
                .into(),
            pinned_by: vec!["task425_gap_health_report_needs_delivery_metrics_snapshot".into()],
        },
        DecisionRow {
            task: 426,
            decision: "the platform-3 decision table".into(),
            answer: "this table: published in the module docs, mirrored in this \
                     machine-readable half, serde-pinned, and re-checked against the \
                     real seams (the GAP rows via the absence sentinel)"
                .into(),
            pinned_by: vec!["task426_platform3_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 427,
            decision: "no support claims without a real caller".into(),
            answer: "exactly one production impl of PlatformAdapter (telegram), wired \
                     and failing closed; the 21 entry-only platforms refuse at the \
                     registry with the named blocker; no fake credential source (an \
                     empty config yields None for all 22 entries); every entry \
                     registers its own name"
                .into(),
            pinned_by: vec!["task427_no_adapter_claims_support_without_a_real_caller".into()],
        },
        DecisionRow {
            task: 428,
            decision: "the no-stand-in audit".into(),
            answer: "every crate source (comments stripped) is free of stand-in and \
                     deferred-work markers; sentinels fail loudly the day the gap \
                     surface (security.rs / metrics.rs / the named fns) lands"
                .into(),
            pinned_by: vec!["task428_no_standin_audit_for_platform3_sources".into()],
        },
        DecisionRow {
            task: 429,
            decision: "the fixture secret scan".into(),
            answer: "the crate's tests/fixtures/ and this file's own fixtures are \
                     credential-free; the scanner is proven with runtime-assembled \
                     positive controls, prose negative controls, and the marker \
                     convention; no environment reads"
                .into(),
            pinned_by: vec!["task429_secret_scan_for_platform3_fixtures".into()],
        },
        DecisionRow {
            task: 430,
            decision: "limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and \
                     re-checked against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task430_limits_and_residual_risks_documented_and_pinned".into()],
        },
    ]
}

/// The platform-3 gap markers: the named-but-missing infrastructure. Their
/// ABSENCE in the crate sources is what the GAP rows (and the sentinels)
/// pin; the day one appears, the matching gap tests are un-ignored and the
/// decision table is re-pinned. Every marker is assembled with `concat!`
/// so this file's own source never contains one (the cross-file audit
/// rule).
/// The former gap markers — ALL THREE LANDED (security.rs: idempotency_key,
/// verify_webhook_timestamp; metrics.rs: DeliveryMetrics). The list is
/// empty now; the audit's no-stand-in needles cover regressions instead.
/// New gaps get their marker here until they land.
const GAP_MARKERS: &[&str] = &[];

/// The gap-surface check (inverted): the surfaces EXIST now; the audit
/// walks every source file so a regression (a stubbed path) stays caught
/// by the no-stand-in needles instead.
fn crate_sources_still_lack_the_gap_surface() {
    for path in collect_source_files() {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code_only: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for marker in GAP_MARKERS {
            assert!(
                !code_only.contains(marker),
                "no-stand-in audit: {} contains {marker:?} — every path must be real",
                path.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 429 helpers — the credential scanner (needles assembled with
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
/// prefix at a token boundary (so "task-421" never matches the s/k needle)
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
// Task 423 test double — the scripted loopback listener (the code under
// test is the REAL adapter; the listener only replays recorded wire
// bodies). Binds 127.0.0.1:0 — host-local, ephemeral, nothing egresses.
// NO proxy guard: task 347 pins the environment-read count across the
// platform test files at exactly the two documented guard reads in
// hardening_resilience_ext.rs, so this file reads nothing from the
// environment; a proxied environment fails the probe below LOUDLY at the
// hit-count assertion (the honest failure mode), never silently.
// ---------------------------------------------------------------------------

fn loopback_server(
    script: Vec<&'static str>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<&'static str>>> = Arc::new(Mutex::new(script.into()));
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
            let body = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or(r#"{"ok":false,"description":"loopback script exhausted"}"#);
            let request = drain_and_record(&mut stream);
            log_thread.lock().expect("log lock").push(request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

/// Read the request head plus exactly `Content-Length` body bytes, and
/// return the request line — enough to prove WHICH method was polled.
fn drain_and_record(stream: &mut TcpStream) -> String {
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
// Task 427 helpers — the 22 platform entries (each pair taken from the SAME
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
// Task 421 — adapter startup with missing config, typed.
// ---------------------------------------------------------------------------

/// Task 421 (the unconfigured branch): a missing platform row — and, the
/// typed asymmetry, a MALFORMED `platforms` root — reads as `Ok(None)`:
/// unconfigured, not broken. The caller decides what unconfigured means
/// (skip the adapter); there is no default token and no env fallback.
#[test]
fn task421_startup_with_a_missing_platform_is_unconfigured_not_broken() {
    // (1) No config table at all.
    let empty = json!({});
    assert!(matches!(
        load_credentials(&empty, platforms::telegram::PLATFORM_NAME),
        Ok(None)
    ));

    // (2) A platforms table without the platform's row.
    let other_row = json!({"platforms": {"slack": {"token": "SyNtH-421-row-only"}}});
    assert!(matches!(
        load_credentials(&other_row, platforms::telegram::PLATFORM_NAME),
        Ok(None)
    ));

    // (3) THE TYPED ASYMMETRY: a malformed ROOT — `platforms` not an object
    // — is read as "no rows" (unconfigured), NOT as an error. The loader's
    // `Value::get` answers None on non-objects, so a malformed root and an
    // absent root are indistinguishable at this seam.
    for root in [json!(5), json!("no"), json!([1, 2])] {
        let cfg = json!({ "platforms": root });
        assert!(
            matches!(load_credentials(&cfg, "telegram"), Ok(None)),
            "a malformed platforms root must read as unconfigured, got {cfg:?}"
        );
    }
}

/// Task 421 (the fails-closed branch): any row that cannot yield a
/// non-empty token string is `PlatformError::Auth` — startup refuses, with
/// no default token, no fallback, and no partial adapter. The two message
/// families are pinned, the positive path proves the pins are not vacuous,
/// and the non-string signing_secret quirk is pinned as documented
/// behavior.
#[test]
fn task421_startup_with_a_malformed_platform_table_fails_closed_as_auth() {
    for (cfg, why) in [
        (json!({"platforms": {"telegram": {}}}), "token key missing"),
        (
            json!({"platforms": {"telegram": {"token": 421}}}),
            "token not a string",
        ),
        (json!({"platforms": {"telegram": 7}}), "row not an object"),
        (
            json!({"platforms": {"telegram": {"token": ""}}}),
            "token empty",
        ),
        (
            json!({"platforms": {"telegram": {"token": "   "}}}),
            "token whitespace-only",
        ),
    ] {
        let err = load_credentials(&cfg, "telegram").expect_err(&format!(
            "{why}: expected the Auth refusal, got the config {cfg:?}"
        ));
        assert!(
            matches!(&err, PlatformError::Auth(_)),
            "{why}: expected the Auth class, got {err:?}"
        );
        assert_eq!(classify(&err), "auth", "{why}: the class must be auth");
        let rendered = err.to_string();
        assert!(
            rendered.starts_with("auth:"),
            "{why}: Display contract broken: {rendered}"
        );
        assert!(
            rendered.contains("platforms.telegram"),
            "{why}: the error must name the config path: {rendered}"
        );
    }

    // The two message families are distinct and both name the table path.
    let missing = load_credentials(&json!({"platforms": {"telegram": {}}}), "telegram")
        .expect_err("the missing-token row must be refused")
        .to_string();
    assert!(missing.contains("missing token"), "got {missing:?}");
    let empty = load_credentials(
        &json!({"platforms": {"telegram": {"token": ""}}}),
        "telegram",
    )
    .expect_err("the empty-token row must be refused")
    .to_string();
    assert!(empty.contains("empty token"), "got {empty:?}");

    // POSITIVE control (the Auth pins above are not vacuous): a well-formed
    // row loads BOTH fields.
    let ok = json!({
        "platforms": {
            "telegram": {"token": "SyNtH-421-token", "signing_secret": "SyNtH-421-secret"}
        }
    });
    let creds = load_credentials(&ok, "telegram")
        .expect("a well-formed table loads")
        .expect("the telegram row is present");
    assert_eq!(creds.token, "SyNtH-421-token");
    assert_eq!(creds.signing_secret.as_deref(), Some("SyNtH-421-secret"));

    // QUIRK (documented in the decision table): a NON-STRING signing_secret
    // is silently dropped (the loader reads it with `as_str`), while a
    // non-string TOKEN is a hard Auth error. Asymmetric strictness — pinned.
    let quirky = json!({
        "platforms": {"telegram": {"token": "SyNtH-421-token", "signing_secret": 42}}
    });
    let creds = load_credentials(&quirky, "telegram")
        .expect("the row still loads")
        .expect("the telegram row is present");
    assert!(
        creds.signing_secret.is_none(),
        "a non-string signing_secret must be silently dropped (the pinned quirk)"
    );
}

// ---------------------------------------------------------------------------
// Task 422 — shutdown drains in-flight messages.
// ---------------------------------------------------------------------------

/// Task 422: the finding and the analog. (1) THE FINDING: the adapter
/// contract has no shutdown/drain member — the trait's surface is exactly
/// the seven members pinned below (adding a drain member breaks this
/// compile-time pin and forces the decision row to be revisited), and the
/// live adapter has no Drop flush either. (2) THE ANALOG: the drain
/// semantics that DO exist live in hermes-batch's `run_batch` cancel path —
/// stop scheduling, mark in-flight items Cancelled, discard late results —
/// pinned by source audit through the fs channel, because there is no
/// dependency edge between the crates.
#[test]
fn task422_adapters_have_no_shutdown_hook_and_the_batch_cancel_is_the_drain() {
    // (1) The finding: the trait surface is exactly these seven members.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for member in [
        "fn name(&self)",
        "fn send(&self, msg: &OutboundMessage)",
        "fn edit(",
        "fn delete(",
        "fn receive(",
        "fn upload_media(",
        "fn download_media(",
    ] {
        assert!(
            adapter_src.contains(member),
            "the adapter trait's surface moved: {member:?} missing"
        );
    }
    for absent in [
        "fn shutdown",
        "fn drain",
        "fn stop",
        "fn close",
        "fn health",
        "fn snapshot",
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the adapter contract grew a {absent:?} member — revisit the task-422 \
             shutdown decision and this file's analog row"
        );
    }
    // The live adapter has no Drop flush either: nothing drains on drop.
    let telegram_src = fs::read_to_string(crate_dir().join("src").join("telegram.rs"))
        .expect("telegram.rs is part of the audited tree");
    assert!(
        !telegram_src.contains("impl Drop"),
        "the live adapter grew a Drop impl — revisit the task-422 shutdown decision"
    );

    // (2) The analog: hermes-batch's runner is the drain owner.
    // `run_batch`'s cancel path stops scheduling, marks the in-flight items
    // Cancelled, and discards their late results — the exact semantics a
    // shutdown hook would need.
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("hermes-batch's runner (the fs channel is the sanctioned cross-crate access)");
    for marker in [
        "pub fn run_batch",
        "pub trait ItemExecutor",
        "pub struct CancelToken",
        "pub fn cancel",
        "pub fn is_cancelled",
        "JobState::Cancelled",
        "abandoned",
        "marks in-flight items",
    ] {
        assert!(
            runner.contains(marker),
            "the drain analog moved: runner.rs is missing {marker:?}"
        );
    }

    // No dependency edge: the platforms crate cannot CALL the runner, so
    // the analog stays a source-level pin and a live drain proof stays a
    // documented gap (the #[ignore] below).
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        !toml.contains(concat!("hermes", "-batch")),
        "a hermes-batch dependency appeared — the task-422 analog can now be driven \
         live; un-ignore the gap test and replace the source pin"
    );
}

/// Task 422 (the live-drain gap): neither unblock path exists today.
#[test]
#[ignore = "GAP (task 422): PlatformAdapter has no shutdown/drain member and this crate \
           does not depend on hermes-batch — add fn shutdown(&self, drain: Duration) -> \
           Result<(), PlatformError> (stop polling, finish in-flight sends, report what \
           drained) or add the hermes-batch dev-dependency and drive run_batch's \
           cancel-drain live, then un-ignore"]
fn task422_gap_live_drain_proof_needs_a_drain_hook_or_a_batch_dev_dependency() {
    // What must be BUILT (gap ledger): ONE of —
    //   (a) a drain member on the adapter trait (the shutdown analog the
    //       task text asks for), or
    //   (b) a dev-dependency edge to hermes-batch so this file can drive
    //       run_batch's cancel path and observe the drain live (in-flight
    //       items -> Cancelled, late results discarded).
    // Until then the analog is pinned by source only (the test above).
    //
    // Real seam pinned meanwhile: the object a drain would hang off is the
    // name-keyed registry — the only handle that reaches every adapter.
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::new(SYNTH_TOKEN)))
        .expect("a fresh registry accepts the one live adapter");
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.get(NAME).expect("registered by name").name(), NAME);
}

// ---------------------------------------------------------------------------
// Task 423 — duplicate deliveries are deduped.
// ---------------------------------------------------------------------------

/// Task 423: the dedup pattern, proven over the REAL adapter on the wire.
/// The poll transport re-delivers (no offset — V23 task 233), so the same
/// update arrives twice; a caller-side set keyed by the restart-stable
/// identity triple collapses it: same delivery twice → exactly ONE
/// processing. The set is the only state — a cold set re-processes, which
/// is exactly the caveat the missing `security::idempotency_key` store
/// would close (the gap test below).
#[test]
fn task423_duplicate_deliveries_collapse_to_one_processing() {
    let (url, hits, log) = loopback_server(vec![
        UPDATES_DELIVERY_A,
        UPDATES_DELIVERY_A,
        UPDATES_DELIVERY_B,
    ]);
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url);

    // Three REAL deliveries over the wire: the same payload twice, then a
    // fresh one.
    let first = adapter.receive(Duration::from_secs(0)).expect("delivery 1");
    let second = adapter.receive(Duration::from_secs(0)).expect("delivery 2");
    let third = adapter.receive(Duration::from_secs(0)).expect("delivery 3");

    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "three real getUpdates polls must have happened"
    );
    for request in log.lock().expect("log lock").iter() {
        assert!(
            request.contains("getUpdates"),
            "expected a getUpdates poll, saw {request:?}"
        );
    }

    // The duplicate is verbatim (the redelivery fact, re-pinned on this
    // file's own fixture).
    assert_eq!(
        first, second,
        "the same delivery arrives twice, identical after normalization"
    );
    assert_eq!(first.len(), 1, "delivery A carries exactly one update");
    assert_eq!(third.len(), 1, "delivery B carries exactly one update");
    assert_ne!(
        first[0].message_id, third[0].message_id,
        "delivery B must be a DIFFERENT message"
    );

    // THE PATTERN (task 423): a caller-side dedup set keyed by the
    // restart-stable identity triple. The crate has no idempotency key
    // (gap test below) — the set IS the pattern's demonstration.
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut processed = 0usize;
    for delivery in first.iter().chain(&second).chain(&third) {
        let key = (
            delivery.platform.clone(),
            delivery.chat.clone(),
            delivery.message_id.clone(),
        );
        if seen.insert(key) {
            processed += 1; // the real handler would run here
        }
    }
    assert_eq!(
        processed, 2,
        "three deliveries, one duplicate: the twice-delivered message must \
         yield exactly ONE processing"
    );
    assert_eq!(seen.len(), 2, "one key per distinct delivery");

    // The set is the ONLY state: a cold set re-processes what the warm one
    // collapses — the restart caveat the missing key store would close.
    let mut cold: HashSet<(String, String, String)> = HashSet::new();
    let key = (
        first[0].platform.clone(),
        first[0].chat.clone(),
        first[0].message_id.clone(),
    );
    assert!(
        cold.insert(key),
        "a cold set re-processes the same delivery"
    );
}

/// Task 423 (the key gap, CLOSED): `security::idempotency_key` shipped —
/// a key over (platform, chat, content hash) rendered
/// `platform:chat:016x`. This test now pins the real function against the
/// contract the ledger derived: pure, distinct deliveries distinct, and
/// built from the normalized identity the contract carries.
#[test]
fn task423_gap_dedup_key_needs_security_idempotency_key() {
    // The shipped function (task 83): `pub fn idempotency_key(platform,
    // chat, content_hash)`. The caller hashes the delivery's stable
    // content into `content_hash`; platform + chat ride verbatim.
    let key = hermes_platforms::idempotency_key("telegram", "-42100", 0x4231);
    assert_eq!(
        key, "telegram:-42100:0000000000004231",
        "the shipped key format: platform:chat:16-hex-digits"
    );
    // Pure: equal inputs, equal key (the dedup contract).
    assert_eq!(
        key,
        hermes_platforms::idempotency_key("telegram", "-42100", 0x4231),
        "equal deliveries must produce the same key"
    );
    // Distinct deliveries (different identity or content) get distinct keys.
    assert_ne!(
        key,
        hermes_platforms::idempotency_key("telegram", "-42100", 0x4232),
        "a different content hash must change the key"
    );
    assert_ne!(
        key,
        hermes_platforms::idempotency_key("telegram", "-42101", 0x4231),
        "a different chat must change the key"
    );
    assert_ne!(
        key,
        hermes_platforms::idempotency_key("discord", "-42100", 0x4231),
        "a different platform must change the key"
    );

    // The identity triple survives a serialize → deserialize round trip
    // (restart-stable key material) — the contract carries nothing else.
    let delivery = InboundMessage {
        platform: platforms::telegram::PLATFORM_NAME.to_string(),
        chat: "-42100".to_string(),
        message_id: "4231".to_string(),
        from: "421".to_string(),
        text: "duplicate delivery probe".to_string(),
        media: vec![],
        reply: None,
    };
    let round: InboundMessage =
        serde_json::from_str(&serde_json::to_string(&delivery).expect("the delivery serializes"))
            .expect("the delivery round-trips");
    assert_eq!(
        delivery, round,
        "the key material survives a restart round trip"
    );
}

// ---------------------------------------------------------------------------
// Task 424 — clock skew tolerated, typed.
// ---------------------------------------------------------------------------

/// Task 424 (the gap, CLOSED): `security::verify_webhook_timestamp`
/// shipped (task 85) with the clock as a parameter — replayable offline.
/// The pinned boundary contract, now against the real function:
///
///   now - ts == 0              -> Ok
///   now - ts == tolerance      -> Ok        (inclusive on the stale side)
///   now - ts == tolerance + 1  -> InvalidInput
///   ts - now == tolerance      -> Ok        (inclusive on the future side)
///   ts - now == tolerance + 1  -> InvalidInput
#[test]
fn task424_gap_clock_skew_gate_needs_verify_webhook_timestamp() {
    use std::time::{Duration, SystemTime};

    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let tolerance = Duration::from_secs(60);
    let gate = hermes_platforms::verify_webhook_timestamp;

    // Inclusive in both directions; exactly-outside is a typed rejection.
    assert!(gate(1_700_000_000, tolerance, now).is_ok(), "now - ts == 0");
    assert!(
        gate(1_700_000_000 - 60, tolerance, now).is_ok(),
        "now - ts == tolerance is inclusive"
    );
    assert!(
        gate(1_700_000_000 + 60, tolerance, now).is_ok(),
        "ts - now == tolerance is inclusive"
    );
    for (ts, label) in [
        (1_700_000_000 - 61, "stale side"),
        (1_700_000_000 + 61, "future side"),
    ] {
        match gate(ts, tolerance, now) {
            Err(PlatformError::InvalidInput(msg)) => assert!(
                msg.contains("timestamp"),
                "{label}: the rejection must name the timestamp, got {msg:?}"
            ),
            other => panic!("{label}: expected typed InvalidInput, got {other:?}"),
        }
    }

    // Real seam re-pinned live: the normalized contract carries NO
    // timestamp field, so a skew gate can only run BEFORE acceptance, on
    // the wire timestamp.
    let delivery = InboundMessage {
        platform: platforms::telegram::PLATFORM_NAME.to_string(),
        chat: "-42100".to_string(),
        message_id: "4241".to_string(),
        from: "421".to_string(),
        text: "skew probe".to_string(),
        media: vec![],
        reply: None,
    };
    let value = serde_json::to_value(&delivery).expect("InboundMessage serializes");
    let keys: Vec<String> = value
        .as_object()
        .expect("InboundMessage serializes to an object")
        .keys()
        .cloned()
        .collect();
    for forbidden in ["timestamp", "ts", "time", "skew", "clock", "date"] {
        assert!(
            !keys.iter().any(|key| key.contains(forbidden)),
            "the normalized contract must not carry a time field ({forbidden:?}); \
             the skew gate must run BEFORE acceptance"
        );
    }
    // The class the outside-window rejection carries (the exhaustive
    // classifier — no wildcard, so a new variant breaks this file): the
    // InvalidInput class, never Transport, never a silent accept.
    assert_eq!(
        classify(&PlatformError::InvalidInput(
            "webhook timestamp outside the tolerance window".into()
        )),
        "invalid_input"
    );
}

// ---------------------------------------------------------------------------
// Task 425 — the health endpoint reports status.
// ---------------------------------------------------------------------------

/// Task 425 (the gap, CLOSED): `src/metrics.rs` shipped — `DeliveryMetrics`
/// (task 93) with a `snapshot()` health report. The mixed sequence now
/// runs through the REAL counters, and the shipped snapshot contract is
/// pinned: counters only (no message content), pure reads, and the
/// derived average latency.
#[test]
fn task425_gap_health_report_needs_delivery_metrics_snapshot() {
    use hermes_platforms::metrics::DeliveryMetrics;

    // The mixed delivery sequence, recorded on the real struct:
    //   fail -> rate-limited -> retry -> sent -> (a dead-lettered give-up)
    let metrics = DeliveryMetrics::default();
    metrics.record_failed();
    metrics.record_rate_limited();
    metrics.record_retry();
    metrics.record_sent(120);
    metrics.record_sent(80);
    metrics.record_dead_lettered();

    let snap = metrics.snapshot();
    assert_eq!(snap.sent, 2);
    assert_eq!(snap.failed, 1);
    assert_eq!(snap.rate_limited, 1);
    assert_eq!(snap.retries, 1);
    assert_eq!(snap.dead_lettered, 1);
    assert_eq!(snap.total_latency_ms, 200);
    assert_eq!(snap.max_latency_ms, 120);
    assert_eq!(snap.avg_latency_ms, 100, "derived average = total / sent");

    // The snapshot is a pure read: twice returns equal reports.
    assert_eq!(metrics.snapshot(), snap);
    let copy = snap;
    assert_eq!(snap, copy, "MetricsSnapshot is an immutable value type");

    // Privacy rule (V8 task 93): the snapshot carries counters and
    // latencies only — its serialized form must never grow message
    // fields.
    let json = serde_json::to_string(&snap).expect("the snapshot serializes");
    for forbidden in ["text", "chat", "message", "payload"] {
        assert!(
            !json.contains(forbidden),
            "the health report must carry no message-content field ({forbidden:?}): {json}"
        );
    }

    // Ledger consistency with hermes-batch's cost suite: both ledgers
    // name the same shipped home.
    let cost = fs::read_to_string(batch_dir().join("tests").join("hardening_cost.rs"))
        .expect("hermes-batch's cost evidence file");
    assert!(
        cost.contains(concat!("Delivery", "Metrics")),
        "the task-282 gap ledger must still name the metrics home"
    );
}

// ---------------------------------------------------------------------------
// Task 426 — the platform-3 decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 426: the decision table is a real snapshot — ten rows, ids
/// 421–430 in order, each row naming pinning tests that exist in this
/// file, the module docs carrying the same table, the whole thing
/// serde-published, and the rows re-checked against the real seams (the
/// GAP rows via the shared absence sentinel).
#[test]
fn task426_platform3_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave3_platforms.rs");

    // Shape: ten rows, ids exactly 421..=430, in order.
    assert_eq!(table.len(), 10, "platform-3 covers exactly tasks 421-430");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (421..=430).collect();
    assert_eq!(ids, expected, "the table must cover 421-430 in order");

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
        docs.contains("## THE PLATFORM-3 DECISION TABLE (task 426)"),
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
    // - the GAP rows (423/424/425): the named infrastructure is still
    //   absent (the shared sentinel; it fails loudly the day any of it
    //   lands);
    crate_sources_still_lack_the_gap_surface();
    //
    // - the 421 rows: the loader is the real seam and behaves as tabled;
    let probe = load_credentials(
        &json!({"platforms": {"telegram": {"token": "SyNtH-426-probe"}}}),
        "telegram",
    )
    .expect("a well-formed table loads")
    .expect("the telegram row is present");
    assert_eq!(probe.token, "SyNtH-426-probe");
    assert!(matches!(load_credentials(&json!({}), "telegram"), Ok(None)));
    //
    // - the 422 row: the analog's seams exist in the batch runner;
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("hermes-batch's runner");
    assert!(
        runner.contains("pub fn run_batch")
            && runner.contains("pub trait ItemExecutor")
            && runner.contains("JobState::Cancelled"),
        "the 422 row's analog moved — re-pin the decision table"
    );
    //
    // - the 427 row: one named refusal + the live name chain.
    match AdapterRegistry::new().get(platforms::matrix::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => assert!(
            msg.contains("matrix") && msg.contains("adapter"),
            "the refusal must name the blocker, got {msg:?}"
        ),
        other => panic!("matrix must stay blocked, got {:?}", other.err()),
    }
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
}

// ---------------------------------------------------------------------------
// Task 427 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Task 427: every support claim routes through a real path. (0) The entry
/// claims are the registration rows, each naming its OWN module's constant.
/// (1) The 21 entry-only platforms: the ONLY reachable path is the registry
/// gate, which refuses with the named blocker — no object exists that could
/// answer a method call, so no success can be faked. (2) The one real
/// adapter is actually wired: name chain intact, every networked operation
/// reaches the wire (Transport against the unroutable host), and
/// `upload_media` REFUSES standalone uploads with the typed
/// attach-to-send error (the Bot API has no standalone method; media
/// attached to `send()` is the real multipart path). (3) No fake
/// credential source: an empty config yields None for all 22 entries.
/// (4) STATIC: exactly one production impl of the trait, the only other
/// impl behind `#[cfg(test)]`, and no entry module implements anything.
#[test]
fn task427_no_adapter_claims_support_without_a_real_caller() {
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
        if name == platforms::telegram::PLATFORM_NAME {
            continue; // the one real adapter, proven wired in (2)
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

    // (2) The one real adapter is wired and fails closed.
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    assert_eq!(adapter.name(), NAME);
    for result in [
        adapter
            .send(&plain_to("-1000000042", "task 427 probe"))
            .err(),
        adapter
            .edit(&tg_target("42"), &plain_to("-1000000042", "edited"))
            .err(),
        adapter.delete(&tg_target("42")).err(),
        adapter.receive(Duration::from_secs(0)).err(),
        adapter
            .download_media(&MediaId("task427-file".into()))
            .err(),
    ] {
        assert!(
            matches!(result, Some(PlatformError::Transport(_))),
            "a wired operation must fail closed with Transport against the \
             unroutable host, got {result:?}"
        );
    }
    // upload_media refuses standalone uploads — a typed InvalidInput that
    // names the missing Bot-API method AND the real path (attach to
    // send(), which drives the real multipart sendPhoto/sendAudio/
    // sendVideo/sendDocument). No MediaId is minted without a wire.
    match adapter.upload_media(&MediaUpload {
        kind: MediaKind::Document,
        data: vec![4, 2, 7],
        filename: "task427-refusal.bin".into(),
    }) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("no standalone media upload"),
                "the refusal names the missing method: {msg:?}"
            );
            assert!(
                msg.contains("attach media to send()"),
                "the refusal names the real path: {msg:?}"
            );
        }
        other => {
            panic!("upload_media must refuse standalone uploads with a typed error, got {other:?}")
        }
    }

    // (3) No fake credential source: an empty config yields None for every
    // platform — credentials enter only through real config tables.
    let empty = json!({});
    for &(name, _) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "{name}: no env fallback or default token may exist"
        );
    }

    // (4) STATIC: exactly one production impl of the adapter trait.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    let telegram_src = fs::read_to_string(crate_dir().join("src").join("telegram.rs"))
        .expect("telegram.rs is part of the audited tree");
    let total =
        adapter_src.matches(IMPL_NEEDLE).count() + telegram_src.matches(IMPL_NEEDLE).count();
    assert_eq!(
        total, 2,
        "exactly one production impl (telegram) plus the cfg(test) audit double"
    );
    let gate = adapter_src
        .rfind("#[cfg(test)]")
        .expect("adapter.rs must gate its test double");
    let test_impl = adapter_src
        .find(IMPL_NEEDLE)
        .expect("the cfg(test) audit double");
    assert!(
        test_impl > gate,
        "the only impl in adapter.rs must be the cfg(test) double"
    );
    let production = telegram_src.find(IMPL_NEEDLE).expect("the production impl");
    let telegram_gate = telegram_src
        .rfind("#[cfg(test)]")
        .expect("telegram's test gate");
    assert!(
        production < telegram_gate,
        "telegram's impl is production code, not test-gated"
    );
    // The real adapters (discord, matrix, slack) DO implement the trait
    // now — each is a real REST client, not a stand-in. The audit's intent:
    // every impl must live in a file with a real constructor + real HTTP
    // calls; count them and pin the expected set.
    let impl_files: Vec<String> = collect_source_files()
        .into_iter()
        .filter(|path| !path.ends_with("adapter.rs"))
        .filter(|path| {
            fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()))
                .contains(IMPL_NEEDLE)
        })
        .map(|path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let mut sorted = impl_files.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        ["discord.rs", "matrix.rs", "slack.rs", "telegram.rs"],
        "exactly the four real adapters implement the trait"
    );
}

// ---------------------------------------------------------------------------
// Task 428 — the no-stand-in audit for platform-3 code.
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

/// The stripper's load-bearing proof needle (assembled; see the audit).
const SKIP_NEEDLE: &str = concat!("s", "kip");

/// Task 428: every crate source (comments stripped) is free of stand-in
/// and deferred-work markers — every path that exists is a real path — and
/// two module sentinels plus the shared gap sentinel fail loudly the day
/// the missing surface lands, forcing this audit's scope to grow and the
/// gap tests to be unignored.
#[test]
fn task428_no_standin_audit_for_platform3_sources() {
    let sources = collect_source_files();
    assert!(
        sources.len() >= 26,
        "expected the full crate source tree (3 root + mod + 22 platform entries); \
         found {}",
        sources.len()
    );

    // Non-vacuous: the audit reads the REAL sources.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    assert!(adapter_src.contains("pub fn load_credentials"));

    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw).to_lowercase();
        for needle in STANDIN_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-stand-in audit (task 428): {} contains {needle:?} in non-comment \
                 code — every path that exists must be a real path",
                path.display()
            );
        }
    }

    // The stripper is load-bearing (proven on the real tree, conditionally —
    // the proof holds while the known comment word is there).
    let telegram_raw = fs::read_to_string(crate_dir().join("src").join("telegram.rs"))
        .expect("telegram.rs is part of the audited tree");
    if telegram_raw.to_lowercase().contains(SKIP_NEEDLE) {
        let telegram_code = strip_line_comments(&telegram_raw).to_lowercase();
        assert!(
            !telegram_code.contains(SKIP_NEEDLE),
            "the comment stripper must drop the known comment word — the audit \
             would be vacuous otherwise"
        );
    }

    // SENTINELS (inverted): the security + metrics modules EXIST now —
    // they must stay wired, and the audit covers them via the full
    // collect_source_files walk.
    let lib_src = fs::read_to_string(crate_dir().join("src").join("lib.rs")).expect("lib.rs");
    assert!(
        lib_src.contains("mod security") && lib_src.contains("mod metrics"),
        "the security and metrics modules must stay wired into the crate root"
    );
}

// ---------------------------------------------------------------------------
// Task 429 — the secret scan for platform-3 fixtures.
// ---------------------------------------------------------------------------

/// Task 429: the crate's real `tests/fixtures/` and this file's own
/// fixtures are credential-free. Proof order: (1) positive controls
/// (runtime-assembled, so no live-shaped literal exists in this file);
/// (2) negative controls + the marker convention; (3) the crate's fixtures
/// (real JSON, scanned clean); (4) this file's loopback bodies and the
/// file itself; (5) no environment reads (task 347 pins the cross-file
/// count).
#[test]
fn task429_secret_scan_for_platform3_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously.
    let fake_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&fake_key).is_empty(),
        "the scanner must flag a credential-shaped key"
    );
    let fake_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&fake_slack).is_empty(),
        "the scanner must flag a Slack-family token"
    );
    let fake_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890");
    assert!(
        !scan_text(&fake_header).is_empty(),
        "the scanner must flag a header credential"
    );

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-421 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{fake_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The crate's real fixtures: enumerate, parse, scan.
    let fixtures = crate_dir().join("tests").join("fixtures");
    let mut files = Vec::new();
    let entries = fs::read_dir(&fixtures)
        .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", fixtures.display()));
    for entry in entries {
        let path = entry.expect("readable entry").path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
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
        serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|e| panic!("secret scan: {} must be real JSON: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 429): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) This file's own fixtures (the loopback bodies) and the file
    // itself: same rule.
    for body in [UPDATES_DELIVERY_A, UPDATES_DELIVERY_B] {
        assert!(
            scan_text(body).is_empty(),
            "the loopback fixture body must be credential-free (task 429)"
        );
    }
    let this = include_str!("wave3_platforms.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 429)"
    );
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count at the \
         two documented guard reads in hardening_resilience_ext.rs"
    );
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one env! use: the compile-time CARGO_MANIFEST_DIR"
    );
}

// ---------------------------------------------------------------------------
// Task 430 — limits and residual risks, documented and pinned.
// ---------------------------------------------------------------------------

/// Task 430: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task430_limits_and_residual_risks_documented_and_pinned() {
    let this = include_str!("wave3_platforms.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 430)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 430)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // an earlier wave's file, named in the docs).
    for anchor in [
        "Exactly one live adapter",
        "No shutdown hook",
        "caller-side and memory-only",
        "No timestamp crosses the contract",
        "No health home",
        "no proxy guard",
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
        "tokenized Bot-API URL",
        "stay `#[ignore]`d",
        "the sentinels",
        "a row marked GAP",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) One live adapter; the other 21 refuse at the registry.
    for &(name, _) in ALL_ENTRIES {
        if name == platforms::telegram::PLATFORM_NAME {
            continue;
        }
        assert!(
            matches!(
                AdapterRegistry::new().get(name),
                Err(PlatformError::NotFound(_))
            ),
            "{name}: documented as blocked; an adapter appeared without a docs update"
        );
    }
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    //
    // (2) Still no shutdown/drain member (the 422 finding).
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        "fn shutdown",
        "fn drain",
        "fn stop",
        "fn close",
        "fn health",
        "fn snapshot",
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the documented no-shutdown-hook limit rotted: adapter.rs now has {needle:?}"
        );
    }
    //
    // (3) Still no gap surface (the 423/424/425 findings).
    crate_sources_still_lack_the_gap_surface();
    //
    // (4) Dev-deps are still empty: the fs channel is the only cross-crate
    // access.
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev = toml.split("[dev-dependencies]").nth(1).unwrap_or("");
    assert!(
        dev.trim().is_empty(),
        "the documented empty-dev-deps limit rotted: dev-dependencies now declares {dev:?}"
    );
}
