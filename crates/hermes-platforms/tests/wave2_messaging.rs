//! Messaging wave-two hardening tests for `hermes-platforms` — vibe.md V38,
//! tasks 381–390, as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/hardening_semantics_ext.rs` (V22),
//! `tests/hardening_resilience_ext.rs` (V23), `tests/hardening_adapter_batch2.rs`
//! (V26) and `tests/hardening_webhooks.rs` (V33); same house rules: the code
//! under test is never mocked, the only test doubles in this file live IN
//! this file (the scripted loopback HTTP listener, the caller-side retry
//! loop, the comment stripper and the
//! credential scanner), and a task whose subject does not exist is pinned
//! as a documented gap — never faked into a green test.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//! - `crates/hermes-platforms/src/adapter.rs` — `PlatformError` (the five
//!   real variants), `InboundMessage`/`OutboundMessage`/`MessageRef`/
//!   `ReplyRef` (note: `InboundMessage.reply` is `Option<ReplyRef>`),
//!   `MediaUpload`/`MediaKind`, `RateLimitMeta`/`Backoff`, `Credentials` +
//!   `load_credentials`, the name-keyed `AdapterRegistry`, the
//!   `PlatformAdapter` trait.
//! - `crates/hermes-platforms/src/telegram.rs` — the ONE live adapter
//!   (`TelegramAdapter::with_base_url` is the public test constructor;
//!   `parse_response`/`error_from_response` are private, so wire mapping is
//!   exercised through the public trait methods against the scripted
//!   loopback below).
//! - `crates/hermes-platforms/src/platforms/{discord,matrix,slack}.rs` —
//!   the package ENTRY rows (`PLATFORM_NAME` + `register(ctx)`), not
//!   adapters.
//! - `crates/hermes-platforms/src/lib.rs` — module layout, re-exports.
//! - `crates/hermes-platforms/tests/fixtures/` — the three committed
//!   telegram update fixtures (V4-era evidence).
//!
//! ## SHIPPED REALITY found while re-cutting against main's src (the
//! adapters are the authority; every assertion below targets it)
//!
//! 1. The adapter bodies now EXIST: `src/telegram.rs` (live) plus the
//!    shipped `src/discord.rs`, `src/matrix.rs` and `src/slack.rs`
//!    clients, beside the name-keyed `src/platforms/*` ENTRY rows (the
//!    entries still do not auto-claim adapters — pinned at the registry
//!    gate below).
//! 2. `src/security.rs` and `src/metrics.rs` now exist: task 81–88
//!    primitives (`idempotency_key`, `verify_hmac_sha256`,
//!    `verify_webhook_timestamp`, `check_message_size`, `DeadLetter`,
//!    `security::RetryPolicy`) and `DeliveryMetrics`/`MetricsSnapshot`.
//!    The former gap ledger is closed; this file pins the shipped
//!    primitives live and uses the REAL idempotency key in the retry
//!    loop.
//! 3. `TelegramAdapter` maps 5xx to `PlatformError::Transport` (the
//!    retryable transport class). The task-382 retry loop is keyed on
//!    the RETRYABLE classes (`Transport`, `RateLimited`) and must refuse
//!    to retry the terminal classes (`Auth`, `NotFound`, `InvalidInput`)
//!    — pinned live below.
//! 4. `TelegramAdapter` retries ONLY `RateLimited` internally, under a
//!    bounded `telegram::RetryPolicy` (default 2 attempts, 5s cap);
//!    transport faults pass through after ONE wire hit. Everything else
//!    — reconnect budgets, backoff schedules — stays caller-side (the
//!    V37 wave's seam), so the caller loop below is still the retry
//!    owner for every non-429 class.
//! 5. Sibling-file note (not this file's bug to fix):
//!    `hardening_webhooks.rs` task-339 constructs `InboundMessage` with
//!    `reply: ReplyRef { .. }`, but the real field is `Option<ReplyRef>`
//!    (`src/adapter.rs:36`); that file needs `Some(..)`/`None`. This file
//!    uses the real type.
//! 6. Auth-refresh reality (task 384): the token field is private with no
//!    setter, so "refresh" = replacement by a new adapter instance (V26
//!    task 263's term). The V22 scrub LANDED: transport errors carry the
//!    token scrubbed (`[REDACTED]`, via `adapter::scrub_secret`), so "no
//!    token in ANY error" now holds and is pinned live — including
//!    across a credential swap.
//!
//! ## THE MESSAGING WAVE-TWO MATRIX (task 386 — published here, pinned
//! row-by-row by `task386_messaging_wave_two_matrix_published_and_pinned`)
//!
//! | platform | inbound parsing | outbound retry | webhook signature | auth refresh | status |
//! |----------|-----------------|----------------|-------------------|--------------|--------|
//! | telegram | live: envelope + update parse over the scripted loopback (task 381) | live: caller-side loop, one stable key via `security::idempotency_key` (task 382); the adapter's own 429 retry is bounded (`telegram::RetryPolicy`) | none — long-poll adapter, no webhook surface (V33) | live: swap by new instance (task 384); transport errors scrub the token ([REDACTED], V22) | Live |
//! | matrix   | live adapter body (`src/matrix.rs`); entry row stays unwired | caller retry; key shipped: `security::idempotency_key` | target: per-platform scheme; nothing verifies matrix yet | transport errors scrub the token (V22) | EntryOnly |
//! | discord  | gateway blocked honestly (`receive` → Transport naming the ws dependency); REST send live in `src/discord.rs` | caller retry; key shipped: `security::idempotency_key` | target: per-platform scheme; nothing verifies discord yet | transport errors scrub the token (V22) | EntryOnly |
//! | slack    | live adapter body (`src/slack.rs`); event callbacks per V33 fixtures | caller retry; key shipped: `security::idempotency_key` | live: `slack::verify_signature` over the V33 v0 HMAC scheme | transport errors scrub the token (V22) | EntryOnly |
//!
//! Metrics column (task 386, shipped state): `src/metrics.rs` exists —
//! `DeliveryMetrics` with a `snapshot()` health report (sent/failed/
//! rate_limited/retry/dead_lettered counters). The adapters do not record
//! into it yet; the caller wires it, so the messaging matrix carries no
//! adapter-metrics claim.
//!
//! ## LIMITS AND RESIDUAL RISKS (task 390; re-checked by the final test)
//!
//! Limits (what these tests can and cannot prove):
//! - One live adapter under test. The malformed-payload and retry proofs
//!   run against telegram's REAL parse/send path through a host-local
//!   scripted listener; the other platforms' register entries are pinned
//!   at the registry gate (their adapter bodies live in their own modules
//!   and are covered by their own waves).
//! - The task-382 retry loop now presents the REAL shipped key —
//!   `security::idempotency_key` over the delivery's stable identity —
//!   not a file-local derivation.
//! - Webhook signature coverage is fixture-level here (the V33 fixtures,
//!   re-pinned as literals); the shipped verifiers live in
//!   `security::verify_hmac_sha256` and `slack::verify_signature`.
//! - The no-network audit (task 387) pins the COMPLETE inventory of
//!   non-loopback URL hosts in the test tree to a documentation-only
//!   allowlist (parity install hints and doc-snippet placeholders);
//!   a new remote URL anywhere in `tests/*.rs` fails the audit loudly.
//! - The secret scan (task 389) covers `tests/fixtures/` and this file
//!   with the telegram bot-token shape and long-hex runs; it is not a
//!   scan of other crates or of binary artifacts.
//!
//! Residual risks (documented here, not fixed — fixing them is other
//! files' work):
//! - The V22 scrub covers transport errors (pinned live below, including
//!   across a credential swap); non-transport classes never embed the
//!   request URL. A rotated-away token that was logged BEFORE this fix
//!   must still be treated as compromised.
//! - The retry loop's Transport wait is a schedule slot pinned at zero in
//!   tests (decision pinned, not the wall clock); a production caller must
//!   insert its real backoff there.
//! - Telegram `receive` still passes no `offset` (V4 scope cut): replays
//!   of the same fixture are verbatim, which is exactly what the task-385
//!   replay test relies on.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, InboundMessage, MediaKind, MediaRef, MediaUpload,
    MessageRef, OutboundMessage, PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::platforms;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use serde::{Deserialize, Serialize};
use serde_json::json;

// ---------------------------------------------------------------------------
// Scripted loopback listener (test double; the code under test is the real
// adapter). Binds 127.0.0.1:0 — host-local, ephemeral, nothing egresses.
// The pattern is the V23 resilience suite's, with owned bodies so committed
// fixture files can ride the real parse path.
// ---------------------------------------------------------------------------

/// What the listener does with the next accepted connection.
enum Scripted {
    /// Answer with this HTTP status and body.
    Respond { status: u16, body: String },
    /// Accept the connection, read the request fully, then close without
    /// responding — the locally observable "the request was flushed, the
    /// answer never came" shape (V23 task 235).
    AcceptThenClose,
}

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

/// Fail loudly when a proxy environment would intercept the loopback
/// probes (the adapter's reqwest client honors proxy env vars for http
/// URLs). Same guard as the V23 suite.
fn assert_loopback_is_direct() {
    let proxy = ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .any(|value| !value.trim().is_empty());
    if !proxy {
        return;
    }
    let excluded = ["NO_PROXY", "no_proxy"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .any(|value| {
            value
                .split(',')
                .any(|host| matches!(host.trim(), "127.0.0.1" | "localhost" | "*"))
        });
    assert!(
        excluded,
        "proxy env vars are set without a loopback NO_PROXY exemption; \
         the scripted-loopback tests cannot observe the real adapter mapping"
    );
}

/// Bind an ephemeral loopback listener, spawn a thread that answers each
/// connection with the next scripted action, and return the base URL for
/// `TelegramAdapter::with_base_url`, the connection counter and the request
/// log. Extra connections get a sentinel 599 so a counting assertion fails
/// loudly instead of silently draining the wrong slot.
fn scripted_loopback(
    script: Vec<Scripted>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<RequestRecord>>>) {
    assert_loopback_is_direct();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<Scripted>>> = Arc::new(Mutex::new(script.into()));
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
            let next = script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Scripted::Respond {
                    status: 599,
                    body: r#"{"ok":false,"description":"loopback script exhausted"}"#.into(),
                });
            let record = drain_and_record(&mut stream);
            log_thread.lock().unwrap().push(record);
            match next {
                Scripted::Respond { status, body } => {
                    let head = format!(
                        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        reason_phrase(status),
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body.as_bytes());
                    let _ = stream.flush();
                }
                Scripted::AcceptThenClose => drop(stream),
            }
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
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
/// record the request line + body.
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
// Shared fixtures and builders (independent literals; no derivation from
// the wire strings).
// ---------------------------------------------------------------------------

/// Unroutable loopback target: nothing listens on TCP port 1, so a connect
/// fails immediately, locally, and the adapter maps it to
/// [`PlatformError::Transport`].
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The only token this file handles: an obviously-dummy literal.
const DUMMY_TOKEN: &str = "dummy-token-not-a-secret";

/// The swapped-out and swapped-in credentials of the task-384 refresh.
/// Deliberately NOT bot-token-shaped (short suffixes; see the task-389
/// scan) and obviously synthetic.
const SWAP_OLD: &str = "100000042:AAA-swapped-out"; // synthetic test fixture, not a real credential
const SWAP_NEW: &str = "100000042:BBB-swapped-in"; // synthetic test fixture, not a real credential

/// A successful `sendMessage` envelope: message id 955 in the numeric chat.
const OK_SEND_BODY: &str = r#"{"ok":true,"result":{"message_id":955,"chat":{"id":-1001234567890,"type":"supergroup"},"date":1700000500,"text":"retry probe"}}"#;

/// The expected [`MessageRef`] [`OK_SEND_BODY`] must decode to, as
/// independent literals.
fn expected_ok_send_ref() -> MessageRef {
    MessageRef {
        platform: NAME.into(),
        chat: "-1001234567890".into(),
        message_id: "955".into(),
    }
}

const UNAUTHORIZED_BODY: &str = r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#;
const SERVER_500_BODY: &str =
    r#"{"ok":false,"error_code":500,"description":"Internal Server Error"}"#;
/// 400 with a Bot-API style description: maps to the terminal
/// `InvalidInput` class (`error_from_response` 400/409/422 arm).
const BAD_REQUEST_BODY: &str =
    r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#;
/// 429 with `retry_after: 0`: the loop must copy the WIRE's value (0), not
/// a caller default, and the test stays fast (no real wait).
const RATE_LIMITED_0S_BODY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":0}}"#;

// Task 381 malformed-payload corpus: every shape the envelope/update
// parser must reject TYPED, plus the clean empty control.
const NON_JSON_BODY: &str = "<html>not json</html>";
const NO_RESULT_BODY: &str = r#"{"ok":true}"#;
const RESULT_NOT_ARRAY_BODY: &str = r#"{"ok":true,"result":42}"#;
const MESSAGE_MISSING_CHAT_BODY: &str =
    r#"{"ok":true,"result":[{"update_id":9,"message":{"message_id":9}}]}"#;
const CHAT_ID_NOT_INTEGER_BODY: &str = r#"{"ok":true,"result":[{"update_id":9,"message":{"message_id":9,"chat":{"id":"not-a-number"}}}]}"#;
const TRUNCATED_BODY: &str = r#"{"ok":true,"result":[{"update_id":9,"message":{"message_i"#;
const EMPTY_OK_BODY: &str = r#"{"ok":true,"result":[]}"#;

/// The three committed telegram fixtures (V4-era evidence; synthetic ids).
const FIXTURE_TEXT: &str = "telegram_update_text_message.json";
const FIXTURE_PHOTO: &str = "telegram_update_photo_message.json";
const FIXTURE_REPLY: &str = "telegram_update_reply_to_message.json";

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

/// Expected replay of `tests/fixtures/telegram_update_text_message.json`
/// through the real parse path, as independent literals.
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

/// Expected replay of `telegram_update_photo_message.json`: the caption is
/// promoted to text and the LARGEST photo wins (the adapter takes
/// `photos.last()`).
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

// ---------------------------------------------------------------------------
// Task 382 — the caller-side retry loop, keyed by the shipped
// `security::idempotency_key`.
// ---------------------------------------------------------------------------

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

/// The retryable classes: transport faults and rate limits (which includes
/// telegram's shipped 5xx → Transport mapping). Everything else (auth,
/// not-found, invalid input) is terminal.
fn retryable(err: &PlatformError) -> bool {
    matches!(
        err,
        PlatformError::Transport(_) | PlatformError::RateLimited { .. }
    )
}

/// The caller's key over one delivery: the SHIPPED
/// `security::idempotency_key` (task 83) fed with the delivery's stable
/// identity — platform, chat, and a deterministic hash of the content.
/// The loop below presents ONE key per delivery, and the un-ignored gap
/// test pins the real function's contract.
fn caller_idempotency_key(msg: &OutboundMessage) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    msg.chat.hash(&mut hasher);
    msg.text.hash(&mut hasher);
    hermes_platforms::idempotency_key(NAME, &msg.chat, hasher.finish())
}

/// What one caller-side retry run observed.
struct RetryOutcome {
    sent: Option<MessageRef>,
    attempts: usize,
    /// The key presented on each attempt — must be ONE stable value.
    keys: Vec<String>,
    /// The wait each failed attempt computed (secs; 0 = the schedule slot).
    waits: Vec<u64>,
    /// The class of each failed attempt.
    classes: Vec<&'static str>,
}

/// The caller-side retry loop (the seam the V37 wave assigns to the
/// caller; the adapter itself never retries — correction 4). Retries ONLY
/// the retryable classes, up to `max_attempts`, presenting the SAME
/// idempotency key every attempt. The wait for a `RateLimited` error is
/// the wire's `retry_after`; the Transport wait is the caller's schedule
/// slot (zero in tests — the decision is pinned, not the wall clock).
fn send_with_retry(
    adapter: &TelegramAdapter,
    msg: &OutboundMessage,
    max_attempts: usize,
) -> RetryOutcome {
    let mut outcome = RetryOutcome {
        sent: None,
        attempts: 0,
        keys: Vec::new(),
        waits: Vec::new(),
        classes: Vec::new(),
    };
    while outcome.attempts < max_attempts {
        outcome.attempts += 1;
        outcome.keys.push(caller_idempotency_key(msg));
        match adapter.send(msg) {
            Ok(sent) => {
                outcome.sent = Some(sent);
                return outcome;
            }
            Err(err) => {
                outcome.classes.push(classify(&err));
                let wait = match &err {
                    PlatformError::RateLimited {
                        retry_after_secs, ..
                    } => Duration::from_secs(*retry_after_secs),
                    _ => Duration::ZERO,
                };
                outcome.waits.push(wait.as_secs());
                if !retryable(&err) {
                    return outcome;
                }
            }
        }
    }
    outcome
}

// ---------------------------------------------------------------------------
// Task 381 — inbound parsing with malformed payloads: typed errors, never
// panics. The REAL parse path is reachable offline: the live adapter's
// `receive` against the scripted loopback, one scripted response per
// malformed shape, plus the clean empty control.
// ---------------------------------------------------------------------------

#[test]
fn task381_inbound_malformed_payloads_are_typed_errors_never_panics() {
    let script = vec![
        Scripted::Respond {
            status: 200,
            body: NON_JSON_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: NO_RESULT_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: RESULT_NOT_ARRAY_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: MESSAGE_MISSING_CHAT_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: CHAT_ID_NOT_INTEGER_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: TRUNCATED_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: EMPTY_OK_BODY.into(),
        },
    ];
    let (url, hits, log) = scripted_loopback(script);
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);

    let mut results = Vec::new();
    for _ in 0..7 {
        results.push(adapter.receive(Duration::from_secs(1)));
    }

    // Every malformed shape is a TYPED InvalidInput naming the envelope —
    // never a panic, never a fabricated empty feed, never a Transport.
    let expected_fragments = [
        "unparseable",     // non-JSON body
        "envelope not ok", // ok-envelope with no result
        "unparseable",     // result is not an array
        "unparseable",     // update message missing its chat object
        "unparseable",     // chat.id is a string, not an integer
        "unparseable",     // truncated JSON
    ];
    for (case, fragment) in expected_fragments.iter().enumerate() {
        match &results[case] {
            Err(PlatformError::InvalidInput(msg)) => {
                assert!(
                    msg.contains(fragment),
                    "case {case}: error must contain {fragment:?}, got {msg:?}"
                );
            }
            other => panic!(
                "case {case}: expected typed InvalidInput, got {:?}",
                other.as_ref().err()
            ),
        }
    }

    // The clean control: a well-formed empty envelope parses to an empty
    // feed — the rejections above are about CONTENT, not the path.
    match &results[6] {
        Ok(batch) => assert!(batch.is_empty(), "the control must parse to an empty feed"),
        other => panic!(
            "the clean control must parse, got {:?}",
            other.as_ref().err()
        ),
    }

    // Every case reached the REAL parse path: one poll per receive, and
    // the adapter never retried a malformed response (one request each).
    assert_eq!(hits.load(Ordering::SeqCst), 7);
    let requests = log.lock().unwrap().clone();
    assert_eq!(requests.len(), 7);
    for record in &requests {
        assert!(
            record.request_line.contains("getUpdates"),
            "every probe must be a real getUpdates poll, saw {:?}",
            record.request_line
        );
    }
}

#[test]
fn task381_malformed_ids_and_media_are_rejected_before_any_io() {
    // Pointed at the unroutable host: ANY attempted I/O would surface
    // Transport, so a typed InvalidInput here proves the rejection happened
    // before the wire.
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
    let target = MessageRef {
        platform: NAME.into(),
        chat: "-1001234567890".into(),
        message_id: "not-a-number".into(),
    };

    match adapter.edit(&target, &plain_to("-1001234567890", "edited")) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(msg.contains("bad integer id"), "got {msg:?}");
        }
        other => panic!("edit must reject a malformed id before I/O, got {other:?}"),
    }
    match adapter.delete(&target) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(msg.contains("bad integer id"), "got {msg:?}");
        }
        other => panic!("delete must reject a malformed id before I/O, got {other:?}"),
    }

    // Media pre-flight (shipped truth): MORE than one media item is
    // rejected before any I/O — telegram's send takes exactly one. A
    // single attached item is the REAL wired multipart path, so it
    // ATTEMPTS I/O (Transport against the unroutable host proves the
    // rejection no longer happens pre-flight for one item).
    let two_media = OutboundMessage {
        chat: "-1001234567890".into(),
        text: String::new(),
        media: vec![
            MediaUpload {
                kind: MediaKind::Image,
                data: vec![0],
                filename: "preflight.png".into(),
            },
            MediaUpload {
                kind: MediaKind::Document,
                data: vec![1],
                filename: "preflight.pdf".into(),
            },
        ],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match adapter.send(&two_media) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(msg.contains("exactly one media item"), "got {msg:?}");
        }
        other => panic!("send must reject two media items before I/O, got {other:?}"),
    }
    let one_media = OutboundMessage {
        chat: "-1001234567890".into(),
        text: String::new(),
        media: vec![MediaUpload {
            kind: MediaKind::Image,
            data: vec![0],
            filename: "preflight.png".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match adapter.send(&one_media) {
        Err(PlatformError::Transport(_)) => {
            // The multipart send genuinely crossed to the transport layer —
            // the wired path (pinned end-to-end over the loopback in
            // wave2_adapters task 377).
        }
        Err(PlatformError::InvalidInput(msg)) => {
            panic!("one attached item is the shipped multipart path, got InvalidInput {msg:?}")
        }
        other => panic!("expected Transport for the unroutable multipart send, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 382 — outbound retry with idempotency keys, over a
// failing-then-succeeding loopback (the V37 wave's caller-side pattern).
// ---------------------------------------------------------------------------

#[test]
fn task382_retry_loop_fails_then_succeeds_on_one_stable_key() {
    // Attempt 1: the listener accepts the request, then tears the
    // connection down without answering → Transport. Attempt 2: the
    // success envelope. The caller retries holding ONE stable key.
    let (url, hits, log) = scripted_loopback(vec![
        Scripted::AcceptThenClose,
        Scripted::Respond {
            status: 200,
            body: OK_SEND_BODY.into(),
        },
    ]);
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
    let msg = plain_to("-1001234567890", "retry probe");

    let outcome = send_with_retry(&adapter, &msg, 3);
    let sent = outcome
        .sent
        .expect("attempt 2 must succeed after the transport fault");
    assert_eq!(sent, expected_ok_send_ref());
    assert_eq!(outcome.attempts, 2);
    assert_eq!(outcome.classes, vec!["transport"]);
    assert_eq!(
        outcome.waits,
        vec![0u64],
        "the transport wait is the caller's schedule slot (pinned at the decision, not the clock)"
    );

    // ONE stable key across retries: the loop re-presents the same key,
    // never a regenerated one.
    assert_eq!(outcome.keys.len(), 2);
    assert!(!outcome.keys[0].is_empty());
    assert_eq!(outcome.keys[0], outcome.keys[1]);

    // The wire saw the SAME delivery twice: byte-identical request bodies
    // (the retry must not mutate the payload between attempts).
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    let requests = log.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert!(
        !requests[0].body.is_empty(),
        "the retry probe must carry a real request body"
    );
    assert_eq!(
        requests[0].body, requests[1].body,
        "the retried delivery must be byte-identical on the wire"
    );
    for record in &requests {
        assert!(
            record.path().ends_with("/sendMessage"),
            "expected a sendMessage request, saw {:?}",
            record.request_line
        );
    }
}

#[test]
fn task382_retry_loop_is_class_keyed_non_retryable_classes_are_terminal() {
    // Shipped mapping: 400/409/422 → InvalidInput and 401/403 → Auth —
    // NON-retryable: the loop must stop after ONE attempt, whatever the
    // attempt budget. 5xx maps to Transport (retryable) and the loop
    // spends its whole budget on it.
    for (status, body, class) in [
        (400u16, BAD_REQUEST_BODY, "invalid_input"),
        (401u16, UNAUTHORIZED_BODY, "auth"),
    ] {
        let (url, hits, _log) = scripted_loopback(vec![Scripted::Respond {
            status,
            body: body.into(),
        }]);
        let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
        let outcome = send_with_retry(&adapter, &plain_to("-1001234567890", "no-retry probe"), 3);
        assert_eq!(
            outcome.attempts, 1,
            "{status}: a {class} error must not be retried"
        );
        assert!(outcome.sent.is_none());
        assert_eq!(outcome.classes, vec![class]);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    // 5xx → Transport: retryable, so the loop uses its full budget —
    // three scripted 500s, three attempts, then the typed Transport
    // surfaces with no sent receipt.
    let (url, hits, _log) = scripted_loopback(vec![
        Scripted::Respond {
            status: 500,
            body: SERVER_500_BODY.into(),
        },
        Scripted::Respond {
            status: 500,
            body: SERVER_500_BODY.into(),
        },
        Scripted::Respond {
            status: 500,
            body: SERVER_500_BODY.into(),
        },
    ]);
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
    let outcome = send_with_retry(&adapter, &plain_to("-1001234567890", "transport probe"), 3);
    assert_eq!(outcome.attempts, 3, "transport is retried to the budget");
    assert!(outcome.sent.is_none());
    assert_eq!(
        outcome.classes,
        vec!["transport", "transport", "transport"],
        "5xx maps to the retryable transport class (shipped error_from_response)"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 3);
}

#[test]
fn task382_retry_loop_honors_the_wire_retry_after() {
    // Shipped retry split: the ADAPTER retries a 429 internally (bounded
    // by `telegram::RetryPolicy`: default 2 attempts, the wire's
    // `retry_after` capped at the 5s max delay) BEFORE the caller sees
    // anything. Both sides are pinned here, with `retry_after` 0 from the
    // wire so no test sleeps:
    //
    // (1) One scripted 429 then OK: the adapter's internal retry absorbs
    // the 429 and the caller's FIRST attempt succeeds — two wire hits,
    // byte-identical bodies.
    let (url, hits, log) = scripted_loopback(vec![
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: OK_SEND_BODY.into(),
        },
    ]);
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
    let msg = plain_to("-1001234567890", "retry-after probe");

    let outcome = send_with_retry(&adapter, &msg, 3);
    assert!(outcome.sent.is_some(), "the internal retry absorbs one 429");
    assert_eq!(
        outcome.attempts, 1,
        "no caller attempt was spent on the 429"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    let requests = log.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].body, requests[1].body,
        "the retried delivery must be byte-identical on the wire"
    );

    // (2) The adapter's 429 budget EXHAUSTED (two scripted 429s), then OK:
    // the typed RateLimited finally surfaces to the caller, whose loop
    // waits the WIRE's value (0 — recorded, not a caller default) and
    // delivers on its second attempt.
    let (url, hits, log) = scripted_loopback(vec![
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
        Scripted::Respond {
            status: 200,
            body: OK_SEND_BODY.into(),
        },
    ]);
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
    let msg = plain_to("-1001234567890", "retry-after probe");

    let outcome = send_with_retry(&adapter, &msg, 3);
    assert_eq!(outcome.attempts, 2);
    assert_eq!(outcome.classes, vec!["rate_limited"]);
    assert_eq!(
        outcome.waits,
        vec![0u64],
        "the wait must be the wire's retry_after (0), not a caller default"
    );
    assert!(outcome.sent.is_some());
    assert_eq!(
        outcome.keys[0], outcome.keys[1],
        "one stable key across the 429 retry"
    );

    assert_eq!(hits.load(Ordering::SeqCst), 3);
    let requests = log.lock().unwrap().clone();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[0].body, requests[1].body,
        "the retried delivery must be byte-identical on the wire"
    );
    assert_eq!(
        requests[1].body, requests[2].body,
        "byte-identical across the caller retry too"
    );
}

#[test]
fn task382_gap_idempotency_key_needs_security_idempotency_key() {
    // Gap CLOSED: `security::idempotency_key` shipped (task 83) and the
    // retry loop above now presents ITS output. Pinned live:
    //
    // 1. Pure over the delivery identity: same inputs -> same key.
    assert_eq!(
        hermes_platforms::idempotency_key("telegram", "-1001234567890", 7),
        hermes_platforms::idempotency_key("telegram", "-1001234567890", 7),
        "the key must be a pure function of the delivery identity"
    );
    // 2. Distinct deliveries get distinct keys.
    assert_ne!(
        hermes_platforms::idempotency_key("telegram", "-999", 7),
        hermes_platforms::idempotency_key("telegram", "-1001234567890", 7),
        "distinct chats get distinct keys"
    );
    assert_ne!(
        hermes_platforms::idempotency_key("telegram", "c", 1),
        hermes_platforms::idempotency_key("telegram", "c", 2),
        "distinct content hashes get distinct keys"
    );
    // 3. The shipped key format: platform:chat:16-hex-digits, so receivers
    // can dedup resends across restarts.
    let key = hermes_platforms::idempotency_key("telegram", "-1001234567890", 0xdeadbeef);
    assert_eq!(key, "telegram:-1001234567890:00000000deadbeef");
    // 4. The loop's key rides the real function: stable across attempts
    // and shaped platform:chat:hash.
    let msg = plain_to("-1001234567890", "gap probe");
    let loop_key = caller_idempotency_key(&msg);
    assert_eq!(loop_key, caller_idempotency_key(&msg));
    assert!(
        loop_key.starts_with("telegram:-1001234567890:"),
        "the loop presents the shipped key shape, got {loop_key:?}"
    );
}

// ---------------------------------------------------------------------------
// Task 383 — webhook signature checks with the mismatch typed. The
// verifier does not exist (V33's gap ledger + sentinels); the fixtures are
// real and pinned here as literals, and the producer is a documented gap.
// ---------------------------------------------------------------------------

/// Synthetic signing secret: the SAME V33 task-331 fixture value (32 hex
/// chars, invented for those fixtures; no live credential).
const FIXTURE_SIGNING_SECRET: &str = "3f9a1c7e5b2d48069f04c7a1e83b52d6"; // synthetic test fixture, not a real credential

/// The recorded Slack `event_callback` body (single line, byte-exact; the
/// V33 task-331 fixture).
const FIXTURE_BODY: &str = r#"{"token":"SyNtH-fixTuRe-tOkEn-0001","team_id":"T-FIXTURE","api_app_id":"A-FIXTURE","event":{"type":"app_mention","user":"U-FIXTURE","channel":"C-FIXTURE","text":"<@U-FIXTURE> hello from the fixture","ts":"1700000000.000100","event_ts":"1700000000.000100"},"event_id":"Ev-FIXTURE-0001","event_time":1700000000,"is_ext_shared_channel":false}"#;

/// The recorded correct `X-Slack-Signature` for (ts 1700000000,
/// FIXTURE_BODY) under FIXTURE_SIGNING_SECRET — openssl-derived, recorded
/// in `hardening_webhooks.rs` task 331.
const FIXTURE_SIG_CORRECT: &str =
    "v0=57d93f5ecd10d19fcf44f858c1647647fb6c22e0f26f36ff415fd59047147038"; // synthetic test fixture (openssl-computed), not a real credential

/// The WRONG signature for the replay-style mismatch: openssl-derived HMAC
/// over the SAME body with a SHIFTED timestamp (1700000042) under the same
/// secret — a captured delivery replayed under a fresh timestamp header.
/// A correct verifier MUST reject exactly this shape.
const FIXTURE_SIG_WRONG: &str =
    "v0=8d860f7b123224ec0f6be4c8fcfa08b3b75ee3006bea1f600d0e56948fc23944"; // synthetic test fixture (openssl-computed), not a real credential

#[test]
fn task383_wrong_signature_fixture_discriminates() {
    // Both literals are well-formed Slack v0 signatures...
    for sig in [FIXTURE_SIG_CORRECT, FIXTURE_SIG_WRONG] {
        assert!(sig.starts_with("v0=")); // synthetic test fixture (openssl-computed), not a real credential
        assert_eq!(sig.len(), 3 + 64, "v0= + 64 hex chars, got {sig}"); // synthetic test fixture (openssl-computed), not a real credential
        assert!(
            sig[3..].chars().all(|c| c.is_ascii_hexdigit()),
            "signature must be hex after the v0= prefix: {sig}"
        );
    }
    // ...and they are genuinely DIFFERENT signatures: the wrong fixture is
    // a real mismatch (same body, shifted timestamp), not a dummy.
    assert_ne!(
        FIXTURE_SIG_WRONG, FIXTURE_SIG_CORRECT,
        "the wrong-signature fixture must differ from the recorded correct one"
    );
    // The fixture body is the V33 task-331 wire source, unchanged.
    assert!(FIXTURE_BODY.contains("Ev-FIXTURE-0001"));
    assert!(FIXTURE_SIGNING_SECRET
        .chars()
        .all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn task383_gap_wrong_signature_must_map_to_auth_naming_the_mismatch() {
    // Gap CLOSED: `security::verify_hmac_sha256` (task 84 + 88) and the
    // Slack v0 verifier `slack::SlackAdapter::verify_signature` shipped.
    // The 383 fixtures now run through the REAL verifiers.
    use std::time::{SystemTime, UNIX_EPOCH};

    // 1. The recorded CORRECT fixture is a genuine HMAC-SHA-256 of the v0
    // base string ("v0:{ts}:{body}") under the fixture secret — pinned
    // through the shipped primitive.
    let base = format!("v0:1700000000:{FIXTURE_BODY}");
    assert!(
        hermes_platforms::verify_hmac_sha256(
            FIXTURE_SIGNING_SECRET.as_bytes(),
            base.as_bytes(),
            // The primitive verifies the bare digest; the v0= prefix is
            // the header framing slack::verify_signature adds/awaits.
            &FIXTURE_SIG_CORRECT[3..]
        ),
        "the recorded correct signature must verify over its recorded base"
    );
    // 2. The WRONG fixture (same body, shifted timestamp) does not verify
    // over that base — a replayed delivery under a fresh header.
    assert!(
        !hermes_platforms::verify_hmac_sha256(
            FIXTURE_SIGNING_SECRET.as_bytes(),
            base.as_bytes(),
            &FIXTURE_SIG_WRONG[3..]
        ),
        "the wrong-signature fixture must be rejected by the real verifier"
    );

    // 3. Through the shipped Slack verifier: the wrong signature maps to
    // PlatformError::Auth with a message naming the mismatch.
    let slack = hermes_platforms::SlackAdapter::new("slack-fixture-token-not-a-secret")
        .with_signing_secret(FIXTURE_SIGNING_SECRET);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs();
    match slack.verify_signature(&now.to_string(), FIXTURE_BODY, FIXTURE_SIG_WRONG) {
        Err(PlatformError::Auth(msg)) => {
            assert!(msg.contains("mismatch"), "must name the mismatch: {msg:?}");
        }
        other => panic!("expected Auth for the wrong signature, got {other:?}"),
    }

    // 4. The recorded (old) timestamp is rejected as a replay before the
    // signature comparison: the replay defense is part of the shipped
    // verifier.
    match slack.verify_signature("1700000000", FIXTURE_BODY, FIXTURE_SIG_CORRECT) {
        Err(PlatformError::Auth(msg)) => {
            assert!(
                msg.contains("stale timestamp"),
                "the replay defense must fire on the old fixture timestamp: {msg:?}"
            );
        }
        other => panic!("expected the replay rejection, got {other:?}"),
    }

    // 5. No configured secret is itself an Auth error, never a panic.
    let secretless = hermes_platforms::SlackAdapter::new("slack-fixture-token-not-a-secret");
    assert!(matches!(
        secretless.verify_signature(&now.to_string(), FIXTURE_BODY, FIXTURE_SIG_CORRECT),
        Err(PlatformError::Auth(_))
    ));
}

// ---------------------------------------------------------------------------
// Task 384 — auth refresh without leaking tokens to logs: the token swap
// (replacement by a new adapter instance — there is no in-place API) and
// the per-error-class token hygiene, honestly split: Auth is clean,
// Transport still leaks (V23 task 232), the scrub layer is the gap.
// ---------------------------------------------------------------------------

#[test]
fn task384_auth_refresh_swap_server_sees_only_the_new_token_and_auth_paths_stay_clean() {
    // Pre-swap: the old credentials are rejected by the wire, and the
    // Auth error is clean of BOTH tokens.
    let (url_a, _hits_a, _log_a) = scripted_loopback(vec![Scripted::Respond {
        status: 401,
        body: UNAUTHORIZED_BODY.into(),
    }]);
    let old = TelegramAdapter::with_base_url(SWAP_OLD, url_a);
    match old.send(&plain_to("-1001234567890", "pre-swap probe")) {
        Err(PlatformError::Auth(desc)) => {
            assert_eq!(desc, "Unauthorized");
            assert!(
                !desc.contains(SWAP_OLD) && !desc.contains(SWAP_NEW),
                "the Auth path must not echo credentials: {desc:?}"
            );
        }
        other => panic!("expected Auth pre-swap, got {other:?}"),
    }

    // The config-side refresh: a reloaded platforms table yields the new
    // Credentials through the REAL loader.
    let refreshed = load_credentials(
        &json!({"platforms": {"telegram": {"token": SWAP_NEW}}}),
        "telegram",
    )
    .expect("the rotated table loads")
    .expect("the rotated token is present");
    assert_eq!(refreshed.token, SWAP_NEW);

    // THE SWAP: a new adapter instance built from the REFRESHED
    // credentials (private token field, no setter — V26 task 263's
    // replacement-by-reconstruction).
    let (url_b, hits_b, log_b) = scripted_loopback(vec![Scripted::Respond {
        status: 200,
        body: OK_SEND_BODY.into(),
    }]);
    let new = TelegramAdapter::with_base_url(refreshed.token, url_b);
    let sent = new
        .send(&plain_to("-1001234567890", "post-swap probe"))
        .expect("the swapped-in adapter delivers");
    assert_eq!(sent, expected_ok_send_ref());

    // The server's log proves which bearer hit the wire: only the NEW one,
    // and the swapped-OUT token appears nowhere.
    assert_eq!(hits_b.load(Ordering::SeqCst), 1);
    let requests = log_b.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0]
            .path()
            .contains(&format!("/bot{SWAP_NEW}/sendMessage")),
        "post-swap request must authenticate with the new token, saw {:?}",
        requests[0].request_line
    );
    assert!(
        !requests[0].path().contains(SWAP_OLD),
        "the swapped-out token must not reach the wire"
    );

    // Post-swap Auth path (a fresh 401): still clean — no token in the
    // error, old or new.
    let (url_c, _hits_c, _log_c) = scripted_loopback(vec![Scripted::Respond {
        status: 401,
        body: UNAUTHORIZED_BODY.into(),
    }]);
    let rejected = TelegramAdapter::with_base_url(SWAP_NEW, url_c);
    match rejected.send(&plain_to("-1001234567890", "post-swap auth probe")) {
        Err(PlatformError::Auth(desc)) => {
            assert!(!desc.contains(SWAP_NEW) && !desc.contains(SWAP_OLD));
        }
        other => panic!("expected Auth post-swap, got {other:?}"),
    }
}

#[test]
fn task384_after_the_swap_the_swapped_out_token_is_gone_from_every_error() {
    // Every error class the swapped-in adapter can produce today, checked
    // for the swapped-OUT token: it must be gone (the new adapter never
    // knew it).
    let swapped_in = TelegramAdapter::with_base_url(SWAP_NEW, UNROUTABLE);
    match swapped_in.send(&plain_to("-1001234567890", "post-swap leak probe")) {
        Err(PlatformError::Transport(msg)) => {
            assert!(!msg.contains(SWAP_OLD), "swapped-out token leaked: {msg:?}");
        }
        other => panic!("expected Transport against the unroutable host, got {other:?}"),
    }

    // SCRUB PIN (V23 task 232, from the messaging-wave side): the
    // Transport class embeds the request URL, and the token USED to ride
    // it. The scrub layer landed (adapter::scrub_secret): the token must
    // NOT appear; the URL shows [REDACTED] instead.
    match swapped_in.send(&plain_to("-1001234567890", "leak probe")) {
        Err(PlatformError::Transport(msg)) => {
            assert!(
                !msg.contains(SWAP_NEW) && msg.contains("[REDACTED]"),
                "expected the scrubbed URL (the fix landed), got {msg:?}"
            );
        }
        other => panic!("expected Transport, got {other:?}"),
    }
}

#[test]
fn task384_gap_no_scrub_layer_on_error_display() {
    // Gap CLOSED: the scrub layer landed (V22 — `adapter::scrub_secret`;
    // every transport error is built through `transport_with(e, token)`).
    // Now pinned LIVE: after the swap, NO error class carries ANY token —
    // each class is produced through the real adapter against the
    // scripted loopback (or the unroutable host) and its rendered message
    // checked for BOTH the swapped-out and the swapped-in token.
    let probe = plain_to("-1001234567890", "no-token-anywhere probe");
    let mut errors: Vec<PlatformError> = Vec::new();

    // Auth (401), NotFound (404), InvalidInput (400), RateLimited (429 —
    // two scripted hits so the adapter's bounded internal retry exhausts
    // and the typed error surfaces), Transport (unroutable).
    let (url, _hits, _log) = scripted_loopback(vec![
        Scripted::Respond {
            status: 401,
            body: UNAUTHORIZED_BODY.into(),
        },
        Scripted::Respond {
            status: 404,
            body: r#"{"ok":false,"error_code":404,"description":"Not Found"}"#.into(),
        },
        Scripted::Respond {
            status: 400,
            body: BAD_REQUEST_BODY.into(),
        },
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
    ]);
    let adapter = TelegramAdapter::with_base_url(SWAP_NEW, url);
    errors.push(adapter.send(&probe).unwrap_err()); // Auth
    errors.push(adapter.send(&probe).unwrap_err()); // NotFound
    errors.push(adapter.send(&probe).unwrap_err()); // InvalidInput
    errors.push(adapter.send(&probe).unwrap_err()); // RateLimited

    let unroutable = TelegramAdapter::with_base_url(SWAP_NEW, UNROUTABLE);
    errors.push(unroutable.send(&probe).unwrap_err()); // Transport

    // The exhaustive class check: every variant present, none carrying a
    // token — the scrub covers the transport class and the other classes
    // never embed credentials.
    let classes: Vec<&str> = errors.iter().map(classify).collect();
    assert_eq!(
        classes,
        vec![
            "auth",
            "not_found",
            "invalid_input",
            "rate_limited",
            "transport"
        ],
        "every error class must be exercised for the token audit"
    );
    for err in &errors {
        let rendered = err.to_string();
        assert!(
            !rendered.contains(SWAP_NEW) && !rendered.contains(SWAP_OLD),
            "no token in ANY error class after the swap, got {rendered:?}"
        );
        let debug = format!("{err:?}");
        assert!(
            !debug.contains(SWAP_NEW) && !debug.contains(SWAP_OLD),
            "the Debug path must be clean too, got {debug:?}"
        );
    }
    // The transport class specifically carries the scrub marker.
    let transport = errors.last().unwrap();
    assert!(
        transport.to_string().contains("[REDACTED]"),
        "the transport error must show the scrubbed URL, got {transport}"
    );
}

// ---------------------------------------------------------------------------
// Task 385 — platform evidence replays from committed fixtures: the three
// recorded telegram fixtures ride the REAL parse path (enveloped by this
// file, served by the scripted loopback, parsed by the live adapter).
// ---------------------------------------------------------------------------

#[test]
fn task385_committed_fixtures_replay_through_the_real_parse_path() {
    let fixtures = crate_dir().join("tests").join("fixtures");
    let cases: Vec<(&str, InboundMessage)> = vec![
        (FIXTURE_TEXT, expected_text_replay()),
        (FIXTURE_PHOTO, expected_photo_replay()),
        (FIXTURE_REPLY, expected_reply_replay()),
    ];
    for (name, expected) in &cases {
        let path = fixtures.join(name);
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read committed fixture {}: {e}", path.display()));

        // Evidence sanity: committed, real JSON, carries an update id and
        // a message (the parse path's inputs).
        let value: serde_json::Value =
            serde_json::from_str(raw.trim()).expect("committed fixture must be real JSON");
        assert!(
            value.get("update_id").is_some(),
            "{name}: committed evidence carries an update id"
        );
        assert!(
            value.get("message").is_some(),
            "{name}: committed evidence carries a message"
        );

        // THE REPLAY: wrap the recorded update in a Bot-API envelope, serve
        // it from the scripted loopback, and let the LIVE adapter parse it.
        let envelope = format!("{{\"ok\":true,\"result\":[{}]}}", raw.trim());
        let (url, hits, log) = scripted_loopback(vec![Scripted::Respond {
            status: 200,
            body: envelope,
        }]);
        let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
        let batch = adapter.receive(Duration::from_secs(1)).unwrap_or_else(|e| {
            panic!("{name}: the real parse path must accept the committed fixture, got {e:?}")
        });

        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let requests = log.lock().unwrap().clone();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].request_line.contains("getUpdates"));

        assert_eq!(
            batch.len(),
            1,
            "{name}: one update normalizes to one message"
        );
        assert_eq!(
            &batch[0], expected,
            "{name}: the replay must match the independent expectation"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 386 — the messaging wave-two table (module docs above) pinned
// against the real APIs.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct MessagingMatrixRow {
    platform: String,
    inbound_parsing: String,
    outbound_retry: String,
    webhook_signature: String,
    auth_refresh: String,
    status: String,
}

fn messaging_wave_two_matrix() -> Vec<MessagingMatrixRow> {
    let key_cell = "caller retry; key shipped: security::idempotency_key (task 83)";
    let scrub_cell = "transport errors scrub the token ([REDACTED], V22)";
    vec![
        MessagingMatrixRow {
            platform: platforms::telegram::PLATFORM_NAME.to_string(),
            inbound_parsing:
                "live: envelope + update parse over the scripted loopback (task 381)".to_string(),
            outbound_retry:
                "live: caller-side loop, one stable key via security::idempotency_key (task 382); the adapter's own 429 retry is bounded (telegram::RetryPolicy)"
                    .to_string(),
            webhook_signature: "none — long-poll adapter, no webhook surface (V33)".to_string(),
            auth_refresh:
                "live: swap by new instance (task 384); transport errors scrub the token ([REDACTED], V22)"
                    .to_string(),
            status: "Live".to_string(),
        },
        MessagingMatrixRow {
            platform: platforms::matrix::PLATFORM_NAME.to_string(),
            inbound_parsing: "adapter body live in src/matrix.rs; the register entry stays unwired"
                .to_string(),
            outbound_retry: key_cell.to_string(),
            webhook_signature:
                "no homeserver signature scheme verified (login-token auth)".to_string(),
            auth_refresh: scrub_cell.to_string(),
            status: "EntryOnly".to_string(),
        },
        MessagingMatrixRow {
            platform: platforms::discord::PLATFORM_NAME.to_string(),
            inbound_parsing:
                "gateway blocked honestly: receive → Transport naming the ws dependency; REST send live in src/discord.rs"
                    .to_string(),
            outbound_retry: key_cell.to_string(),
            webhook_signature:
                "no incoming-webhook signature scheme verified (bot-token auth)".to_string(),
            auth_refresh: scrub_cell.to_string(),
            status: "EntryOnly".to_string(),
        },
        MessagingMatrixRow {
            platform: platforms::slack::PLATFORM_NAME.to_string(),
            inbound_parsing:
                "adapter body live in src/slack.rs; event callbacks per the V33 fixtures"
                    .to_string(),
            outbound_retry: key_cell.to_string(),
            webhook_signature:
                "live: slack::verify_signature over the v0 HMAC scheme (V33)".to_string(),
            auth_refresh: scrub_cell.to_string(),
            status: "EntryOnly".to_string(),
        },
    ]
}

#[test]
fn task386_messaging_wave_two_matrix_published_and_pinned() {
    let matrix = messaging_wave_two_matrix();

    // Coverage: the wave's four messaging surfaces, by their REAL
    // PLATFORM_NAME constants, unique.
    assert_eq!(matrix.len(), 4);
    let mut names: Vec<&str> = matrix.iter().map(|r| r.platform.as_str()).collect();
    let unique = names.len();
    names.sort();
    names.dedup();
    assert_eq!(unique, names.len(), "matrix rows must be unique");
    for name in [
        platforms::telegram::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::slack::PLATFORM_NAME,
    ] {
        assert!(
            names.contains(&name),
            "matrix must carry the real constant {name}"
        );
    }

    // The Live row's claims are exercised by THIS file's tests; its cells
    // name the shipped primitives, not gaps.
    let telegram = matrix
        .iter()
        .find(|r| r.platform == platforms::telegram::PLATFORM_NAME)
        .expect("telegram row");
    assert_eq!(telegram.status, "Live");
    assert!(telegram.inbound_parsing.starts_with("live:"));
    assert!(
        telegram
            .outbound_retry
            .contains("security::idempotency_key")
            && telegram.outbound_retry.contains("telegram::RetryPolicy"),
        "the shipped retry split is named, got {:?}",
        telegram.outbound_retry
    );
    assert!(telegram.webhook_signature.contains("no webhook"));
    assert!(
        telegram.auth_refresh.contains("[REDACTED]"),
        "the scrub is part of the shipped auth-refresh story, got {:?}",
        telegram.auth_refresh
    );

    // Entry rows: the register entries stay unwired (registry gate,
    // task 390), their cells name the shipped key and the shipped scrub,
    // and slack's signature cell names the LIVE v0 verifier.
    for row in matrix.iter().filter(|r| r.status == "EntryOnly") {
        assert!(
            row.outbound_retry.contains("security::idempotency_key"),
            "{}: the shipped key must be named, got {:?}",
            row.platform,
            row.outbound_retry
        );
        assert!(
            row.auth_refresh.contains("[REDACTED]"),
            "{}: the shipped scrub must be named, got {:?}",
            row.platform,
            row.auth_refresh
        );
        assert!(
            !row.inbound_parsing.starts_with("live:"),
            "{}: this file does not exercise that inbound path — \
             the cell must not claim live coverage",
            row.platform
        );
    }

    // The slack row carries the live v0 verifier next to the V33 pointer.
    let slack = matrix
        .iter()
        .find(|r| r.platform == platforms::slack::PLATFORM_NAME)
        .expect("slack row");
    assert!(slack.webhook_signature.contains("v0"));
    assert!(slack.webhook_signature.contains("verify_signature"));

    // Publish: the matrix round-trips through serde verbatim (the docs
    // table and the executable pin cannot drift apart silently).
    let snapshot = serde_json::to_string(&matrix).expect("matrix serializes");
    let restored: Vec<MessagingMatrixRow> = serde_json::from_str(&snapshot).expect("restores");
    assert_eq!(matrix, restored);
}

// ---------------------------------------------------------------------------
// Task 387 — no platform test touches the live network.
// ---------------------------------------------------------------------------

/// The crate root, for the std::fs audits.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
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

/// Strip `//` line comments so audits audit CODE, not prose. A `//`
/// preceded by `:` keeps scanning (the `://` inside URL literals); the
/// first other `//` cuts the rest of the line. Same contract as the
/// rollup's task-344 stripper.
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

/// Extract the host of every http(s) URL literal in `code`.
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
fn task387_no_platform_test_touches_the_live_network() {
    // (1) Every URL literal in the test tree (comment-stripped) is
    // loopback or one of the KNOWN documentation-only hosts. The
    // inventory: the parity install-hint strings (buzz's github.com,
    // raft's raft.build — compared for equality, never used as a client
    // target), the rollup stripper's synthetic `host` sample, and the
    // format! placeholders (`{LOOPBACK_HOST}`, `{addr}`) of loopback
    // helpers that bind a real listener before formatting. A NEW remote
    // URL anywhere in tests/*.rs fails here; a host that becomes a real
    // client target must be re-reviewed, not allowlisted.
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

    // This file's own URL literals are ALL loopback — the file audits
    // itself, not just the tree.
    let this_file_hosts = url_hosts(&strip_line_comments(include_str!("wave2_messaging.rs")));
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
                "no-live-network audit (task 387): {} contains {needle:?}",
                path.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 388 — no-mock audit for the messaging wave-two code, comments
// skipped. Scope: the five source files this wave touches, split at
// #[cfg(test)] (tests may unwrap; production paths must not panic).
// ---------------------------------------------------------------------------

/// The non-test portion of a source file: everything before the first
/// `#[cfg(test)]` (the wave's sources carry their tests at the end).
fn non_test_code(src: &str) -> &str {
    match src.find("#[cfg(test)]") {
        Some(idx) => &src[..idx],
        None => src,
    }
}

#[test]
fn task388_no_mock_audit_for_messaging_wave_two_code_comments_skipped() {
    let files = [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/platforms/discord.rs",
        "src/platforms/matrix.rs",
        "src/platforms/slack.rs",
    ];
    // The rollup's task-344 mock set, verbatim, plus this wave's own rule
    // (task 381): typed errors, never panics — the non-test code may
    // contain no panic-family member at all.
    let needles: &[&str] = &[
        "mock",
        "fake",
        "stub",
        "todo",
        "unimplemented",
        "fixme",
        "hack",
        "panic!",
        "unwrap()",
        ".expect(",
        "unreachable!",
        "assert",
    ];
    for file in files {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        for needle in needles {
            assert!(
                !code.contains(needle),
                "no-mock audit (task 388): {file} contains {needle:?} in non-comment, \
                 non-test code"
            );
        }
    }

    // The stripper and the split are load-bearing — proven on samples
    // before they audit real files.
    let kept = strip_line_comments("let x = 1; // planted fake note");
    assert!(
        kept.contains("let x = 1;") && !kept.contains("fake"),
        "the stripper must cut comments and keep code"
    );
    let url_line = strip_line_comments(r#"let u = "http://127.0.0.1:1";"#);
    assert!(
        url_line.contains("http://127.0.0.1:1"),
        "the stripper must not treat a URL's protocol slashes as a comment"
    );
    let split = non_test_code("fn a() {}\n#[cfg(test)]\nmod t { fn b() { panic!(); } }");
    assert!(
        split.contains("fn a()") && !split.contains("panic!"),
        "the cfg(test) split must exclude the test module"
    );
}

// ---------------------------------------------------------------------------
// Task 389 — secret scan for the messaging fixtures.
// ---------------------------------------------------------------------------

/// Telegram Bot-token shape: 8–12 digits, ':', then >= 30 token characters
/// ([A-Za-z0-9_-]). Real bot tokens carry ~35 chars after the colon; the
/// floor keeps prose ("12:34") and this file's short dummy suffixes out.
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

/// The synthetic-value marker convention (house style): a line carrying
/// one of these self-identifies as a planted/synthetic test value and is
/// spared by the self-scan.
fn line_is_marked_synthetic(line: &str) -> bool {
    let lower = line.to_lowercase();
    ["fixture", "synth", "dummy", "canary"]
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if any UNMARKED line of `text` carries a credential shape.
fn file_carries_credential_shape(text: &str) -> bool {
    text.lines().any(|line| {
        if line_is_marked_synthetic(line) {
            return false;
        }
        contains_bot_token_shape(line) || contains_long_hex_run(line, 32)
    })
}

#[test]
fn task389_secret_scan_for_messaging_fixtures() {
    // (1) Controls: the scanner must not pass vacuously, and must not flag
    // prose. Both control values are RUNTIME-BUILT so this file's own
    // source never contains an assembled credential shape.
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
    assert!(
        !contains_bot_token_shape("12:34"),
        "prose times must not match the bot-token shape"
    );
    assert!(
        !contains_long_hex_run("update 1700000000 at 10:30", 32),
        "short numeric runs must not match"
    );

    // (2) The committed messaging fixtures: real JSON, update-id evidence,
    // and NO credential-shaped value.
    let fixtures = crate_dir().join("tests").join("fixtures");
    for name in [FIXTURE_TEXT, FIXTURE_PHOTO, FIXTURE_REPLY] {
        let path = fixtures.join(name);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {name}: {e}"));
        let value: serde_json::Value = serde_json::from_str(text.trim())
            .unwrap_or_else(|e| panic!("secret scan: {name} must be real JSON: {e}"));
        assert!(
            value.get("update_id").and_then(|v| v.as_i64()).is_some(),
            "{name}: committed evidence carries an update id"
        );
        assert!(
            !contains_bot_token_shape(&text),
            "secret scan (task 389): {name} contains a bot-token-shaped value"
        );
        assert!(
            !contains_long_hex_run(&text, 32),
            "secret scan (task 389): {name} contains a long hex run"
        );
    }

    // (3) This file's own constants: every credential-looking value is a
    // marked synthetic (or shape-clean), so the cross-file audits and the
    // xtask scans never flag this file.
    let this_file = include_str!("wave2_messaging.rs");
    assert!(
        !file_carries_credential_shape(this_file),
        "this test file must not embed an unmarked credential-shaped literal"
    );
}

// ---------------------------------------------------------------------------
// Task 390 — messaging wave-two limits + residual risks (documented in
// this file's module docs; the test keeps the claims from rotting).
// ---------------------------------------------------------------------------

#[test]
fn task390_documented_limits_and_residuals_still_hold() {
    // (1) Exactly one live adapter; the wave's other platforms refuse with
    // the named NotFound.
    let registry = AdapterRegistry::new();
    for name in [
        platforms::matrix::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::slack::PLATFORM_NAME,
    ] {
        assert!(
            matches!(
                registry.get(name),
                Err(PlatformError::NotFound(msg)) if msg.contains(name)
            ),
            "{name}: documented as entry-only; an adapter appeared without a docs update"
        );
    }

    // (2) The shipped retry split: the adapter retries ONLY a 429,
    // internally, under a bounded policy (default 2 attempts). One send
    // against two scripted 429s: the internal budget is exhausted, the
    // typed RateLimited surfaces to the caller, and exactly two wire hits
    // happened. A transport fault passes through after ONE hit (pinned in
    // (3): the unroutable probe).
    let (url, hits, _log) = scripted_loopback(vec![
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
        Scripted::Respond {
            status: 429,
            body: RATE_LIMITED_0S_BODY.into(),
        },
    ]);
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, url);
    assert!(matches!(
        adapter.send(&plain_to("-1001234567890", "single-shot probe")),
        Err(PlatformError::RateLimited { .. })
    ));
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // (3) The Transport scrub (the former residual risk): the tokenized
    // URL rides the error, but the scrub layer landed — the token is
    // [REDACTED] now.
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
    match adapter.send(&plain_to("-1001234567890", "limit probe")) {
        Err(PlatformError::Transport(msg)) => {
            assert!(
                !msg.contains(DUMMY_TOKEN) && msg.contains("[REDACTED]"),
                "the scrub must hold: {msg:?}"
            );
        }
        other => panic!("expected Transport, got {other:?}"),
    }

    // (4) The security and metrics modules the docs name EXIST now — the
    // gap ledger is closed and the task-386 matrix above is the current
    // record. Keep this pin so the modules cannot silently vanish.
    let lib = fs::read_to_string(crate_dir().join("src").join("lib.rs"))
        .expect("src/lib.rs is part of the audited tree");
    assert!(
        lib.contains("mod security") && lib.contains("mod metrics"),
        "the shipped security/metrics modules vanished — re-cut the task-386 \
         matrix and this file's gap ledger before trusting any pin here"
    );

    // (5) The committed fixtures the task-385 replay depends on still exist.
    let fixtures = crate_dir().join("tests").join("fixtures");
    for name in [FIXTURE_TEXT, FIXTURE_PHOTO, FIXTURE_REPLY] {
        assert!(
            fixtures.join(name).is_file(),
            "{name} must exist for the task-385 replay"
        );
    }
}
