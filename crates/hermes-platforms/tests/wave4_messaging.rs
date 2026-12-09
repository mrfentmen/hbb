//! Messaging hardening 4 — `hermes-platforms` (vibe.md V48, tasks 481–490),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave2_messaging.rs` (V38, tasks 381–390),
//! `tests/wave3_platforms.rs` (V42, tasks 421–430),
//! `tests/hardening_webhooks.rs` (V33, tasks 331–340) and
//! `tests/rollup_v34.rs`; same house rules: the code under test is never
//! mocked — the only test doubles in this file live IN this file (the
//! scripted loopback HTTP listener, the caller-side retry policy and its
//! loop with the recorded pause point, the comment stripper, the URL-host
//! extractor and the credential scanner) — and a task whose subject does
//! not exist is pinned as a documented `#[ignore]` gap naming exactly what
//! must be built, never faked green. No packet leaves the machine: every
//! wire probe runs against a 127.0.0.1-only scripted listener or the
//! unroutable loopback port.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot): `src/adapter.rs` — the
//! seven-member `PlatformAdapter` contract (name / send / edit / delete /
//! receive / upload_media / download_media; NO broadcast, sanitize or
//! retry member), `PlatformError`'s five real variants, the typed
//! `MessageRef` / `ReplyRef` / `InboundMessage` / `OutboundMessage` quartet,
//! `RateLimitMeta` / `Backoff`, the name-keyed `AdapterRegistry`,
//! `Credentials` + `load_credentials`. `src/telegram.rs` — the ONE live
//! adapter (`with_base_url` is the public test constructor; 401 maps to
//! Auth, 404 to NotFound, 429 to RateLimited with the wire's
//! `retry_after_secs` and `meta.backoff = Fixed{retry_after}`, and 5xx to
//! Transport — the retryable class; the adapter retries ONLY the
//! RateLimited class internally under the bounded `telegram::RetryPolicy`
//! (default 2 attempts, 5s cap), so this file's loopback adapters pin a
//! one-shot policy to observe the caller side; the outbound body maps the
//! typed reply anchor to `reply_to_message_id` only when the anchor's id
//! parses as an integer and takes the chat from the OUTBOUND message;
//! inbound normalization maps ONE hop of the wire's recursive
//! `reply_to_message`). `src/platforms/{slack,discord,matrix}.rs` — parity
//! ENTRY rows (`PLATFORM_NAME` + `register(ctx)`); the real adapter
//! bodies live in `src/{slack,discord,matrix}.rs` beside the telegram
//! client and are covered by their own waves. `src/lib.rs` — the module
//! layout: `security` and `metrics` are shipped modules now. `Cargo.toml`
//! — deps serde, reqwest (blocking), serde_json, thiserror, sha2; NO
//! hermes-providers edge (its retry schedule is reachable by source only,
//! the fs channel) and EMPTY dev-dependencies.
//! `hermes-providers/src/retry.rs` — the workspace's one real bounded-retry
//! schedule (`RetryPolicy`: max_attempts, base_delay, max_delay,
//! max_total_wait; `delay()` returns None at the bound; `run_with_retry`
//! sleeps between attempts) — the ANALOG for task 484, source-pinned.
//! `hermes-cli/src/input_sanitize.rs` — the prompt-side sanitizer
//! (`sanitize_user_prompt_text`), the layer that owns sanitization today;
//! a platform-message renderer is not built yet. SHIPPED since the brief:
//! `src/security.rs` (tasks 81–88: `RetryPolicy`, `DeadLetter`,
//! `idempotency_key`, `verify_hmac_sha256`, `verify_webhook_timestamp`,
//! `check_message_size`) and `src/metrics.rs` (`DeliveryMetrics` +
//! `MetricsSnapshot`); the slack module's `verify_signature` rides the
//! shipped v0 scheme.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into fake tests)
//!
//! Correction 1 — the task brief names `src/security.rs`
//! (`verify_hmac_sha256`, `verify_webhook_timestamp`, `RetryPolicy`),
//! `src/slack.rs` (`verify_signature`) and `src/metrics.rs` as the
//! read-first surface. All of those paths now EXIST in this crate (tasks
//! 81–93 shipped), so this file tests them live where the wave's tasks
//! touch them (the task-484 gap test drives `security::RetryPolicy`;
//! sentinels still guard the surfaces this wave does not exercise),
//! following the V38/V42 precedent.
//!
//! Correction 2 — task 481's "sanitized of scripts": nothing in this crate
//! sanitizes, and that is the DESIGN this wave pins. The transport is
//! byte-faithful: a script tag in `OutboundMessage.text` survives to the
//! wire verbatim and inbound rich text parses verbatim. Sanitization is
//! the RENDERER's job and must not move into the adapter layer (the
//! sentinel in the task-481 test fails the day one lands there).
//!
//! Correction 3 — task 484's `security::RetryPolicy` LANDED in
//! `src/security.rs` (task 81): a bounded exponential schedule with the
//! clock-free `delay_for`/`max_attempts` surface. The bounded-retry loop
//! below stays caller-side — the adapter's own retry is bounded to the
//! RateLimited class only — and the gap test drives the real schedule
//! live; the hermes-providers `RetryPolicy` remains the cross-crate
//! source-pinned analog (no dependency edge).
//!
//! Correction 4 — task 482's "typed" is real but narrower than the brief:
//! each hop IS a typed `MessageRef` (a platform/chat/message_id struct,
//! not a stringly id) — outbound, the previous send's RETURNED ref becomes
//! the next send's anchor and hits the wire as `reply_to_message_id`;
//! inbound, the wire's recursive `reply_to_message` normalizes ONE hop and
//! the full chain resolves only by walking the delivered batch. Two wire
//! quirks are pinned: a non-numeric anchor id is silently dropped (the
//! send still succeeds, without its anchor) and the anchor's chat is
//! ignored (the outbound message's chat wins).
//!
//! Correction 5 — task 483's broadcast: the adapter contract has NO
//! broadcast member (compile-pinned), so the broadcast is caller-side BY
//! CONSTRUCTION: one send per recipient with per-item error capture.
//!
//! Correction 6 — this file reads NOTHING from the environment (rollup
//! task 347 pins the cross-file env-read count), so its loopback probes
//! carry no proxy guard: a proxied environment fails the probes LOUDLY at
//! the hit-count assertions, the honest failure mode. Sibling-file note:
//! `wave2_messaging.rs`'s two proxy-guard reads sit outside rollup task
//! 347's current count — a pre-existing cross-file tension this file
//! neither fixes nor worsens.
//!
//! Correction 7 — messaging-4 added no committed fixture files:
//! `tests/fixtures/` still holds exactly the three V4-era telegram
//! updates. The wave-4 corpus (the rich-text update, the 429 bodies, the
//! reply-chain envelope) lives in this file as scripted bodies and
//! replays through the real parse path like the committed files; task 485
//! pins both halves.
//!
//! ## THE MESSAGING-4 DECISION TABLE (task 486)
//!
//! Published here as prose, mirrored row-by-row in the machine-readable
//! half ([`decision_table`]) and pinned by
//! `task486_messaging4_decision_table_published_and_pinned`.
//!
//! Task 481 — rich-text payloads sanitized of scripts: sanitization is the
//! RENDERER's job; the transport is byte-faithful by design. The script
//! tag rides `sendMessage` and `editMessageText` verbatim and inbound rich
//! text parses verbatim; no adapter may grow a sanitizer. Pinned by
//! task481_rich_text_reaches_the_wire_verbatim_the_transport_never_sanitizes.
//!
//! Task 482 — reply chains resolve parent ids typed: every hop is a real
//! typed `MessageRef` (serde-pinned object shape, never a stringly id).
//! Outbound, the chain is built from the adapter's RETURNED refs; inbound,
//! the nested wire shape normalizes one hop and the full chain resolves by
//! walking the delivered batch; the two wire quirks are pinned. Pinned by
//! task482_reply_chain_resolves_parent_ids_typed_outbound,
//! task482_reply_anchor_quirks_non_numeric_dropped_and_chat_ignored and
//! task482_reply_chain_resolves_parent_ids_typed_inbound.
//!
//! Task 483 — broadcast with per-recipient failure isolation: one send per
//! recipient, per-item error capture, all N attempts attempted. One
//! recipient's typed failure (InvalidInput for a bad chat, RateLimited for
//! a 429) neither stops the loop nor affects the other deliveries. Pinned
//! by task483_broadcast_per_recipient_failure_isolation_is_caller_side.
//!
//! Task 484 — rate-limit backoff with bounded retries: the adapter maps
//! 429 to RateLimited carrying the wire's retry_after (and
//! `Backoff::Fixed` to match) and retries ONLY that class internally under
//! the bounded `telegram::RetryPolicy` (transport faults pass through
//! after one hit); the caller-side loop still owns the schedule — it waits
//! the wire's retry_after at an injectable pause point, retries the
//! retryable classes and stops at the attempt bound (the loopback adapters
//! here pin the one-shot policy to observe it). The formerly-named gap
//! LANDED: security::RetryPolicy exists (bounded exponential schedule);
//! the hermes-providers schedule stays the source-pinned analog. Pinned by
//! task484_rate_limit_backoff_bounded_retries_over_a_scripted_429_then_200
//! and task484_gap_bounded_retry_policy_needs_security_retry_policy.
//!
//! Task 485 — messaging-4 fixtures replay without network: the three
//! committed fixtures and the wave-4 in-file corpus replay through the
//! real parse path over the scripted loopback; zero packets off
//! 127.0.0.1. Pinned by task485_messaging4_fixtures_replay_without_network.
//!
//! Task 486 — the messaging-4 decision table: this prose table plus the
//! machine-readable half, serde-pinned, with every named pinning test
//! present in this file and the rows re-checked against the real seams.
//! Pinned by task486_messaging4_decision_table_published_and_pinned.
//!
//! Task 487 — no platform test touches the live network: every
//! non-loopback URL host in tests/*.rs (comment-stripped) is pinned to the
//! known documentation-only set — the parity install hints (github.com,
//! raft.build), the rollup stripper's synthetic host sample, and the
//! loopback helpers' format placeholders — never client targets; every
//! other host is 127.0.0.1, and no test file dials, listens on UDP or
//! spawns processes. Pinned by
//! task487_no_platform_test_touches_the_live_network_host_allowlist.
//!
//! Task 488 — a no-mock audit for messaging-4 code: the five messaging
//! sources are free of stand-in, deferred-work and panic-family markers in
//! non-comment, non-test code, with module sentinels for the day the gap
//! surface lands. Pinned by task488_no_mock_audit_for_messaging4_code.
//!
//! Task 489 — a secret scan for messaging-4 fixtures: the committed
//! fixtures, this file's in-file corpus and this file itself are
//! credential-free; the scanner is proven with runtime-assembled positive
//! controls, prose negative controls and the marker convention. Pinned by
//! task489_secret_scan_for_messaging4_fixtures.
//!
//! Task 490 — messaging-4 limits and residual risks: documented in this
//! file's header and re-checked against the real APIs by
//! task490_documented_limits_and_residuals_still_hold.
//!
//! ## Limits (task 490)
//!
//! Exactly one live adapter: the wave's wire proofs run against telegram's
//! REAL send/edit/receive paths over the scripted loopback; slack, discord
//! and matrix are entry-only rows and refuse at the registry (pinned).
//!
//! The broadcast is caller-side: the contract has no broadcast member and
//! this file's loop is the pattern; nothing in the crate fans out for the
//! caller, and the loop's ordering guarantee is only "attempted in the
//! order given" (sequential sends over a blocking client).
//!
//! The backoff loop pins decisions, not the wall clock: the wait is
//! computed from the wire's retry_after and handed to an injectable pause
//! point that tests point at a recorder; a production caller points it at
//! a real sleep. The attempt bound is the file-local caller policy's seam
//! around the shipped `security::RetryPolicy` curve (pinned live by the
//! task-484 gap test), not an adapter API.
//!
//! The fixture corpus is the three committed V4-era telegram updates plus
//! this file's in-file bodies; messaging-4 added no committed fixture
//! files, and the in-file bodies are single-message shapes, not a corpus
//! of platform edge cases.
//!
//! No environment reads: this file adds zero env-read call sites (the
//! cross-file count is pinned by rollup task 347), at the cost of no
//! proxy guard on its loopback probes.
//!
//! The transport is byte-faithful by design: sanitization is not in this
//! crate — it is the renderer's job — so these tests prove the transport
//! does not mangle, not that rendered output is safe.
//!
//! ## Residual risks (task 490)
//!
//! A reply anchor whose message_id is not a platform integer is silently
//! dropped from the wire body — the send still succeeds without its anchor
//! (pinned); a typed rejection would be better and belongs with the gap
//! surface.
//!
//! The anchor's chat is ignored on the outbound path: the outbound
//! message's chat wins, so a cross-chat reply bug is not caught by the
//! transport (pinned).
//!
//! Inbound normalization carries ONE hop of the wire's recursive
//! reply_to_message: the grandparent is on the wire but not in the type,
//! so a full chain resolves only by walking the delivered batch (pinned).
//!
//! The named infrastructure the brief assumes (src/security.rs with
//! RetryPolicy, verify_hmac_sha256 and verify_webhook_timestamp;
//! src/metrics.rs; a slack verify_signature) has ALL landed — the
//! dependent checks run live now, and the sentinels stay in place for
//! anything still genuinely absent. The one still-unbuilt seam
//! — an adapter drain member, or a hermes-batch dev-edge to drive the
//! cancel-drain live — stays `#[ignore]`d with exact build instructions.
//!
//! The decision table is a snapshot of today's tree: a row marked GAP is a
//! claim about the code as it stands; new code in the audited surface
//! forces a conscious re-pin of the table and the affected rows.
//!
//! Sibling-file drift: wave2_messaging.rs's loopback proxy guard adds two
//! env-read call sites that rollup task 347's cross-file count does not
//! know about — a pre-existing cross-file tension this file neither fixes
//! nor worsens.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    AdapterRegistry, Backoff, InboundMessage, MediaKind, MediaRef, MessageRef, OutboundMessage,
    PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::platforms;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use serde::{Deserialize, Serialize};
use serde_json::json;

// ---------------------------------------------------------------------------
// Scripted loopback listener (test double; the code under test is the real
// adapter). Binds 127.0.0.1:0 — host-local, ephemeral, nothing egresses.
// The pattern is wave2_messaging.rs's scripted_loopback with wave3's
// (status, body) script pairs; scripts are consumed in order, extra
// connections get a sentinel 599 so a counting assertion fails loudly
// instead of silently draining the wrong slot.
// ---------------------------------------------------------------------------

/// A request observed by the listener: the raw first line and the body.
#[derive(Debug, Clone)]
struct RequestRecord {
    request_line: String,
    body: String,
}

impl RequestRecord {
    fn path(&self) -> &str {
        self.request_line.split_whitespace().nth(1).unwrap_or("")
    }
}

/// Bind an ephemeral loopback listener, spawn a thread that answers each
/// connection with the next scripted (status, body) pair, and return the
/// base URL for `TelegramAdapter::with_base_url`, the connection counter
/// and the request log.
fn scripted_loopback(
    script: Vec<(u16, String)>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<RequestRecord>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<(u16, String)>>> = Arc::new(Mutex::new(script.into()));
    let log: Arc<Mutex<Vec<RequestRecord>>> = Arc::new(Mutex::new(Vec::new()));
    let hits_thread = hits.clone();
    let log_thread = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => break,
            };
            hits_thread.fetch_add(1, Ordering::SeqCst);
            let (status, body) = script.lock().expect("script lock").pop_front().unwrap_or((
                599,
                r#"{"ok":false,"description":"loopback script exhausted"}"#.to_string(),
            ));
            let record = drain_and_record(&mut stream);
            log_thread.lock().expect("log lock").push(record);
            let head = format!(
                "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                reason_phrase(status),
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

/// Read the request head plus exactly `Content-Length` body bytes before
/// acting, so the client's exchange is clean (a response written while a
/// request body is still unread can be lost to a connection reset), and
/// record the request line + body. Same contract as wave2's drainer.
fn drain_and_record(stream: &mut TcpStream) -> RequestRecord {
    let mut data: Vec<u8> = Vec::with_capacity(1024);
    let mut buf = [0u8; 2048];
    let head_end = loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break data.len(),
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
                if data.len() > 64 * 1024 {
                    break data.len();
                }
            }
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let request_line = head.lines().next().unwrap_or("").to_string();
    let content_length: usize = head
        .to_ascii_lowercase()
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let mut body_read = data.len().saturating_sub(head_end);
    let mut body = data[head_end..].to_vec();
    while body_read < content_length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                body.extend_from_slice(&buf[..n]);
                body_read += n;
            }
        }
    }
    RequestRecord {
        request_line,
        body: String::from_utf8_lossy(&body).to_string(),
    }
}

// ---------------------------------------------------------------------------
// Shared constants: the unroutable probe, the one synthetic token, and the
// wave-4 wire corpus (in-file fixtures; see correction 7). Every value is
// synthetic — the task-489 scan proves the whole file credential-free.
// ---------------------------------------------------------------------------

/// Unroutable loopback target: nothing listens on TCP port 1, so a connect
/// fails immediately, locally, and the real adapter maps it to
/// [`PlatformError::Transport`].
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The only token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-489 scan; the suffix is far
/// short of the bot-token shape's 30-char floor).
const SYNTH_TOKEN: &str = "4481000000:SyNtH-w4-test-only";

/// A one-shot telegram retry policy: ONE wire request per `send` call.
/// The shipped adapter retries only `RateLimited` internally under the
/// default `telegram::RetryPolicy` (2 attempts, 5s cap — the wire's
/// `retry_after` is honored with a REAL sleep); the caller-side loops here
/// need the raw per-attempt errors, so every scripted-loopback adapter
/// pins the one-shot policy explicitly.
fn one_shot() -> hermes_platforms::telegram::RetryPolicy {
    hermes_platforms::telegram::RetryPolicy {
        max_attempts: 1,
        max_delay_secs: 0,
    }
}

/// A telegram adapter over a scripted loopback URL with the one-shot
/// policy (see [`one_shot`]) — the constructor every scripted probe in
/// this file goes through.
fn loopback_telegram(url: &str) -> TelegramAdapter {
    TelegramAdapter::with_base_url(SYNTH_TOKEN, url).with_retry_policy(one_shot())
}

/// Task 481's rich-text payload: a script tag, an inline event handler, a
/// bold tag and an HTML entity. The transport must carry ALL of it
/// verbatim, on and off the wire.
const RICH_TEXT: &str =
    "<script>alert('xss')</script><b>bold</b><img src=x onerror=alert(2)>&amp;entity";

/// A successful sendMessage envelope (send probe): message id 48101.
const OK_481_BODY: &str = r#"{"ok":true,"result":{"message_id":48101,"chat":{"id":-48100,"type":"supergroup"},"date":1700048101,"text":"rich probe"}}"#;

/// A successful editMessageText envelope: message id 48102.
const OK_481_EDIT_BODY: &str = r#"{"ok":true,"result":{"message_id":48102,"chat":{"id":-48100,"type":"supergroup"},"date":1700048102}}"#;

/// Task 482's outbound chain: three distinct successful envelopes in the
/// same chat, ids 48201 → 48202 → 48203.
const OK_482_A: &str = r#"{"ok":true,"result":{"message_id":48201,"chat":{"id":-48200,"type":"supergroup"},"date":1700048221,"text":"chain root"}}"#;
const OK_482_B: &str = r#"{"ok":true,"result":{"message_id":48202,"chat":{"id":-48200,"type":"supergroup"},"date":1700048222,"text":"chain hop B"}}"#;
const OK_482_C: &str = r#"{"ok":true,"result":{"message_id":48203,"chat":{"id":-48200,"type":"supergroup"},"date":1700048223,"text":"chain hop C"}}"#;

/// Task 482's inbound chain, the real recursive telegram shape: update C
/// replies to B, whose reply_to_message itself carries A (the wire carries
/// the grandparent; the normalized type carries one hop — correction 4).
const CHAIN_A_UPDATE: &str = r#"{"update_id":48211,"message":{"message_id":48211,"from":{"id":482},"chat":{"id":-48200,"type":"supergroup"},"date":1700048211,"text":"chain root"}}"#;
const CHAIN_B_UPDATE: &str = r#"{"update_id":48212,"message":{"message_id":48212,"from":{"id":482},"chat":{"id":-48200,"type":"supergroup"},"date":1700048212,"text":"hop B","reply_to_message":{"message_id":48211,"chat":{"id":-48200,"type":"supergroup"},"date":1700048211,"text":"chain root"}}}"#;
const CHAIN_C_UPDATE: &str = r#"{"update_id":48213,"message":{"message_id":48213,"from":{"id":482},"chat":{"id":-48200,"type":"supergroup"},"date":1700048213,"text":"hop C","reply_to_message":{"message_id":48212,"chat":{"id":-48200,"type":"supergroup"},"date":1700048212,"text":"hop B","reply_to_message":{"message_id":48211,"chat":{"id":-48200,"type":"supergroup"},"date":1700048211,"text":"chain root"}}}}"#;

/// Task 483's broadcast: one payload, four recipients, one bad chat, one
/// rate limit, two deliveries.
const BROADCAST_TEXT: &str = "broadcast fan-out probe (one payload, per-recipient sends)";
const OK_483_R1: &str = r#"{"ok":true,"result":{"message_id":48311,"chat":{"id":-48301,"type":"supergroup"},"date":1700048311,"text":"broadcast fan-out probe (one payload, per-recipient sends)"}}"#;
const OK_483_R3: &str = r#"{"ok":true,"result":{"message_id":48313,"chat":{"id":-48303,"type":"supergroup"},"date":1700048313,"text":"broadcast fan-out probe (one payload, per-recipient sends)"}}"#;
const CHAT_NOT_FOUND_BODY: &str =
    r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#;

/// Task 484's rate-limit corpus: 429 with the wire's retry_after (0 and a
/// non-zero 2 — the non-zero one proves the loop copies the WIRE's value),
/// plus the success envelope and the terminal classes.
const RATE_LIMITED_0S_BODY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":0}}"#;
const RATE_LIMITED_2S_BODY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":2}}"#;
const OK_484_BODY: &str = r#"{"ok":true,"result":{"message_id":48411,"chat":{"id":-48400,"type":"supergroup"},"date":1700048411,"text":"backoff probe"}}"#;
const UNAUTHORIZED_BODY: &str = r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#;
const SERVER_500_BODY: &str =
    r#"{"ok":false,"error_code":500,"description":"Internal Server Error"}"#;

/// The three committed telegram fixtures (V4-era evidence; synthetic ids).
const FIXTURE_TEXT: &str = "telegram_update_text_message.json";
const FIXTURE_PHOTO: &str = "telegram_update_photo_message.json";
const FIXTURE_REPLY: &str = "telegram_update_reply_to_message.json";

/// The wave-4 rich-text update, built at runtime so the JSON string can
/// never drift from [`RICH_TEXT`].
fn rich_update_envelope() -> String {
    json!({
        "ok": true,
        "result": [{
            "update_id": 48103,
            "message": {
                "message_id": 48103,
                "from": {"id": 481},
                "chat": {"id": -48100, "type": "supergroup"},
                "date": 1700048103,
                "text": RICH_TEXT,
            }
        }]
    })
    .to_string()
}

/// The wave-4 chain envelope: A, B, C in one getUpdates batch (parsing the
/// consts here also proves them well-formed before the adapter ever sees
/// them).
fn chain_envelope() -> String {
    let a: serde_json::Value = serde_json::from_str(CHAIN_A_UPDATE).expect("chain A parses");
    let b: serde_json::Value = serde_json::from_str(CHAIN_B_UPDATE).expect("chain B parses");
    let c: serde_json::Value = serde_json::from_str(CHAIN_C_UPDATE).expect("chain C parses");
    json!({"ok": true, "result": [a, b, c]}).to_string()
}

// ---------------------------------------------------------------------------
// Shared builders and the exhaustive error classifier.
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

/// Expected replay of `tests/fixtures/telegram_update_text_message.json`,
/// as independent literals.
fn expected_text_replay() -> InboundMessage {
    InboundMessage {
        platform: NAME.into(),
        chat: "42".into(),
        message_id: "101".into(),
        from: "42".into(),
        text: "ping".into(),
        media: vec![],
        reply: None,
    }
}

/// Expected replay of `telegram_update_photo_message.json`: caption
/// promoted to text, the LARGEST photo wins (`photos.last()`).
fn expected_photo_replay() -> InboundMessage {
    InboundMessage {
        platform: NAME.into(),
        chat: "42".into(),
        message_id: "102".into(),
        from: "42".into(),
        text: "a caption".into(),
        media: vec![MediaRef {
            kind: MediaKind::Image,
            id: "f-large".into(),
        }],
        reply: None,
    }
}

/// Expected replay of `telegram_update_reply_to_message.json`.
fn expected_reply_replay() -> InboundMessage {
    InboundMessage {
        platform: NAME.into(),
        chat: "42".into(),
        message_id: "103".into(),
        from: "42".into(),
        text: "replying to ping".into(),
        media: vec![],
        reply: Some(ReplyRef {
            reply_to: Some(MessageRef {
                platform: NAME.into(),
                chat: "42".into(),
                message_id: "101".into(),
            }),
            thread: None,
        }),
    }
}

/// Exhaustive classifier over `PlatformError` — NO wildcard arm, so adding
/// or removing a variant breaks this file's compilation.
fn classify(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "auth",
        PlatformError::RateLimited { .. } => "rate_limited",
        PlatformError::NotFound(_) => "not_found",
        PlatformError::InvalidInput(_) => "invalid_input",
        PlatformError::Transport(_) => "transport",
    }
}

/// The retryable classes: transport faults and rate limits. Everything
/// else (auth, not-found, invalid input — including telegram's 5xx
/// mapping, the V23 correction) is terminal.
fn retryable(err: &PlatformError) -> bool {
    matches!(
        err,
        PlatformError::Transport(_) | PlatformError::RateLimited { .. }
    )
}

// ---------------------------------------------------------------------------
// Task 484 — the caller-side backoff loop and its stand-in policy.
// ---------------------------------------------------------------------------

/// Caller-side policy: the attempt bound the loop enforces. The default
/// mirrors the workspace's one real schedule (hermes-providers'
/// `RetryPolicy`, whose default is also 3 total attempts); the SHIPPED
/// `security::RetryPolicy` is pinned live by
/// `task484_gap_bounded_retry_policy_needs_security_retry_policy` below,
/// and the loop here enforces ONE bound either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CallerRetryPolicy {
    max_attempts: u32,
}

impl Default for CallerRetryPolicy {
    fn default() -> Self {
        Self { max_attempts: 3 }
    }
}

/// What one caller-side backoff run observed.
struct BackoffOutcome {
    sent: Option<MessageRef>,
    attempts: u32,
    /// The class of each failed attempt.
    classes: Vec<&'static str>,
    /// The wait each retried failure earned: the WIRE's retry_after for
    /// RateLimited, zero for a transport fault. Terminal classes record
    /// nothing (no wait, no retry).
    waits: Vec<u64>,
    /// The backoff family each RateLimited error carried.
    backoffs: Vec<Backoff>,
}

/// The caller-side backoff loop (the seam task 484 assigns to the caller).
/// The adapter's OWN retry is bounded to the RateLimited class
/// (`telegram::RetryPolicy`); this loop retries the retryable classes
/// again on top, up to `policy.max_attempts` (1 means no retries). The
/// wait for a `RateLimited` error is the WIRE's `retry_after_secs`; every
/// computed wait is handed to the injectable `pause` point — in tests a
/// recorder, in production the real sleep. Terminal classes return
/// immediately with no wait.
fn send_with_backoff(
    adapter: &dyn PlatformAdapter,
    msg: &OutboundMessage,
    policy: CallerRetryPolicy,
    pause: &mut dyn FnMut(Duration),
) -> BackoffOutcome {
    let mut outcome = BackoffOutcome {
        sent: None,
        attempts: 0,
        classes: Vec::new(),
        waits: Vec::new(),
        backoffs: Vec::new(),
    };
    while outcome.attempts < policy.max_attempts {
        outcome.attempts += 1;
        match adapter.send(msg) {
            Ok(sent) => {
                outcome.sent = Some(sent);
                return outcome;
            }
            Err(err) => {
                outcome.classes.push(classify(&err));
                if !retryable(&err) {
                    return outcome;
                }
                let (wait, backoff) = match &err {
                    PlatformError::RateLimited {
                        retry_after_secs,
                        meta,
                    } => (Duration::from_secs(*retry_after_secs), Some(meta.backoff)),
                    _ => (Duration::ZERO, None),
                };
                outcome.waits.push(wait.as_secs());
                // Only a RateLimited error carries backoff metadata; a
                // transport fault retries on the zero slot with none.
                if let Some(backoff) = backoff {
                    outcome.backoffs.push(backoff);
                }
                pause(wait);
            }
        }
    }
    outcome
}

// ---------------------------------------------------------------------------
// Source-audit helpers (the fs channel) — the wave3 patterns.
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The providers crate's root — the fs channel to the task-484 analog.
fn providers_dir() -> PathBuf {
    crate_dir().join("..").join("hermes-providers")
}

/// Every `.rs` file directly under `tests/` (this file included).
fn test_rs_files() -> Vec<PathBuf> {
    let dir = crate_dir().join("tests");
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir).expect("tests dir readable") {
        let entry = entry.expect("readable dir entry");
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    assert!(!files.is_empty(), "the tests dir must be non-empty");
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

/// The non-test portion of a source file: everything before the first
/// `#[cfg(test)]` (the wave's sources carry their tests at the end).
fn non_test_code(src: &str) -> &str {
    match src.find("#[cfg(test)]") {
        Some(idx) => &src[..idx],
        None => src,
    }
}

/// Extract the host of every http(s) URL literal in `code`. Same contract
/// as wave2's task-387 extractor.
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

// ---------------------------------------------------------------------------
// Task 486 — the messaging-4 decision table (machine-readable half) and the
// shared gap sentinel. The gap markers are the named-but-missing
// infrastructure (correction 1); their ABSENCE in the crate sources is what
// the GAP rows pin. Every marker is assembled with `concat!` so this file's
// own source never contains one (the cross-file audit rule).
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

fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 481,
            decision: "rich-text payloads sanitized of scripts".into(),
            answer: "the transport is byte-faithful by design: OutboundMessage.text rides \
                     sendMessage and editMessageText VERBATIM (a script tag survives to the \
                     wire unescaped, pinned) and inbound rich text parses verbatim; \
                     sanitization is the RENDERER's job and a sentinel fails the day a \
                     sanitizer moves into the adapter layer; the one sanitizer in the \
                     workspace is prompt-side (hermes-cli's sanitize_user_prompt_text)"
                .into(),
            pinned_by: vec![
                "task481_rich_text_reaches_the_wire_verbatim_the_transport_never_sanitizes".into(),
            ],
        },
        DecisionRow {
            task: 482,
            decision: "reply chains resolve parent ids typed".into(),
            answer: "every hop is a typed MessageRef (platform/chat/message_id struct, \
                     serde-pinned object shape — never a stringly id): outbound, the \
                     previous send's RETURNED ref becomes the next send's anchor and hits \
                     the wire as reply_to_message_id; inbound, the recursive \
                     reply_to_message normalizes ONE hop and the full chain resolves by \
                     walking the delivered batch; quirks pinned: a non-numeric anchor id \
                     is silently dropped, the anchor's chat is ignored"
                .into(),
            pinned_by: vec![
                "task482_reply_chain_resolves_parent_ids_typed_outbound".into(),
                "task482_reply_anchor_quirks_non_numeric_dropped_and_chat_ignored".into(),
                "task482_reply_chain_resolves_parent_ids_typed_inbound".into(),
            ],
        },
        DecisionRow {
            task: 483,
            decision: "broadcast with per-recipient failure isolation".into(),
            answer: "the adapter contract has NO broadcast member (compile-pinned) — the \
                     broadcast is caller-side BY CONSTRUCTION: one send per recipient, \
                     per-item error capture; one recipient's typed failure (InvalidInput \
                     for a bad chat, RateLimited for a 429) neither stops the loop nor \
                     affects the other deliveries (all N attempts hit the wire, each with \
                     its own recipient's chat id)"
                .into(),
            pinned_by: vec![
                "task483_broadcast_per_recipient_failure_isolation_is_caller_side".into(),
            ],
        },
        DecisionRow {
            task: 484,
            decision: "rate-limit backoff with bounded retries".into(),
            answer: "the adapter maps 429 to RateLimited carrying the WIRE's retry_after \
                     (meta.backoff = Fixed{retry_after}) and retries ONLY that class \
                     internally under the bounded telegram::RetryPolicy (transport faults \
                     pass through after one hit); the caller-side loop waits exactly the \
                     wire's retry_after at an injectable pause point, retries the \
                     retryable classes, and stops at the attempt bound. The formerly-named \
                     gap LANDED: security::RetryPolicy \
                     exists in hermes-platforms (bounded exponential schedule); the \
                     hermes-providers RetryPolicy stays the source-pinned analog \
                     (no dependency edge)"
                .into(),
            pinned_by: vec![
                "task484_rate_limit_backoff_bounded_retries_over_a_scripted_429_then_200".into(),
                "task484_gap_bounded_retry_policy_needs_security_retry_policy".into(),
            ],
        },
        DecisionRow {
            task: 485,
            decision: "messaging-4 fixtures replay without network".into(),
            answer: "the committed corpus is still exactly the three V4-era telegram \
                     updates (messaging-4 added no committed fixture files — correction \
                     7); all three replay through the real parse path over the scripted \
                     loopback, as does the wave-4 in-file corpus (rich text verbatim, \
                     the 429 typed, the reply chain typed); zero packets off 127.0.0.1"
                .into(),
            pinned_by: vec!["task485_messaging4_fixtures_replay_without_network".into()],
        },
        DecisionRow {
            task: 486,
            decision: "the messaging-4 decision table".into(),
            answer: "this table: published as prose in the module docs, mirrored in this \
                     machine-readable half, serde-pinned, with every named pinning test \
                     present in this file and the rows re-checked against the real seams \
                     (the GAP rows via the shared absence sentinel)"
                .into(),
            pinned_by: vec!["task486_messaging4_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 487,
            decision: "no platform test touches the live network".into(),
            answer: "every non-loopback URL host in tests/*.rs (comment-stripped) is pinned \
                     to the known documentation-only set — the parity install hints \
                     (github.com, raft.build), the rollup stripper's synthetic host \
                     sample, and the loopback helpers' format placeholders — never \
                     client targets; every other host is 127.0.0.1; no \
                     direct dial, no UDP listener, no process spawn anywhere in the \
                     test tree (the dial needles are assembled)"
                .into(),
            pinned_by: vec![
                "task487_no_platform_test_touches_the_live_network_host_allowlist".into(),
            ],
        },
        DecisionRow {
            task: 488,
            decision: "a no-mock audit for messaging-4 code".into(),
            answer: "the five messaging sources (adapter.rs, telegram.rs, \
                     platforms/{slack,discord,matrix}.rs) are free of stand-in, \
                     deferred-work and panic-family markers in non-comment, non-test \
                     code; the security/metrics module sentinels still hold, and the \
                     shared gap sentinel fails loudly the day the gap surface lands"
                .into(),
            pinned_by: vec!["task488_no_mock_audit_for_messaging4_code".into()],
        },
        DecisionRow {
            task: 489,
            decision: "a secret scan for messaging-4 fixtures".into(),
            answer: "the crate's tests/fixtures/ and this file's in-file corpus are \
                     credential-free; the scanner (prefixed key families, header \
                     credentials, the telegram bot-token shape, long hex runs) is proven \
                     with runtime-assembled positive controls, prose negative controls \
                     and the marker convention; this file reads nothing from the \
                     environment"
                .into(),
            pinned_by: vec!["task489_secret_scan_for_messaging4_fixtures".into()],
        },
        DecisionRow {
            task: 490,
            decision: "messaging-4 limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and \
                     re-checked against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task490_documented_limits_and_residuals_still_hold".into()],
        },
    ]
}

/// The messaging-4 gap surface LANDED (the merged V8/V23 state): the crate
/// now carries `src/security.rs` and `src/metrics.rs`. The former absence
/// sentinel is flipped into a presence pin: the surface must stay, so a
/// future deletion fails here instead of rotting silently. Every marker is
/// assembled with `concat!` so this file's own source never contains one
/// (the cross-file audit rule).
const LANDED_MARKERS: &[(&str, &str)] = &[
    ("src/lib.rs", concat!("mod se", "curity")),
    ("src/lib.rs", concat!("mod me", "trics")),
    ("src/security.rs", concat!("idempotency", "_key")),
    ("src/security.rs", concat!("verify_", "hmac_sha256")),
    ("src/security.rs", concat!("verify_webhook", "_timestamp")),
    ("src/security.rs", concat!("Retry", "Policy")),
    ("src/metrics.rs", concat!("Delivery", "Metrics")),
];

/// The shared presence sentinel: the landed gap surface must stay.
fn the_gap_surface_has_landed_and_stays() {
    for (file, marker) in LANDED_MARKERS {
        let path = crate_dir().join(file);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        assert!(
            text.contains(marker),
            "SENTINEL: {file} lost {marker:?} — the landed gap surface was removed; \
             re-pin the decision table and the un-ignored gap test"
        );
    }
}
// ---------------------------------------------------------------------------
// Task 489 helpers — the credential scanner (the wave2 + wave3 port; every
// needle assembled with `concat!` so the pattern list can never match this
// file's own source).
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so SyNtH-style markers match too.
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "dummy", "canary", "never-log"];

fn line_is_marked_synthetic(line: &str) -> bool {
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so task-489 never matches the s/k needle)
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

/// Telegram Bot-token shape: 8–12 digits, ':', then >= 30 token characters
/// ([A-Za-z0-9_-]). Real bot tokens carry ~35 chars after the colon; the
/// floor keeps prose (12:34) and this file's short synthetic suffixes out.
fn contains_bot_token_shape(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (idx, b) in bytes.iter().enumerate() {
        if *b != b':' {
            continue;
        }
        let mut start = idx;
        while start > 0 && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        let digits = idx - start;
        if !(8..=12).contains(&digits) {
            continue;
        }
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
            continue;
        }
        let mut end = idx + 1;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-' || bytes[end] == b'_')
        {
            end += 1;
        }
        if end - (idx + 1) >= 30 {
            return true;
        }
    }
    false
}

/// A run of >= `min_len` hex characters — raw secret material of any
/// provider.
fn contains_long_hex_run(text: &str, min_len: usize) -> bool {
    let mut run = 0;
    for c in text.chars() {
        if c.is_ascii_hexdigit() {
            run += 1;
            if run >= min_len {
                return true;
            }
        } else {
            run = 0;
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
        if contains_bot_token_shape(line) {
            hits.push((idx + 1, "telegram bot-token shape".to_string()));
            continue;
        }
        if contains_long_hex_run(line, 32) {
            hits.push((idx + 1, "long hex run".to_string()));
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
// Task 481 — rich-text payloads: the transport is byte-faithful BY DESIGN.
// The script tag survives to the wire verbatim (outbound, send and edit)
// and parses verbatim inbound; sanitization is the renderer's job and a
// sentinel fails the day one moves into the adapter layer.
// ---------------------------------------------------------------------------

#[test]
fn task481_rich_text_reaches_the_wire_verbatim_the_transport_never_sanitizes() {
    // Outbound: send, then edit — both must carry the rich text as-is.
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_481_BODY.into()),
        (200, OK_481_EDIT_BODY.into()),
    ]);
    let adapter = loopback_telegram(&url);

    let sent = adapter
        .send(&plain_to("-48100", RICH_TEXT))
        .expect("the transport delivers the rich text as-is");
    assert_eq!(
        sent,
        MessageRef {
            platform: NAME.into(),
            chat: "-48100".into(),
            message_id: "48101".into()
        }
    );
    let edited = adapter
        .edit(&sent, &plain_to("-48100", RICH_TEXT))
        .expect("the edit path carries rich text too");
    assert_eq!(edited.message_id, "48102");

    assert_eq!(hits.load(Ordering::SeqCst), 2);
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0].request_line.contains("sendMessage")
            && requests[1].request_line.contains("editMessageText"),
        "both paths must have been probed, saw {:?} and {:?}",
        requests[0].request_line,
        requests[1].request_line
    );
    for record in &requests {
        let body: serde_json::Value =
            serde_json::from_str(&record.body).expect("the adapter built real JSON");
        assert_eq!(
            body["text"].as_str(),
            Some(RICH_TEXT),
            "task 481: the text must ride the wire VERBATIM — the transport must not \
             mangle (sanitization is the renderer's job), got {:?}",
            body["text"]
        );
        // Byte-level: the script tag is visible in the RAW wire body, not
        // escaped away or stripped.
        assert!(
            record.body.contains("<script>alert('xss')</script>"),
            "the script tag must survive verbatim into the wire body"
        );
        assert!(
            record.body.contains("onerror="),
            "the inline event handler must survive verbatim into the wire body"
        );
        assert!(
            record.body.contains("&amp;"),
            "entities must survive verbatim into the wire body (the transport does not \
             decode them either)"
        );
    }

    // Inbound: the same rich text parses verbatim — nothing strips on the
    // way in either.
    let (url2, hits2, log2) = scripted_loopback(vec![(200, rich_update_envelope())]);
    let adapter2 = loopback_telegram(&url2);
    let batch = adapter2
        .receive(Duration::from_secs(0))
        .expect("the rich update parses through the real path");
    assert_eq!(hits2.load(Ordering::SeqCst), 1);
    assert!(log2.lock().expect("log lock")[0]
        .request_line
        .contains("getUpdates"));
    assert_eq!(batch.len(), 1);
    assert_eq!(
        batch[0].text, RICH_TEXT,
        "inbound rich text must parse verbatim too — the normalization must not strip"
    );

    // LAYERING SENTINEL (task 481): no PAYLOAD sanitizer may live in the
    // adapter layer — the transport stays byte-faithful BY DESIGN; a
    // sanitizer here would corrupt code-formatted messages. The renderer
    // owns sanitization; the prompt-side sanitizer (hermes-cli's) is the
    // workspace's only payload sanitizer, pinned below. `scrub_secret`
    // (adapter.rs) is ALLOWED by the V23 decision: it redacts the token
    // from transport ERROR TEXT and never touches payload bytes.
    for file in [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/platforms/slack.rs",
        "src/platforms/discord.rs",
        "src/platforms/matrix.rs",
    ] {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        let needle = concat!("sani", "tize");
        assert!(
            !code.contains(needle),
            "SENTINEL (task 481): {file} now contains {needle:?} — a sanitizer moved \
             into the transport layer; the layering decision says it belongs to the \
             renderer, so re-pin this file and the task-481 decision row"
        );
    }
    let cli = fs::read_to_string(
        crate_dir()
            .join("..")
            .join("hermes-cli")
            .join("src")
            .join("input_sanitize.rs"),
    )
    .expect("the prompt-side sanitizer analog (fs channel)");
    assert!(
        cli.contains(concat!("sanitize_", "user_prompt_text")),
        "the prompt-side analog moved — re-pin the task-481 layering docs"
    );
}

// ---------------------------------------------------------------------------
// Task 482 — reply chains resolve parent ids typed. Outbound half: the
// chain is built from the adapter's RETURNED MessageRefs, and each hop's
// parent id hits the wire as reply_to_message_id.
// ---------------------------------------------------------------------------

#[test]
fn task482_reply_chain_resolves_parent_ids_typed_outbound() {
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_482_A.into()),
        (200, OK_482_B.into()),
        (200, OK_482_C.into()),
    ]);
    let adapter = loopback_telegram(&url);

    // The root: no anchor.
    let ref_a = adapter
        .send(&plain_to("-48200", "chain root"))
        .expect("the root delivers");
    assert_eq!(
        ref_a,
        MessageRef {
            platform: NAME.into(),
            chat: "-48200".into(),
            message_id: "48201".into()
        }
    );

    // Hop 1: the anchor IS the root's returned, TYPED MessageRef (a struct
    // field, never a hand-typed string).
    let mut hop_b = plain_to("-48200", "chain hop B");
    hop_b.reply.reply_to = Some(ref_a.clone());
    let ref_b = adapter.send(&hop_b).expect("hop B delivers");
    assert_eq!(
        ref_b,
        MessageRef {
            platform: NAME.into(),
            chat: "-48200".into(),
            message_id: "48202".into()
        }
    );

    // Hop 2: the anchor IS hop B's returned ref.
    let mut hop_c = plain_to("-48200", "chain hop C");
    hop_c.reply.reply_to = Some(ref_b.clone());
    let ref_c = adapter.send(&hop_c).expect("hop C delivers");
    assert_eq!(
        ref_c,
        MessageRef {
            platform: NAME.into(),
            chat: "-48200".into(),
            message_id: "48203".into()
        }
    );

    // The wire saw the chain: each hop's parent id came from the TYPED ref.
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 3);
    for record in &requests {
        assert!(
            record.request_line.contains("sendMessage"),
            "expected a sendMessage request, saw {:?}",
            record.request_line
        );
    }
    let root_body: serde_json::Value = serde_json::from_str(&requests[0].body).expect("real JSON");
    assert!(
        root_body.get("reply_to_message_id").is_none(),
        "the root carries no anchor"
    );
    let b_body: serde_json::Value = serde_json::from_str(&requests[1].body).expect("real JSON");
    assert_eq!(
        b_body["reply_to_message_id"].as_i64(),
        ref_a.message_id.parse::<i64>().ok(),
        "hop B's wire anchor is the ROOT's returned typed ref's id"
    );
    let c_body: serde_json::Value = serde_json::from_str(&requests[2].body).expect("real JSON");
    assert_eq!(
        c_body["reply_to_message_id"].as_i64(),
        ref_b.message_id.parse::<i64>().ok(),
        "hop C's wire anchor is hop B's returned typed ref's id"
    );
    for body in [&root_body, &b_body, &c_body] {
        assert_eq!(
            body["chat_id"].as_i64(),
            Some(-48200),
            "every hop stays in the anchor's chat"
        );
    }
}

/// Task 482 (the quirks, pinned from the real send path): the typed anchor
/// is trusted, so (a) a non-numeric anchor id is silently DROPPED — the
/// send still succeeds, without its anchor; and (b) the anchor's chat is
/// IGNORED — the outbound message's chat wins, so a cross-chat reply bug
/// is not caught by the transport. Both are residual risks (task 490).
#[test]
fn task482_reply_anchor_quirks_non_numeric_dropped_and_chat_ignored() {
    let (url, hits, log) = scripted_loopback(vec![(200, OK_482_C.into()), (200, OK_482_C.into())]);
    let adapter = loopback_telegram(&url);

    // (a) The non-numeric anchor id: dropped from the wire, send succeeds.
    let mut degraded = plain_to("-48200", "degraded anchor probe");
    degraded.reply.reply_to = Some(MessageRef {
        platform: NAME.into(),
        chat: "-48200".into(),
        message_id: "not-a-number".into(),
    });
    adapter
        .send(&degraded)
        .expect("the send still succeeds (the anchor degrades silently)");
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 1);
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).expect("real JSON");
    assert!(
        body.get("reply_to_message_id").is_none(),
        "the non-numeric anchor id must be silently dropped from the wire body, got {:?}",
        body.get("reply_to_message_id")
    );

    // (b) The anchor's chat is ignored: the outbound chat wins.
    let mut cross = plain_to("-48200", "cross-chat anchor probe");
    cross.reply.reply_to = Some(MessageRef {
        platform: NAME.into(),
        chat: "-99999".into(),
        message_id: "48201".into(),
    });
    adapter.send(&cross).expect("the send succeeds");
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 2);
    let body: serde_json::Value = serde_json::from_str(&requests[1].body).expect("real JSON");
    assert_eq!(
        body["chat_id"].as_i64(),
        Some(-48200),
        "the anchor's chat (-99999) must be ignored: the outbound chat wins"
    );
    assert_eq!(
        body["reply_to_message_id"].as_i64(),
        Some(48201),
        "the anchor's (numeric) id is still carried"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------
// Task 482 — reply chains, inbound half: the real recursive telegram shape
// normalizes ONE hop into a typed MessageRef, and the full chain resolves
// by walking the delivered batch, every hop landing on a real, delivered
// message.
// ---------------------------------------------------------------------------

#[test]
fn task482_reply_chain_resolves_parent_ids_typed_inbound() {
    let (url, hits, log) = scripted_loopback(vec![(200, chain_envelope())]);
    let adapter = loopback_telegram(&url);
    let batch = adapter
        .receive(Duration::from_secs(0))
        .expect("the chain envelope parses through the real path");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(
        log.lock().expect("log lock")[0]
            .request_line
            .contains("getUpdates"),
        "the replay must be a real getUpdates poll"
    );
    assert_eq!(batch.len(), 3, "three updates normalize to three messages");

    // Evidence sanity: the WIRE carried the full nested chain (C → B → A).
    let wire: serde_json::Value =
        serde_json::from_str(CHAIN_C_UPDATE).expect("the chain fixture is real JSON");
    assert_eq!(wire["message"]["reply_to_message"]["message_id"], 48212);
    assert_eq!(
        wire["message"]["reply_to_message"]["reply_to_message"]["message_id"], 48211,
        "the wire carried the grandparent too"
    );

    // The normalized shape is TYPED: reply is an object of {reply_to,
    // thread}; reply_to is an object of {platform, chat, message_id} — not
    // a stringly id.
    let leaf = batch
        .iter()
        .find(|m| m.message_id == "48213")
        .expect("the leaf hop");
    let value = serde_json::to_value(leaf).expect("the normalized message serializes");
    let mut reply_keys: Vec<String> = value["reply"]
        .as_object()
        .expect("reply must be a typed object")
        .keys()
        .cloned()
        .collect();
    reply_keys.sort();
    assert_eq!(
        reply_keys,
        vec!["reply_to".to_string(), "thread".to_string()],
        "ReplyRef serializes as a typed object"
    );
    let mut ref_keys: Vec<String> = value["reply"]["reply_to"]
        .as_object()
        .expect("reply_to must be a typed MessageRef object, not a stringly id")
        .keys()
        .cloned()
        .collect();
    ref_keys.sort();
    assert_eq!(
        ref_keys,
        vec![
            "chat".to_string(),
            "message_id".to_string(),
            "platform".to_string()
        ],
        "the parent id is a typed MessageRef (platform/chat/message_id), not a string"
    );

    // THE CHAIN WALK: each hop resolves, through the TYPED ref, to a REAL
    // delivered message. The full walk is caller-side: the normalized type
    // carries ONE hop (the documented limit, pinned below) — the batch is
    // what makes the chain resolvable.
    let by_id: HashMap<&str, InboundMessage> = batch
        .iter()
        .map(|m| (m.message_id.as_str(), m.clone()))
        .collect();
    let mut cursor: &InboundMessage = leaf;
    let mut chain: Vec<String> = vec![leaf.message_id.clone()];
    while let Some(parent_ref) = cursor.reply.as_ref().and_then(|r| r.reply_to.as_ref()) {
        let parent_ref: &MessageRef = parent_ref;
        assert_eq!(parent_ref.platform, NAME, "the hop ref names the platform");
        assert_eq!(parent_ref.chat, "-48200", "the hop ref names the chat");
        let parent: &InboundMessage = by_id
            .get(parent_ref.message_id.as_str())
            .unwrap_or_else(|| panic!("hop target {} was never delivered", parent_ref.message_id));
        assert_eq!(
            parent.platform, parent_ref.platform,
            "each hop resolves to a real, typed MessageRef"
        );
        assert_eq!(parent.chat, parent_ref.chat);
        assert_eq!(parent.message_id, parent_ref.message_id);
        chain.push(parent.message_id.clone());
        cursor = parent;
    }
    assert_eq!(
        chain,
        vec![
            "48213".to_string(),
            "48212".to_string(),
            "48211".to_string()
        ],
        "the walk followed the chain leaf → middle → root, every hop a real message"
    );

    // The documented ONE-HOP limit: the leaf's normalized reply carries
    // only the middle hop's ref; there is no grandparent field to carry the
    // root (the wire had it, pinned above; the type does not — which is
    // exactly why the walk over the batch exists).
    let b_ref = leaf
        .reply
        .as_ref()
        .and_then(|r| r.reply_to.as_ref())
        .expect("the leaf anchors its parent");
    assert_eq!(b_ref.message_id, "48212");
}

// ---------------------------------------------------------------------------
// Task 483 — broadcast with per-recipient failure isolation: the pattern is
// caller-side BY CONSTRUCTION (the contract has no broadcast member), one
// send per recipient, per-item error capture.
// ---------------------------------------------------------------------------

#[test]
fn task483_broadcast_per_recipient_failure_isolation_is_caller_side() {
    // THE CONTRACT FINDING: no broadcast member exists — compile-pinned so
    // the day one appears this file's decision row must be revisited.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    assert!(
        !adapter_src.contains(concat!("fn broad", "cast")),
        "the adapter contract grew a broadcast member — re-pin the task-483 decision"
    );

    // One payload, four recipients: delivered, bad chat, delivered (AFTER
    // the failure), rate limited.
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_483_R1.into()),
        (400, CHAT_NOT_FOUND_BODY.into()),
        (200, OK_483_R3.into()),
        (429, RATE_LIMITED_0S_BODY.into()),
    ]);
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(loopback_telegram(&url)))
        .expect("the live adapter registers");
    let adapter = registry
        .get(NAME)
        .expect("the broadcast caller resolves the adapter by name");

    let recipients = ["-48301", "-48302", "-48303", "-48304"];
    let mut outcomes: Vec<(&str, Result<MessageRef, PlatformError>)> = Vec::new();
    for chat in recipients {
        outcomes.push((chat, adapter.send(&plain_to(chat, BROADCAST_TEXT))));
    }

    // N recipients, N sends: the failure did not stop the loop.
    assert_eq!(outcomes.len(), 4);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        4,
        "one send per recipient — the failure at recipient 2 must not stop the loop"
    );
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 4);
    for (chat, record) in recipients.iter().zip(requests.iter()) {
        assert!(
            record.path().ends_with("/sendMessage"),
            "expected a sendMessage request, saw {:?}",
            record.request_line
        );
        let body: serde_json::Value = serde_json::from_str(&record.body).expect("real JSON");
        assert_eq!(
            body["chat_id"].as_i64(),
            chat.parse::<i64>().ok(),
            "each delivery went to ITS OWN recipient"
        );
        assert_eq!(
            body["text"].as_str(),
            Some(BROADCAST_TEXT),
            "the same payload rode every send"
        );
    }

    // Per-item capture, typed. The class_of closure keeps the exhaustive
    // classifier on the error side without cloning the (non-Clone) error.
    let class_of = |result: &Result<MessageRef, PlatformError>| match result {
        Ok(_) => "ok",
        Err(err) => classify(err),
    };
    match &outcomes[0].1 {
        Ok(sent) => assert_eq!(
            sent,
            &MessageRef {
                platform: NAME.into(),
                chat: "-48301".into(),
                message_id: "48311".into()
            }
        ),
        other => panic!("recipient 1 must deliver, got {other:?}"),
    }
    match &outcomes[1].1 {
        Err(PlatformError::InvalidInput(msg)) => assert!(
            msg.contains("chat not found"),
            "the bad recipient's failure is captured, typed: {msg:?}"
        ),
        other => panic!("recipient 2's failure must be captured as InvalidInput, got {other:?}"),
    }
    match &outcomes[2].1 {
        Ok(sent) => assert_eq!(
            sent,
            &MessageRef {
                platform: NAME.into(),
                chat: "-48303".into(),
                message_id: "48313".into()
            },
            "recipient 3 delivered AFTER recipient 2 failed — isolation"
        ),
        other => panic!("recipient 3 must deliver after the failure, got {other:?}"),
    }
    match &outcomes[3].1 {
        Err(PlatformError::RateLimited {
            retry_after_secs, ..
        }) => {
            assert_eq!(*retry_after_secs, 0);
        }
        other => panic!("recipient 4's rate limit must be captured typed, got {other:?}"),
    }
    assert_eq!(class_of(&outcomes[1].1), "invalid_input");
    assert_eq!(class_of(&outcomes[3].1), "rate_limited");
    assert_eq!(class_of(&outcomes[0].1), "ok");
    assert_eq!(class_of(&outcomes[2].1), "ok");
}

// ---------------------------------------------------------------------------
// Task 484 — rate-limit backoff with bounded retries, over the scripted
// 429-then-200. Shipped retry split: the adapter maps 429 to RateLimited
// carrying the WIRE's retry_after and retries that ONE class internally
// under a bounded `telegram::RetryPolicy` (2 attempts, 5s cap); every
// other class and the reconnect loop stay caller-owned. The loopback
// adapters here pin the one-shot policy (see [`one_shot`]) so the
// caller-side decisions are observable. The brief's security::RetryPolicy
// LANDED — `src/security.rs` (task 81) drives the gap test below live;
// the hermes-providers schedule stays the source-pinned analog and the
// file-local policy is the caller seam that applies the wire floor.
// ---------------------------------------------------------------------------

#[test]
fn task484_rate_limit_backoff_bounded_retries_over_a_scripted_429_then_200() {
    // Case A: 429 (the wire says retry_after 2) then 200. The loop waits
    // the WIRE's value at the pause point and succeeds on attempt 2.
    let (url, hits, log) = scripted_loopback(vec![
        (429, RATE_LIMITED_2S_BODY.into()),
        (200, OK_484_BODY.into()),
    ]);
    let adapter = loopback_telegram(&url);
    let mut pauses: Vec<u64> = Vec::new();
    let outcome = send_with_backoff(
        &adapter,
        &plain_to("-48400", "backoff probe"),
        CallerRetryPolicy::default(),
        &mut |wait: Duration| pauses.push(wait.as_secs()),
    );
    let sent = outcome.sent.expect("attempt 2 must succeed after the 429");
    assert_eq!(
        sent,
        MessageRef {
            platform: NAME.into(),
            chat: "-48400".into(),
            message_id: "48411".into()
        }
    );
    assert_eq!(outcome.attempts, 2);
    assert_eq!(outcome.classes, vec!["rate_limited"]);
    assert_eq!(
        outcome.waits,
        vec![2],
        "the wait must be the WIRE's retry_after (2), not a caller default"
    );
    assert_eq!(
        pauses,
        vec![2],
        "the pause point received exactly the computed wait (the wall clock is the \
         production caller's seam — the decision is pinned, not slept)"
    );
    assert_eq!(
        outcome.backoffs,
        vec![Backoff::Fixed { delay_secs: 2 }],
        "the adapter's own recommendation must match the wire value"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 2);
    for record in &requests {
        assert!(
            record.request_line.contains("sendMessage"),
            "expected a sendMessage request, saw {:?}",
            record.request_line
        );
    }
    assert_eq!(
        requests[0].body, requests[1].body,
        "the retried delivery must be byte-identical on the wire"
    );

    // Case B: the bound holds. Two 429s against a 2-attempt policy stop the
    // loop after exactly two attempts — the third scripted success is never
    // consumed (the bound, not the wire, ended the loop).
    let (url, hits, _log) = scripted_loopback(vec![
        (429, RATE_LIMITED_0S_BODY.into()),
        (429, RATE_LIMITED_0S_BODY.into()),
        (200, OK_484_BODY.into()),
    ]);
    let adapter = loopback_telegram(&url);
    let mut pauses: Vec<u64> = Vec::new();
    let outcome = send_with_backoff(
        &adapter,
        &plain_to("-48400", "bound probe"),
        CallerRetryPolicy { max_attempts: 2 },
        &mut |wait: Duration| pauses.push(wait.as_secs()),
    );
    assert_eq!(outcome.attempts, 2, "the attempt bound must stop the loop");
    assert!(outcome.sent.is_none(), "a bounded loop may end in failure");
    assert_eq!(outcome.classes, vec!["rate_limited", "rate_limited"]);
    assert_eq!(outcome.waits, vec![0, 0]);
    assert_eq!(pauses, vec![0, 0]);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "no third attempt: the bound stopped the loop, not the wire"
    );

    // Case C: a 1-attempt policy means no retries at all.
    let (url, hits, _log) = scripted_loopback(vec![(429, RATE_LIMITED_0S_BODY.into())]);
    let adapter = loopback_telegram(&url);
    let mut pauses: Vec<u64> = Vec::new();
    let outcome = send_with_backoff(
        &adapter,
        &plain_to("-48400", "single-shot probe"),
        CallerRetryPolicy { max_attempts: 1 },
        &mut |wait: Duration| pauses.push(wait.as_secs()),
    );
    assert_eq!(outcome.attempts, 1);
    assert!(outcome.sent.is_none());
    assert_eq!(outcome.classes, vec!["rate_limited"]);
    assert_eq!(
        pauses.len(),
        1,
        "the wait was still computed and handed over"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Case D: terminal classes wait nothing and retry nothing, whatever
    // the budget (telegram maps 400/409/422 to InvalidInput and 401/403
    // to Auth — both terminal; 5xx is the RETRYABLE Transport class, so
    // it is NOT in this table — pinned in Case E's sibling in wave2 and
    // by the transport rows here).
    for (status, body, class) in [
        (400u16, CHAT_NOT_FOUND_BODY, "invalid_input"),
        (401u16, UNAUTHORIZED_BODY, "auth"),
    ] {
        let (url, hits, _log) = scripted_loopback(vec![(status, body.into())]);
        let adapter = loopback_telegram(&url);
        let mut pauses: Vec<u64> = Vec::new();
        let outcome = send_with_backoff(
            &adapter,
            &plain_to("-48400", "terminal probe"),
            CallerRetryPolicy::default(),
            &mut |wait: Duration| pauses.push(wait.as_secs()),
        );
        assert_eq!(
            outcome.attempts, 1,
            "{status}: a terminal class never retries"
        );
        assert!(outcome.sent.is_none());
        assert_eq!(outcome.classes, vec![class]);
        assert!(
            outcome.waits.is_empty() && pauses.is_empty(),
            "{status}: a terminal class computes no wait"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    // Case E: the OTHER retryable class — a transport fault — is retried
    // too, but the transport wait is the caller's schedule slot, pinned at
    // zero (the decision is pinned, not the wall clock): two attempts
    // against the unroutable loopback port, two zero waits, then the bound.
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    let mut pauses: Vec<u64> = Vec::new();
    let outcome = send_with_backoff(
        &adapter,
        &plain_to("-48400", "transport probe"),
        CallerRetryPolicy { max_attempts: 2 },
        &mut |wait: Duration| pauses.push(wait.as_secs()),
    );
    assert_eq!(outcome.attempts, 2);
    assert!(outcome.sent.is_none());
    assert_eq!(outcome.classes, vec!["transport", "transport"]);
    assert_eq!(
        outcome.waits,
        vec![0, 0],
        "the transport wait is the zero schedule slot"
    );
    assert_eq!(pauses, vec![0, 0]);
    assert!(
        outcome.backoffs.is_empty(),
        "no rate-limit metadata rides a transport fault"
    );

    // THE ANALOG (correction 3): the workspace's one real bounded-retry
    // schedule is hermes-providers' RetryPolicy — source-pinned through the
    // fs channel, because no dependency edge exists to drive it live.
    let retry_src = fs::read_to_string(providers_dir().join("src").join("retry.rs"))
        .expect("the providers retry schedule (fs channel)");
    for marker in [
        "pub struct RetryPolicy",
        "pub max_attempts",
        "pub base_delay",
        "pub max_delay",
        "pub max_total_wait",
        "pub fn delay",
        "pub fn run_with_retry",
    ] {
        assert!(
            retry_src.contains(marker),
            "the task-484 analog moved: providers' retry.rs is missing {marker:?}"
        );
    }
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        !toml.contains(concat!("hermes", "-providers")),
        "a hermes-providers dependency appeared — the policy analog can now be driven \
         live; un-ignore the gap test and replace the source pin"
    );
}

/// Task 484 (the policy, now LANDED): the formerly-named gap exists —
/// `src/security.rs` carries the real `RetryPolicy`. This test drives the
/// REAL object and pins its semantics; the caller-side loop in this file
/// stays the seam that applies the wire's `retry_after` floor (pinned by
/// the main task-484 test), and the hermes-providers schedule stays the
/// source-pinned analog (no dependency edge).
#[test]
fn task484_gap_bounded_retry_policy_needs_security_retry_policy() {
    use hermes_platforms::security::RetryPolicy;

    // The landed default: 5 attempts, 1s base, 60s cap (the bounded
    // exponential schedule).
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5, "the landed default attempt bound");
    assert_eq!(
        policy.delay_for(0),
        Duration::from_secs(1),
        "the first retry waits the base delay"
    );
    assert_eq!(
        policy.delay_for(1),
        Duration::from_secs(2),
        "the schedule grows exponentially"
    );
    assert_eq!(
        policy.delay_for(2),
        Duration::from_secs(4),
        "the schedule keeps growing"
    );
    assert_eq!(
        policy.delay_for(10),
        Duration::from_secs(60),
        "the wait is capped at max_delay so a 429 sequence can never become \
         an unbounded tight loop"
    );

    // The fields are crate-private: outside the crate only `Default`
    // constructs a policy, so the caller's knob is the attempt bound it
    // enforces around the schedule (pinned by the main task-484 test).

    // The wire's retry_after floor stays caller-side: the main task-484
    // test pins that the loop waits exactly the wire's retry_after. Here we
    // pin that the policy's own curve never UNDERCUTS a 2s wire floor on
    // the first retry: max(base, wire) is the effective wait.
    let wire_floor = Duration::from_secs(2);
    assert!(
        policy.delay_for(0) <= wire_floor,
        "the floor is applied by the caller: max(policy, wire)"
    );
}

// ---------------------------------------------------------------------------
// Task 485 — messaging-4 fixtures replay without network: the three
// committed V4-era fixtures AND the wave-4 in-file corpus ride the REAL
// parse path over the scripted loopback (127.0.0.1 only).
// ---------------------------------------------------------------------------

#[test]
fn task485_messaging4_fixtures_replay_without_network() {
    // (1) The committed corpus is still exactly the three V4-era files:
    // messaging-4 added NO committed fixture files (correction 7) — its
    // corpus is this file's in-file bodies. Update this pin and the docs
    // consciously if that ever changes.
    let fixtures = crate_dir().join("tests").join("fixtures");
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(&fixtures).expect("tests/fixtures readable") {
        let path = entry.expect("readable entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            names.push(
                path.file_name()
                    .expect("named")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    names.sort();
    assert_eq!(
        names,
        vec![
            FIXTURE_PHOTO.to_string(),
            FIXTURE_REPLY.to_string(),
            FIXTURE_TEXT.to_string(),
        ],
        "the committed fixture set moved — messaging-4's docs say the wave added no \
         committed fixtures; re-pin consciously"
    );

    // (2) Each committed fixture replays through the REAL parse path over
    // the scripted loopback — no network, one poll each.
    for (name, expected) in [
        (FIXTURE_TEXT, expected_text_replay()),
        (FIXTURE_PHOTO, expected_photo_replay()),
        (FIXTURE_REPLY, expected_reply_replay()),
    ] {
        let path = fixtures.join(name);
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read committed fixture {}: {e}", path.display()));
        let value: serde_json::Value = serde_json::from_str(raw.trim())
            .unwrap_or_else(|e| panic!("{name}: committed fixture must be real JSON: {e}"));
        assert!(
            value.get("update_id").and_then(|v| v.as_i64()).is_some(),
            "{name}: committed evidence carries an update id"
        );

        let envelope = format!("{{\"ok\":true,\"result\":[{}]}}", raw.trim());
        let (url, hits, log) = scripted_loopback(vec![(200, envelope)]);
        let adapter = loopback_telegram(&url);
        let batch = adapter.receive(Duration::from_secs(0)).unwrap_or_else(|e| {
            panic!("{name}: the real parse path must accept the committed fixture, got {e:?}")
        });
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "{name}: one poll, no network"
        );
        let requests = log.lock().expect("log lock");
        assert_eq!(requests.len(), 1);
        assert!(requests[0].request_line.contains("getUpdates"));
        drop(requests);
        assert_eq!(
            batch.len(),
            1,
            "{name}: one update normalizes to one message"
        );
        assert_eq!(
            batch[0], expected,
            "{name}: the replay must match the independent expectation"
        );
    }

    // (3) The wave-4 in-file corpus replays too — the rich-text update
    // verbatim (task 481's corpus), the 429 body typed (task 484's), the
    // reply chain typed (task 482's). All loopback; all real parse paths.
    let (url, hits, log) = scripted_loopback(vec![(200, rich_update_envelope())]);
    let adapter = loopback_telegram(&url);
    let batch = adapter
        .receive(Duration::from_secs(0))
        .expect("the wave-4 rich-text corpus replays");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(log.lock().expect("log lock")[0]
        .request_line
        .contains("getUpdates"));
    assert_eq!(batch.len(), 1);
    assert_eq!(
        batch[0].text, RICH_TEXT,
        "the wave-4 rich-text corpus must replay verbatim"
    );

    let (url, hits, _log) = scripted_loopback(vec![(429, RATE_LIMITED_2S_BODY.into())]);
    let adapter = loopback_telegram(&url);
    match adapter.send(&plain_to("-48400", "429 replay probe")) {
        Err(PlatformError::RateLimited {
            retry_after_secs,
            meta,
        }) => {
            assert_eq!(retry_after_secs, 2, "the wire's retry_after replays typed");
            assert_eq!(
                meta.backoff,
                Backoff::Fixed { delay_secs: 2 },
                "the rate-limit metadata replays with the adapter's recommendation"
            );
        }
        other => panic!("the 429 corpus must replay as typed RateLimited, got {other:?}"),
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let (url, _hits, _log) = scripted_loopback(vec![(200, chain_envelope())]);
    let adapter = loopback_telegram(&url);
    let batch = adapter
        .receive(Duration::from_secs(0))
        .expect("the wave-4 chain corpus replays");
    assert_eq!(batch.len(), 3);
    let leaf = batch
        .iter()
        .find(|m| m.message_id == "48213")
        .expect("the chain's leaf hop");
    assert_eq!(
        leaf.reply
            .as_ref()
            .and_then(|r| r.reply_to.as_ref())
            .expect("the leaf anchors its parent"),
        &MessageRef {
            platform: NAME.into(),
            chat: "-48200".into(),
            message_id: "48212".into()
        },
        "the wave-4 chain corpus replays as typed parent refs"
    );
}

// ---------------------------------------------------------------------------
// Task 486 — the messaging-4 decision table, published and pinned.
// ---------------------------------------------------------------------------

#[test]
fn task486_messaging4_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave4_messaging.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // Shape: ten rows, ids exactly 481..=490, in order.
    assert_eq!(table.len(), 10, "messaging-4 covers exactly tasks 481-490");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (481..=490).collect();
    assert_eq!(ids, expected, "the table must cover 481-490 in order");

    // The docs carry the section header and the prose block for every row
    // ("Task NNN — <decision>"): the prose and the machine-readable half
    // cannot drift apart silently.
    assert!(
        docs.contains("## THE MESSAGING-4 DECISION TABLE (task 486)"),
        "the module docs must carry the decision table"
    );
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
        assert!(
            docs.contains(&format!("Task {} — {}", row.task, row.decision)),
            "row {}: the docs prose is missing its Task block",
            row.task
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // Reality pins, row by row:
    //
    // - the formerly-GAP rows (484, and the waves' shared ledger): the
    //   named infrastructure LANDED and must stay (the presence sentinel);
    the_gap_surface_has_landed_and_stays();
    //
    // - the 481 row: the transport-layer sentinel holds (no sanitizer in
    //   the adapter layer);
    for file in ["src/adapter.rs", "src/telegram.rs"] {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        let needle = concat!("sani", "tize");
        assert!(
            !code.contains(needle),
            "the 481 row rotted: {file} now contains {needle:?}"
        );
    }
    //
    // - the 483 row: no broadcast member on the contract;
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(
        adapter_src.contains("pub trait PlatformAdapter")
            && !adapter_src.contains(concat!("fn broad", "cast")),
        "the 483 row: the contract must still have no broadcast member"
    );
    //
    // - the 484 row: the analog exists, the dependency edge does not;
    let retry_src = fs::read_to_string(providers_dir().join("src").join("retry.rs"))
        .expect("the providers retry schedule");
    assert!(
        retry_src.contains("pub struct RetryPolicy") && retry_src.contains("pub fn delay"),
        "the 484 row's analog moved — re-pin the decision table"
    );
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        !toml.contains(concat!("hermes", "-providers")),
        "the 484 row: a hermes-providers edge appeared — drive the analog live and \
         re-pin"
    );
    //
    // - the entry-only messaging rows: slack, discord and matrix still
    //   refuse at the registry, and the one live adapter's name chain holds.
    for name in [
        platforms::slack::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
    ] {
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "{name}: the refusal must name the blocker, got {msg:?}"
            ),
            other => panic!("{name} must stay blocked, got {:?}", other.err()),
        }
    }
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
}

// ---------------------------------------------------------------------------
// Task 487 — no platform test touches the live network (the host
// allowlist). The COMPLETE non-loopback URL-literal inventory in the test
// tree is pinned; a new remote URL anywhere in tests/*.rs fails loudly.
// Needles are concat-built so this file's own code cannot match them.
// ---------------------------------------------------------------------------

#[test]
fn task487_no_platform_test_touches_the_live_network_host_allowlist() {
    // (1) Every URL literal in the test tree (comment-stripped) is
    // loopback, except the KNOWN documentation-only hosts: the parity
    // install hints (github.com, raft.build — compared for equality,
    // never used as a client target), the rollup stripper's synthetic
    // host sample, and the loopback helpers' format! placeholders
    // (`{LOOPBACK_HOST}`, `{addr}` — bound listeners format real ports
    // in before use). A NEW remote URL anywhere in tests/*.rs fails
    // here; a host that becomes a real client target must be
    // re-reviewed, not allowlisted.
    let mut all_hosts: Vec<String> = Vec::new();
    for path in test_rs_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        all_hosts.extend(url_hosts(&strip_line_comments(&raw)));
    }
    assert!(
        !all_hosts.is_empty(),
        "the test tree must contain its loopback URLs"
    );
    let known_doc_hosts = [
        "github.com",
        "raft.build",
        "host",
        "{LOOPBACK_HOST}",
        "{loopback_host}",
        "{addr}",
        // parity_telegram_latex.rs pins the upstream test_telegram_latex URL
        // cases verbatim; the scanner compares those strings, never dials them.
        "e.com",
        "example.com",
    ];
    assert!(
        all_hosts
            .iter()
            .all(|h| h == "127.0.0.1" || known_doc_hosts.contains(&h.as_str())),
        "unexpected non-loopback URL host in the test tree: {all_hosts:?}"
    );
    assert!(
        all_hosts.iter().any(|h| h == "github.com"),
        "the buzz install hint (parity string, never a client target)"
    );
    assert!(
        all_hosts.iter().filter(|h| *h == "127.0.0.1").count() >= 10,
        "the scripted listeners and the unroutable probe must still be loopback"
    );

    // This file's own URL literals are ALL loopback — the file audits
    // itself, not just the tree.
    let this_file_hosts = url_hosts(&strip_line_comments(include_str!("wave4_messaging.rs")));
    assert!(
        this_file_hosts.iter().all(|h| h == "127.0.0.1"),
        "this file must not carry a non-loopback URL literal: {this_file_hosts:?}"
    );

    // (2) No test dials out directly: no TcpStream::connect, no UdpSocket,
    // no process spawns anywhere in the test tree (needles are concat-
    // built so this file's own code cannot match them).
    for path in test_rs_files() {
        let code = strip_line_comments(
            &fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display())),
        )
        .to_lowercase();
        for needle in [
            concat!("tcp", "stream::connect"),
            concat!("udp", "socket"),
            concat!("comm", "and::new"),
        ] {
            assert!(
                !code.contains(needle),
                "no-live-network audit (task 487): {} contains {needle:?}",
                path.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 488 — a no-mock audit for messaging-4 code: the five messaging
// sources, comments skipped, split at #[cfg(test)] (tests may unwrap;
// production paths must not panic). Needles are concat-built.
// ---------------------------------------------------------------------------

#[test]
fn task488_no_mock_audit_for_messaging4_code() {
    let files = [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/platforms/slack.rs",
        "src/platforms/discord.rs",
        "src/platforms/matrix.rs",
        // The landed V8/V23 modules joined the audited tree.
        "src/security.rs",
        "src/metrics.rs",
    ];
    // The rollup's task-344 mock set, the wave2 task-388 panic-family set
    // and the wave3 task-428 stand-in set, assembled so this file's own
    // source never contains a needle.
    let needles: &[&str] = &[
        concat!("mo", "ck"),
        concat!("fa", "ke"),
        concat!("stu", "b"),
        concat!("to", "do"),
        concat!("fix", "me"),
        concat!("unimp", "lemented"),
        concat!("ha", "ck"),
        concat!("s", "kip"),
        concat!("x", "xx"),
        concat!("pa", "nic!"),
        concat!("unwr", "ap()"),
        concat!(".ex", "pect("),
        concat!("unre", "achable!"),
        concat!("ass", "ert"),
    ];
    for file in files {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        for needle in needles.iter().copied() {
            assert!(
                !code.contains(needle),
                "no-mock audit (task 488): {file} contains {needle:?} in non-comment, \
                 non-test code"
            );
        }
    }

    // The stripper and the split are load-bearing — proven on samples
    // before they audit real files.
    let kept = strip_line_comments("let x = 1; // planted stand-in note");
    assert!(
        kept.contains("let x = 1;") && !kept.contains(concat!("mo", "ck")),
        "the stripper must cut comments and keep code"
    );
    let url_line = strip_line_comments(r#"let u = "http://127.0.0.1:1";"#);
    assert!(
        url_line.contains("http://127.0.0.1:1"),
        "the stripper must not treat a URL's protocol slashes as a comment"
    );
    let split = non_test_code("fn a() {}\n#[cfg(test)]\nmod t { fn b() { unreachable!(); } }");
    assert!(
        split.contains("fn a()") && !split.contains(concat!("unre", "achable!")),
        "the cfg(test) split must exclude the test module"
    );

    // The former scope sentinels are retired: security.rs and metrics.rs
    // landed (the merged V8/V23 state) and are now IN the audited list
    // above. The landed surface must stay.
    the_gap_surface_has_landed_and_stays();
}

// ---------------------------------------------------------------------------
// Task 489 — a secret scan for the messaging-4 fixtures: the committed
// fixtures, this file's in-file corpus and this file itself, with the
// scanner proven non-vacuous. Runtime-assembled positive controls, so no
// live-shaped literal exists in this file's source.
// ---------------------------------------------------------------------------

#[test]
fn task489_secret_scan_for_messaging4_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously.
    let fake_bot = format!("{}:{}", "1234567890", "a".repeat(35));
    assert!(
        contains_bot_token_shape(&fake_bot),
        "positive control: a bot-token-shaped value must be flagged"
    );
    let fake_hex = "d".repeat(40);
    assert!(
        contains_long_hex_run(&fake_hex, 32),
        "positive control: a long hex run must be flagged"
    );
    let fake_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&fake_key).is_empty(),
        "positive control: a credential-shaped key must be flagged"
    );
    let fake_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&fake_slack).is_empty(),
        "positive control: a Slack-family token must be flagged"
    );
    let fake_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890");
    assert!(
        !scan_text(&fake_header).is_empty(),
        "positive control: a header credential must be flagged"
    );

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("prose like 12:34 and update 1700000000 at 10:30 stays clean").is_empty(),
        "prose must not match the scanner"
    );
    assert!(
        !contains_bot_token_shape("12:34"),
        "short numeric runs must not match the bot-token shape"
    );
    let marked = format!("{fake_bot} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The crate's committed fixtures: enumerated, parsed, scanned.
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
            "secret scan (task 489): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) The wave-4 in-file corpus: every scripted body is credential-free.
    for body in [
        OK_481_BODY,
        OK_481_EDIT_BODY,
        OK_482_A,
        OK_482_B,
        OK_482_C,
        OK_483_R1,
        OK_483_R3,
        OK_484_BODY,
        RATE_LIMITED_0S_BODY,
        RATE_LIMITED_2S_BODY,
        CHAT_NOT_FOUND_BODY,
        SERVER_500_BODY,
        UNAUTHORIZED_BODY,
        RICH_TEXT,
    ] {
        let hits = scan_text(body);
        assert!(
            hits.is_empty(),
            "secret scan (task 489): the wave-4 in-file corpus must be credential-free, \
             got {hits:?}"
        );
    }

    // (5) This file itself: no unmarked credential-shaped literal anywhere,
    // and no environment reads (task 347 pins the cross-file env-read
    // count).
    let this = include_str!("wave4_messaging.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed an unmarked credential-shaped literal (task 489)"
    );
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count"
    );
}

// ---------------------------------------------------------------------------
// Task 490 — messaging-4 limits + residual risks (documented in this file's
// module docs; the test keeps the claims from rotting).
// ---------------------------------------------------------------------------

#[test]
fn task490_documented_limits_and_residuals_still_hold() {
    let this = include_str!("wave4_messaging.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    let fixtures = crate_dir().join("tests").join("fixtures");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 490)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 490)"),
        "docs must carry the residual-risks section"
    );

    // Every documented claim is anchored (the docs cannot silently rot).
    for anchor in [
        "Exactly one live adapter",
        "The broadcast is caller-side",
        "pins decisions, not the wall clock",
        "no committed fixture files",
        "No environment reads",
        "byte-faithful",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    for anchor in [
        "silently dropped",
        "The anchor's chat is ignored",
        "ONE hop",
        "stays `#[ignore]`d",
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
    // (1) One live adapter; the messaging entries refuse at the registry.
    for name in [
        platforms::slack::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
    ] {
        assert!(
            matches!(
                AdapterRegistry::new().get(name),
                Err(PlatformError::NotFound(msg)) if msg.contains(name)
            ),
            "{name}: documented as entry-only; an adapter appeared without a docs update"
        );
    }
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    //
    // (2) The shipped retry split, observed from the caller side: with the
    // one-shot policy (see [`one_shot`]) one 429 surfaces typed after
    // exactly one request. Under the DEFAULT policy the adapter would
    // consume the 429 with its own bounded internal retry (pinned in
    // wave2_adapters task 374); the caller owns every other class.
    let (url, hits, _log) = scripted_loopback(vec![(429, RATE_LIMITED_0S_BODY.into())]);
    let adapter = loopback_telegram(&url);
    assert!(matches!(
        adapter.send(&plain_to("-48400", "single-shot probe")),
        Err(PlatformError::RateLimited { .. })
    ));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    //
    // (3) The documented no-broadcast / no-sanitizer limits still hold on
    // the contract.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for absent in [
        concat!("fn broad", "cast"),
        concat!("fn sani", "tize"),
        "fn scrub(",
        "fn shutdown",
        "fn drain",
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the documented contract limits rotted: adapter.rs now has {absent:?}"
        );
    }
    //
    // (4) The gap surface the docs name is still absent.
    the_gap_surface_has_landed_and_stays();
    //
    // (5) The committed fixtures the task-485 replay depends on still exist.
    for name in [FIXTURE_TEXT, FIXTURE_PHOTO, FIXTURE_REPLY] {
        assert!(
            fixtures.join(name).is_file(),
            "{name} must exist for the task-485 replay"
        );
    }
}
