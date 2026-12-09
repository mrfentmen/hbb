//! Messaging hardening 5 — `hermes-platforms` (vibe.md V53, tasks 531–540),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave2_messaging.rs` (V38, tasks 381–390),
//! `tests/wave3_platforms.rs` (V42, tasks 421–430),
//! `tests/wave4_messaging.rs` (V48, tasks 481–490) and the wave-4 platform
//! sides; same house rules: the code under test is never replaced by a test
//! double — the only doubles in this file live IN this file (the scripted
//! loopback HTTP listener, the caller-side scheduled-send queue, the
//! caller-side do-not-disturb gate and the credential scanner) — and a task
//! whose subject does not exist in production is pinned per the sentinel
//! rule: what exists is pinned present, what is missing is pinned absent
//! with its owner/decision reference, never faked into a green test. No
//! packet leaves the machine: every wire probe runs against a 127.0.0.1-only
//! scripted listener or the unroutable loopback port. This file reads
//! nothing from the environment; every audit needle is runtime-assembled
//! from split literals so this file's own source can never match it, and
//! every planted synthetic value is built with `format!` under the marker
//! comment.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot): `src/lib.rs` — the module layout
//! as it stands today: FOUR live adapters (`telegram`, `slack`, `discord`,
//! `matrix` as top-level modules, each with a `with_base_url`/local
//! constructor), the `platforms/` entry rows, and the landed
//! `security`/`metrics` modules. `src/adapter.rs` — the seven-member
//! `PlatformAdapter` contract (name / send / edit / delete / receive /
//! upload_media / download_media; NO broadcast, NO fetch/quote-resolution
//! member, NO sanitizer), `PlatformError`'s five real variants, the typed
//! `MessageRef` / `ReplyRef` / `ThreadRef` / `InboundMessage` /
//! `OutboundMessage` family, `MediaRef` / `MediaKind` / `MediaUpload` /
//! `MediaId`, `RateLimitMeta` / `Backoff`, the name-keyed
//! `AdapterRegistry`, `Credentials` + `load_credentials`. `src/telegram.rs`
//! — the blocking Bot-API client: the outbound reply anchor rides
//! `reply_to_message_id` only when it parses as an integer; a
//! media-carrying send goes over the wire as REAL multipart
//! (sendPhoto/sendAudio/sendVideo/sendDocument); `upload_media` REFUSES
//! standalone uploads (typed InvalidInput — attach media to send());
//! `download_media` is getFile plus a
//! raw file fetch. `src/slack.rs` — the blocking Web API client: send maps
//! ONLY the thread anchor to `thread_ts` (a typed `reply_to` anchor is
//! silently dropped); `receive` and `upload_media` are named `Transport`
//! blockers; `verify_signature` is real. `src/discord.rs` — the blocking
//! REST v10 client: the outbound anchor rides `message_reference`
//! {message_id, channel_id} verbatim from the typed ref; `receive` and
//! `upload_media` are named `Transport` blockers; a 429 maps to
//! `RateLimited` with ceil'd `retry_after` and `meta.reset_in_secs`.
//! `src/matrix.rs` — the blocking Client-Server r0 client: send posts
//! `m.room.message` with NO reply relation (`m.relates_to` rides edits
//! only, as `m.replace`); `login` exchanges credentials. `src/security.rs`
//! — `RetryPolicy` (bounded exponential: 5 attempts, 1s base, 60s cap),
//! `DeadLetter`, `idempotency_key`, `verify_hmac_sha256`,
//! `verify_webhook_timestamp` (the crate's one real time-window gate),
//! `check_message_size` + the 1 MiB caps. `src/metrics.rs` —
//! `DeliveryMetrics` / `MetricsSnapshot`. `Cargo.toml` — deps serde, sha2,
//! reqwest (blocking), serde_json, thiserror; dev-dependencies EMPTY; no
//! hermes-cron / hermes-batch / hermes-providers edge. `tests/fixtures/` —
//! exactly the three V4-era telegram updates. `hermes-cron/src/` (fs
//! channel, no dependency edge) — the workspace's REAL schedule machinery
//! (`parse_cron_expr`, `CronExpr::next_after`, `next_in_zone`), the
//! source-pinned analog for task 533.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into fake tests)
//!
//! Correction 1 — the brief's surfaces that DO NOT exist in this crate,
//! each pinned per the sentinel rule instead of faked: a quoted-reply
//! RESOLUTION API (no adapter member fetches a quoted message's content —
//! the resolution that exists is the typed-anchor round-trip plus inbound
//! one-hop normalization; task 531); an attachment content-scan hook (zero
//! scan call sites in the crate's non-test sources; the real hook points
//! are the trait's media boundaries plus the size cap; task 532); a
//! scheduled-send API (send is immediate and synchronous, pinned over the
//! wire; the workspace's schedule machinery is the hermes-cron crate,
//! source-pinned, no dependency edge; task 533); a do-not-disturb /
//! quiet-hours surface (the real windows this crate knows are the wire's
//! rate-limit window and the webhook replay window; task 534).
//!
//! Correction 2 — task 532's hook points, stated exactly: the boundaries
//! exist (the frozen `upload_media` / `download_media` trait members and
//! their `MediaUpload` / `MediaRef` / `MediaId` types, plus
//! `security::check_message_size`, the one content-adjacent gate that
//! landed); the scan itself does not exist, and the transport layer is
//! pinned, not invoked: zero scan call sites anywhere in the messaging
//! sources, telegram's attachment-carrying send riding the REAL multipart
//! path (one wire call) while slack / discord / matrix reject such sends
//! before the wire, and downloaded bytes passing through byte-faithfully
//! with only the real wire calls in the log. A sentinel fails the day the
//! transport layer grows a scan call site.
//!
//! Correction 3 — "quoted replies resolved" is narrower than the brief on
//! two adapters, and that is today's pinned reality: slack's send maps
//! only the thread anchor (a typed `reply_to` anchor is silently dropped,
//! the send still succeeding) and matrix's send carries no reply quote at
//! all; telegram (`reply_to_message_id`) and discord (`message_reference`
//! with the anchor's channel id) carry and resolve the typed anchor.
//!
//! Correction 4 — messaging-5 adds no committed fixture files (the
//! committed inventory stays the three V4-era telegram updates); the
//! wave-5 corpus lives in this file and replays through the real parse
//! paths exactly like the committed files (task 535).
//!
//! ## THE MESSAGING-5 DECISION TABLE (task 536)
//!
//! Published here as prose, mirrored row-by-row in the machine-readable
//! half ([`decision_table`]) and pinned by
//! `task536_messaging5_decision_table_published_and_pinned`.
//!
//! Task 531 — quoted replies resolve as typed anchors on the adapters that
//! carry them: every anchor is a typed `MessageRef` built from the
//! previous send's RETURNED ref; telegram resolves it onto
//! `reply_to_message_id` and discord onto `message_reference`
//! {message_id, channel_id}; slack resolves only thread anchors
//! (`thread_ts`) and silently drops a typed `reply_to`; matrix's send
//! carries no reply quote; and the contract has NO fetch/quote-resolution
//! member — resolution is anchor transport, never content fetch. Pinned by
//! task531_quoted_replies_resolve_as_typed_anchors_on_the_adapters_that_carry_them.
//!
//! Task 532 — attachment scan hook points are pinned boundaries the
//! transport never invokes: the boundaries exist (upload_media /
//! download_media plus the media types and the size cap), the scan does
//! not exist anywhere in the crate, the transport is pinned, not invoked
//! (telegram's attachment send rides the real multipart path; slack,
//! discord and matrix reject attachment sends pre-wire; downloads
//! byte-faithful with only the real wire calls logged), and a sentinel
//! fails the day a scan call site lands in the transport layer. Pinned by
//! task532_attachment_scan_hook_points_pinned_boundaries_not_invoked.
//!
//! Task 533 — scheduled sends are caller-side; the crate owns none: send
//! is immediate and synchronous (its outcome observable at the call site),
//! no scheduling surface exists in the messaging sources, the caller-side
//! due-time queue is this file's seam demo over the REAL adapter, and the
//! workspace's real schedule (hermes-cron) is source-pinned with no
//! dependency edge. Pinned by
//! task533_scheduled_sends_are_caller_side_the_crate_owns_none.
//!
//! Task 534 — do-not-disturb windows are caller-side; the real windows are
//! pinned: no quiet-hours surface exists; the windows the crate really
//! knows are the wire's rate-limit window (`RateLimitMeta.reset_in_secs`
//! over a real 429) and the webhook replay window
//! (`verify_webhook_timestamp`'s tolerance, boundary-pinned); the
//! caller-side gate withholds in-window sends and delivers out-of-window
//! ones with the clock injected, never read. Pinned by
//! task534_do_not_disturb_windows_are_caller_side_real_windows_pinned.
//!
//! Task 535 — messaging-5 fixtures replay without network: the committed
//! corpus is still exactly the three V4-era telegram updates (messaging-5
//! added no committed fixture files) and each replays through the real
//! parse path; the wave-5 in-file corpus (quoted replies, the attachment
//! download, the rate limit) replays through the real adapter paths too;
//! every probe is 127.0.0.1-only with exact hit counts. Pinned by
//! task535_messaging5_fixtures_replay_without_network.
//!
//! Task 536 — the messaging-5 decision table: this prose table plus the
//! machine-readable half, serde-pinned, with every named pinning test
//! present in this file and the rows re-checked against the real seams.
//! Pinned by task536_messaging5_decision_table_published_and_pinned.
//!
//! Task 537 — no platform test touches the live network: the sibling test
//! sources carry NO live vendor host name in code (the four canonical API
//! hosts; slack's only occurrences sit inside the webhook-needle scanner
//! family), no canonical vendor base URL anywhere raw, no dial/udp/spawn
//! needle, and the URL-literal host allowlist is re-pinned (everything
//! loopback but the pinned documentation strings). Pinned by
//! task537_no_platform_test_dials_a_live_vendor_host.
//!
//! Task 538 — a no-test-double audit for messaging-5 code: the seven
//! messaging sources are free of test-double, deferred-work and panic-family
//! markers in non-comment, non-test code (matrix's serde
//! skip_serializing_if attribute the one pinned carve-out), the stripper
//! and cfg(test) split are proven load-bearing, and no double framework
//! exists to import (dev-dependencies empty). Pinned by
//! task538_no_test_double_audit_for_messaging5_code.
//!
//! Task 539 — a secret scan for messaging-5 fixtures: the committed
//! fixtures, this file's in-file corpus and this file itself are
//! credential-free; the scanner is proven non-vacuous with
//! runtime-assembled positive controls, prose negative controls and the
//! marker convention; no environment reads. Pinned by
//! task539_secret_scan_for_messaging5_fixtures.
//!
//! Task 540 — messaging-5 limits and residual risks are documented and
//! pinned: documented in this file's header and re-checked against the
//! real APIs (named blockers, the bounded schedule, the size caps) by
//! task540_messaging5_limits_and_residual_risks_hold.
//!
//! ## Limits (task 540)
//!
//! Four live adapters, one scripted listener: the wave's wire proofs run
//! against the real telegram / slack / discord / matrix paths over the
//! scripted 127.0.0.1 listener; the entry-only rows still refuse at a
//! fresh registry (pinned).
//!
//! The caller-side patterns are THIS FILE's seam demos, not crate APIs:
//! the scheduled-send queue and the do-not-disturb gate exist only here,
//! take `now` as a parameter (security.rs's own replayable-clock
//! convention), and pin the decision that scheduling and windowing live
//! above the adapter contract, never inside it.
//!
//! The hook-point audit (task 532) is textual: it pins zero scan call
//! sites in the crate's messaging sources; a scan hook living OUTSIDE the
//! audited files (a future receiver process, for example) would not be
//! seen by this file — the boundary pin holds only for the transport
//! layer it audits.
//!
//! Inbound quoted-reply resolution beyond telegram is not reachable from
//! integration tests: discord's `to_inbound` and slack's `parse_event`
//! are private, and both adapters' production receive paths are named
//! blockers; the typed-anchor outbound half and telegram's one-hop inbound
//! normalization (wave4, task 482) are the reachable surface.
//!
//! No environment reads: this file adds zero env-read call sites, at the
//! cost of no proxy guard on its loopback probes — a proxied environment
//! fails the probes LOUDLY at the hit-count assertions, the honest
//! failure mode.
//!
//! The decision table is a snapshot of today's tree: a row marked GAP is a
//! claim about the code as it stands; new code in the audited surface
//! forces a conscious re-pin of the table and the affected rows.
//!
//! ## Residual risks (task 540)
//!
//! Slack silently drops a typed `reply_to` anchor on send (thread-only):
//! the send succeeds without the anchor, so a mis-anchored reply is not
//! caught by the transport (pinned).
//!
//! Matrix silently drops the reply anchor on send: quoted replies cannot
//! be expressed on matrix today, and the send still succeeds (pinned).
//!
//! Discord rides the anchor's channel id verbatim into
//! `message_reference.channel_id`: a cross-channel quote is sent as
//! given, unvalidated (pinned).
//!
//! Downloaded attachment bytes pass through byte-faithfully with no
//! content inspection: the pinned boundary is where a scan hook must
//! attach before bytes reach callers, and until one lands the transport
//! forwards whatever the wire returned (pinned, not invoked).
//!
//! The scheduled-send queue has no persistence: parked messages die with
//! the process; the crate's `DeadLetter` stores failures with reasons, not
//! future-dated deliveries (pinned).
//!
//! The do-not-disturb gate is per-send and caller-side: nothing in the
//! crate prevents a caller from bypassing the window entirely (pinned).
//!
//! Sibling-file drift: wave2_messaging.rs's loopback proxy guard adds two
//! env-read call sites that the cross-file env-read count does not know
//! about — a pre-existing cross-file tension this file neither fixes nor
//! worsens.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use hermes_platforms::adapter::{
    AdapterRegistry, Backoff, InboundMessage, MediaId, MediaKind, MediaRef, MediaUpload,
    MessageRef, OutboundMessage, PlatformAdapter, PlatformError, ReplyRef, ThreadRef,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::discord::NAME as DISCORD;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::matrix::NAME as MATRIX;
use hermes_platforms::platforms;
use hermes_platforms::security::{check_message_size, verify_webhook_timestamp, RetryPolicy};
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::slack::NAME as SLACK;
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::telegram::NAME as TELEGRAM;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Scripted loopback listener (test double; the code under test is the real
// adapter). Binds 127.0.0.1:0 — host-local, ephemeral, nothing egresses.
// Same contract as wave4_messaging.rs's listener: scripts are consumed in
// order, extra connections get a sentinel 599 so a counting assertion fails
// loudly instead of silently draining the wrong slot.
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
/// base URL for the adapters' `with_base_url` constructors, the connection
/// counter and the request log.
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
        429 => "Too Many Requests",
        _ => "Status",
    }
}

/// Read the request head plus exactly `Content-Length` body bytes before
/// acting, so the client's exchange is clean (a response written while a
/// request body is still unread can be lost to a connection reset), and
/// record the request line + body. Same contract as wave4's drainer.
fn drain_and_record(stream: &mut std::net::TcpStream) -> RequestRecord {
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
// Planted synthetic values, assembled at runtime from split literals so
// this file's source never carries a credential-shaped literal. Each
// assembly line carries the marker comment and self-marks (the fragments
// contain the SyNtH marker the scanner spares).
// ---------------------------------------------------------------------------

/// The synthetic telegram-shaped token (digits, colon, short suffix — far
/// under the real token's 30-char floor).
fn synth_telegram_token() -> String {
    format!("{}:{}{}", "4481000531", ":", "SyNtH-w5-tg") // secret-scan: allow (planted synthetic)
}

/// The synthetic slack token (no vendor shape; rides the auth header only).
fn synth_slack_token() -> String {
    format!("{}{}", "SyNtH-slack-w5-", "t0ken") // secret-scan: allow (planted synthetic)
}

/// The synthetic discord token (no vendor shape; rides the auth header only).
fn synth_discord_token() -> String {
    format!("{}{}", "SyNtH-discord-w5-", "t0ken") // secret-scan: allow (planted synthetic)
}

// ---------------------------------------------------------------------------
// Shared constants: the unroutable probe and the wave-5 wire corpus (in-file
// fixtures; correction 4). Every value is synthetic — the task-539 scan
// proves the whole file credential-free.
// ---------------------------------------------------------------------------

/// Unroutable loopback target: nothing listens on TCP port 1, so a connect
/// fails immediately, locally, and the real adapter maps it to
/// [`PlatformError::Transport`] — the synchronous-failure pin for task 533
/// (send is immediate) and the never-dialed base URL for registry probes.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// Task 531, telegram: two successful sendMessage envelopes, ids
/// 53101 (root) and 53102 (quoted reply), one chat.
const OK_531_TG_ROOT: &str = r#"{"ok":true,"result":{"message_id":53101,"chat":{"id":-53100},"date":1700053101,"text":"w5 root"}}"#;
const OK_531_TG_REPLY: &str = r#"{"ok":true,"result":{"message_id":53102,"chat":{"id":-53100},"date":1700053102,"text":"w5 reply"}}"#;

/// Task 531, discord: two message envelopes, ids 53111/53112, channel 53110.
const OK_531_DC_ROOT: &str = r#"{"id":"53111","channel_id":"53110"}"#;
const OK_531_DC_REPLY: &str = r#"{"id":"53112","channel_id":"53110"}"#;

/// Task 531, slack: two chat.postMessage envelopes (Slack's flat shape),
/// thread root ts and reply ts, one channel.
const OK_531_SL_ROOT: &str = r#"{"ok":true,"ts":"1700053111.000100","channel":"C053100"}"#;
const OK_531_SL_REPLY: &str = r#"{"ok":true,"ts":"1700053112.000100","channel":"C053100"}"#;

/// Task 531, matrix: two send envelopes (the allocated event ids).
const OK_531_MX_ROOT: &str = r#"{"event_id":"$w5five01:local"}"#;
const OK_531_MX_REPLY: &str = r#"{"event_id":"$w5five02:local"}"#;

/// Task 532, telegram: the success envelope the REAL multipart send
/// (sendDocument for a document attachment) returns.
const OK_532_TG_DOC: &str = r#"{"ok":true,"result":{"message_id":53201,"chat":{"id":-53200},"date":1700053201,"caption":"attachment probe"}}"#;

/// Task 532: getFile's success envelope and the attachment bytes the file
/// fetch returns. The bytes are plain text so the scripted listener can
/// carry them; the pin is pass-through verbatim, not binary integrity.
const TG_GET_FILE_OK: &str = r#"{"ok":true,"result":{"file_path":"docs/w5-attachment.bin"}}"#;
const DOWNLOAD_BYTES: &str = "w5-attachment-bytes-pass-through-verbatim";

/// Task 534: discord's real 429 body — a fractional retry_after, the wire's
/// rate-window report the adapter ceils into the typed metadata.
const DC_429_BODY: &str = r#"{"message":"You are being rate limited.","retry_after":2.5}"#;

/// The three committed telegram fixtures (V4-era evidence; synthetic ids).
const FIXTURE_TEXT: &str = "telegram_update_text_message.json";
const FIXTURE_PHOTO: &str = "telegram_update_photo_message.json";
const FIXTURE_REPLY: &str = "telegram_update_reply_to_message.json";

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
        platform: TELEGRAM.into(),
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
        platform: TELEGRAM.into(),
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
        platform: TELEGRAM.into(),
        chat: "42".into(),
        message_id: "103".into(),
        from: "42".into(),
        text: "replying to ping".into(),
        media: vec![],
        reply: Some(ReplyRef {
            reply_to: Some(MessageRef {
                platform: TELEGRAM.into(),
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

// ---------------------------------------------------------------------------
// Source-audit helpers (the fs channel) — the wave3/wave4 patterns.
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A sibling workspace crate's root — the fs channel to source-pinned
/// analogs in crates this crate has no dependency edge to.
fn workspace_crate_dir(name: &str) -> PathBuf {
    crate_dir().join("..").join(name)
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

/// The module docs as one whitespace-normalized string: the header block up
/// to the first `use` line, with each doc line's `//!` marker stripped and
/// lines joined on single spaces, so an anchor check survives rustfmt's
/// line wrapping of the prose.
fn docs_flat(this: &str) -> String {
    let docs = this.split("\nuse ").next().unwrap_or("");
    docs.lines()
        .map(|line| line.trim_start_matches(['/', '!']).trim_start())
        .collect::<Vec<_>>()
        .join(" ")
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
// Caller-side pattern demos (tasks 533 + 534) — the seams the tasks assign
// to the caller, exactly as wave4's caller-side backoff loop and broadcast
// were. These are NOT crate APIs; they are this file's doubles, taking
// `now` as a parameter so everything stays deterministic and replayable.
// ---------------------------------------------------------------------------

/// One parked scheduled send: the message plus the due time it releases at.
struct ScheduledSend {
    due_at_secs: u64,
    msg: OutboundMessage,
}

/// The caller-side scheduler demo: release every parked item whose due time
/// has arrived (<= now), keep the rest parked, preserving order both sides.
/// Nothing here sleeps or polls — the caller decides when to call this.
fn release_due(scheduled: &mut Vec<ScheduledSend>, now_secs: u64) -> Vec<OutboundMessage> {
    let mut due = Vec::new();
    let mut kept = Vec::new();
    for item in scheduled.drain(..) {
        if item.due_at_secs <= now_secs {
            due.push(item.msg);
        } else {
            kept.push(item);
        }
    }
    *scheduled = kept;
    due
}

/// A caller-side do-not-disturb window: seconds-of-day `[start, end)`, with
/// wrap-around when start > end (a window crossing midnight).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QuietWindow {
    start_secs: u64,
    end_secs: u64,
}

impl QuietWindow {
    /// Whether `now_secs` falls inside the window. The clock is INJECTED:
    /// nothing here reads a wall clock (security.rs's own replayable-clock
    /// convention for every check that needs a time).
    fn holds(&self, now_secs: u64) -> bool {
        let day = now_secs % 86_400;
        if self.start_secs <= self.end_secs {
            day >= self.start_secs && day < self.end_secs
        } else {
            day >= self.start_secs || day < self.end_secs
        }
    }
}

/// The caller-side DND gate over the REAL adapter: an in-window send is
/// withheld (`Ok(None)`) and never touches the wire; an out-of-window send
/// goes straight through, the adapter's typed result untouched.
fn deliver_respecting_dnd(
    adapter: &dyn PlatformAdapter,
    msg: &OutboundMessage,
    window: &QuietWindow,
    now_secs: u64,
) -> Result<Option<MessageRef>, PlatformError> {
    if window.holds(now_secs) {
        return Ok(None);
    }
    adapter.send(msg).map(Some)
}

// ---------------------------------------------------------------------------
// Task 536 — the messaging-5 decision table (machine-readable half). The
// decision strings must appear verbatim in the module docs' prose blocks
// ("Task NNN — <decision>"); the pinning test keeps them from drifting.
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
            task: 531,
            decision: "quoted replies resolve as typed anchors on the adapters that carry them"
                .into(),
            answer: "every anchor is a typed MessageRef built from the previous send's \
                     RETURNED ref: telegram resolves it onto reply_to_message_id (integer \
                     ids only), discord onto message_reference {message_id, channel_id} — \
                     the anchor's channel rides verbatim; slack resolves only thread \
                     anchors (thread_ts) and silently DROPS a typed reply_to; matrix's \
                     send carries no reply quote at all (m.relates_to rides edits only); \
                     the contract has NO fetch/quote-resolution member — resolution is \
                     anchor transport, never content fetch"
                .into(),
            pinned_by: vec![
                "task531_quoted_replies_resolve_as_typed_anchors_on_the_adapters_that_carry_them"
                    .into(),
            ],
        },
        DecisionRow {
            task: 532,
            decision: "attachment scan hook points are pinned boundaries the transport never \
                       invokes"
                .into(),
            answer: "the boundaries exist (the frozen upload_media / download_media trait \
                     members, the MediaUpload / MediaRef / MediaId types and \
                     security::check_message_size, the one content-adjacent gate); the \
                     scan itself does not exist — zero scan call sites in the crate's \
                     non-test sources; telegram's attachment-carrying send rides the \
                     real multipart path (one wire call), slack / discord / matrix \
                     reject attachment sends BEFORE the wire; downloaded bytes pass \
                     through byte-faithfully with only the real wire calls logged — \
                     the scan is pinned, not invoked; a sentinel fails the day the \
                     transport layer grows a scan call site"
                .into(),
            pinned_by: vec![
                "task532_attachment_scan_hook_points_pinned_boundaries_not_invoked".into(),
            ],
        },
        DecisionRow {
            task: 533,
            decision: "scheduled sends are caller-side; the crate owns none".into(),
            answer: "send is immediate and synchronous (the outcome observable at the call \
                     site: Ok on the scripted loopback, a local Transport error on the \
                     unroutable port); zero scheduling surface exists in the messaging \
                     sources; the caller-side due-time queue is this file's seam demo over \
                     the REAL adapter (due items released in order, future items parked); \
                     the workspace's real schedule is the hermes-cron crate \
                     (parse_cron_expr / CronExpr::next_after / next_in_zone), \
                     source-pinned with no dependency edge — a scheduled-send surface is \
                     a runner-layer decision, not an adapter-contract one"
                .into(),
            pinned_by: vec!["task533_scheduled_sends_are_caller_side_the_crate_owns_none".into()],
        },
        DecisionRow {
            task: 534,
            decision: "do-not-disturb windows are caller-side; the real windows are pinned".into(),
            answer: "no quiet-hours surface exists in the crate; the windows it really knows \
                     are the wire's rate-limit window (discord's real 429 body ceils into \
                     RateLimited with meta.reset_in_secs = Some(3)) and the webhook replay \
                     window (verify_webhook_timestamp: at-tolerance fresh, beyond stale); \
                     the caller-side gate withholds in-window sends (nothing touches the \
                     wire) and delivers out-of-window ones, with wrap-around windows \
                     pinned and the clock injected, never read"
                .into(),
            pinned_by: vec![
                "task534_do_not_disturb_windows_are_caller_side_real_windows_pinned".into(),
            ],
        },
        DecisionRow {
            task: 535,
            decision: "messaging-5 fixtures replay without network".into(),
            answer: "the committed corpus is still exactly the three V4-era telegram \
                     updates (messaging-5 added no committed fixture files — correction \
                     4) and each replays through the real parse path over the scripted \
                     loopback with independent expected values; the wave-5 in-file corpus \
                     (the quoted-reply pairs, the attachment download bytes, the rate \
                     limit) replays through the real adapter paths too; every probe is \
                     127.0.0.1-only with exact hit counts"
                .into(),
            pinned_by: vec!["task535_messaging5_fixtures_replay_without_network".into()],
        },
        DecisionRow {
            task: 536,
            decision: "the messaging-5 decision table".into(),
            answer: "this table: published as prose in the module docs, mirrored in this \
                     machine-readable half, serde-pinned, with every named pinning test \
                     present in this file and the rows re-checked against the real seams \
                     (the four live adapters register and answer; the entry rows refuse; \
                     the media boundaries exist; the schedule analog exists with no \
                     dependency edge)"
                .into(),
            pinned_by: vec!["task536_messaging5_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 537,
            decision: "no platform test touches the live network".into(),
            answer: "the sibling test sources carry NO live vendor host name in \
                     comment-stripped code (the four canonical API hosts; slack's only \
                     occurrences sit inside the hooks-slack webhook-needle scanner \
                     family), no canonical vendor base URL anywhere raw, no websocket URL, no \
                     dial/udp/spawn needle, and the URL-literal host allowlist is \
                     re-pinned: everything loopback but the pinned documentation strings"
                .into(),
            pinned_by: vec!["task537_no_platform_test_dials_a_live_vendor_host".into()],
        },
        DecisionRow {
            task: 538,
            decision: "a no-test-double audit for messaging-5 code".into(),
            answer: "the seven messaging sources (adapter.rs, telegram.rs, slack.rs, \
                     discord.rs, matrix.rs, security.rs, metrics.rs) are free of \
                     test-double, deferred-work and panic-family markers in non-comment, \
                     non-test code; matrix's serde skip_serializing_if attribute is the \
                     one pinned carve-out; the stripper and cfg(test) split are proven \
                     load-bearing; and no double framework exists to import \
                     (dev-dependencies empty)"
                .into(),
            pinned_by: vec!["task538_no_test_double_audit_for_messaging5_code".into()],
        },
        DecisionRow {
            task: 539,
            decision: "a secret scan for messaging-5 fixtures".into(),
            answer: "the crate's committed fixtures, this file's in-file corpus and this \
                     file itself are credential-free; the scanner (prefixed key families, \
                     header credentials, the telegram bot-token shape, long hex runs) is \
                     proven non-vacuous with runtime-assembled positive controls, prose \
                     negative controls and the marker convention; this file reads \
                     nothing from the environment"
                .into(),
            pinned_by: vec!["task539_secret_scan_for_messaging5_fixtures".into()],
        },
        DecisionRow {
            task: 540,
            decision: "messaging-5 limits and residual risks are documented and pinned".into(),
            answer: "documented in this file's header (Limits / Residual risks) and \
                     re-checked against the real APIs by the pinning test: the named \
                     blockers still name themselves, the bounded schedule still caps, \
                     the size caps still hold"
                .into(),
            pinned_by: vec!["task540_messaging5_limits_and_residual_risks_hold".into()],
        },
    ]
}

// ---------------------------------------------------------------------------
// Task 489/539 helpers — the credential scanner (the wave2 + wave3 + wave4
// port; every needle assembled with `concat!` so the pattern list can never
// match this file's own source).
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
/// prefix at a token boundary (so a scanner never matches its own needle)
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
    (concat!("gh", "p_"), 16), // GitHub PATs
    (concat!("gh", "o_"), 16),
    (concat!("gh", "s_"), 16),
    (concat!("gh", "u_"), 16),
    (concat!("sk-an", "t-"), 16),                  // Anthropic keys
    (concat!("sk_li", "ve_"), 16),                 // Stripe keys
    (concat!("A", "KIA"), 16),                     // AWS access-key ids
    (concat!("AI", "za"), 16),                     // Google keys
    (concat!("np", "m_"), 16),                     // npm tokens
    (concat!("hooks.sla", "ck.com/services/"), 8), // incoming-webhook URLs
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
// Task 531 — quoted replies resolve as typed anchors on the adapters that
// carry them. The anchor is always the previous send's RETURNED MessageRef;
// the wire proof runs against the real telegram, discord, slack and matrix
// paths over the scripted loopback, and the adapters that do not carry the
// anchor are pinned as the wire behavior they actually have.
// ---------------------------------------------------------------------------

#[test]
fn task531_quoted_replies_resolve_as_typed_anchors_on_the_adapters_that_carry_them() {
    // TELEGRAM: the anchor rides reply_to_message_id (the wave4 half,
    // re-pinned so this test's resolution matrix is self-contained).
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![
        (200, OK_531_TG_ROOT.into()),
        (200, OK_531_TG_REPLY.into()),
    ]);
    let telegram = TelegramAdapter::with_base_url(synth_telegram_token(), tg_url);
    let tg_root = telegram
        .send(&plain_to("-53100", "w5 root"))
        .expect("the root delivers");
    assert_eq!(
        tg_root,
        MessageRef {
            platform: TELEGRAM.into(),
            chat: "-53100".into(),
            message_id: "53101".into()
        }
    );
    let mut tg_reply = plain_to("-53100", "w5 reply");
    tg_reply.reply.reply_to = Some(tg_root.clone());
    let tg_ref = telegram.send(&tg_reply).expect("the reply delivers");
    assert_eq!(tg_ref.message_id, "53102");
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let tg_body: serde_json::Value = serde_json::from_str(&tg_requests[1].body).expect("real JSON");
    assert_eq!(
        tg_body["reply_to_message_id"].as_i64(),
        tg_root.message_id.parse::<i64>().ok(),
        "telegram resolves the typed anchor onto reply_to_message_id"
    );
    assert_eq!(tg_hits.load(Ordering::SeqCst), 2);

    // DISCORD: the anchor rides message_reference with the anchor's channel
    // id — both resolved from the TYPED ref, verbatim.
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![
        (200, OK_531_DC_ROOT.into()),
        (200, OK_531_DC_REPLY.into()),
    ]);
    let discord = DiscordAdapter::with_base_url(synth_discord_token(), dc_url);
    let dc_root = discord
        .send(&plain_to("53110", "w5 root"))
        .expect("the root delivers");
    assert_eq!(
        dc_root,
        MessageRef {
            platform: DISCORD.into(),
            chat: "53110".into(),
            message_id: "53111".into()
        }
    );
    let mut dc_reply = plain_to("53110", "w5 reply");
    dc_reply.reply.reply_to = Some(dc_root.clone());
    let dc_ref = discord.send(&dc_reply).expect("the reply delivers");
    assert_eq!(
        dc_ref,
        MessageRef {
            platform: DISCORD.into(),
            chat: "53110".into(),
            message_id: "53112".into()
        }
    );
    let dc_requests = dc_log.lock().expect("log lock").clone();
    assert!(dc_requests[0].path().ends_with("/messages"));
    let plain_body: serde_json::Value =
        serde_json::from_str(&dc_requests[0].body).expect("real JSON");
    assert!(
        plain_body.get("message_reference").is_none(),
        "a non-quoted discord send carries no message_reference"
    );
    let quoted_body: serde_json::Value =
        serde_json::from_str(&dc_requests[1].body).expect("real JSON");
    assert_eq!(
        quoted_body["message_reference"]["message_id"].as_str(),
        Some(dc_root.message_id.as_str()),
        "discord resolves the typed anchor's id onto message_reference"
    );
    assert_eq!(
        quoted_body["message_reference"]["channel_id"].as_str(),
        Some(dc_root.chat.as_str()),
        "the anchor's channel id rides verbatim (the cross-channel residual risk)"
    );
    assert_eq!(dc_hits.load(Ordering::SeqCst), 2);

    // SLACK: only THREAD anchors resolve (thread_ts); a typed reply_to
    // anchor is silently dropped and the send still succeeds — the pinned
    // slack reality.
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![
        (200, OK_531_SL_ROOT.into()),
        (200, OK_531_SL_REPLY.into()),
    ]);
    let slack = SlackAdapter::with_base_url(synth_slack_token(), sl_url);
    let sl_root = slack
        .send(&plain_to("C053100", "w5 root"))
        .expect("the root delivers");
    assert_eq!(
        sl_root,
        MessageRef {
            platform: SLACK.into(),
            chat: "C053100".into(),
            message_id: "1700053111.000100".into()
        }
    );
    let mut sl_reply = plain_to("C053100", "w5 thread reply");
    sl_reply.reply.thread = Some(ThreadRef {
        chat: "C053100".into(),
        thread_id: sl_root.message_id.clone(),
    });
    let sl_ref = slack.send(&sl_reply).expect("the thread reply delivers");
    assert_eq!(sl_ref.message_id, "1700053112.000100");
    let sl_requests = sl_log.lock().expect("log lock").clone();
    let thread_body: serde_json::Value =
        serde_json::from_str(&sl_requests[1].body).expect("real JSON");
    assert_eq!(
        thread_body["thread_ts"].as_str(),
        Some(sl_root.message_id.as_str()),
        "slack resolves the typed THREAD anchor onto thread_ts"
    );
    assert_eq!(sl_hits.load(Ordering::SeqCst), 2);

    // The slack drop pin: a typed reply_to anchor WITHOUT a thread anchor
    // rides nothing — the send succeeds without its anchor.
    let (sl_url2, sl_hits2, sl_log2) = scripted_loopback(vec![(200, OK_531_SL_ROOT.into())]);
    let slack2 = SlackAdapter::with_base_url(synth_slack_token(), sl_url2);
    let mut sl_dropped = plain_to("C053100", "w5 dropped anchor");
    sl_dropped.reply.reply_to = Some(sl_root.clone());
    let _sent = slack2
        .send(&sl_dropped)
        .expect("the send succeeds even though the anchor is dropped");
    let dropped_requests = sl_log2.lock().expect("log lock").clone();
    let dropped_body: serde_json::Value =
        serde_json::from_str(&dropped_requests[0].body).expect("real JSON");
    let mut dropped_keys: Vec<String> = dropped_body
        .as_object()
        .expect("object")
        .keys()
        .cloned()
        .collect();
    dropped_keys.sort();
    assert_eq!(
        dropped_keys,
        vec!["channel".to_string(), "text".to_string()],
        "the typed reply_to anchor must be silently dropped from slack's wire body"
    );
    assert!(!dropped_requests[0].body.contains("1700053111"));
    assert_eq!(sl_hits2.load(Ordering::SeqCst), 1);

    // MATRIX: the send carries NO reply quote at all — the wire body has no
    // relation keys and never mentions the anchor; the send still succeeds.
    let (mx_url, mx_hits, mx_log) = scripted_loopback(vec![
        (200, OK_531_MX_ROOT.into()),
        (200, OK_531_MX_REPLY.into()),
    ]);
    let matrix = MatrixAdapter::new(mx_url);
    let mx_root = matrix
        .send(&plain_to("!w5five:local", "w5 root"))
        .expect("the root delivers");
    assert_eq!(
        mx_root,
        MessageRef {
            platform: MATRIX.into(),
            chat: "!w5five:local".into(),
            message_id: "$w5five01:local".into()
        }
    );
    let mut mx_reply = plain_to("!w5five:local", "w5 reply");
    mx_reply.reply.reply_to = Some(mx_root.clone());
    let mx_ref = matrix.send(&mx_reply).expect("the reply delivers");
    assert_eq!(mx_ref.message_id, "$w5five02:local");
    let mx_requests = mx_log.lock().expect("log lock").clone();
    assert!(
        mx_requests[1]
            .request_line
            .contains("/send/m.room.message/"),
        "expected a real room send, saw {:?}",
        mx_requests[1].request_line
    );
    let mx_body: serde_json::Value = serde_json::from_str(&mx_requests[1].body).expect("real JSON");
    assert!(
        mx_body.get("m.relates_to").is_none(),
        "matrix's send must carry no reply relation"
    );
    assert!(
        !mx_requests[1].body.contains(concat!("m.in_reply", "_to")),
        "matrix's send must carry no threaded fallback relation"
    );
    assert!(
        !mx_requests[1].body.contains("w5five01"),
        "the anchor must be silently dropped from matrix's wire body"
    );
    assert_eq!(mx_hits.load(Ordering::SeqCst), 2);

    // THE CONTRACT FINDING: no fetch/quote-resolution member exists — the
    // resolution above is anchor transport, never a content fetch. Pinned
    // by source so the day one lands the row is consciously revisited.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for absent in [
        concat!("fn fet", "ch_"),
        concat!("fn get_me", "ssage"),
        concat!("fn reso", "lve"),
        concat!("fn qu", "ote"),
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the contract grew a quote-resolution member ({absent:?}) — re-pin the \
             task-531 decision row"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 532 — attachment scan hook points: pinned boundaries, not invoked.
// The boundaries (the trait's media members + the size cap) exist; the scan
// does not exist anywhere in the crate; the transport layer is pinned, not
// invoked: telegram's attachment send rides the real multipart path while
// slack/discord/matrix reject attachment sends BEFORE the wire, downloads
// pass through byte-faithfully with only the real wire calls logged, and a
// sentinel fails the day the transport grows a scan call site.
// ---------------------------------------------------------------------------

#[test]
fn task532_attachment_scan_hook_points_pinned_boundaries_not_invoked() {
    // (1) THE BOUNDARIES EXIST: the trait's media members and their types
    // are the pinned hook points; the crate's one content-adjacent gate is
    // the size cap.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for boundary in [
        "fn upload_media",
        "fn download_media",
        "pub struct MediaUpload",
        "pub struct MediaRef",
        "pub struct MediaId",
    ] {
        assert!(
            adapter_src.contains(boundary),
            "the pinned media boundary moved: adapter.rs is missing {boundary:?}"
        );
    }

    // (2) THE SCAN DOES NOT EXIST: zero scan-hook call sites in the crate's
    // non-test messaging sources. Needles are assembled so this file's own
    // scanner vocabulary can never match.
    for file in [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/slack.rs",
        "src/discord.rs",
        "src/matrix.rs",
        "src/security.rs",
        "src/metrics.rs",
    ] {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        for needle in [
            concat!("vi", "rus"),
            concat!("malwa", "re"),
            concat!("antivi", "rus"),
            concat!("scan_ho", "ok"),
            concat!("attachment_s", "can"),
            concat!("scan_medi", "a"),
            concat!("content_s", "can"),
        ] {
            assert!(
                !code.contains(needle),
                "SENTINEL (task 532): {file} now contains {needle:?} — a content-scan \
                 call site moved into the messaging layer; the boundary decision says a \
                 scan attaches AT the media boundaries, so re-pin this file and the \
                 task-532 decision row"
            );
        }
    }

    // (3) THE TRANSPORT NEVER INSPECTS ATTACHMENT BYTES: telegram's
    // attachment send rides the REAL multipart path (one sendDocument wire
    // call, the bytes on it verbatim); slack / discord / matrix reject an
    // attachment-carrying send BEFORE the wire.
    let attachment = MediaUpload {
        kind: MediaKind::Document,
        data: vec![1, 2, 3],
        filename: "w5-attachment.bin".into(),
    };
    let mut with_media = plain_to("-53200", "attachment probe");
    with_media.media = vec![attachment.clone()];

    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![(200, OK_532_TG_DOC.into())]);
    let telegram = TelegramAdapter::with_base_url(synth_telegram_token(), tg_url);
    let sent = telegram
        .send(&with_media)
        .expect("the real multipart path delivers");
    assert_eq!(
        sent,
        MessageRef {
            platform: TELEGRAM.into(),
            chat: "-53200".into(),
            message_id: "53201".into()
        }
    );
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        1,
        "exactly one wire call: the multipart send — no scan-shaped call beside it"
    );
    let tg_requests = tg_log.lock().expect("log lock").clone();
    assert!(
        tg_requests[0].request_line.contains("sendDocument"),
        "the document attachment rides sendDocument: {}",
        tg_requests[0].request_line
    );
    assert!(
        tg_requests[0].body.contains("w5-attachment.bin"),
        "the attachment rides the wire untouched (its filename verbatim in the part)"
    );
    assert!(
        tg_requests[0].body.contains("attachment probe"),
        "the caption rides the multipart body verbatim"
    );

    let (sl_url, sl_hits, _sl_log) = scripted_loopback(vec![]);
    let slack = SlackAdapter::with_base_url(synth_slack_token(), sl_url);
    let err = slack.send(&with_media).unwrap_err();
    assert_eq!(classify(&err), "invalid_input", "slack: {err:?}");
    assert_eq!(sl_hits.load(Ordering::SeqCst), 0);

    let (dc_url, dc_hits, _dc_log) = scripted_loopback(vec![]);
    let discord = DiscordAdapter::with_base_url(synth_discord_token(), dc_url);
    let err = discord.send(&with_media).unwrap_err();
    assert_eq!(classify(&err), "invalid_input", "discord: {err:?}");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 0);

    let (mx_url, mx_hits, _mx_log) = scripted_loopback(vec![]);
    let matrix = MatrixAdapter::new(mx_url);
    let err = matrix.send(&with_media).unwrap_err();
    assert_eq!(classify(&err), "invalid_input", "matrix: {err:?}");
    assert_eq!(mx_hits.load(Ordering::SeqCst), 0);

    // (4) THE DOWNLOAD BOUNDARY PASSES THROUGH, UNTOUCHED: the real
    // getFile + file-fetch pair, exactly two wire calls, the planted bytes
    // returned verbatim — the scan is pinned, not invoked, on the way in.
    let (url, hits, log) = scripted_loopback(vec![
        (200, TG_GET_FILE_OK.into()),
        (200, DOWNLOAD_BYTES.into()),
    ]);
    let telegram = TelegramAdapter::with_base_url(synth_telegram_token(), url);
    let bytes = telegram
        .download_media(&MediaId("w5-attachment-file-id".into()))
        .expect("the real download path returns the bytes");
    assert_eq!(
        bytes,
        DOWNLOAD_BYTES.as_bytes().to_vec(),
        "the bytes must pass through byte-faithfully — the transport does not inspect"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "exactly the two real wire calls (getFile + file fetch) — no third, \
         scan-shaped call exists to intercept them"
    );
    let requests = log.lock().expect("log lock").clone();
    assert!(requests[0].request_line.contains("getFile"));
    assert!(requests[1].request_line.contains("/file/bot"));
    assert_eq!(
        requests.len(),
        2,
        "pinned, not invoked: no interception call"
    );

    // (5) The upload boundary: telegram REFUSES standalone uploads with a
    // typed InvalidInput that names the real path (attach media to send) —
    // zero wire calls, nothing egresses there either.
    let (url2, hits2, _log2) = scripted_loopback(vec![]);
    let telegram2 = TelegramAdapter::with_base_url(synth_telegram_token(), url2);
    let err = telegram2.upload_media(&attachment).unwrap_err();
    assert_eq!(classify(&err), "invalid_input", "telegram: {err:?}");
    assert!(
        err.to_string().contains("no standalone media upload"),
        "the refusal names the blocker and the real path: {err:?}"
    );
    assert_eq!(
        hits2.load(Ordering::SeqCst),
        0,
        "the refusal is pre-flight: no standalone upload endpoint is dialed"
    );

    // (6) The one content-adjacent gate that EXISTS: the size cap, live.
    assert!(check_message_size(8, "outbound").is_ok());
    let err = check_message_size(
        hermes_platforms::security::MAX_OUTBOUND_MESSAGE_BYTES + 1,
        "outbound",
    )
    .unwrap_err();
    assert!(matches!(err, PlatformError::InvalidInput(msg) if msg.contains("too large")));
}

// ---------------------------------------------------------------------------
// Task 533 — scheduled sends are caller-side; the crate owns none. Send is
// immediate and synchronous (pinned over the wire and over the unroutable
// port); no scheduling surface exists in the messaging sources; the
// caller-side due-time queue is the seam demo over the REAL adapter; the
// workspace's real schedule (hermes-cron) is source-pinned with no
// dependency edge.
// ---------------------------------------------------------------------------

#[test]
fn task533_scheduled_sends_are_caller_side_the_crate_owns_none() {
    // (1) THE CRATE OWNS NONE: zero scheduling surface in the messaging
    // sources. Needles assembled so this file never carries one joined.
    for file in [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/slack.rs",
        "src/discord.rs",
        "src/matrix.rs",
        "src/security.rs",
        "src/metrics.rs",
    ] {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        for needle in [
            concat!("schedu", "le"),
            concat!("send_a", "t"),
            concat!("send_qu", "eue"),
            concat!("deferred_s", "end"),
            concat!("outbox", "_"),
        ] {
            assert!(
                !code.contains(needle),
                "SENTINEL (task 533): {file} now contains {needle:?} — a scheduled-send \
                 surface landed in the messaging layer; re-pin the task-533 decision row \
                 and the caller-side demo"
            );
        }
    }

    // (2) SEND IS IMMEDIATE AND SYNCHRONOUS: the outcome is observable at
    // the call site — success against the scripted listener...
    let (url, hits, log) = scripted_loopback(vec![(200, OK_531_TG_ROOT.into())]);
    let telegram = TelegramAdapter::with_base_url(synth_telegram_token(), url);
    let sent = telegram
        .send(&plain_to("-53100", "immediate probe"))
        .expect("the immediate send delivers");
    assert_eq!(sent.message_id, "53101");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the request is already on the wire when send() returns"
    );
    assert_eq!(log.lock().expect("log lock").len(), 1);
    // ...and a local, typed failure against the unroutable port — no queue
    // swallowed the outcome, no retry deferred it.
    let unroutable = TelegramAdapter::with_base_url(synth_telegram_token(), UNROUTABLE);
    let err = unroutable
        .send(&plain_to("-53100", "immediate failure probe"))
        .unwrap_err();
    assert_eq!(
        classify(&err),
        "transport",
        "the failure is synchronous: {err:?}"
    );

    // (3) THE CALLER-SIDE SEAM DEMO: a due-time queue over the REAL
    // adapter. One item is due now, one is parked an hour out; only the due
    // item is released and only it touches the wire; the parked one is
    // released (and sent) when the caller's clock passes its due time.
    let (url2, hits2, log2) = scripted_loopback(vec![
        (200, OK_531_TG_ROOT.into()),
        (200, OK_531_TG_REPLY.into()),
    ]);
    let telegram2 = TelegramAdapter::with_base_url(synth_telegram_token(), url2);
    let now: u64 = 1_700_053_300;
    let mut scheduled = vec![
        ScheduledSend {
            due_at_secs: now - 1,
            msg: plain_to("-53100", "due probe"),
        },
        ScheduledSend {
            due_at_secs: now + 3_600,
            msg: plain_to("-53100", "parked probe"),
        },
    ];
    let due = release_due(&mut scheduled, now);
    assert_eq!(due.len(), 1, "only the due item releases");
    assert_eq!(scheduled.len(), 1, "the future item stays parked");
    let sent_due = telegram2.send(&due[0]).expect("the released item delivers");
    assert_eq!(sent_due.message_id, "53101");
    assert_eq!(hits2.load(Ordering::SeqCst), 1);
    assert!(log2.lock().expect("log lock")[0]
        .request_line
        .contains("sendMessage"));
    // The parked item never went out early.
    assert!(
        !log2.lock().expect("log lock")[0]
            .body
            .contains("parked probe"),
        "the parked message must stay parked"
    );
    // One hour later the parked item is due; release, send, count.
    let due = release_due(&mut scheduled, now + 3_600);
    assert_eq!(due.len(), 1);
    assert!(scheduled.is_empty());
    let sent_parked = telegram2
        .send(&due[0])
        .expect("the parked item delivers once due");
    assert_eq!(sent_parked.message_id, "53102");
    assert_eq!(hits2.load(Ordering::SeqCst), 2);
    assert!(
        log2.lock().expect("log lock")[1]
            .body
            .contains("parked probe"),
        "the parked message rode the wire only after its due time"
    );

    // (4) THE ANALOG: the workspace's REAL schedule machinery is the
    // hermes-cron crate — source-pinned through the fs channel, because no
    // dependency edge exists to drive it live from this crate.
    let cron_src = fs::read_to_string(
        workspace_crate_dir("hermes-cron")
            .join("src")
            .join("cron_expr.rs"),
    )
    .expect("the hermes-cron schedule (fs channel)");
    for marker in [
        "pub struct CronExpr",
        "pub fn parse_cron_expr",
        "pub fn next_after",
        "pub fn next_in_zone",
        "pub fn validate",
    ] {
        assert!(
            cron_src.contains(marker),
            "the task-533 analog moved: hermes-cron's cron_expr.rs is missing {marker:?}"
        );
    }
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        !toml.contains(concat!("hermes", "-cron")) && !toml.contains(concat!("hermes", "-batch")),
        "a scheduler dependency appeared — the analog can now be driven live; re-pin \
         the task-533 row and decide whether the caller-side demo stays"
    );
}

// ---------------------------------------------------------------------------
// Task 534 — do-not-disturb windows are caller-side; the real windows are
// pinned. No quiet-hours surface exists; the windows the crate really knows
// are the wire's rate-limit window and the webhook replay window; the
// caller-side gate withholds in-window sends with the clock injected.
// ---------------------------------------------------------------------------

#[test]
fn task534_do_not_disturb_windows_are_caller_side_real_windows_pinned() {
    // (1) THE CRATE OWNS NONE: zero quiet-hours surface in the messaging
    // sources.
    for file in [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/slack.rs",
        "src/discord.rs",
        "src/matrix.rs",
        "src/security.rs",
        "src/metrics.rs",
    ] {
        let raw = fs::read_to_string(crate_dir().join(file))
            .unwrap_or_else(|e| panic!("audit: {file}: {e}"));
        let code = strip_line_comments(non_test_code(&raw)).to_lowercase();
        for needle in [
            concat!("quiet_ho", "urs"),
            concat!("dist", "urb"),
            concat!("dnd_wi", "ndow"),
            concat!("active_ho", "urs"),
            concat!("off_ho", "urs"),
        ] {
            assert!(
                !code.contains(needle),
                "SENTINEL (task 534): {file} now contains {needle:?} — a quiet-hours \
                 surface landed in the messaging layer; re-pin the task-534 decision row"
            );
        }
    }

    // (2) REAL WINDOW #1 — the wire's rate-limit window: discord's real 429
    // body ceils its fractional retry_after into the typed metadata, where
    // reset_in_secs is the window the wire reported.
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![(429, DC_429_BODY.into())]);
    let discord = DiscordAdapter::with_base_url(synth_discord_token(), dc_url);
    match discord.send(&plain_to("53110", "window probe")) {
        Err(PlatformError::RateLimited {
            retry_after_secs,
            meta,
        }) => {
            assert_eq!(retry_after_secs, 3, "2.5 ceils to 3");
            assert_eq!(
                meta.reset_in_secs,
                Some(3),
                "the REAL window the wire reported, typed onto the metadata"
            );
            assert_eq!(
                meta.backoff,
                Backoff::Fixed { delay_secs: 1 },
                "the adapter's own recommendation stays fixed"
            );
        }
        other => panic!("the 429 must map to typed RateLimited, got {other:?}"),
    }
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1);
    assert!(dc_log.lock().expect("log lock")[0]
        .request_line
        .contains("/messages"));

    // (3) REAL WINDOW #2 — the webhook replay window: the crate's one real
    // time-window gate, boundary-pinned with an injected clock (at
    // tolerance is fresh; one second beyond is stale).
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_053_400);
    let tolerance = Duration::from_secs(300);
    assert!(verify_webhook_timestamp(1_700_053_100, tolerance, now).is_ok());
    assert!(verify_webhook_timestamp(1_700_053_700, tolerance, now).is_ok());
    let err = verify_webhook_timestamp(1_700_053_099, tolerance, now).unwrap_err();
    assert!(matches!(err, PlatformError::InvalidInput(msg) if msg == "stale webhook timestamp"));

    // (4) THE CALLER-SIDE SEAM DEMO: the DND gate over the REAL adapter.
    // Inside the window the message is withheld and nothing touches the
    // wire; outside it delivers. The window wraps midnight and the clock is
    // injected, never read.
    let night = QuietWindow {
        start_secs: 85_800, // 23:50
        end_secs: 600,      // 00:10 — start > end: the window wraps midnight
    };
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_531_TG_ROOT.into()),
        (200, OK_531_TG_REPLY.into()),
    ]);
    let telegram = TelegramAdapter::with_base_url(synth_telegram_token(), url);
    let msg = plain_to("-53100", "dnd probe");

    let decision = deliver_respecting_dnd(&telegram, &msg, &night, 86_100)
        .expect("the gate never errors on its own");
    assert!(decision.is_none(), "23:55 is inside the window: withheld");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "a withheld send must never touch the wire"
    );

    let decision = deliver_respecting_dnd(&telegram, &msg, &night, 300)
        .expect("the gate never errors on its own");
    assert!(
        decision.is_none(),
        "00:05 is inside the wrapped window: withheld"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    let delivered = deliver_respecting_dnd(&telegram, &msg, &night, 85_000)
        .expect("the gate never errors on its own")
        .expect("23:36 is outside the window: delivered");
    assert_eq!(delivered.message_id, "53101");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(
        log.lock().expect("log lock")[0].body.contains("dnd probe"),
        "the out-of-window message rode the real wire"
    );

    // A non-wrapping window: exactly at start is inside, at end is outside.
    let morning = QuietWindow {
        start_secs: 7_200, // 02:00
        end_secs: 7_800,   // 02:10
    };
    assert!(deliver_respecting_dnd(&telegram, &msg, &morning, 7_200)
        .expect("gate")
        .is_none());
    assert!(deliver_respecting_dnd(&telegram, &msg, &morning, 7_800)
        .expect("gate")
        .is_some());
}

// ---------------------------------------------------------------------------
// Task 535 — messaging-5 fixtures replay without network: the committed
// V4-era fixtures AND the wave-5 in-file corpus ride the REAL parse paths
// over the scripted loopback (127.0.0.1 only, exact hit counts).
// ---------------------------------------------------------------------------

#[test]
fn task535_messaging5_fixtures_replay_without_network() {
    // (1) The committed corpus is still exactly the three V4-era files:
    // messaging-5 added NO committed fixture files (correction 4) — its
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
        "the committed fixture set moved — messaging-5's docs say the wave added no \
         committed fixtures; re-pin consciously"
    );

    // (2) The fixtures carry no URL: nothing in them names an endpoint to
    // dial — the replay is parse-only by construction.
    for name in [FIXTURE_TEXT, FIXTURE_PHOTO, FIXTURE_REPLY] {
        let raw = fs::read_to_string(fixtures.join(name))
            .unwrap_or_else(|e| panic!("cannot read committed fixture {name}: {e}"));
        serde_json::from_str::<serde_json::Value>(raw.trim())
            .unwrap_or_else(|e| panic!("{name}: committed fixture must be real JSON: {e}"));
        assert!(
            !raw.contains(concat!("htt", "p://")) && !raw.contains(concat!("htt", "ps://")),
            "{name} carries a URL — the no-network replay claim needs a re-pin"
        );
    }

    // (3) Each committed fixture replays through the REAL parse path over
    // the scripted loopback — one poll each, expected values independent.
    for (name, expected) in [
        (FIXTURE_TEXT, expected_text_replay()),
        (FIXTURE_PHOTO, expected_photo_replay()),
        (FIXTURE_REPLY, expected_reply_replay()),
    ] {
        let raw = fs::read_to_string(fixtures.join(name))
            .unwrap_or_else(|e| panic!("cannot read committed fixture {name}: {e}"));
        let envelope = format!("{{\"ok\":true,\"result\":[{}]}}", raw.trim());
        let (url, hits, log) = scripted_loopback(vec![(200, envelope)]);
        let adapter = TelegramAdapter::with_base_url(synth_telegram_token(), url);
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
            batch,
            vec![expected],
            "{name}: the replay must match the independent expectation"
        );
    }

    // (4) The wave-5 in-file corpus replays through the REAL adapter paths
    // too: the discord quoted-reply pair, the telegram attachment download
    // pair, and the typed rate limit. Every probe loopback; exact counts.
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![
        (200, OK_531_DC_ROOT.into()),
        (200, OK_531_DC_REPLY.into()),
    ]);
    let discord = DiscordAdapter::with_base_url(synth_discord_token(), dc_url);
    let dc_root = discord
        .send(&plain_to("53110", "w5 root"))
        .expect("the corpus root delivers");
    let mut dc_reply = plain_to("53110", "w5 reply");
    dc_reply.reply.reply_to = Some(dc_root.clone());
    discord.send(&dc_reply).expect("the corpus reply delivers");
    let dc_requests = dc_log.lock().expect("log lock").clone();
    assert_eq!(dc_requests.len(), 2);
    assert!(dc_requests[1].body.contains("message_reference"));
    assert_eq!(dc_hits.load(Ordering::SeqCst), 2);

    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![
        (200, TG_GET_FILE_OK.into()),
        (200, DOWNLOAD_BYTES.into()),
    ]);
    let telegram = TelegramAdapter::with_base_url(synth_telegram_token(), tg_url);
    let bytes = telegram
        .download_media(&MediaId("w5-attachment-file-id".into()))
        .expect("the corpus download delivers");
    assert_eq!(bytes, DOWNLOAD_BYTES.as_bytes().to_vec());
    assert_eq!(tg_hits.load(Ordering::SeqCst), 2);
    assert_eq!(tg_log.lock().expect("log lock").len(), 2);

    let (dc429_url, dc429_hits, _dc429_log) = scripted_loopback(vec![(429, DC_429_BODY.into())]);
    let discord2 = DiscordAdapter::with_base_url(synth_discord_token(), dc429_url);
    assert!(matches!(
        discord2.send(&plain_to("53110", "429 replay probe")),
        Err(PlatformError::RateLimited { .. })
    ));
    assert_eq!(dc429_hits.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------------------
// Task 536 — the messaging-5 decision table, published and pinned.
// ---------------------------------------------------------------------------

#[test]
fn task536_messaging5_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave5_messaging.rs");
    let docs = docs_flat(this);

    // Shape: ten rows, ids exactly 531..=540, in order.
    assert_eq!(table.len(), 10, "messaging-5 covers exactly tasks 531-540");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (531..=540).collect();
    assert_eq!(ids, expected, "the table must cover 531-540 in order");

    // The docs carry the section header and the prose block for every row
    // ("Task NNN — <decision>"): the prose and the machine-readable half
    // cannot drift apart silently.
    assert!(
        docs.contains("## THE MESSAGING-5 DECISION TABLE (task 536)"),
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
    // - the four live adapters register and answer their names (the
    //   "one live adapter" wave-4 claim is stale: four are live now), and
    //   the entry-only rows still refuse at a fresh registry;
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            synth_telegram_token(),
            UNROUTABLE,
        )))
        .expect("telegram registers");
    registry
        .register(Box::new(SlackAdapter::with_base_url(
            synth_slack_token(),
            UNROUTABLE,
        )))
        .expect("slack registers");
    registry
        .register(Box::new(DiscordAdapter::with_base_url(
            synth_discord_token(),
            UNROUTABLE,
        )))
        .expect("discord registers");
    registry
        .register(Box::new(MatrixAdapter::new(UNROUTABLE)))
        .expect("matrix registers");
    assert_eq!(registry.len(), 4);
    for name in [TELEGRAM, SLACK, DISCORD, MATRIX] {
        assert_eq!(
            registry.get(name).expect("stored").name(),
            name,
            "{name}: the stored adapter must answer its registration name"
        );
    }
    for name in [
        platforms::slack::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
        platforms::telegram::PLATFORM_NAME,
    ] {
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "{name}: the refusal must name the blocker, got {msg:?}"
            ),
            other => panic!(
                "{name} must stay unregistered by default, got {:?}",
                other.err()
            ),
        }
    }
    assert_eq!(platforms::telegram::PLATFORM_NAME, TELEGRAM);
    //
    // - the 532 row: the media boundaries exist on the contract;
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(
        adapter_src.contains("fn upload_media") && adapter_src.contains("fn download_media"),
        "the 532 row: the pinned media boundaries moved"
    );
    //
    // - the 533 row: the schedule analog exists, the dependency edge does not;
    let cron_src = fs::read_to_string(
        workspace_crate_dir("hermes-cron")
            .join("src")
            .join("cron_expr.rs"),
    )
    .expect("the hermes-cron schedule");
    assert!(
        cron_src.contains("pub struct CronExpr") && cron_src.contains("pub fn next_after"),
        "the 533 row's analog moved — re-pin the decision table"
    );
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        !toml.contains(concat!("hermes", "-cron")) && !toml.contains(concat!("hermes", "-batch")),
        "the 533 row: a scheduler dependency appeared — drive the analog live and re-pin"
    );
    //
    // - the 535 row: the committed fixtures the replay depends on exist.
    let fixtures = crate_dir().join("tests").join("fixtures");
    for name in [FIXTURE_TEXT, FIXTURE_PHOTO, FIXTURE_REPLY] {
        assert!(
            fixtures.join(name).is_file(),
            "{name} must exist for the task-535 replay"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 537 — no platform test touches the live network: the sibling test
// sources carry no live vendor host name in code, no canonical vendor base
// URL anywhere, no dial/udp/spawn needle, and the URL-literal host
// allowlist is re-pinned. Needles are concat-built so this file's own code
// cannot match them (it carries only the split halves).
// ---------------------------------------------------------------------------

#[test]
fn task537_no_platform_test_dials_a_live_vendor_host() {
    // The four canonical vendor API hosts the adapters default to,
    // assembled so this file's own source never carries one complete.
    let tg_host = concat!("api.telegram.or", "g");
    let dc_host = concat!("discord.co", "m");
    let sl_host = concat!("slack.co", "m");
    let sl_hook_prefix = concat!("hooks.slack.co", "m");
    let mx_host = concat!("matrix.or", "g");

    let files = test_rs_files();
    assert!(
        files.len() >= 10,
        "the sibling inventory must be non-trivial, found {}",
        files.len()
    );
    let mut slack_total = 0usize;
    let mut hooked_total = 0usize;
    for path in &files {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));

        // No canonical vendor BASE URL anywhere — not even in comments.
        // The scheme is assembled too: a literal `https://{host}` template
        // would itself read as a URL literal to the host extractor below.
        let scheme = concat!("htt", "ps://");
        for host in [tg_host, dc_host, sl_host, mx_host] {
            let base = format!("{scheme}{host}");
            assert!(
                !raw.contains(&base),
                "{} references the live base URL {base:?} — no test may name a live \
                 vendor endpoint",
                path.display()
            );
        }
        assert!(
            !raw.contains(concat!("ws", "s://")),
            "{} contains a websocket URL — the gateway blocker must stay named, not dialed",
            path.display()
        );

        // No live vendor host name in CODE (comments stripped): the brief's
        // four hosts. Slack's carve-out: its only allowed occurrences sit
        // inside the hooks-slack webhook-needle family (scanner needles,
        // never client targets).
        let code = strip_line_comments(&raw).to_lowercase();
        for host in [tg_host, dc_host, mx_host] {
            assert!(
                !code.contains(host),
                "no-live-network audit (task 537): {} carries the live host {host:?} in \
                 code",
                path.display()
            );
        }
        let n_slack = code.matches(sl_host).count();
        let n_hooked = code.matches(sl_hook_prefix).count();
        assert_eq!(
            n_slack,
            n_hooked,
            "{}: every occurrence of the slack host in code must sit inside the hooks-slack \
             webhook-needle family (found {n_slack} vs {n_hooked})",
            path.display()
        );
        slack_total += n_slack;
        hooked_total += n_hooked;

        // No direct dial, no UDP, no process spawn anywhere in the tree.
        for needle in [
            concat!("tcpstr", "eam::connect"),
            concat!("udp", "socket"),
            concat!("comm", "and::new"),
        ] {
            assert!(
                !code.contains(needle),
                "no-live-network audit (task 537): {} contains {needle:?}",
                path.display()
            );
        }
    }
    assert!(
        slack_total >= 1 && slack_total == hooked_total,
        "the webhook-needle family must still exist (and stay fully hooked) for this \
         audit to be non-vacuous"
    );

    // The URL-literal host allowlist, re-pinned (wave4 task-487's
    // inventory, current counts): every URL literal in the test tree is
    // loopback except the three pinned documentation strings.
    let mut hosts: Vec<String> = Vec::new();
    for path in &files {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        hosts.extend(url_hosts(&strip_line_comments(&raw)));
    }
    assert!(
        !hosts.is_empty(),
        "the test tree must contain its loopback URLs"
    );
    assert!(
        hosts.iter().all(|h| {
            h == "127.0.0.1"
                || h == "github.com"
                || h == "raft.build"
                || h == "host"
                || h == "{LOOPBACK_HOST}"
                || h == "{loopback_host}"
                || h == "{addr}"
                // Ground (CI run 48222498932): Block Kit parity fixtures use
                // example.com only as inline renderer input; no client target.
                || h == "example.com"
        }),
        "unexpected non-loopback URL host in the test tree: {hosts:?}"
    );
    assert_eq!(
        hosts.iter().filter(|h| *h == "github.com").count(),
        1,
        "the buzz install hint (parity string, never a client target)"
    );
    assert_eq!(
        hosts.iter().filter(|h| *h == "raft.build").count(),
        1,
        "the raft install hint (parity string, never a client target)"
    );
    assert_eq!(
        hosts.iter().filter(|h| *h == "host").count(),
        2,
        "the rollup stripper's synthetic sample"
    );
    assert!(
        hosts.iter().filter(|h| *h == "{addr}").count() >= 1,
        "the scripted listeners' loopback addr templates stay pinned — \
         each {{addr}} is the local 127.0.0.1 listener's socket addr, never a vendor host"
    );
    assert!(
        hosts.iter().filter(|h| *h == "127.0.0.1").count() >= 20,
        "the scripted listeners and the unroutable probe must still be loopback"
    );

    // Self-discipline proof: this file carries only the SPLIT halves — no
    // complete vendor host literal anywhere in its own source.
    let this = include_str!("wave5_messaging.rs");
    for host in [tg_host, dc_host, sl_host, mx_host, sl_hook_prefix] {
        assert!(
            !this.contains(host),
            "this file must carry only split-literal host needles, never a joined one"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 538 — a no-test-double audit for messaging-5 code: the seven
// messaging sources, comments skipped, split at #[cfg(test)] (tests may
// unwrap; production paths must not panic). Needles are concat-built.
// ---------------------------------------------------------------------------

#[test]
fn task538_no_test_double_audit_for_messaging5_code() {
    let files = [
        "src/adapter.rs",
        "src/telegram.rs",
        "src/slack.rs",
        "src/discord.rs",
        "src/matrix.rs",
        "src/security.rs",
        "src/metrics.rs",
    ];
    // The rollup's task-344 set, the wave2 task-388 panic-family set and
    // the wave3 task-428 placeholder-marker set, assembled so this file's own source
    // never contains a needle. ("skip" is audited separately below: serde's
    // attribute name carries it.)
    let skip_needle = concat!("s", "kip");
    let needles: &[&str] = &[
        concat!("mo", "ck"),
        concat!("fa", "ke"),
        concat!("stu", "b"),
        concat!("to", "do"),
        concat!("fix", "me"),
        concat!("unimp", "lemented"),
        concat!("ha", "ck"),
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
                "no-test-double audit (task 538): {file} contains {needle:?} in \
                 non-comment, non-test code"
            );
        }
        if file != "src/matrix.rs" {
            assert!(
                !code.contains(skip_needle),
                "no-test-double audit (task 538): {file} contains {skip_needle:?} in \
                 non-comment, non-test code"
            );
        }
    }

    // The one pinned carve-out: matrix.rs's only skip-family occurrences
    // are serde's skip_serializing_if attribute, not deferred work.
    let matrix_raw = fs::read_to_string(crate_dir().join("src").join("matrix.rs"))
        .expect("matrix.rs is part of the audited tree");
    let matrix_code = strip_line_comments(non_test_code(&matrix_raw)).to_lowercase();
    let serde_attr = concat!("skip_serial", "izing_if");
    assert_eq!(
        matrix_code.matches(skip_needle).count(),
        matrix_code.matches(serde_attr).count(),
        "matrix.rs grew a skip occurrence that is not serde's attribute — audit it"
    );

    // The stripper and the split are load-bearing — proven on samples
    // before they audit real files.
    let kept = strip_line_comments("let x = 1; // planted placeholder note");
    assert!(
        kept.contains("let x = 1;"),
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

    // No double framework exists to import: the dev-dependencies section is
    // empty.
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev_start = toml
        .find("[dev-dependencies]")
        .expect("a dev-dependencies section must exist");
    let dev_section = &toml[dev_start..];
    assert!(
        !dev_section.contains('='),
        "a dev-dependency appeared — audit it before re-pinning this row"
    );
}

// ---------------------------------------------------------------------------
// Task 539 — a secret scan for the messaging-5 fixtures: the committed
// fixtures, this file's in-file corpus and this file itself, with the
// scanner proven non-vacuous. Runtime-assembled positive controls, so no
// live-shaped literal exists in this file's source.
// ---------------------------------------------------------------------------

#[test]
fn task539_secret_scan_for_messaging5_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously.
    let planted_bot = format!("{}:{}", "1234567890", "a".repeat(35)); // secret-scan: allow (planted synthetic)
    assert!(
        contains_bot_token_shape(&planted_bot),
        "positive control: a bot-token-shaped value must be flagged"
    );
    assert!(
        contains_long_hex_run(&"d".repeat(40), 32), // secret-scan: allow (planted synthetic)
        "positive control: a long hex run must be flagged"
    );
    let planted_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&planted_key).is_empty(),
        "positive control: a credential-shaped key must be flagged"
    );
    let planted_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&planted_slack).is_empty(),
        "positive control: a Slack-family token must be flagged"
    );
    let planted_gh = format!("{}{}", concat!("gh", "p_"), "0123456789abcdef"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&planted_gh).is_empty(),
        "positive control: a GitHub-shaped token must be flagged"
    );
    let planted_aws = format!("{}{}", concat!("A", "KIA"), "3EXAMPLE7EXAMPLE"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&planted_aws).is_empty(),
        "positive control: an AWS-shaped key id must be flagged"
    );
    let planted_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&planted_header).is_empty(),
        "positive control: a header credential must be flagged"
    );

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("prose like 12:34 and update 1700053101 at 10:30 stays clean").is_empty(),
        "prose must not match the scanner"
    );
    assert!(
        !contains_bot_token_shape("12:34"),
        "short numeric runs must not match the bot-token shape"
    );
    let marked = format!("{planted_bot} planted synthetic");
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
        files.len() == 3,
        "the committed fixture set must still be the three V4-era files"
    );
    for path in &files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|e| panic!("secret scan: {} must be real JSON: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 539): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) The wave-5 in-file corpus: every scripted body is credential-free.
    for body in [
        OK_531_TG_ROOT,
        OK_531_TG_REPLY,
        OK_531_DC_ROOT,
        OK_531_DC_REPLY,
        OK_531_SL_ROOT,
        OK_531_SL_REPLY,
        OK_531_MX_ROOT,
        OK_531_MX_REPLY,
        TG_GET_FILE_OK,
        DOWNLOAD_BYTES,
        DC_429_BODY,
    ] {
        let hits = scan_text(body);
        assert!(
            hits.is_empty(),
            "secret scan (task 539): the wave-5 in-file corpus must be credential-free, \
             got {hits:?}"
        );
    }

    // (5) This file itself: no unmarked credential-shaped literal anywhere,
    // and no environment reads (task 347 pins the cross-file env-read
    // count).
    let this = include_str!("wave5_messaging.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed an unmarked credential-shaped literal (task 539)"
    );
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count"
    );
}

// ---------------------------------------------------------------------------
// Task 540 — messaging-5 limits + residual risks (documented in this file's
// module docs; the test keeps the claims from rotting).
// ---------------------------------------------------------------------------

#[test]
fn task540_messaging5_limits_and_residual_risks_hold() {
    let this = include_str!("wave5_messaging.rs");
    let docs = docs_flat(this);

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 540)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 540)"),
        "docs must carry the residual-risks section"
    );

    // Every documented claim is anchored (the docs cannot silently rot).
    for anchor in [
        "Four live adapters, one scripted listener",
        "caller-side",
        "pinned, not invoked",
        "no committed fixture files",
        "No environment reads",
        "snapshot of today's tree",
        "byte-faithfully",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    for anchor in [
        "silently drops a typed `reply_to` anchor on send",
        "silently drops the reply anchor on send",
        "rides the anchor's channel id verbatim",
        "no content inspection",
        "no persistence",
        "bypassing the window",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The named blockers still name themselves (all offline calls —
    // nothing dials).
    let discord = DiscordAdapter::with_base_url(synth_discord_token(), UNROUTABLE);
    let err = discord
        .receive(Duration::from_secs(0))
        .expect_err("discord receive stays blocked");
    assert!(
        matches!(&err, PlatformError::Transport(msg) if msg.contains("gateway websocket")),
        "the documented gateway blocker moved: {err:?}"
    );
    let err = discord
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![1, 2, 3],
            filename: "w5.bin".into(),
        })
        .expect_err("discord upload stays blocked");
    assert!(
        matches!(&err, PlatformError::Transport(msg) if msg.contains("not wired")),
        "the documented upload blocker moved: {err:?}"
    );
    let slack = SlackAdapter::with_base_url(synth_slack_token(), UNROUTABLE);
    let err = slack
        .receive(Duration::from_secs(0))
        .expect_err("slack receive stays blocked");
    assert!(
        matches!(&err, PlatformError::Transport(msg) if msg.contains("webhook endpoint")),
        "the documented webhook blocker moved: {err:?}"
    );
    let err = slack
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![1, 2, 3],
            filename: "w5.bin".into(),
        })
        .expect_err("slack upload stays blocked");
    assert!(
        matches!(&err, PlatformError::Transport(msg) if msg.contains("not wired")),
        "the documented upload blocker moved: {err:?}"
    );
    //
    // (2) The bounded schedule still caps (the documented limit behind the
    // caller-side retry/window patterns).
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    assert_eq!(
        policy.delay_for(100),
        Duration::from_secs(60),
        "the schedule still caps at 60s"
    );
    //
    // (3) The size caps still hold at 1 MiB.
    assert_eq!(
        hermes_platforms::security::MAX_INBOUND_MESSAGE_BYTES,
        1_048_576
    );
    assert_eq!(
        hermes_platforms::security::MAX_OUTBOUND_MESSAGE_BYTES,
        1_048_576
    );
}
