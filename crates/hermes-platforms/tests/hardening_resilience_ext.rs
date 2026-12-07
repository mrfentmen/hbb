//! Extended adapter-resilience tests for `hermes-platforms` — vibe.md V23,
//! tasks 231–240, as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/hardening_semantics_ext.rs` (V22, tasks 221–229) and
//! to the V18 resilience suite in sibling trees; same house rules: the code
//! under test is never mocked — the only test doubles in this file are the
//! scripted loopback HTTP listener (host-local, ephemeral port, no packet
//! leaves the machine) and the test-side records (request log, failure
//! counter, dead-letter queue) that a caller would own.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets it):
//! - `crates/hermes-platforms/src/adapter.rs` — `PlatformError` (`Auth`,
//!   `RateLimited`, `NotFound`, `InvalidInput`, `Transport`),
//!   `RateLimitMeta`, the `Backoff` families, `Credentials` +
//!   `load_credentials`, and the name-keyed `AdapterRegistry`.
//! - `crates/hermes-platforms/src/telegram.rs` — the one live adapter.
//!   `TelegramAdapter::with_base_url(token, base_url)` is the public
//!   constructor; `error_from_response(status, body)` is PRIVATE, so wire
//!   mapping is exercised through the public `PlatformAdapter` methods
//!   against the scripted loopback below. Refused/aborted connections are
//!   produced with `http://127.0.0.1:1` (nothing listens on TCP port 1) —
//!   fails locally, immediately, deterministically.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into fake tests — a test that cannot compile is not written)
//!
//! 1. The security module EXISTS (`src/security.rs`): `DeadLetter<T>` (a
//!    bounded dead-letter store with push/take_all/dropped_count),
//!    `idempotency_key`, `verify_webhook_timestamp`,
//!    `verify_hmac_sha256`, `check_message_size`, and a caller-side
//!    `RetryPolicy`. Task 236 pins the dead-letter cycle over the REAL
//!    `DeadLetter` type now.
//! 2. `RetryPolicy` ALSO lives in `crates/hermes-providers/src/retry.rs`,
//!    and the spec's premise "RetryPolicy has no jitter" is WRONG for that
//!    tree: the real signature is
//!    `RetryPolicy::delay(&self, failure: u32, error: &ProviderError,
//!    jitter: f64) -> Option<Duration>` — an explicit caller-supplied
//!    jitter fraction. What it does NOT have is *internal* randomness:
//!    `delay` is a pure function of `(attempt, error, jitter)`, the
//!    production driver `run_with_retry` injects the randomness at the
//!    call site (`jitter_fraction()`, clock⊕pid xorshift64*), and the
//!    jittered wait is `backoff * (0.5 + 0.5 * jitter.clamp(0.0, 1.0))`
//!    with a provider's `Retry-After` as a floor. This crate does not
//!    dev-depend on `hermes-providers`, so its curve cannot be called
//!    from here; the determinism that task 231 asks for is pinned at the
//!    adapter layer (identical 429 responses ⇒ identical backoff inputs)
//!    and the jitter ownership is named in comments where the spec wants
//!    it. (The curve itself is exercised in `hermes-providers`' own
//!    tests, e.g. `tests/reliability.rs`.)
//! 3. Telegram's 5xx responses map to `PlatformError::Transport` — the
//!    RETRYABLE transport class, matching every other adapter's wire
//!    failure. `ProviderError::is_transient` in hermes-providers accepts
//!    `RateLimit` and `Transport`, so a caller keyed on transient classes
//!    sees a telegram 5xx storm as retryable. Pinned live in tasks
//!    237/240. (The adapter's own retry loop is bounded: only 429s are
//!    retried in-adapter, once, under the default policy.)
//! 4. The blocking reqwest client is built with `Client::new()` — NO
//!    `timeout`/`connect_timeout` is configured — so a peer that accepts
//!    and stalls hangs the caller forever. The spec's "send timeout"
//!    scenario therefore cannot be exercised locally without hanging
//!    `cargo test`; it is named BLOCKED (task 239) and the two locally
//!    observable no-receipt failure shapes are pinned instead (task 235).
//! 5. `getUpdates` is polled WITHOUT an `offset` parameter (asserted on
//!    the recorded request line in task 233), and `TgUpdate` does not
//!    even deserialize `update_id` — the only ordering signal is dropped
//!    at the wire-type boundary (task 234).
//! 6. CREDENTIAL-LEAK: FIXED and pinned (task 232). reqwest attaches the
//!    request URL to every `Kind::Request` error and `Display` appends
//!    `" for url ({url})"`, while the Bot API token lives in the URL path
//!    (`/bot<token>/…`). The adapter now scrubs the token at the boundary
//!    (`scrub_secret`), so every `PlatformError::Transport` message
//!    carries `[REDACTED]` where the token used to be. The 401→`Auth`
//!    path is clean (the message is the wire body's description).
//! 7. `MessageRef` — the only stable identity triple (platform, chat,
//!    message_id) — derives `Eq`/serde but NOT `Hash`, so a caller dedup
//!    set cannot key on it without a newtype (noted in task 233).
//!
//! ## Retry loop vs raw mapping (shipped behavior, pinned in this file)
//!
//! The shipped telegram adapter wraps every wire call in a bounded retry
//! (`with_retry`): ONLY a 429 is retried in-adapter, once, under the
//! default policy (`max_attempts: 2`), with the delay taken from
//! `retry_after` capped at `max_delay_secs`; transport failures (5xx,
//! refused, torn) pass through on the first response. The raw
//! status→error mapping tests below disable that loop with the PUBLIC
//! policy override (`with_retry_policy(max_attempts: 1)`) so one scripted
//! exchange maps one response; the bounded retry itself is pinned in
//! `telegram_v4.rs`.
//!
//! ## Resilience policy per adapter (task 238 snapshot)
//!
//! | adapter | what the ADAPTER supplies on a 429 | caller-side schedule (cited, not callable from this crate) | status |
//! |---------|-------------------------------------|-------------------------------------------------------------|--------|
//! | telegram | `RateLimited { retry_after_secs, meta.backoff = Fixed { delay_secs = parameters.retry_after or 0 } }`; `remaining`/`reset_in_secs` always `None`; retried once in-adapter under the default policy | `RetryPolicy::default()`: 3 attempts, 500 ms base, 30 s cap, 90 s total — `delay(failure, error, jitter)` pure, jitter injected by `run_with_retry` | Live |
//! | matrix | 429 or `M_LIMIT_EXCEEDED` → `RateLimited { Fixed { delay_secs = retry_after_ms/1000 } }` | n/a | Live |
//! | discord | 429 → `RateLimited { retry_after_secs = ceil(retry_after), Fixed { delay_secs: 1 } }` | n/a | Live |
//! | slack | 429 → `RateLimited { retry_after_secs = Retry-After or 0, Fixed { same } }` | n/a | Live |
//! | the 18 remaining entry-only platforms | none — no adapter object exists | n/a — blocked behind `NotFound` | Entry-only |
//!
//! ## Extended resilience matrix (task 240; pinned by the final test)
//!
//! | dimension | telegram (live-pinned here) | the other shipped adapters | the 18 entry-only platforms |
//! |-----------|-----------------------------|----------------------------|------------------------------|
//! | auth (401) | wire 401 → `Auth(body description)`; empty/missing config token → `Auth` before any I/O | 401/403 → `Auth` (pinned in the adapters' unit tests + wave suites) | blocked: `NotFound` at the registry |
//! | rate limit (429) | → `RateLimited { retry_after_secs, Fixed { delay_secs } }` | → `RateLimited` with each adapter's metadata (table above) | blocked |
//! | server 5xx | → `Transport` (retryable class, pinned live) | discord: 5xx → `InvalidInput` (see its unit tests); matrix/slack per their mappings | blocked |
//! | network / timeout | refused/aborted → `Transport`; GAP: no timeout configured | same client shape | blocked |
//! | invalid input (pre-flight) | media-on-text rejected before I/O; bad integer ids | matrix/discord/slack: send-with-media → `InvalidInput` | n/a |
//! | unknown target (404) | → `NotFound` | 404 → `NotFound` | blocked |
//! | duplicate delivery | GAP: verbatim redelivery — no offset, no dedup, no idempotency key | adapter-dependent | blocked |
//! | ordering signal | GAP: `update_id` dropped at the wire boundary; gaps/regressions invisible | adapter-dependent | blocked |
//! | idempotency key | `idempotency_key` ships in `security.rs`; the adapter layer does not apply it | same | blocked |
//! | dead letter | `DeadLetter<T>` ships in `security.rs`; the adapter layer does not populate it (task 236 pins the cycle over the real type) | same | blocked |
//! | credential rotation | rotation = new instance (no in-place API); transport errors scrub the token (`[REDACTED]`) | same shape (slack/discord scrub the bot token; matrix the access token) | blocked |
//! | circuit breaker | GAP: none; 429 retried once in-adapter (bounded), 5xx/transport never | same | blocked |
//! | stale-webhook rejection | GAP: no webhook surface (poll adapter); `verify_webhook_timestamp` exists in `security.rs` for the webhook-based adapters | slack: `verify_signature` (v0 HMAC + replay window); telegram: n/a | blocked |
//!
//! ## Untestable-here paths — BLOCKED, not passed (task 239)
//!
//! These need a live platform or a fault injector and are pinned only at
//! their typed error surface:
//! - real credential rejection (needs live Telegram credentials) — the
//!   401 mapping is pinned against a loopback body instead;
//! - real rate-limit windows (needs the platform's limiter) — the 429
//!   metadata mapping is pinned against a loopback body instead;
//! - real network stalls (needs fault injection; today NO timeout is
//!   configured, so a stall hangs the caller — see correction 4);
//! - webhook timestamp/stale-signature rejection FOR TELEGRAM — no
//!   webhook surface (poll adapter); the shipped
//!   `verify_webhook_timestamp`/slack `verify_signature` are pinned in
//!   their own suites (`hardening_webhooks.rs` and the adapter unit
//!   tests);
//! - dead-letter persistence on disk — `DeadLetter<T>` is an in-memory
//!   store; the replay cycle is pinned over the real type (task 236).
//!
//! Task map: 231 → backoff determinism + jitter ownership; 232 → rotation
//! as a new instance + the token-leak pin; 233 → restart redelivery and
//! the identity primitive; 234 → sequence-gap invisibility; 235 →
//! no-receipt transport failures; 236 → dead-letter record, drain, replay;
//! 237 → no circuit breaker across repeated 5xx; 238 → policy snapshot;
//! 239 → blocked types exist + entry-only paths are blocked; 240 → the
//! matrix, pinned row by row.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, MessageRef, OutboundMessage, PlatformAdapter,
    PlatformError, RateLimitMeta, ReplyRef,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{Credentials, InboundMessage, PluginCtx};
use serde_json::json;

// ---------------------------------------------------------------------------
// Scripted loopback listener (test double; the code under test is the real
// adapter). Binds 127.0.0.1:0 — host-local, ephemeral, nothing egresses.
// ---------------------------------------------------------------------------

/// What the listener does with the next accepted connection.
#[derive(Clone)]
enum Action {
    /// Answer with this HTTP status and Telegram-shaped body.
    Respond { status: u16, body: &'static str },
    /// Same, plus one extra response header (e.g. Slack's `Retry-After`,
    /// which its 429 mapping reads from the response headers).
    RespondWithHeader {
        status: u16,
        body: &'static str,
        name: &'static str,
        value: String,
    },
    /// Accept the connection, read the request fully, then close without
    /// responding — the locally observable shape of "the request was
    /// flushed, the answer never came" (task 235 receipt ambiguity).
    AcceptThenClose,
}

fn respond(status: u16, body: &'static str) -> Action {
    Action::Respond { status, body }
}

/// One scripted response carrying a single extra header.
fn respond_with_header(status: u16, body: &'static str, name: &'static str, value: &str) -> Action {
    Action::RespondWithHeader {
        status,
        body,
        name,
        value: value.to_string(),
    }
}

/// A request observed by the listener: the raw first line (method, path
/// with query, version) and the drained body.
#[derive(Debug, Clone)]
struct RequestRecord {
    request_line: String,
    #[allow(dead_code)] // recorded for test fidelity; assertions read request_line
    body: String,
}

impl RequestRecord {
    fn path(&self) -> &str {
        self.request_line.split_whitespace().nth(1).unwrap_or("")
    }
}

/// Bind an ephemeral loopback listener, spawn a thread that answers each
/// connection with the next scripted action, and return the base URL for
/// `TelegramAdapter::with_base_url`, the connection counter, and the
/// request log. Extra connections get a sentinel 599 so a counting
/// assertion fails loudly instead of silently draining the wrong slot.
fn loopback_server(
    script: Vec<Action>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<RequestRecord>>>) {
    assert_loopback_is_direct();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<Action>>> = Arc::new(Mutex::new(script.into()));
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
                .unwrap_or(Action::Respond {
                    status: 599,
                    body: r#"{"ok":false,"description":"loopback script exhausted"}"#,
                });
            let record = drain_and_record(&mut stream);
            log_thread.lock().unwrap().push(record);
            match next {
                Action::Respond { status, body } => {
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
                Action::RespondWithHeader {
                    status,
                    body,
                    name,
                    value,
                } => {
                    let head = format!(
                        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\n{name}: {value}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        reason_phrase(status),
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body.as_bytes());
                    let _ = stream.flush();
                }
                Action::AcceptThenClose => {
                    // Request fully read and recorded above; tear the
                    // connection down without a response.
                    drop(stream);
                }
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
/// request body is still unread can be lost to a connection reset) — and
/// record the request line + body for the assertions that need to see
/// WHICH token instance was used and WHICH method was polled.
fn drain_and_record(stream: &mut TcpStream) -> RequestRecord {
    let mut data: Vec<u8> = Vec::with_capacity(1024);
    let mut buf = [0u8; 2048];
    let head_end = loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => {
                return RequestRecord {
                    request_line: String::from_utf8_lossy(&data)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string(),
                    body: String::new(),
                }
            }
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

/// Fail loudly when a proxy environment would intercept the loopback
/// probes: the adapter's reqwest client honors proxy env vars for http
/// URLs, and a proxied probe never reaches the scripted listener.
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
         the scripted-loopback mapping tests cannot observe the real \
         adapter mapping through a proxy"
    );
}

// ---------------------------------------------------------------------------
// Fixtures: Telegram-shaped wire bodies and the one unroutable target.
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally,
/// and the adapter maps it to `PlatformError::Transport`.
const UNROUTABLE: &str = "http://127.0.0.1:1";

const OK_SEND_BODY: &str = r#"{"ok":true,"result":{"message_id":555,"chat":{"id":-1001234567890,"type":"supergroup"},"date":1700000100,"text":"sent"}}"#;
const UNAUTHORIZED_BODY: &str = r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#;
const RATE_LIMITED_5S_BODY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":5}}"#;
const RATE_LIMITED_NO_PARAMS_BODY: &str =
    r#"{"ok":false,"error_code":429,"description":"Too Many Requests"}"#;
const NOT_FOUND_BODY: &str = r#"{"ok":false,"error_code":404,"description":"chat not found"}"#;
const SERVER_ERROR_500_BODY: &str =
    r#"{"ok":false,"error_code":500,"description":"Internal Server Error"}"#;
const DUPLICATE_UPDATES_BODY: &str = r#"{"ok":true,"result":[{"update_id":77,"message":{"message_id":777,"from":{"id":7},"chat":{"id":-1001234567890,"type":"supergroup"},"date":1700000000,"text":"duplicate payload"}}]}"#;
/// Descending `update_id`s (1005 → 1001) with a gap (1002–1004 missing):
/// an ordering REGRESSION plus a sequence gap in one payload (task 234).
const GAPPED_REGRESSING_UPDATES_BODY: &str = r#"{"ok":true,"result":[{"update_id":1005,"message":{"message_id":505,"from":{"id":7},"chat":{"id":-1001234567890,"type":"supergroup"},"date":1700000005,"text":"after the gap"}},{"update_id":1001,"message":{"message_id":501,"from":{"id":7},"chat":{"id":-1001234567890,"type":"supergroup"},"date":1700000001,"text":"regression: earlier sequence, later position"}}]}"#;

const OLD_TOKEN: &str = "100000000:AAA-old-rotated-away";
const NEW_TOKEN: &str = "100000000:BBB-new-rotated-in";

/// Matrix 429 with `retry_after_ms` (task 238's matrix row).
const MX_RATE_LIMITED_BODY: &str =
    r#"{"errcode":"M_LIMIT_EXCEEDED","error":"Too many requests","retry_after_ms":2000}"#;
/// Discord 429 with `retry_after` seconds (task 238's discord row).
const DISCORD_RATE_LIMITED_BODY: &str =
    r#"{"message":"You are being rate limited.","retry_after":1.23}"#;

// ---------------------------------------------------------------------------
// Small builders shared by the tests.
// ---------------------------------------------------------------------------

fn outbound(text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: "-1001234567890".into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// The message ref the success body must decode to, as independent
/// literals (never derived from the fixture string).
fn expected_send_ref() -> MessageRef {
    MessageRef {
        platform: NAME.into(),
        chat: "-1001234567890".into(),
        message_id: "555".into(),
    }
}

/// Assert the error is the Transport class and return its message.
fn transport_message(err: PlatformError) -> String {
    match err {
        PlatformError::Transport(msg) => msg,
        other => panic!("expected PlatformError::Transport, got {other:?}"),
    }
}

/// The adapter with its bounded in-adapter 429 retry loop DISABLED (one
/// attempt) via the PUBLIC policy override — so the raw status→error
/// mapping is observed in exactly one scripted exchange. The shipped
/// default (`max_attempts: 2`) retries a 429 once; that bounded loop is
/// pinned in `telegram_v4.rs`.
fn raw_mapping_adapter(token: &str, url: &str) -> TelegramAdapter {
    TelegramAdapter::with_base_url(token, url).with_retry_policy(
        hermes_platforms::telegram::RetryPolicy {
            max_attempts: 1,
            max_delay_secs: 0,
        },
    )
}

// ---------------------------------------------------------------------------
// Task 231 — backoff with jitter on rate limits.
//
// SPEC CORRECTION (see header, correction 2): the real `RetryPolicy::delay`
// in `crates/hermes-providers/src/retry.rs` takes jitter EXPLICITLY —
// `delay(&self, failure: u32, error: &ProviderError, jitter: f64)` — and is
// a PURE function of (attempt, error, jitter); the randomness lives at the
// `run_with_retry` call site (`jitter_fraction()`), NOT inside the policy.
// This crate does not dev-depend on hermes-providers, so the curve itself
// cannot be called from here; what IS callable — and pinned below — is the
// adapter-side rate-limit metadata that feeds the schedule: for identical
// wire responses it is identical (Eq), i.e. deterministic, and it names
// exactly the delay the caller's schedule must honor.
// ---------------------------------------------------------------------------

#[test]
fn task231_rate_limited_error_carries_fixed_backoff_from_retry_after() {
    let (url, hits, _log) = loopback_server(vec![respond(429, RATE_LIMITED_5S_BODY)]);
    // The in-adapter retry loop is disabled (public policy override) so
    // the RAW mapping is observed in one exchange; see the header.
    let adapter = raw_mapping_adapter(OLD_TOKEN, &url);
    let err = adapter.send(&outbound("rate limited probe")).unwrap_err();
    match err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(retry_after_secs, 5);
            // The schedule input: Retry-After surfaces as a Fixed backoff of
            // the same length. RetryPolicy::delay treats a provider's
            // Retry-After as a FLOOR on the jittered wait
            // (`(*retry_after).max(jittered)`), so this value is the
            // minimum the caller may wait.
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 5 });
            // Telegram reports no window counters; absent inputs are part
            // of the deterministic metadata (never synthesized here).
            assert_eq!(meta.remaining, None);
            assert_eq!(meta.reset_in_secs, None);
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
    // Exactly one request under the one-attempt policy: the raw mapping
    // adds no retry of its own. (Under the SHIPPED default policy the
    // adapter retries a 429 once, bounded — pinned in telegram_v4.rs; the
    // caller's schedule with its jitter sits on top of the metadata.)
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn task231_identical_429_responses_map_identically_and_jitter_belongs_to_the_caller() {
    // The determinism half of task 231: the adapter layer adds NO
    // randomness, so the same wire response deterministically produces the
    // same schedule input. (`RateLimitMeta` derives PartialEq.)
    let (url, hits, _log) = loopback_server(vec![
        respond(429, RATE_LIMITED_5S_BODY),
        respond(429, RATE_LIMITED_5S_BODY),
    ]);
    // One-attempt policy on both probes: each send maps exactly its own
    // scripted response (see the header).
    let adapter = raw_mapping_adapter(OLD_TOKEN, &url);
    let first = adapter.send(&outbound("probe 1")).unwrap_err();
    let second = adapter.send(&outbound("probe 2")).unwrap_err();
    let (retry_a, meta_a) = match first {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => (retry_after_secs, meta),
        other => panic!("expected RateLimited, got {other:?}"),
    };
    let (retry_b, meta_b) = match second {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => (retry_after_secs, meta),
        other => panic!("expected RateLimited, got {other:?}"),
    };
    assert_eq!(retry_a, retry_b);
    assert_eq!(meta_a, meta_b);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    //
    // WHERE THE JITTER BELONGS: in `RetryPolicy::delay(failure, error,
    // jitter)`'s third argument, supplied per attempt by `run_with_retry`
    // via `jitter_fraction()` (clock ⊕ pid). Because `delay` is pure, the
    // same attempt under the same error and the same jitter yields the
    // same delay — "same attempt ⇒ same delay" holds by construction, and
    // the spread is bounded: jittered = backoff × (0.5 + 0.5 × jitter),
    // i.e. between half and the full backoff. Nothing in THIS crate may
    // add randomness on top: callers that want jitter must pass it there,
    // not reinterpret the metadata below.
}

#[test]
fn task231_backoff_families_round_trip_as_pure_data() {
    // The schedule inputs are plain serializable data (`Backoff` is
    // Copy + Eq + Serialize + Deserialize): whatever stores/publishes the
    // resilience policy (tasks 238/240) round-trips it losslessly.
    for backoff in [
        Backoff::None,
        Backoff::Fixed { delay_secs: 5 },
        Backoff::Exponential {
            base_secs: 2,
            max_secs: 60,
        },
    ] {
        let json = serde_json::to_string(&backoff).unwrap();
        let back: Backoff = serde_json::from_str(&json).unwrap();
        assert_eq!(back, backoff, "round trip of {json}");
    }
    // The zero-metadata default a fresh RateLimitMeta carries: no backoff.
    assert_eq!(RateLimitMeta::default().backoff, Backoff::None);
}

#[test]
fn task231_429_without_parameters_defaults_to_zero_delay_fixed_backoff() {
    // A 429 with no `parameters.retry_after` still maps to RateLimited,
    // but with a ZERO delay and Fixed{0}: there is no floor at all, so the
    // caller's schedule (base delay + jitter — never a bare tight loop) is
    // the only thing standing between this and a retry storm.
    let (url, _hits, _log) = loopback_server(vec![respond(429, RATE_LIMITED_NO_PARAMS_BODY)]);
    let adapter = raw_mapping_adapter(OLD_TOKEN, &url);
    match adapter.send(&outbound("no-params probe")).unwrap_err() {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(retry_after_secs, 0);
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 0 });
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 232 — credential rotation mid-session.
//
// The adapter struct holds the token in a PRIVATE field and exposes no
// rotate/mutate API, so mid-session rotation = constructing a NEW adapter
// instance with the new token (or a fresh registry entry). The loopback
// listener records each request line, so the tests observe WHICH token
// instance actually hit the wire — stronger than poking struct fields.
// ---------------------------------------------------------------------------

#[test]
fn task232_rotation_is_a_new_instance_and_the_server_sees_only_the_new_token() {
    let (url, hits, log) = loopback_server(vec![
        respond(401, UNAUTHORIZED_BODY), // old credentials rejected
        respond(200, OK_SEND_BODY),      // rotated credentials accepted
    ]);

    // Before rotation: the old adapter authenticates with the OLD token.
    let old = TelegramAdapter::with_base_url(OLD_TOKEN, url.clone());
    assert!(matches!(
        old.send(&outbound("pre-rotation")),
        Err(PlatformError::Auth(_))
    ));

    // Mid-session rotation = a NEW instance with the NEW token (there is
    // no in-place mutation API — the token field is private and no setter
    // exists). The config-side seam rotates with it: a reloaded
    // `platforms.telegram` table yields the new `Credentials`.
    let new = TelegramAdapter::with_base_url(NEW_TOKEN, url.clone());
    let rotated: Credentials = load_credentials(
        &json!({"platforms": {"telegram": {"token": NEW_TOKEN}}}),
        "telegram",
    )
    .unwrap()
    .expect("rotated credentials present");
    assert_eq!(rotated.token, NEW_TOKEN);

    // After rotation the new adapter succeeds, and the SERVER's request
    // log proves which bearer each instance used.
    let sent = new.send(&outbound("post-rotation")).unwrap();
    assert_eq!(sent, expected_send_ref());
    let requests = log.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0]
            .path()
            .contains(&format!("/bot{OLD_TOKEN}/sendMessage")),
        "old adapter must authenticate with the old token, saw {:?}",
        requests[0].request_line
    );
    assert!(
        !requests[0].path().contains(NEW_TOKEN),
        "pre-rotation request must not carry the new token"
    );
    assert!(
        requests[1]
            .path()
            .contains(&format!("/bot{NEW_TOKEN}/sendMessage")),
        "rotated adapter must authenticate with the new token, saw {:?}",
        requests[1].request_line
    );
    assert!(
        !requests[1].path().contains(OLD_TOKEN),
        "GAP CHECK: post-rotation output must not retain the old token"
    );
    // The success output is pure contract data — no token anywhere in it.
    let rendered = format!("{sent:?}");
    assert!(!rendered.contains(OLD_TOKEN) && !rendered.contains(NEW_TOKEN));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[test]
fn task232_registry_rotation_replaces_the_entry_it_cannot_stack_a_second() {
    // The registry keys adapters by NAME and rejects duplicates, so a
    // mid-session rotation cannot register a second "telegram" — the
    // caller rotates by building a fresh registry (or replacing the whole
    // one) around the new-token instance. Pinned over the real registry.
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            OLD_TOKEN, UNROUTABLE,
        )))
        .unwrap();
    assert!(matches!(
        registry.register(Box::new(TelegramAdapter::with_base_url(
            NEW_TOKEN,
            UNROUTABLE
        ))),
        Err(PlatformError::InvalidInput(msg)) if msg.contains("duplicate adapter name: telegram")
    ));
    // The rotation path that works: fresh registry, new instance, and the
    // name-keyed lookup hands out the new bearer.
    let mut rotated_registry = AdapterRegistry::new();
    rotated_registry
        .register(Box::new(TelegramAdapter::with_base_url(
            NEW_TOKEN, UNROUTABLE,
        )))
        .unwrap();
    let adapter = rotated_registry.get("telegram").unwrap();
    assert_eq!(adapter.name(), "telegram");
}

#[test]
fn task232_transport_errors_scrub_the_token_from_the_url() {
    // FIXED (was a leak pin): reqwest attaches the request URL to
    // request-class errors and its Display appends " for url ({url})";
    // the Bot API token lives in that URL path. The adapter now scrubs the
    // token at the boundary (adapter.rs `scrub_secret`), so the Transport
    // message carries `[REDACTED]` where the token used to be. This test
    // pins the fix so it cannot regress silently.
    let old = TelegramAdapter::with_base_url(OLD_TOKEN, UNROUTABLE);
    let msg = transport_message(old.send(&outbound("leak probe")).unwrap_err());
    assert!(
        !msg.contains(OLD_TOKEN),
        "the transport error must not carry the token; got {msg:?}"
    );
    assert!(
        msg.contains("[REDACTED]"),
        "the scrubbed URL must mark the redaction; got {msg:?}"
    );

    // The 401 (Auth) path is clean: the message is the wire body's
    // description, never the URL.
    let (url, _hits, _log) = loopback_server(vec![respond(401, UNAUTHORIZED_BODY)]);
    let rejected = TelegramAdapter::with_base_url(OLD_TOKEN, url);
    match rejected.send(&outbound("auth probe")).unwrap_err() {
        PlatformError::Auth(desc) => {
            assert_eq!(desc, "Unauthorized");
            assert!(!desc.contains(OLD_TOKEN));
        }
        other => panic!("expected Auth, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 233 — duplicate delivery across restarts.
//
// The adapter holds NO dedup state (the struct is token + base_url +
// client — nothing to persist), and `receive` polls `getUpdates` WITHOUT
// an offset, so the platform re-delivers unconfirmed updates forever.
// Restart-independence of the dedup KEY is therefore true by
// construction: the only identity that crosses a restart is the pure
// (platform, chat, message_id) triple = `MessageRef`, a plain value
// derived from the wire data alone.
// ---------------------------------------------------------------------------

#[test]
fn task233_redelivery_after_restart_is_verbatim_and_structural() {
    // Two identical getUpdates payloads: the second fetch simulates a
    // fresh process ("restart") reading the same unconfirmed updates.
    let (url, hits, log) = loopback_server(vec![
        respond(200, DUPLICATE_UPDATES_BODY),
        respond(200, DUPLICATE_UPDATES_BODY),
    ]);
    let first_process = TelegramAdapter::with_base_url(OLD_TOKEN, url.clone());
    let restarted_process = TelegramAdapter::with_base_url(OLD_TOKEN, url);

    let batch_one: Vec<InboundMessage> = first_process.receive(Duration::from_secs(1)).unwrap();
    let batch_two: Vec<InboundMessage> = restarted_process.receive(Duration::from_secs(1)).unwrap();

    // Both "processes" polled; both got the SAME update verbatim.
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(batch_one.len(), 1);
    assert_eq!(batch_one, batch_two, "redelivery after restart is verbatim");
    let delivered = &batch_one[0];
    assert_eq!(delivered.platform, NAME);
    assert_eq!(delivered.chat, "-1001234567890");
    assert_eq!(delivered.message_id, "777");
    assert_eq!(delivered.text, "duplicate payload");

    // Structural cause, observed on the wire: the poll sends NO offset, so
    // the platform has nothing to acknowledge against.
    let requests = log.lock().unwrap().clone();
    for record in &requests {
        assert!(
            record.request_line.contains("getUpdates"),
            "expected a getUpdates poll, saw {:?}",
            record.request_line
        );
        assert!(
            !record.request_line.contains("offset="),
            "GAP CHECK: the poll carries no offset — unconfirmed updates \
             re-deliver across restarts by construction"
        );
    }

    // The dedup key a caller must build is the pure identity triple; it is
    // equal across the two "processes" because it is a pure function of
    // the wire data (no process state involved) — restart-independent by
    // construction. NOTE: `MessageRef` derives Eq but NOT Hash, so today a
    // dedup set needs a newtype or a (String, String, String) tuple key.
    let key_one = MessageRef {
        platform: batch_one[0].platform.clone(),
        chat: batch_one[0].chat.clone(),
        message_id: batch_one[0].message_id.clone(),
    };
    let key_two = MessageRef {
        platform: batch_two[0].platform.clone(),
        chat: batch_two[0].chat.clone(),
        message_id: batch_two[0].message_id.clone(),
    };
    assert_eq!(key_one, key_two);
}

// ---------------------------------------------------------------------------
// Task 234 — ordering violations with sequence gaps.
//
// SPEC CORRECTION (header correction 5): the spec's
// `verify_webhook_timestamp` (increasing/decreasing timestamps, stale
// rejection) targets an API that does not exist in this workspace
// (grep-verified zero matches), and telegram is a POLLING adapter with no
// webhook surface at all. The real ordering signal is `update_id` — and it
// is dropped at the wire-type boundary (`TgUpdate` never deserializes it;
// `InboundMessage` has no sequence field), so gaps and regressions are
// invisible at the contract surface. Pinned live, including the serialized
// contract shape.
// ---------------------------------------------------------------------------

#[test]
fn task234_sequence_gaps_and_regressions_are_invisible_at_the_boundary() {
    // Payload: update_id 1005 followed by update_id 1001 — a regression
    // (descending) riding a gap (1002–1004 never delivered).
    let (url, hits, _log) = loopback_server(vec![respond(200, GAPPED_REGRESSING_UPDATES_BODY)]);
    let adapter = TelegramAdapter::with_base_url(OLD_TOKEN, url);

    let batch = adapter.receive(Duration::from_secs(1)).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // The violation is ACCEPTED SILENTLY: both messages are delivered, in
    // payload order, with no error and no reordering signal.
    assert_eq!(batch.len(), 2);
    assert_eq!(batch[0].message_id, "505");
    assert_eq!(batch[0].text, "after the gap");
    assert_eq!(batch[1].message_id, "501");
    assert_eq!(
        batch[1].text,
        "regression: earlier sequence, later position"
    );

    // The contract boundary provably carries NO sequence information: the
    // serialized inbound message exposes exactly these fields and nothing
    // like `update_id` — a stale-rejection layer CANNOT be built on the
    // current contract without re-polling the raw wire.
    for message in &batch {
        let value = serde_json::to_value(message).unwrap();
        let mut keys: Vec<String> = value
            .as_object()
            .expect("InboundMessage serializes to an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "chat",
                "from",
                "media",
                "message_id",
                "platform",
                "reply",
                "text"
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>(),
            "the contract boundary must not carry a sequence field"
        );
        assert!(value.get("update_id").is_none());
    }
    // And where the spec's check would have lived: there is no
    // `verify_webhook_timestamp` (or any webhook verification) API in this
    // workspace — when it lands it must gate BEFORE update acceptance,
    // because the boundary below this point has already dropped the only
    // ordering signal (header correction 5).
}

// ---------------------------------------------------------------------------
// Task 235 — send timeout with receipt ambiguity.
//
// A timeout AFTER the platform received the message is receipt-ambiguous:
// the caller can neither confirm nor safely repeat. SPEC CORRECTION
// (header correction 4): the blocking client configures NO timeout, so a
// stalling peer hangs forever and the timeout scenario itself is
// live-only (BLOCKED, task 239). What IS locally observable — and pinned
// here — is the no-receipt half: every failure path returns a bare
// `PlatformError` with no message ref attached, and even a failure AFTER
// the request was flushed carries nothing the caller could reconcile.
// ---------------------------------------------------------------------------

#[test]
fn task235_transport_failure_carries_no_receipt() {
    // Connect-refused: the request never reached a server, so "no receipt"
    // is unambiguous — but observe that the failure type is still the same
    // Transport class the ambiguous cases produce.
    let adapter = TelegramAdapter::with_base_url(OLD_TOKEN, UNROUTABLE);
    let err = adapter.send(&outbound("refused probe")).unwrap_err();
    let msg = transport_message(err);
    assert!(!msg.is_empty());
    // Structural: an `Err` of `Result<MessageRef, PlatformError>` carries
    // no `MessageRef` — no variant of `PlatformError` pairs a failure with
    // a receipt (compiler-pinned by the exhaustive match in task 239). A
    // caller that must reconcile an ambiguous send needs an out-of-band
    // lookup (e.g. by client-generated identifiers); the error type offers
    // nothing to reconcile with.
}

#[test]
fn task235_request_flushed_then_connection_torn_is_still_no_receipt() {
    // The locally observable receipt-ambiguity shape: the listener ACCEPTS
    // the connection, fully reads the request, then closes without
    // responding. The platform (here: the listener) demonstrably received
    // the request — and the adapter still returns a bare Transport error
    // with no receipt, so the caller cannot know whether the send "took".
    let (url, hits, log) = loopback_server(vec![Action::AcceptThenClose]);
    let adapter = TelegramAdapter::with_base_url(OLD_TOKEN, url);
    let err = adapter
        .send(&outbound("torn connection probe"))
        .unwrap_err();
    transport_message(err); // Transport — no receipt attached (see above).

    // The request demonstrably left the adapter and was fully consumed by
    // the far end before the tear — the ambiguity is real, not an artifact
    // of an early failure.
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let requests = log.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].path().contains("/sendMessage"),
        "the request must have been flushed before the close, saw {:?}",
        requests[0].request_line
    );
    // GAP (header correction 4): no timeout is configured on the blocking
    // client, so the truly dangerous ambiguity — a peer that accepts and
    // STALLS — has no local bound at all; exercising it requires fault
    // injection and is named BLOCKED in task 239's list.
}

// ---------------------------------------------------------------------------
// Task 236 — dead-letter retention and replay.
//
// SPEC CORRECTION UPDATE (header correction 1): `DeadLetter<T>` now SHIPS
// in `src/security.rs` — a bounded store whose entries pair the item with
// its rejection reason (`push` / `take_all` / `dropped_count`). The cycle
// below pins the REAL type: `OutboundMessage` (Clone + Eq + serde) is the
// durable record; `PlatformError` is NOT Clone, retained as its Display
// string — the rejection reason. The replay re-sends the deserialized
// record through the real adapter.
// ---------------------------------------------------------------------------

#[test]
fn task236_dead_letter_record_survives_drain_and_replays() {
    // First "process": the send fails (5xx → Transport, the shipped
    // retryable class); the caller dead-letters the serialized record +
    // the reason into the REAL `DeadLetter` store.
    let (fail_url, _hits, _log) = loopback_server(vec![respond(500, SERVER_ERROR_500_BODY)]);
    let failing = TelegramAdapter::with_base_url(OLD_TOKEN, fail_url);
    let probe = outbound("dead-letter replay probe");
    let reason = match failing.send(&probe).unwrap_err() {
        err @ PlatformError::Transport(_) => format!("{err}"),
        other => panic!("expected Transport (the shipped 5xx class), got {other:?}"),
    };
    assert!(
        reason.contains("telegram http 500"),
        "the Display string is today's dead-letter reason; got {reason:?}"
    );

    // RETENTION: the record is the serialized OutboundMessage — the only
    // part of the failed delivery that survives a restart verbatim.
    let record = serde_json::to_string(&probe).unwrap();

    // The REAL dead-letter store (security.rs): push, check, then drain.
    let mut dead_letters: hermes_platforms::DeadLetter<String> =
        hermes_platforms::DeadLetter::new();
    assert!(dead_letters.is_empty());
    dead_letters.push(record, reason);
    assert_eq!(dead_letters.len(), 1);
    assert_eq!(dead_letters.dropped_count(), 0);
    let drained: Vec<(String, String)> = dead_letters.take_all();
    assert!(dead_letters.is_empty(), "drain empties the queue");
    assert_eq!(drained.len(), 1);

    // REPLAY, in a fresh "process" (fresh adapter, fresh listener): the
    // deserialized record is re-processed and succeeds.
    let (ok_url, ok_hits, _log) = loopback_server(vec![respond(200, OK_SEND_BODY)]);
    let replayed = TelegramAdapter::with_base_url(NEW_TOKEN, ok_url);
    for (record, _reason) in &drained {
        let message: OutboundMessage = serde_json::from_str(record).unwrap();
        let sent = replayed.send(&message).unwrap();
        assert_eq!(sent, expected_send_ref());
    }
    assert_eq!(ok_hits.load(Ordering::SeqCst), 1);
    // The replayed record equals the original message bit-for-bit —
    // retention did not lose or mutate the payload.
    let restored: OutboundMessage = serde_json::from_str(&drained[0].0).unwrap();
    assert_eq!(restored, probe);
}

// ---------------------------------------------------------------------------
// Task 237 — circuit breaking after repeated 5xx.
//
// SPEC CORRECTION UPDATE (header corrections 1 and 3): no circuit breaker
// exists in the adapter layer, and telegram maps 5xx to
// `PlatformError::Transport` — the retryable transport class. The breaker
// belongs in the CALLER; this test drives the real adapter through a 5xx
// storm with a test-side consecutive-failure counter (the seam a breaker
// would own) and pins that the adapter self-limits at NOTHING on 5xx:
// transport failures are not retried in-adapter (one request per call),
// and nothing opens a breaker.
// ---------------------------------------------------------------------------

#[test]
fn task237_no_breaker_after_repeated_5xx_adapter_keeps_sending() {
    const ATTEMPTS: usize = 6;
    let (url, hits, _log) = loopback_server(vec![respond(500, SERVER_ERROR_500_BODY); ATTEMPTS]);
    let adapter = TelegramAdapter::with_base_url(OLD_TOKEN, url);

    // Test-side counter — the consecutive-failure seam a caller-side
    // breaker would watch. (Test double in THIS file only; the adapter has
    // no such counter — that is the gap under test.)
    let mut consecutive_failures: usize = 0;
    let mut first_reason: Option<String> = None;
    for attempt in 0..ATTEMPTS {
        match adapter.send(&outbound("5xx storm probe")) {
            Err(err @ PlatformError::Transport(_)) => {
                consecutive_failures += 1;
                let reason = format!("{err}");
                match &first_reason {
                    Some(first) => assert_eq!(
                        &reason, first,
                        "the mapped error must be stable across repeats"
                    ),
                    None => first_reason = Some(reason),
                }
            }
            Err(other) => panic!("attempt {attempt}: expected Transport, got {other:?}"),
            Ok(sent) => panic!("attempt {attempt}: unexpected success {sent:?}"),
        }
    }
    assert_eq!(consecutive_failures, ATTEMPTS);

    // The adapter made EXACTLY one request per call: 5xx is NOT retried
    // in-adapter (only 429s are, once, under the default policy) and no
    // in-adapter breaker self-limits — a caller with a threshold of 3
    // would have opened after the third failure, yet all six attempts hit
    // the wire.
    assert_eq!(hits.load(Ordering::SeqCst), ATTEMPTS);

    // THE CLASS TODAY: the stable error class is `Transport` — the
    // retryable transport class. `ProviderError::is_transient` (the
    // classification pattern in hermes-providers/src/contract.rs) accepts
    // `RateLimit` and `Transport`, so a retry driver or breaker keyed on
    // "transient" classes now SEES a telegram 5xx storm as retryable and
    // will trip on it. The gap under test is the missing breaker itself:
    // without one at the caller, the storm is attempted unboundedly.
}

// ---------------------------------------------------------------------------
// Task 238 — snapshot the resilience policy per adapter.
//
// The snapshot below is compile-checked against the real entry modules
// (adding/renaming a platform breaks this file) and pinned against live
// behavior for the one live adapter. Caller-side schedule constants are
// CITATIONS of hermes-providers/src/retry.rs (not callable from this
// crate — see the header).
// ---------------------------------------------------------------------------

/// Every `platforms::*` entry with NO shipped adapter — the 18 name-only
/// packages: name + the module's own `register` fn, so the table cannot
/// drift from the real entries. (The second-batch adapters — matrix,
/// discord, slack — HAVE shipped; they are pinned as real types in
/// `hardening_adapter_batch2.rs` and their 429 mappings in task 238 here.)
type EntryFn = fn(&dyn PluginCtx);

const UNWIRED_ENTRIES: &[(&str, EntryFn)] = &[
    (platforms::a2a::PLATFORM_NAME, platforms::a2a::register),
    (platforms::buzz::PLATFORM_NAME, platforms::buzz::register),
    (
        platforms::dingtalk::PLATFORM_NAME,
        platforms::dingtalk::register,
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
    (platforms::sms::PLATFORM_NAME, platforms::sms::register),
    (platforms::teams::PLATFORM_NAME, platforms::teams::register),
    (platforms::wecom::PLATFORM_NAME, platforms::wecom::register),
    (
        platforms::whatsapp::PLATFORM_NAME,
        platforms::whatsapp::register,
    ),
];

/// The policy snapshot (task 238): the backoff family each adapter
/// supplies on a 429. The four SHIPPED adapters' rows are the live-pinned
/// mappings (task238's test exercises each over the scripted loopback);
/// the unwired rows have no adapter, hence no observable policy.
const POLICY_TABLE: &[(&str, Backoff)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        Backoff::Fixed { delay_secs: 5 },
    ),
    (
        platforms::matrix::PLATFORM_NAME,
        Backoff::Fixed { delay_secs: 2 },
    ),
    (
        platforms::discord::PLATFORM_NAME,
        Backoff::Fixed { delay_secs: 1 },
    ),
    (
        platforms::slack::PLATFORM_NAME,
        Backoff::Fixed { delay_secs: 7 },
    ),
    (platforms::a2a::PLATFORM_NAME, Backoff::None),
    (platforms::buzz::PLATFORM_NAME, Backoff::None),
    (platforms::dingtalk::PLATFORM_NAME, Backoff::None),
    (platforms::email::PLATFORM_NAME, Backoff::None),
    (platforms::feishu::PLATFORM_NAME, Backoff::None),
    (platforms::google_chat::PLATFORM_NAME, Backoff::None),
    (platforms::homeassistant::PLATFORM_NAME, Backoff::None),
    (platforms::irc::PLATFORM_NAME, Backoff::None),
    (platforms::line::PLATFORM_NAME, Backoff::None),
    (platforms::mattermost::PLATFORM_NAME, Backoff::None),
    (platforms::ntfy::PLATFORM_NAME, Backoff::None),
    (platforms::photon::PLATFORM_NAME, Backoff::None),
    (platforms::raft::PLATFORM_NAME, Backoff::None),
    (platforms::simplex::PLATFORM_NAME, Backoff::None),
    (platforms::sms::PLATFORM_NAME, Backoff::None),
    (platforms::teams::PLATFORM_NAME, Backoff::None),
    (platforms::wecom::PLATFORM_NAME, Backoff::None),
    (platforms::whatsapp::PLATFORM_NAME, Backoff::None),
];

#[test]
fn task238_resilience_policy_snapshot_pinned_per_platform() {
    // Snapshot shape: one row per platform entry (the 4 shipped adapters +
    // the 18 unwired packages), compile-checked by POLICY_TABLE's use of
    // the real PLATFORM_NAME constants.
    assert_eq!(POLICY_TABLE.len(), UNWIRED_ENTRIES.len() + 4);

    // The SHIPPED rows: a real 429 produces exactly the snapshotted backoff
    // family, not merely "some" backoff. Each adapter maps its own wire
    // shape over the same scripted loopback.
    let row = |name: &str| {
        POLICY_TABLE
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no snapshot row for {name}"))
            .1
    };

    // telegram: retry_after=5 → Fixed{5} (one-attempt policy: raw mapping).
    let (url, _hits, _log) = loopback_server(vec![respond(429, RATE_LIMITED_5S_BODY)]);
    let adapter = raw_mapping_adapter(OLD_TOKEN, &url);
    let observed = match adapter.send(&outbound("policy probe")).unwrap_err() {
        PlatformError::RateLimited { meta, .. } => meta.backoff,
        other => panic!("telegram row: expected RateLimited, got {other:?}"),
    };
    assert_eq!(observed, row(platforms::telegram::PLATFORM_NAME));
    assert_eq!(observed, Backoff::Fixed { delay_secs: 5 });

    // matrix: M_LIMIT_EXCEEDED + retry_after_ms=2000 → Fixed{2}.
    let (url, _hits, _log) = loopback_server(vec![respond(429, MX_RATE_LIMITED_BODY)]);
    let matrix = MatrixAdapter::new(url);
    let observed = match matrix
        .send(&OutboundMessage {
            chat: "!room:example.org".into(),
            text: "policy probe".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        })
        .unwrap_err()
    {
        PlatformError::RateLimited { meta, .. } => meta.backoff,
        other => panic!("matrix row: expected RateLimited, got {other:?}"),
    };
    assert_eq!(observed, row(platforms::matrix::PLATFORM_NAME));
    assert_eq!(observed, Backoff::Fixed { delay_secs: 2 });

    // discord: 429 + retry_after=1.23 → Fixed{1}, seconds = ceil = 2.
    let (url, _hits, _log) = loopback_server(vec![respond(429, DISCORD_RATE_LIMITED_BODY)]);
    let discord = DiscordAdapter::with_base_url(OLD_TOKEN, url);
    let observed = match discord
        .send(&OutboundMessage {
            chat: "555".into(),
            text: "policy probe".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        })
        .unwrap_err()
    {
        PlatformError::RateLimited { meta, .. } => meta.backoff,
        other => panic!("discord row: expected RateLimited, got {other:?}"),
    };
    assert_eq!(observed, row(platforms::discord::PLATFORM_NAME));
    assert_eq!(observed, Backoff::Fixed { delay_secs: 1 });

    // slack: 429 + Retry-After: 7 → Fixed{7}.
    let (url, _hits, _log) = loopback_server(vec![respond_with_header(
        429,
        r#"{"ok":false,"error":"ratelimited"}"#,
        "Retry-After",
        "7",
    )]);
    let slack = SlackAdapter::with_base_url(OLD_TOKEN, url);
    let observed = match slack
        .send(&OutboundMessage {
            chat: "C123".into(),
            text: "policy probe".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        })
        .unwrap_err()
    {
        PlatformError::RateLimited { meta, .. } => meta.backoff,
        other => panic!("slack row: expected RateLimited, got {other:?}"),
    };
    assert_eq!(observed, row(platforms::slack::PLATFORM_NAME));
    assert_eq!(observed, Backoff::Fixed { delay_secs: 7 });

    // The unwired rows: no adapter object exists, so there is no policy to
    // observe — blocked behind NotFound, never a silent default.
    let registry = AdapterRegistry::new();
    for (name, _) in UNWIRED_ENTRIES {
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(_))),
            "entry-only platform {name} must have no observable policy"
        );
    }

    // The snapshot is publishable: Backoff is Serialize + Deserialize, so
    // the pinned table round-trips verbatim (task 240 publishes it).
    let snapshot = serde_json::to_string(&POLICY_TABLE).unwrap();
    let restored: Vec<(String, Backoff)> = serde_json::from_str(&snapshot).unwrap();
    for ((name, backoff), (restored_name, restored_backoff)) in POLICY_TABLE.iter().zip(&restored) {
        assert_eq!(name, restored_name);
        assert_eq!(backoff, restored_backoff);
    }
}

// ---------------------------------------------------------------------------
// Task 239 — untestable paths are BLOCKED, not passed.
//
// The live-only paths are named in the module docs (see "Untestable-here
// paths"); this test pins the BLOCKED error surface they will surface
// through: the typed variants exist and are constructible, the variant set
// is compiler-pinned by an exhaustive match, and every entry-only platform
// is BLOCKED (NotFound), never silently "supported".
// ---------------------------------------------------------------------------

/// Exhaustive classifier over `PlatformError` — NO wildcard arm, so
/// adding or removing a variant breaks this test's compilation. The
/// returned tags are the matrix's error classes.
fn classify(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "auth",
        PlatformError::RateLimited { .. } => "rate_limited",
        PlatformError::NotFound(_) => "not_found",
        PlatformError::InvalidInput(_) => "invalid_input",
        PlatformError::Transport(_) => "transport",
    }
}

#[test]
fn task239_blocked_error_types_exist_and_are_exhaustive() {
    // The BLOCKED classes (live-only paths surface through these):
    // construct each and pin its class + Display — proving the types
    // exist and are reachable from caller code.
    let blocked: Vec<PlatformError> = vec![
        PlatformError::Auth("live-only: real credential rejection".into()),
        PlatformError::RateLimited {
            retry_after_secs: 1,
            meta: RateLimitMeta::default(),
        },
        PlatformError::Transport("live-only: real network fault".into()),
        PlatformError::NotFound("blocked: no adapter for this platform".into()),
    ];
    for err in &blocked {
        assert!(!format!("{err}").is_empty(), "Display must render: {err:?}");
    }
    assert_eq!(classify(&blocked[0]), "auth");
    assert_eq!(classify(&blocked[1]), "rate_limited");
    assert_eq!(classify(&blocked[2]), "transport");
    assert_eq!(classify(&blocked[3]), "not_found");

    // The one pre-flight-testable class (no I/O needed).
    let preflight = PlatformError::InvalidInput("testable: rejected before any I/O".into());
    assert_eq!(classify(&preflight), "invalid_input");
}

#[test]
fn task239_entry_only_paths_are_blocked_not_passed() {
    // Every unwired platform is BLOCKED at the registry: the lookup is
    // NotFound, naming the missing adapter — never a fabricated adapter or
    // a "supported" claim (V22's rule, re-pinned as 239's blocking rule).
    let mut registry = AdapterRegistry::new();
    for (name, register) in UNWIRED_ENTRIES {
        register(&hermes_platforms::RecordingCtx::default()); // the entry itself must not panic
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(msg)) if msg.contains(*name)),
            "platform {name} must be blocked (NotFound), not passed"
        );
    }
    // And the SHIPPED adapters are resolvable once registered —
    // blocked-ness is per platform, not a blanket state.
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            OLD_TOKEN, UNROUTABLE,
        )))
        .unwrap();
    registry
        .register(Box::new(MatrixAdapter::new(UNROUTABLE)))
        .unwrap();
    registry
        .register(Box::new(DiscordAdapter::with_base_url(
            OLD_TOKEN, UNROUTABLE,
        )))
        .unwrap();
    registry
        .register(Box::new(SlackAdapter::with_base_url(OLD_TOKEN, UNROUTABLE)))
        .unwrap();
    assert_eq!(registry.get(NAME).unwrap().name(), NAME);
    assert_eq!(
        registry
            .get(platforms::matrix::PLATFORM_NAME)
            .unwrap()
            .name(),
        platforms::matrix::PLATFORM_NAME
    );
    assert_eq!(
        registry
            .get(platforms::discord::PLATFORM_NAME)
            .unwrap()
            .name(),
        platforms::discord::PLATFORM_NAME
    );
    assert_eq!(
        registry
            .get(platforms::slack::PLATFORM_NAME)
            .unwrap()
            .name(),
        platforms::slack::PLATFORM_NAME
    );
    assert_eq!(registry.len(), 4);
}

// ---------------------------------------------------------------------------
// Task 240 — the extended resilience matrix, published.
//
// The full matrix lives in the module docs above; this test pins it row by
// row against real behavior: the telegram wire mappings live over the
// scripted loopback, the network-failure row over the unroutable target,
// and every entry-only row over the real registry.
// ---------------------------------------------------------------------------

#[test]
fn task240_extended_resilience_matrix_pinned_row_by_row() {
    // Telegram rows: one adapter, one scripted listener, five wire
    // mappings asserted in matrix order. The one-attempt policy disables
    // the in-adapter 429 retry (shipped default: one bounded retry, pinned
    // in telegram_v4.rs) so each row maps exactly its scripted response.
    let (url, hits, _log) = loopback_server(vec![
        respond(200, OK_SEND_BODY),          // success → receipt
        respond(401, UNAUTHORIZED_BODY),     // auth row
        respond(429, RATE_LIMITED_5S_BODY),  // rate-limit row
        respond(500, SERVER_ERROR_500_BODY), // server-5xx row
        respond(404, NOT_FOUND_BODY),        // unknown-target row
    ]);
    let adapter = raw_mapping_adapter(OLD_TOKEN, &url);

    let sent = adapter.send(&outbound("matrix: success row")).unwrap();
    assert_eq!(sent, expected_send_ref());

    let auth = adapter.send(&outbound("matrix: auth row")).unwrap_err();
    assert!(matches!(auth, PlatformError::Auth(_)), "auth row: {auth:?}");
    assert_eq!(classify(&auth), "auth");

    let limited = adapter
        .send(&outbound("matrix: rate-limit row"))
        .unwrap_err();
    match &limited {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(*retry_after_secs, 5);
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 5 });
        }
        other => panic!("rate-limit row: expected RateLimited, got {other:?}"),
    }

    // Server-5xx row, SHIPPED MAPPING: 5xx → Transport, the retryable
    // class (was the InvalidInput misclassification; fixed in the
    // adapter). Pinned live so it cannot regress silently.
    let server = adapter.send(&outbound("matrix: 5xx row")).unwrap_err();
    assert!(
        matches!(server, PlatformError::Transport(ref m) if m.contains("500")),
        "5xx row: must be the shipped retryable Transport class, got {server:?}"
    );
    assert_eq!(classify(&server), "transport");

    let unknown = adapter
        .send(&outbound("matrix: unknown-target row"))
        .unwrap_err();
    assert!(
        matches!(unknown, PlatformError::NotFound(_)),
        "404 row: {unknown:?}"
    );

    // Network-failure row: refused connect → Transport, no receipt.
    let refused = TelegramAdapter::with_base_url(OLD_TOKEN, UNROUTABLE);
    let network = transport_message(refused.send(&outbound("matrix: network row")).unwrap_err());
    assert!(!network.is_empty());

    // Exactly five wire exchanges for five calls (under the one-attempt
    // policy): the raw mapping adds no retries of its own.
    assert_eq!(hits.load(Ordering::SeqCst), 5);

    // Duplicate-delivery / ordering / idempotency / dead-letter /
    // rotation / breaker rows are pinned by tasks 233, 234, 236, 232 and
    // 237 respectively (see the matrix in the module docs); this walk
    // re-pins the wire-mapping cells they hang off.

    // The 18 unwired rows: blocked at the registry, exactly once each.
    let registry = AdapterRegistry::new();
    assert_eq!(UNWIRED_ENTRIES.len(), 18);
    for (name, _register) in UNWIRED_ENTRIES {
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(_))),
            "matrix row for {name}: blocked (NotFound), never passed"
        );
    }
}
