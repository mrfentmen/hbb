//! Multiplatform hardening 1 — `hermes-platforms` (vibe.md V58, tasks
//! 581–590), as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave5_platforms.rs` (V52, tasks 521–530),
//! `tests/wave4_platforms.rs` (V47, tasks 471–480) and
//! `crates/hermes-batch/tests/wave6_batch.rs` (V55, tasks 551–560); same
//! house rules: the code under test is never replaced by a test double —
//! the only doubles in this file are the scripted loopback listeners,
//! defined here, while the router, the cross-platform forwarder and the
//! per-platform caps are CALLER-SIDE helpers over the real registry and the
//! real typed errors (the contract has no router, forward, or cap member) —
//! and a capability that does not exist is pinned as an asserted-absent
//! audit or a documented drop, never invented green. No packet leaves the
//! machine: every wire probe runs against a 127.0.0.1-only scripted
//! listener or the unroutable loopback port. Every scan needle is assembled
//! with `concat!` of two or more fragments so cross-file audits and the
//! xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter` (exactly seven members: name /
//!   send / edit / delete / receive / upload_media / download_media; NO
//!   router, forward or cap member), the five `PlatformError` variants
//!   (`RateLimited { retry_after_secs, meta: RateLimitMeta }` with the
//!   `Backoff` families), `AdapterRegistry` (name-keyed, keys derived from
//!   `adapter.name()`; duplicates rejected as `InvalidInput`; unknown names
//!   `NotFound("adapter: <name>")`), `Credentials` + `load_credentials`
//!   (empty config yields `None`), and `scrub_secret` — the V23 redaction
//!   layer, `pub(crate)`, wired into every adapter's Transport path.
//! - `src/telegram.rs` — blocking Bot-API client, `with_base_url` seam;
//!   the token rides the URL path (`/bot<token>/<method>`), so Transport
//!   errors embed it and the scrub layer redacts it; 429 maps
//!   `parameters.retry_after` onto `RateLimited` with a `Fixed` backoff.
//! - `src/discord.rs` — REST v10 client; `send` →
//!   `POST /channels/{id}/messages`; 429 maps the body's `retry_after`
//!   (ceil) onto `RateLimited` with `reset_in_secs`.
//! - `src/matrix.rs` — Client-Server r0 client; `send` rides
//!   `PUT /rooms/{id}/send/m.room.message/{txn}`; outbound calls carry no
//!   Authorization header (the wave-five documented defect, still present).
//! - `src/slack.rs` — Web API client; `send` → `chat.postMessage`,
//!   `edit` → `chat.update`; auth rides the Bearer header, never the URL.
//! - `src/platforms/*.rs` — 22 entry-only parity rows (`PLATFORM_NAME` +
//!   `register`); four of those names (telegram, discord, matrix, slack)
//!   also have real adapter bodies at the crate root.
//! - `Cargo.toml` — deps serde, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (the fs channel is the only cross-crate
//!   access).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests — a test that cannot compile is not written)
//!
//! 1. Task 581's "two adapters behind one router": the contract has NO
//!    router/dispatch member (exactly seven members). The router is
//!    caller-side BY CONSTRUCTION: this file's `Router` wraps the REAL
//!    `AdapterRegistry` and dispatches by name; each adapter runs against
//!    its OWN scripted loopback server.
//! 2. Task 582's "cross-platform message forwarding redacted": no
//!    forwarding primitive and no content scrubber exist. Forwarding is
//!    caller-side (receive on the source adapter, send on the target
//!    adapter). The redaction the crate actually performs is the V23
//!    error-path scrub — `adapter::scrub_secret`, wired into every
//!    adapter's Transport path — so this wave pins BOTH halves: the
//!    forwarded payload crosses verbatim and carries no credential-shaped
//!    value, and the arc's failing leg surfaces a Transport message that
//!    shows the redaction marker, never the token.
//! 3. Task 583's "per-platform caps": the contract carries rate-limit
//!    METADATA only (`RateLimited` + `RateLimitMeta`); no limiter exists.
//!    The caps are caller-side: this file's `PlatformCaps` — a per-platform
//!    token bucket plus a lockout fed by the REAL 429 bodies (telegram's
//!    `parameters.retry_after`, discord's body `retry_after`) — driven by a
//!    caller-held clock so the test never sleeps.
//! 4. Task 584's "platform outage isolates one adapter": no circuit breaker
//!    exists. Isolation is the registry's name-keyed dispatch plus typed
//!    errors: the outage adapter (unroutable loopback) fails `Transport`
//!    repeatedly without poisoning the registry, while the healthy adapter
//!    on its own loopback keeps delivering throughout.
//! 5. Task 585's "multiplatform-1 fixtures": this wave COMMITS the
//!    recorded cross-platform arc — one JSON document under
//!    `tests/fixtures/wave6_multiplatform/` (the batch-6 fixture
//!    precedent). The flat fixture set stays exactly the three V4-era
//!    telegram updates (task 475's count pin lists the flat dir only, so a
//!    subdirectory does not move it). The arc replays through the REAL
//!    adapters' wire paths over the loopback.
//! 6. This file reads NOTHING from the environment (rollup task 347 pins
//!    the cross-file env-read count), so its loopback probes carry no
//!    proxy guard: a proxied environment fails the probes LOUDLY at the
//!    hit-count assertions, the honest failure mode.
//! 7. Matrix outbound calls carry no Authorization header (the wave-five
//!    residual risk, still present); the task-584 outage leg needs no login
//!    and the healthy slack leg is loopback-fed, so no pin rides that
//!    defect.
//!
//! ## THE MULTIPLATFORM-1 DECISION TABLE (task 586)
//!
//! Published here and pinned row-by-row by
//! `task586_multiplatform1_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 581 | two adapters behind one router | caller-side router over the real name-keyed AdapterRegistry: two REAL adapters (telegram, slack), each on its OWN scripted 127.0.0.1 listener, dispatched by name, per-platform wire shapes and receipts pinned, unknown names refuse NotFound, no cross-talk between the two servers |
//! | 582 | cross-platform message forwarding, redacted | forwarding is caller-side (receive on the source, send on the target — no forward member exists); the forwarded payload reaches the target verbatim and carries no credential-shaped value; the arc's failing leg exercises the REAL V23 scrub: the Transport message shows the redaction marker, never the token |
//! | 583 | per-platform caps enforced independently | the contract carries RateLimited metadata only; the caps are caller-side: a per-platform token bucket plus a lockout fed by the REAL 429 bodies (telegram parameters.retry_after, discord retry_after); one platform's exhaustion or lockout never touches the other's budget, both ways |
//! | 584 | platform outage isolates one adapter | no circuit breaker exists; isolation is the registry's name-keyed dispatch plus typed errors: the outage adapter (unroutable loopback) fails Transport repeatedly without poisoning the registry, while the healthy adapter on its own loopback keeps delivering throughout |
//! | 585 | multiplatform-1 fixtures replay without network | the multiplatform-1 fixture is the recorded five-step cross-platform arc (one committed JSON document under tests/fixtures/wave6_multiplatform/, the batch-6 precedent); the flat three-file set is untouched (task 475 counts only the flat dir); the arc replays through the real adapters' wire paths over the loopback; zero packets leave the machine |
//! | 586 | snapshot the multiplatform-1 decision table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams |
//! | 587 | no adapter claims support without a real caller | the contract declares exactly seven members (no router or forward member), exactly the four real adapters plus the cfg(test) audit double implement it, the 18 entry-only platforms refuse at the registry, an empty config yields credentials for none, and the only router in the tree is this file's caller-side one |
//! | 588 | no-replacement audit for multiplatform-1 code | every crate source (comments stripped, test-gated code excluded) is free of deferred-work and scripted-replacement markers; the stripper and the cfg(test) split are proven load-bearing; the landed security and metrics surfaces stay wired |
//! | 589 | secret scan for multiplatform-1 fixtures | the crate's fixtures (the flat set and the multiplatform-1 arc), this file's recorded wire bodies and the file itself are credential-free; the scanner is proven with runtime-assembled positive controls and marker-spared negative controls; no environment reads |
//! | 590 | limits and residual risks documented | documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test |
//!
//! ## ABSENT-BUT-PINNED (why no ignored gap test this wave)
//!
//! Unlike wave 4 (task 473), nothing here needed an ignored gap: every
//! absent capability (a router member, a forwarding primitive, a content
//! scrubber, a limiter, a circuit breaker) is observable as a typed
//! refusal, a caller-side helper over real errors, or a source-audit
//! absence, so all of this file's pins RUN. The day any absent surface
//! lands, its pin fails loudly and the row must be revisited.
//!
//! ## Limits (task 590)
//!
//! - The router is caller-side: a name-keyed dispatch over the real
//!   `AdapterRegistry`; the contract gained no member; the registry holds
//!   only adapters that were really registered.
//! - Forwarding is caller-side: receive on the source, one send per
//!   inbound message on the target, sequential, text-only (media is the
//!   adapters' named multipart gap).
//! - The redaction pin covers the error path only: the crate has no
//!   content scrubber, so a secret typed INTO a message text is forwarded
//!   verbatim by design; the pinned guarantee is that no credential the
//!   CRATE holds (the adapters' tokens) rides the forwarded payload or an
//!   error message.
//! - The caps are caller-side: a per-platform token bucket plus a lockout
//!   fed by the real 429 metadata; the clock is the caller's (virtual
//!   seconds — the test never sleeps); no src-side limiter exists.
//! - Outage isolation is dispatch-level: the outage adapter is the
//!   unroutable loopback seam (connect refused, locally, immediately); no
//!   circuit breaker, no health tracking, no automatic recovery exists.
//! - The multiplatform-1 fixture is committed (one JSON document, five
//!   steps) and replays through the real wire paths over the loopback; the
//!   flat fixture set is untouched.
//! - No packet leaves the machine; this file reads no environment
//!   variables.
//! - The crate's dev-deps are empty: no test-only crates are reachable,
//!   and cross-crate pins stay fs-channel source audits.
//!
//! ## Residual risks (task 590)
//!
//! - The scripted loopback is in-memory only: it proves the adapters' wire
//!   behavior, not a real platform.
//! - Matrix outbound edit/delete carry no authorization header (a real
//!   homeserver refuses; the loopback answers regardless — the fix is a
//!   source change, out of scope for a test-only wave).
//! - The caps' clock is the caller's: a real deployment needs a monotonic
//!   source; the bucket's window refill is coarse (the whole budget
//!   returns at once).
//! - A budget refusal is local: it never reaches the wire, so a caller
//!   that ignores the local refusal class cannot distinguish "capped
//!   here" from "capped there" without the typed metadata this file's
//!   caps attach.
//! - The outage isolation is proven against connect-refused only: a
//!   hanging peer (long timeouts) is a different failure shape, unpinned.
//! - The forwarded payload is text-only: media forwarding rides the
//!   adapters' named upload blockers and is unpinned here.
//! - The fixture set is a snapshot: the arc's recorded bodies rot the
//!   moment the adapters' wire shapes change; the replay test fails
//!   loudly then.
//! - The decision table is a snapshot: a row rots the moment the named
//!   surface changes; the sentinels in tasks 586–588 catch that.
//!
//! Task map: Task 581 — two real adapters behind one caller-side router,
//! one loopback each, dispatch by name, no cross-talk (one test). Task
//! 582 — the cross-platform forward over real receive/send, the payload
//! credential-free, the failing leg's Transport message scrubbed by the
//! real V23 path (one test). Task 583 — per-platform caps: caller-side
//! buckets, real 429 metadata driving per-platform lockouts, independence
//! both ways (one test). Task 584 — the outage adapter isolated from the
//! healthy one through one registry (one test). Task 585 — the
//! multiplatform-1 fixture arc replays through the real wire paths
//! without network (one test). Task 586 — the decision table, published
//! and pinned (one test). Task 587 — no adapter claims support without a
//! real caller (one test). Task 588 — the no-replacement audit over the
//! crate's sources (one test). Task 589 — the secret scan for the
//! multiplatform-1 fixtures (one test). Task 590 — limits and residual
//! risks, documented and pinned (one test).

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, MessageRef, OutboundMessage, PlatformAdapter,
    PlatformError, RateLimitMeta,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{PlatformRegistration, PluginCtx, RecordingCtx, ReplyRef};
use serde::{Deserialize, Serialize};
use serde_json::json;

// ---------------------------------------------------------------------------
// Shared constants
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally, and
/// the real adapters map that to [`PlatformError::Transport`]. Used wherever
/// an adapter must be CONSTRUCTED (registration never sends) or where an
/// outage must be guaranteed.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-589 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "581000000:SyNtH-w6-test-only"; // secret-scan: allow (planted synthetic)

/// This wave's conversations (one per platform family).
const TG_CHAT: &str = "-58100";
const SL_CHAT: &str = "C58100";
const DC_CHAT: &str = "58130";

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-589 secret scan.
// ---------------------------------------------------------------------------

/// Task 581's receipts: one telegram sendMessage receipt and one slack
/// chat.postMessage receipt.
const TG_SEND_OK_581: &str = r#"{"ok":true,"result":{"message_id":58111,"chat":{"id":-58100,"type":"supergroup"},"date":1700058111,"text":"route me to both platforms"}}"#;
const SL_SEND_OK_581: &str = r#"{"ok":true,"ts":"1700058110.000100","channel":"C58100"}"#;

/// Task 582's arc: the source update (telegram inbound) and the target
/// receipt (slack send).
const FORWARD_UPDATE_582: &str = r#"{"ok":true,"result":[{"update_id":58200,"message":{"message_id":4210,"from":{"id":7,"is_bot":false,"first_name":"Ada"},"chat":{"id":-58100,"type":"supergroup"},"date":1700058200,"text":"relay: deploy finished, board is green"}}]}"#;
const SL_SEND_OK_582: &str = r#"{"ok":true,"ts":"1700058200.000100","channel":"C58100"}"#;

/// Task 583's telegram script: three OK receipts, one 429 carrying the
/// Bot-API `parameters.retry_after`, then two more OK receipts.
const TG_OK_583: &str = r#"{"ok":true,"result":{"message_id":58311,"chat":{"id":-58100,"type":"supergroup"},"date":1700058311,"text":"cap probe"}}"#;
const TG_RATE_LIMITED_583: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests: retry after 30","parameters":{"retry_after":30}}"#;
const TG_OK_LATER_583: &str = r#"{"ok":true,"result":{"message_id":58312,"chat":{"id":-58100,"type":"supergroup"},"date":1700058312,"text":"cap probe"}}"#;

/// Task 583's discord script: two OK receipts, one 429 carrying the body
/// `retry_after`, then one more OK receipt.
const DC_OK_583: &str = r#"{"id":"58331","channel_id":"58130","content":"cap probe"}"#;
const DC_RATE_LIMITED_583: &str = r#"{"message":"You are being rate limited.","retry_after":45}"#;
const DC_OK_LATER_583: &str = r#"{"id":"58332","channel_id":"58130","content":"cap probe"}"#;

/// Task 584's healthy-side receipts (slack keeps delivering throughout the
/// outage leg).
const SL_OK_A_584: &str = r#"{"ok":true,"ts":"1700058410.000100","channel":"C58100"}"#;
const SL_OK_B_584: &str = r#"{"ok":true,"ts":"1700058411.000100","channel":"C58100"}"#;
const SL_OK_C_584: &str = r#"{"ok":true,"ts":"1700058412.000100","channel":"C58100"}"#;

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

/// Cut everything from the first `#[cfg(test)]` gate: only production code
/// is audited (the adapters' test modules hold scripted fixtures).
fn non_test_code(src: &str) -> &str {
    match src.find("#[cfg(test)]") {
        Some(idx) => &src[..idx],
        None => src,
    }
}

/// The code-only view of a source file: test-gated code dropped, then `//`
/// comments stripped.
fn code_only(src: &str) -> String {
    strip_line_comments(non_test_code(src))
}

/// The crate's FLAT fixture files (sorted for determinism): task 475's set,
/// three V4-era telegram updates. Subdirectories are not listed — the
/// multiplatform-1 fixture lives in its own directory and does not move
/// this pin (task 585).
fn flat_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir().join("tests").join("fixtures");
    let mut files = Vec::new();
    let entries = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("fixtures: readable entry").path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// The multiplatform-1 fixture files (sorted for determinism): everything
/// under `tests/fixtures/wave6_multiplatform/`.
fn wave6_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave6_multiplatform");
    let mut files = Vec::new();
    let entries = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("fixtures: readable entry").path();
        if path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    files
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
// The scripted loopback listener (the code under test is the REAL adapter;
// the listener only replays recorded wire bodies). Binds 127.0.0.1:0 —
// host-local, ephemeral, nothing egresses. NO proxy guard: task 347 pins
// the environment-read count across the platform test files, so this file
// reads nothing from the environment; a proxied environment fails the
// probes LOUDLY at the hit-count assertions (the honest failure mode),
// never silently.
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
/// base URL, the connection counter and the request log. Scripts are
/// consumed in order; extra connections get a sentinel 599 so a counting
/// assertion fails loudly instead of silently draining the wrong slot.
fn scripted_loopback(
    script: Vec<(u16, String)>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<RequestRecord>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<(u16, String)>>> = Arc::new(Mutex::new(script.into()));
    let log: Arc<Mutex<Vec<RequestRecord>>> = Arc::new(Mutex::new(Vec::new()));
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
            let (status, body) = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or((
                    599,
                    r#"{"ok":false,"description":"wave6 script exhausted"}"#.to_string(),
                ));
            let record = drain_and_record(&mut stream);
            log_thread.lock().expect("log lock").push(record);
            let head = format!(
                "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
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
/// record the request line + body. Same contract as wave-4's drainer.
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
// Shared helpers — the 22 platform entries (each pair taken from the SAME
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

/// The four names that have real adapter bodies at the crate root.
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

// ---------------------------------------------------------------------------
// Task 581's router and task 582's forwarder (caller-side BY CONSTRUCTION:
// the contract has no router, forward, or cap member — task 587 pins the
// absence).
// ---------------------------------------------------------------------------

/// The caller-side router (task 581): dispatch over the REAL name-keyed
/// `AdapterRegistry`. One router, any number of real adapters; the caller
/// picks the platform name, the registry picks the adapter, the adapter
/// talks to its own host.
struct Router<'a> {
    registry: &'a AdapterRegistry,
}

impl Router<'_> {
    fn send_to(&self, platform: &str, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        self.registry.get(platform)?.send(msg)
    }
}

/// The caller-side cross-platform forwarder (task 582): receive on the
/// source adapter, then send each inbound message's text on the target
/// adapter. Per-item capture: one failed forward stops nothing.
fn forward_all(
    source: &dyn PlatformAdapter,
    target: &dyn PlatformAdapter,
    target_chat: &str,
) -> Vec<(String, Result<MessageRef, PlatformError>)> {
    source
        .receive(Duration::from_secs(0))
        .expect("the source leg receives over its loopback")
        .into_iter()
        .map(|inbound| {
            let out = plain_to(target_chat, &inbound.text);
            (inbound.text, target.send(&out))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Task 583's per-platform caps (caller-side): a token bucket per platform
// name plus a lockout fed by the REAL `PlatformError::RateLimited` metadata.
// The clock is the caller's (virtual seconds), so the test never sleeps.
// ---------------------------------------------------------------------------

struct Bucket {
    tokens: i64,
    window_started: u64,
    locked_until: u64,
}

/// Per-platform rate caps: `budget` sends per `window_secs`, refilled at the
/// window boundary, plus a per-platform lockout that `penalize` sets from a
/// real wire-side `RateLimited` error. Buckets are keyed by platform name:
/// one platform's spend, exhaustion or lockout is invisible to the others.
struct PlatformCaps {
    budget: i64,
    window_secs: u64,
    buckets: HashMap<String, Bucket>,
}

impl PlatformCaps {
    fn new(budget: i64, window_secs: u64) -> Self {
        Self {
            budget,
            window_secs,
            buckets: HashMap::new(),
        }
    }

    /// Consume one send slot for `platform` at virtual time `now`, or refuse
    /// with a typed `RateLimited` naming the remaining wait. A refusal
    /// consumes nothing and touches NO other platform's bucket.
    fn take(&mut self, platform: &str, now: u64) -> Result<(), PlatformError> {
        let (budget, window) = (self.budget, self.window_secs);
        let bucket = self.buckets.entry(platform.to_string()).or_insert(Bucket {
            tokens: budget,
            window_started: now,
            locked_until: 0,
        });
        if now >= bucket.window_started + window {
            bucket.tokens = budget;
            bucket.window_started = now;
        }
        if bucket.locked_until > now {
            return Err(local_rate_limited(bucket.locked_until - now));
        }
        if bucket.tokens <= 0 {
            return Err(local_rate_limited(bucket.window_started + window - now));
        }
        bucket.tokens -= 1;
        Ok(())
    }

    /// Feed a REAL wire-side `RateLimited` back into the platform's own
    /// bucket: lock it until `now + retry_after_secs`. Returns whether the
    /// error was a rate limit (other classes pass through untouched).
    fn penalize(&mut self, platform: &str, err: &PlatformError, now: u64) -> bool {
        if let PlatformError::RateLimited {
            retry_after_secs, ..
        } = err
        {
            if let Some(bucket) = self.buckets.get_mut(platform) {
                bucket.locked_until = now + retry_after_secs;
            }
            true
        } else {
            false
        }
    }

    /// The bucket keys seen so far, sorted (the isolation proof reads this).
    fn platforms(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.buckets.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
}

/// The local refusal's typed shape: same variant as the wire's, metadata
/// naming the remaining wait.
fn local_rate_limited(wait_secs: u64) -> PlatformError {
    PlatformError::RateLimited {
        retry_after_secs: wait_secs,
        meta: RateLimitMeta {
            remaining: Some(0),
            reset_in_secs: Some(wait_secs),
            backoff: Backoff::Fixed {
                delay_secs: wait_secs,
            },
        },
    }
}

// ---------------------------------------------------------------------------
// Task 586 — the multiplatform-1 decision table (machine-readable half)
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

/// The machine-readable half of the docs table (task 586). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 581,
            decision: "two adapters behind one router".into(),
            answer: "caller-side router over the real name-keyed AdapterRegistry: two REAL \
                     adapters (telegram, slack), each on its OWN scripted 127.0.0.1 listener, \
                     dispatched by name, per-platform wire shapes and receipts pinned, unknown \
                     names refuse NotFound, no cross-talk between the two servers"
                .into(),
            pinned_by: vec!["task581_two_real_adapters_route_behind_one_registry".into()],
        },
        DecisionRow {
            task: 582,
            decision: "cross-platform message forwarding, redacted".into(),
            answer: "forwarding is caller-side (receive on the source, send on the target — no \
                     forward member exists); the forwarded payload reaches the target verbatim \
                     and carries no credential-shaped value; the arc's failing leg exercises the \
                     REAL V23 scrub: the Transport message shows the redaction marker, never \
                     the token"
                .into(),
            pinned_by: vec![
                "task582_cross_platform_forward_is_real_and_error_paths_stay_redacted".into(),
            ],
        },
        DecisionRow {
            task: 583,
            decision: "per-platform caps enforced independently".into(),
            answer: "the contract carries RateLimited metadata only; the caps are caller-side: a \
                     per-platform token bucket plus a lockout fed by the REAL 429 bodies \
                     (telegram parameters.retry_after, discord retry_after); one platform's \
                     exhaustion or lockout never touches the other's budget, both ways"
                .into(),
            pinned_by: vec!["task583_per_platform_caps_enforced_independently".into()],
        },
        DecisionRow {
            task: 584,
            decision: "platform outage isolates one adapter".into(),
            answer: "no circuit breaker exists; isolation is the registry's name-keyed dispatch \
                     plus typed errors: the outage adapter (unroutable loopback) fails Transport \
                     repeatedly without poisoning the registry, while the healthy adapter on its \
                     own loopback keeps delivering throughout"
                .into(),
            pinned_by: vec!["task584_outage_isolates_one_adapter_from_the_other".into()],
        },
        DecisionRow {
            task: 585,
            decision: "multiplatform-1 fixtures replay without network".into(),
            answer: "the multiplatform-1 fixture is the recorded five-step cross-platform arc \
                     (one committed JSON document under tests/fixtures/wave6_multiplatform/, \
                     the batch-6 precedent); the flat three-file set is untouched (task 475 \
                     counts only the flat dir); the arc replays through the real adapters' wire \
                     paths over the loopback; zero packets leave the machine"
                .into(),
            pinned_by: vec![
                "task585_multiplatform1_fixtures_replay_through_real_wire_paths_without_network"
                    .into(),
            ],
        },
        DecisionRow {
            task: 586,
            decision: "snapshot the multiplatform-1 decision table".into(),
            answer: "this table: published in the module docs, mirrored in the machine-readable \
                     half, serde-pinned, and re-checked against the real seams"
                .into(),
            pinned_by: vec!["task586_multiplatform1_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 587,
            decision: "no adapter claims support without a real caller".into(),
            answer: "the contract declares exactly seven members (no router or forward member), \
                     exactly the four real adapters plus the cfg(test) audit double implement \
                     it, the 18 entry-only platforms refuse at the registry, an empty config \
                     yields credentials for none, and the only router in the tree is this \
                     file's caller-side one"
                .into(),
            pinned_by: vec!["task587_no_adapter_claims_support_without_a_real_caller".into()],
        },
        DecisionRow {
            task: 588,
            decision: "no-replacement audit for multiplatform-1 code".into(),
            answer: "every crate source (comments stripped, test-gated code excluded) is free of \
                     deferred-work and scripted-replacement markers; the stripper and the \
                     cfg(test) split are proven load-bearing; the landed security and metrics \
                     surfaces stay wired"
                .into(),
            pinned_by: vec!["task588_no_replacement_audit_for_multiplatform_sources".into()],
        },
        DecisionRow {
            task: 589,
            decision: "secret scan for multiplatform-1 fixtures".into(),
            answer: "the crate's fixtures (the flat set and the multiplatform-1 arc), this \
                     file's recorded wire bodies and the file itself are credential-free; the \
                     scanner is proven with runtime-assembled positive controls and \
                     marker-spared negative controls; no environment reads"
                .into(),
            pinned_by: vec!["task589_secret_scan_for_multiplatform1_fixtures".into()],
        },
        DecisionRow {
            task: 590,
            decision: "limits and residual risks documented".into(),
            answer: "documented in this file's header (Limits / Residual risks) and re-checked \
                     against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task590_limits_and_residual_risks_documented_and_pinned".into()],
        },
    ]
}

// ---------------------------------------------------------------------------
// Task 581 — two adapters behind one router.
// ---------------------------------------------------------------------------

/// Task 581: one caller-side router, two REAL adapters, two SEPARATE
/// loopback servers. Dispatch is by name through the real registry; each
/// adapter talks only to its own server with its own wire shape; the
/// unknown name refuses with the registry's typed NotFound; and the
/// contract still has no router member (the static pin at the end).
#[test]
fn task581_two_real_adapters_route_behind_one_registry() {
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![(200, TG_SEND_OK_581.into())]);
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![(200, SL_SEND_OK_581.into())]);
    assert!(
        tg_url.starts_with("http://127.0.0.1:") && sl_url.starts_with("http://127.0.0.1:"),
        "both legs are host-local: {tg_url} / {sl_url}"
    );
    assert!(
        tg_url != sl_url,
        "two loopback SERVERS, not one shared endpoint"
    );

    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            tg_url.as_str(),
        )))
        .expect("telegram registers");
    registry
        .register(Box::new(SlackAdapter::with_base_url(
            SYNTH_TOKEN,
            sl_url.as_str(),
        )))
        .expect("slack registers");
    assert_eq!(registry.len(), 2, "one router, two adapters behind it");
    let router = Router {
        registry: &registry,
    };

    // One payload, both platforms, dispatched by name over the real send.
    let payload = "route me to both platforms";
    let tg_receipt = router
        .send_to("telegram", &plain_to(TG_CHAT, payload))
        .expect("telegram leg delivers");
    let sl_receipt = router
        .send_to("slack", &plain_to(SL_CHAT, payload))
        .expect("slack leg delivers");
    assert_eq!(
        tg_receipt,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT.into(),
            message_id: "58111".into(),
        }
    );
    assert_eq!(
        sl_receipt,
        MessageRef {
            platform: "slack".into(),
            chat: SL_CHAT.into(),
            message_id: "1700058110.000100".into(),
        }
    );

    // Each leg hit exactly its own server, exactly once, with its own wire
    // shape and its own conversation.
    assert_eq!(tg_hits.load(Ordering::SeqCst), 1, "telegram leg: one send");
    assert_eq!(sl_hits.load(Ordering::SeqCst), 1, "slack leg: one send");
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let sl_requests = sl_log.lock().expect("log lock").clone();
    assert!(tg_requests[0].path().ends_with("/sendMessage"));
    let tg_body: serde_json::Value =
        serde_json::from_str(&tg_requests[0].body).expect("real JSON body");
    assert_eq!(tg_body["chat_id"].as_i64(), Some(-58100));
    assert_eq!(tg_body["text"].as_str(), Some(payload));
    assert!(sl_requests[0].path().contains("/chat.postMessage"));
    let sl_body: serde_json::Value =
        serde_json::from_str(&sl_requests[0].body).expect("real JSON body");
    assert_eq!(sl_body["channel"].as_str(), Some(SL_CHAT));
    assert_eq!(sl_body["text"].as_str(), Some(payload));

    // No cross-talk: neither server ever saw the other platform's route.
    for (server, records, other) in [
        ("telegram", &tg_requests, "postMessage"),
        ("slack", &sl_requests, "sendMessage"),
    ] {
        for record in records {
            assert!(
                !record.request_line.contains(other),
                "{server}'s server must never see a {other} route: {record:?}"
            );
        }
    }

    // The unknown name refuses at the registry, typed, naming the adapter.
    match router.send_to("matrix", &plain_to("x", "y")) {
        Err(PlatformError::NotFound(msg)) => assert!(
            msg.contains("matrix") && msg.contains("adapter"),
            "the refusal must name the missing adapter, got {msg:?}"
        ),
        other => panic!("expected the registry's NotFound, got {:?}", other.err()),
    }

    // STATIC: the contract has no router member — the day one appears, this
    // row's decision must be revisited (needles assembled per house rules).
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for absent in [
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the adapter contract grew a router member ({absent:?}) — re-pin the task-581 \
             decision"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 582 — cross-platform message forwarding, redacted.
// ---------------------------------------------------------------------------

/// Task 582: the forward is caller-side (receive on the source, send on the
/// target — no forward member exists). The forwarded payload reaches the
/// target verbatim and carries no credential-shaped value; and the arc's
/// failing leg exercises the REAL V23 scrub: the Transport message shows
/// the redaction marker, never the token.
#[test]
fn task582_cross_platform_forward_is_real_and_error_paths_stay_redacted() {
    // Source: telegram on its own loopback (one recorded update). Target:
    // slack on a different loopback.
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![(200, FORWARD_UPDATE_582.into())]);
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![(200, SL_SEND_OK_582.into())]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());

    // The forward: telegram inbound -> slack outbound, per-item capture.
    let forwards = forward_all(&tg, &sl, SL_CHAT);
    assert_eq!(forwards.len(), 1, "one inbound, one forward");
    let (text, outcome) = &forwards[0];
    assert_eq!(text, "relay: deploy finished, board is green");
    let receipt = outcome.as_ref().expect("the forward delivers");
    assert_eq!(
        *receipt,
        MessageRef {
            platform: "slack".into(),
            chat: SL_CHAT.into(),
            message_id: "1700058200.000100".into(),
        }
    );

    // The target's wire: the payload crossed verbatim and carries NOTHING
    // from the source platform's credentials (the slack token rides the
    // Bearer header by design; the telegram token must not appear at all).
    assert_eq!(sl_hits.load(Ordering::SeqCst), 1);
    let sl_requests = sl_log.lock().expect("log lock").clone();
    assert!(sl_requests[0].path().contains("/chat.postMessage"));
    let body: serde_json::Value =
        serde_json::from_str(&sl_requests[0].body).expect("real JSON body");
    assert_eq!(body["text"].as_str(), Some(text.as_str()));
    assert_eq!(body["channel"].as_str(), Some(SL_CHAT));
    assert!(
        !sl_requests[0].request_line.contains(SYNTH_TOKEN)
            && !sl_requests[0].body.contains(SYNTH_TOKEN),
        "no source-platform credential may ride the target's wire: {sl_requests:?}"
    );
    assert!(
        !sl_requests[0].request_line.contains("/bot"),
        "no Bot-API URL fragment may ride the target's wire: {sl_requests:?}"
    );

    // THE REDACTION HALF (the real V23 scrub path): the source leg dying
    // mid-forward surfaces a Transport error whose embedded URL carried the
    // token — and the scrub layer replaces it with the redaction marker.
    let dead_source = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    match dead_source.receive(Duration::from_secs(0)) {
        Err(PlatformError::Transport(msg)) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the scrub layer must redact the token from the error path, got {msg:?}"
            );
            assert!(
                msg.contains("/getUpdates"),
                "the scrubbed message keeps the wire shape (method), got {msg:?}"
            );
        }
        other => panic!("expected a Transport refusal, got {other:?}"),
    }
    // Same guarantee on the outbound half: a telegram DELIVERY failure on
    // the forward's source platform is scrubbed the same way.
    let dead_target = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    match dead_target.send(&plain_to(TG_CHAT, "relay probe")) {
        Err(PlatformError::Transport(msg)) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the send path's Transport message must be scrubbed too, got {msg:?}"
            );
        }
        other => panic!("expected a Transport refusal, got {other:?}"),
    }

    // The healthy source leg was the only live telegram call.
    assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
    assert!(
        tg_log.lock().expect("log lock")[0]
            .request_line
            .contains("getUpdates"),
        "the source leg's live call is the poll"
    );
}

// ---------------------------------------------------------------------------
// Task 583 — per-platform caps enforced independently.
// ---------------------------------------------------------------------------

/// Task 583: the caps are caller-side — a token bucket per platform name,
/// plus a lockout fed by the REAL wire-side `RateLimited` metadata. The
/// scenario proves independence BOTH ways over two real adapters on two
/// loopbacks: telegram exhausts its budget and eats a wire 429 (surfaced
/// after the adapter's OWN single bounded retry — two scripted 429s
/// exhaust it) while discord keeps delivering, and later discord eats its
/// own 429 while telegram keeps delivering. Every local refusal is typed
/// and names its own remaining wait; no local refusal touches the wire.
#[test]
fn task583_per_platform_caps_enforced_independently() {
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![
        (200, TG_OK_583.into()),
        (200, TG_OK_583.into()),
        (200, TG_OK_583.into()),
        // The wire 429 surfaces only after the adapter's OWN single bounded
        // retry: two scripted 429s exhaust it and the second surfaces.
        (429, TG_RATE_LIMITED_583.into()),
        (429, TG_RATE_LIMITED_583.into()),
        (200, TG_OK_LATER_583.into()),
        (200, TG_OK_LATER_583.into()),
    ]);
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![
        (200, DC_OK_583.into()),
        (200, DC_OK_583.into()),
        (429, DC_RATE_LIMITED_583.into()),
        (200, DC_OK_LATER_583.into()),
    ]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());
    let mut caps = PlatformCaps::new(3, 60);
    let mut now: u64 = 1_700_005_800;

    // A tiny caller-side delivery helper: cap, then send, then feed any real
    // rate limit back into that platform's own bucket.
    fn deliver(
        adapter: &dyn PlatformAdapter,
        caps: &mut PlatformCaps,
        platform: &str,
        chat: &str,
        now: u64,
    ) -> Result<MessageRef, PlatformError> {
        caps.take(platform, now)?;
        let outcome = adapter.send(&plain_to(chat, "cap probe"));
        if let Err(err) = &outcome {
            caps.penalize(platform, err, now);
        }
        outcome
    }

    // t=0: telegram spends its whole budget (three wire sends); the fourth
    // send is refused LOCALLY (typed, 60s of window left, no wire hit).
    for _ in 0..3 {
        deliver(&tg, &mut caps, "telegram", TG_CHAT, now).expect("within budget");
    }
    assert_eq!(tg_hits.load(Ordering::SeqCst), 3);
    let capped = deliver(&tg, &mut caps, "telegram", TG_CHAT, now)
        .expect_err("the budget cap must refuse locally");
    assert_eq!(classify(&capped), "rate_limited");
    assert!(
        matches!(
            &capped,
            PlatformError::RateLimited {
                retry_after_secs: 60,
                ..
            }
        ),
        "the local budget refusal names its own remaining wait: {capped:?}"
    );
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        3,
        "a local budget refusal must not touch the wire"
    );

    // Independence, first direction: telegram is exhausted; discord's first
    // send goes straight through on its own bucket.
    deliver(&dc, &mut caps, "discord", DC_CHAT, now).expect("discord is not telegram");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1);

    // t=60: telegram's window refills; the next send reaches the wire and
    // the WIRE answers 429 (retry after 30) — surfaced after the adapter's
    // OWN single bounded retry consumed the first scripted 429. The real
    // metadata drives the lockout, with the adapter's own backoff family
    // attached.
    now += 60;
    let wire_limited =
        deliver(&tg, &mut caps, "telegram", TG_CHAT, now).expect_err("the wire's 429 must surface");
    assert_eq!(classify(&wire_limited), "rate_limited");
    assert!(
        matches!(
            &wire_limited,
            PlatformError::RateLimited {
                retry_after_secs: 30,
                ..
            }
        ),
        "the wire's retry_after must ride the error: {wire_limited:?}"
    );
    assert_eq!(tg_hits.load(Ordering::SeqCst), 5);
    // Independence, second direction: telegram is locked out; discord keeps
    // delivering on its own budget.
    deliver(&dc, &mut caps, "discord", DC_CHAT, now).expect("discord during tg lockout");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 2);
    // The lockout refuses LOCALLY until its own deadline, naming the wait.
    let locked = deliver(&tg, &mut caps, "telegram", TG_CHAT, now)
        .expect_err("the lockout must refuse locally");
    assert!(
        matches!(
            &locked,
            PlatformError::RateLimited {
                retry_after_secs: 30,
                ..
            }
        ),
        "the lockout refusal must carry the wire's remaining wait: {locked:?}"
    );
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        5,
        "a lockout refusal must not touch the wire"
    );

    // t=90: telegram's lockout expired at exactly its own deadline; discord
    // then eats ITS OWN 429 (retry after 45) while telegram keeps sending.
    now += 30;
    deliver(&tg, &mut caps, "telegram", TG_CHAT, now).expect("lockout expired");
    assert_eq!(tg_hits.load(Ordering::SeqCst), 6);
    let dc_limited = deliver(&dc, &mut caps, "discord", DC_CHAT, now)
        .expect_err("discord's own wire 429 must surface");
    assert!(
        matches!(
            &dc_limited,
            PlatformError::RateLimited {
                retry_after_secs: 45,
                ..
            }
        ),
        "discord's retry_after must ride the error: {dc_limited:?}"
    );
    assert_eq!(dc_hits.load(Ordering::SeqCst), 3);
    // Independence, third direction: discord is locked out; telegram keeps
    // delivering.
    deliver(&tg, &mut caps, "telegram", TG_CHAT, now).expect("tg during dc lockout");
    assert_eq!(tg_hits.load(Ordering::SeqCst), 7);
    let dc_locked = deliver(&dc, &mut caps, "discord", DC_CHAT, now)
        .expect_err("discord's lockout must refuse locally");
    assert!(
        matches!(
            &dc_locked,
            PlatformError::RateLimited {
                retry_after_secs: 45,
                ..
            }
        ),
        "discord's lockout refusal must carry its own remaining wait: {dc_locked:?}"
    );
    assert_eq!(dc_hits.load(Ordering::SeqCst), 3);

    // t=135: discord's lockout expires at exactly its own deadline.
    now += 45;
    deliver(&dc, &mut caps, "discord", DC_CHAT, now).expect("discord lockout expired");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 4);

    // The buckets are per-platform: exactly the two platforms that sent,
    // keyed independently.
    assert_eq!(caps.platforms(), ["discord", "telegram"]);

    // Every wire request was a real send on its own server.
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let dc_requests = dc_log.lock().expect("log lock").clone();
    assert_eq!(tg_requests.len(), 7);
    assert_eq!(dc_requests.len(), 4);
    for record in &tg_requests {
        assert!(
            record.path().ends_with("/sendMessage"),
            "expected a telegram send, saw {record:?}"
        );
    }
    for record in &dc_requests {
        assert!(
            record.path().contains("/channels/58130/messages"),
            "expected a discord send, saw {record:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 584 — platform outage isolates one adapter.
// ---------------------------------------------------------------------------

/// Task 584: one registry, one outage adapter (matrix against the
/// unroutable loopback seam), one healthy adapter (slack against its own
/// scripted loopback). The outage fails TYPED (Transport) repeatedly
/// without poisoning the registry or the other leg; the healthy adapter
/// keeps delivering before, between and after the outage attempts; and no
/// outage traffic ever reaches the healthy server.
#[test]
fn task584_outage_isolates_one_adapter_from_the_other() {
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![
        (200, SL_OK_A_584.into()),
        (200, SL_OK_B_584.into()),
        (200, SL_OK_C_584.into()),
    ]);
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(MatrixAdapter::new(UNROUTABLE)))
        .expect("the outage adapter still registers (registration never sends)");
    registry
        .register(Box::new(SlackAdapter::with_base_url(
            SYNTH_TOKEN,
            sl_url.as_str(),
        )))
        .expect("slack registers");
    assert_eq!(registry.len(), 2);
    let router = Router {
        registry: &registry,
    };

    // Before: the healthy leg delivers.
    let first = router
        .send_to("slack", &plain_to(SL_CHAT, "before the outage"))
        .expect("slack delivers before the outage attempt");
    assert_eq!(first.message_id, "1700058410.000100");

    // During: the outage adapter fails TYPED, twice, identically — the
    // failure poisons nothing.
    for attempt in 0..2 {
        let err = router
            .send_to("matrix", &plain_to("!w584:example.org", "outage probe"))
            .expect_err("the outage leg must fail");
        assert_eq!(
            classify(&err),
            "transport",
            "outage attempt {attempt} must be the typed Transport class, got {err:?}"
        );
    }
    // ...and the healthy leg delivers BETWEEN and AFTER the outage attempts.
    let second = router
        .send_to("slack", &plain_to(SL_CHAT, "between outage attempts"))
        .expect("slack delivers between outage attempts");
    assert_eq!(second.message_id, "1700058411.000100");
    let third = router
        .send_to("slack", &plain_to(SL_CHAT, "after the outage attempts"))
        .expect("slack delivers after the outage attempts");
    assert_eq!(third.message_id, "1700058412.000100");

    // The outage touched nothing: slack's server saw exactly its three
    // sends, all slack-shaped, no matrix path or payload anywhere.
    assert_eq!(sl_hits.load(Ordering::SeqCst), 3);
    let requests = sl_log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 3);
    for record in &requests {
        assert!(
            record.path().contains("/chat.postMessage"),
            "only slack sends reached the healthy server, saw {record:?}"
        );
        assert!(
            !record.request_line.contains("_matrix"),
            "no matrix traffic may reach the healthy server: {record:?}"
        );
        assert!(
            !record.body.contains("!w584"),
            "no outage payload may reach the healthy server: {record:?}"
        );
    }

    // The registry is unpoisoned: both names still resolve to their own
    // adapters with intact name chains.
    assert_eq!(registry.len(), 2);
    assert_eq!(
        registry.get("matrix").expect("still registered").name(),
        "matrix"
    );
    assert_eq!(
        registry.get("slack").expect("still registered").name(),
        "slack"
    );

    // STATIC: no circuit breaker exists anywhere in the crate's production
    // code — the day one appears, this row's decision must be revisited.
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("cir", "cuit"),
            concat!("brea", "ker"),
            concat!("heal", "th_ch"),
        ] {
            assert!(
                !code.contains(needle),
                "the crate grew outage plumbing ({needle:?}) — re-pin the task-584 decision: {}",
                path.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 585 — the multiplatform-1 fixtures replay without network.
// ---------------------------------------------------------------------------

/// One recorded step of the multiplatform-1 arc fixture.
#[derive(Debug, Deserialize)]
struct ArcStep {
    step: u32,
    platform: String,
    kind: String,
    body: serde_json::Value,
}

/// The committed multiplatform-1 fixture: the recorded cross-platform arc.
#[derive(Debug, Deserialize)]
struct ArcFixture {
    corpus: String,
    steps: Vec<ArcStep>,
}

/// Task 585: the multiplatform-1 fixture is the recorded five-step
/// cross-platform arc, committed under
/// `tests/fixtures/wave6_multiplatform/` (the batch-6 precedent); the flat
/// fixture set stays exactly the three V4-era telegram updates (task 475
/// counts only the flat dir); and the arc replays through the REAL
/// adapters' wire paths — telegram receive/send/delete, slack send/edit —
/// over two 127.0.0.1 loopbacks. Zero packets leave the machine.
#[test]
fn task585_multiplatform1_fixtures_replay_through_real_wire_paths_without_network() {
    // (1) The flat fixture set is still exactly the three V4-era files:
    // platform-6 moved nothing there (task 475's count pin, restated).
    let flat = flat_fixture_paths();
    let flat_names: Vec<String> = flat
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        flat_names,
        [
            "telegram_update_photo_message.json".to_string(),
            "telegram_update_reply_to_message.json".to_string(),
            "telegram_update_text_message.json".to_string(),
        ],
        "the flat fixture set moved — task 475's pin and the wave-6 docs must be re-pinned \
         consciously"
    );

    // (2) The multiplatform-1 fixture: exactly one committed JSON document.
    let wave6 = wave6_fixture_paths();
    assert_eq!(
        wave6.len(),
        1,
        "the multiplatform-1 fixture dir holds exactly the arc document"
    );
    assert!(
        wave6[0]
            .file_name()
            .expect("named")
            .to_string_lossy()
            .ends_with("multiplatform6_arc.json"),
        "the arc fixture moved: {}",
        wave6[0].display()
    );

    // (3) Parse the arc: five steps, indexed by (platform, kind) so a
    // reordered or edited fixture fails loudly.
    let raw = fs::read_to_string(&wave6[0])
        .unwrap_or_else(|e| panic!("replay: cannot read {}: {e}", wave6[0].display()));
    let arc: ArcFixture = serde_json::from_str(&raw).expect("the arc fixture is real JSON");
    assert!(
        arc.corpus.contains("multiplatform-1"),
        "the fixture must name its wave corpus: {}",
        arc.corpus
    );
    assert_eq!(arc.steps.len(), 5, "the arc is five recorded steps");
    let expected_steps = [
        ("telegram", "inbound_update"),
        ("slack", "send_receipt"),
        ("slack", "edit_receipt"),
        ("telegram", "send_receipt"),
        ("telegram", "delete_ack"),
    ];
    for (platform, kind) in expected_steps {
        assert!(
            arc.steps
                .iter()
                .any(|s| s.platform == platform && s.kind == kind),
            "the arc must carry the {platform}/{kind} step"
        );
    }
    let step_numbers: Vec<u32> = arc.steps.iter().map(|s| s.step).collect();
    assert_eq!(
        step_numbers,
        [1, 2, 3, 4, 5],
        "the arc's steps are numbered 1..=5 in order"
    );
    let step = |platform: &str, kind: &str| -> serde_json::Value {
        arc.steps
            .iter()
            .find(|s| s.platform == platform && s.kind == kind)
            .unwrap_or_else(|| panic!("the arc lacks the {platform}/{kind} step"))
            .body
            .clone()
    };
    let inbound = step("telegram", "inbound_update");
    let sl_receipt = step("slack", "send_receipt");
    let sl_edit_receipt = step("slack", "edit_receipt");
    let tg_receipt = step("telegram", "send_receipt");
    let tg_delete_ack = step("telegram", "delete_ack");
    let inbound_text = inbound["message"]["text"]
        .as_str()
        .expect("the arc's update carries text")
        .to_string();

    // (4) Replay the arc through the REAL wire paths. The inbound update is
    // wrapped in the getUpdates envelope at serve time (task 475's pattern;
    // the fixture bytes stay untouched on disk).
    let tg_script = vec![
        (200, json!({"ok": true, "result": [inbound]}).to_string()),
        (200, tg_receipt.to_string()),
        (200, tg_delete_ack.to_string()),
    ];
    let sl_script = vec![
        (200, sl_receipt.to_string()),
        (200, sl_edit_receipt.to_string()),
    ];
    let (tg_url, tg_hits, tg_log) = scripted_loopback(tg_script);
    let (sl_url, sl_hits, sl_log) = scripted_loopback(sl_script);
    assert!(
        tg_url.starts_with("http://127.0.0.1:") && sl_url.starts_with("http://127.0.0.1:"),
        "the replay is host-local: {tg_url} / {sl_url}"
    );
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());

    // Step 1: the source update arrives over the real receive path, exactly
    // as the fixture recorded it.
    let relayed = tg.receive(Duration::from_secs(0)).expect("replay receive");
    assert_eq!(relayed.len(), 1);
    assert_eq!(relayed[0].platform, NAME);
    assert_eq!(relayed[0].chat, TG_CHAT);
    assert_eq!(relayed[0].text, inbound_text);
    assert_eq!(relayed[0].message_id, "4200");

    // Steps 2-3: forward to slack, then edit it there — real wire receipts
    // pinned field by field.
    let forwarded = sl
        .send(&plain_to(SL_CHAT, &relayed[0].text))
        .expect("replay forward");
    assert_eq!(forwarded.message_id, "1700058100.000100");
    assert_eq!(forwarded.chat, SL_CHAT);
    assert_eq!(
        sl_receipt["ts"].as_str(),
        Some("1700058100.000100"),
        "the fixture's send receipt is what the wire returned"
    );
    let edited = sl
        .edit(
            &forwarded,
            &plain_to(SL_CHAT, "relay ack: the multiplatform arc is live"),
        )
        .expect("replay edit");
    assert_eq!(edited.message_id, "1700058101.000100");
    assert_eq!(
        sl_edit_receipt["ts"].as_str(),
        Some("1700058101.000100"),
        "the fixture's edit receipt is what the wire returned"
    );

    // Steps 4-5: the ack home over the real send path, then the delete.
    let ack = tg
        .send(&plain_to(
            TG_CHAT,
            "relay ack: the multiplatform arc is live",
        ))
        .expect("replay ack");
    assert_eq!(
        tg_receipt["result"]["message_id"].as_i64(),
        Some(58101),
        "the fixture's send receipt is the ack the wire returned"
    );
    assert_eq!(ack.message_id, "58101");
    assert_eq!(ack.chat, TG_CHAT);
    tg.delete(&ack).expect("replay delete");

    // (5) The wire log: every step rode its own real endpoint and the
    // counts are exact — one wire request per arc step.
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        3,
        "telegram: receive + send + delete"
    );
    assert_eq!(sl_hits.load(Ordering::SeqCst), 2, "slack: send + edit");
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let sl_requests = sl_log.lock().expect("log lock").clone();
    assert!(
        tg_requests[0].path().contains("/getUpdates"),
        "expected the getUpdates poll, saw {:?}",
        tg_requests[0].request_line
    );
    assert!(tg_requests[1].path().ends_with("/sendMessage"));
    assert!(tg_requests[2].path().ends_with("/deleteMessage"));
    assert!(sl_requests[0].path().contains("/chat.postMessage"));
    assert!(sl_requests[1].path().contains("/chat.update"));
}

// ---------------------------------------------------------------------------
// Task 586 — the multiplatform-1 decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 586: the decision table is a real snapshot — ten rows, ids 581–590
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams.
#[test]
fn task586_multiplatform1_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave6_multiplatform.rs");

    // Shape: ten rows, ids exactly 581..=590, in order.
    assert_eq!(
        table.len(),
        10,
        "multiplatform-1 covers exactly tasks 581-590"
    );
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (581..=590).collect();
    assert_eq!(ids, expected, "the table must cover 581-590 in order");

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
    // `use`): the section header and one row per task, with the decision
    // cell matching the machine half.
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE MULTIPLATFORM-1 DECISION TABLE (task 586)"),
        "the module docs must carry the decision table"
    );
    for row in &table {
        assert!(
            docs.contains(&format!("| {} | {} |", row.task, row.decision)),
            "the docs table is missing or drifting on the row for task {}",
            row.task
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // Reality pins, row by row:
    //
    // - the 581/582 rows: the contract has no router or forward member, and
    //   the scrub layer is real;
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for absent in [
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the 581/582 rows rotted: the contract grew {absent:?}"
        );
    }
    assert!(
        adapter_src.contains(concat!("fn scrub_", "secret")) && adapter_src.contains("[REDACTED]"),
        "the 582 row rotted: the scrub layer moved"
    );
    //
    // - the 583/584 rows: the RateLimited metadata and the Transport
    //   variant are real;
    assert!(
        adapter_src.contains("RateLimited") && adapter_src.contains("retry_after_secs"),
        "the 583 row rotted: the rate-limit metadata moved"
    );
    assert!(
        adapter_src.contains("pub enum Backoff") && adapter_src.contains("Transport(String)"),
        "the 583/584 rows rotted: the typed error surface moved"
    );
    //
    // - the 585 row: the replay inputs exist;
    assert!(
        !flat_fixture_paths().is_empty() && !wave6_fixture_paths().is_empty(),
        "the 585 row's committed replay inputs vanished"
    );
    //
    // - the 587 row: the impl census is unchanged.
    let impl_files = collect_source_files()
        .into_iter()
        .filter(|path| {
            fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()))
                .contains("impl PlatformAdapter for")
        })
        .count();
    assert_eq!(
        impl_files, 5,
        "the 587 row's impl census moved: adapter.rs's cfg(test) double plus the four real \
         adapters"
    );
}

// ---------------------------------------------------------------------------
// Task 587 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Task 587: no adapter claims support it cannot honor, for the surfaces
/// this wave asks about. (1) The trait block declares exactly the seven
/// real members and none of the absent ones (router/forward included). (2)
/// No router/forward plumbing exists in ANY crate source's production code
/// — the only router in the tree is this file's caller-side one. (3) The
/// impl census is exactly the four real adapters plus the cfg(test) audit
/// double. (4) The registry is the only caller path: the four real
/// adapters are wired and reachable by name, the 18 entry-only platforms
/// refuse with the named blocker, and an empty config yields credentials
/// for none of the 22 entries. (5) The behavioral halves (routing,
/// forwarding, caps, outage isolation) are tasks 581-584's pins, named
/// here as the live cross-pins.
#[test]
fn task587_no_adapter_claims_support_without_a_real_caller() {
    // (1) The trait block: exactly seven members, none absent.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    let start = adapter_src
        .find("pub trait PlatformAdapter")
        .expect("the adapter contract");
    let end = start
        + adapter_src[start..]
            .find("pub struct MediaId")
            .expect("the item after the trait block");
    let trait_block = strip_line_comments(&adapter_src[start..end]);
    for member in [
        "fn name(",
        "fn send(",
        "fn edit(",
        "fn delete(",
        "fn receive(",
        "fn upload_media(",
        "fn download_media(",
    ] {
        assert!(
            trait_block.contains(member),
            "the trait block must still declare {member:?}"
        );
    }
    assert_eq!(
        trait_block.matches("fn ").count(),
        7,
        "the contract must declare exactly seven members — a new member is a decision-table \
         event (task 586)"
    );
    for absent in [
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
    ] {
        assert!(
            !trait_block.contains(absent),
            "the contract grew {absent:?} — re-pin the task-587 decision"
        );
    }

    // (2) No router/forward plumbing in ANY production code — a caller must
    // exist for every claimed path, and the only router in this tree is
    // this file's (a real caller over the real registry).
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("struct rou", "ter"),
            concat!("struct dis", "patch"),
            concat!("fn rou", "te("),
            concat!("fn for", "ward("),
        ] {
            assert!(
                !code.contains(needle),
                "no-claims audit (task 587): {} contains {needle:?} in non-comment code",
                path.display()
            );
        }
    }

    // (3) The impl census: exactly the four real adapters plus the
    // cfg(test) double, with the production impls above their test gates.
    let mut production: Vec<String> = Vec::new();
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        if !raw.contains("impl PlatformAdapter for") {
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
                .expect("adapter.rs must gate its audit double");
            let impl_at = raw
                .find("impl PlatformAdapter for")
                .expect("the cfg(test) double");
            assert!(
                impl_at > gate,
                "the only impl in adapter.rs must be the cfg(test) double"
            );
        } else {
            let gate = raw
                .rfind("#[cfg(test)]")
                .expect("a test gate on every adapter file");
            let impl_at = raw
                .find("impl PlatformAdapter for")
                .expect("the production impl");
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

    // (4) The registry is the only caller path. The entry claims first:
    // each entry registers exactly once and names its OWN constant — a
    // claim cannot drift onto another platform's name.
    for &(name, entry) in ALL_ENTRIES {
        let reg = registered(entry);
        assert_eq!(
            reg.name, name,
            "{name}: the entry must register its own constant"
        );
    }
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("telegram registers");
    // The loopback seams — `new` would default to the real hosts and this
    // suite must never leave 127.0.0.1.
    registry
        .register(Box::new(DiscordAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("discord registers");
    registry
        .register(Box::new(MatrixAdapter::new(UNROUTABLE)))
        .expect("matrix registers");
    registry
        .register(Box::new(SlackAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("slack registers");
    assert_eq!(registry.len(), 4, "one registry, the four real adapters");
    for name in REAL_ADAPTER_NAMES {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("{name}: expected to be reachable, got {e:?}"));
        assert_eq!(adapter.name(), name, "the name chain must be intact");
    }
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue;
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

    // (5) No invented credential source: an empty config yields None for
    // every platform — credentials enter only through real config tables.
    let empty = json!({});
    for &(name, _) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "{name}: no env fallback or default token may exist"
        );
    }

    // (6) The behavioral cross-pins: the router, forwarder, caps and outage
    // pins live in tasks 581-584 (same file, running) — named here so the
    // rows' behavioral halves cannot be dropped without losing their pins.
    let this = include_str!("wave6_multiplatform.rs");
    for cross_pin in [
        "fn task581_two_real_adapters_route_behind_one_registry()",
        "fn task582_cross_platform_forward_is_real_and_error_paths_stay_redacted()",
        "fn task583_per_platform_caps_enforced_independently()",
        "fn task584_outage_isolates_one_adapter_from_the_other()",
    ] {
        assert!(
            this.contains(cross_pin),
            "the 587 row's behavioral cross-pin moved: {cross_pin}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 588 — the no-replacement audit for multiplatform-1 code.
// ---------------------------------------------------------------------------

/// The deferred-work needles (task 588), assembled from two or more
/// fragments each so this file's source never contains one itself. The
/// batch wave's `skip` needle is excluded here with cause: matrix.rs's
/// serde attribute legitimately carries `skip_serializing_if`, a real serde
/// option, not a deferred-work marker.
const DEFERRED_WORK_NEEDLES: &[&str] = &[
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
];

/// Task 588: every crate source (comments stripped, test-gated code
/// excluded) is free of deferred-work and scripted-replacement markers —
/// every path that exists is a real path — the stripper and the cfg(test)
/// split are proven load-bearing, and the sentinels keep the landed
/// surfaces (security, metrics) wired.
#[test]
fn task588_no_replacement_audit_for_multiplatform_sources() {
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
        let code = code_only(&raw).to_lowercase();
        for needle in DEFERRED_WORK_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-replacement audit (task 588): {} contains {needle:?} in non-comment code \
                 — every path that exists must be a real path",
                path.display()
            );
        }
    }

    // The needle assembly is non-vacuous: each fragment pair reassembles to
    // the real word, and the scanner detects it in a control string.
    for needle in DEFERRED_WORK_NEEDLES {
        assert!(needle.len() >= 2, "assembled needles are real words");
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "the scanner must detect {needle:?} in a control"
        );
    }

    // The cfg(test) split is load-bearing: code after the gate is excluded.
    let split = non_test_code("fn a() {}\n#[cfg(test)]\nmod t { fn b() { return; } }");
    assert!(
        split.contains("fn a()") && !split.contains("fn b()"),
        "the cfg(test) split must exclude the test module"
    );
    // The stripper is load-bearing: code survives, comments do not.
    let sample = "let x = 1; // a deferred-work note lives here";
    let stripped = strip_line_comments(sample);
    assert!(
        stripped.contains("let x = 1;") && !stripped.contains("deferred-work note"),
        "the stripper must cut comments and keep code"
    );
    let url_line = strip_line_comments(r#"let u = "http://127.0.0.1:1";"#);
    assert!(
        url_line.contains("http://127.0.0.1:1"),
        "the stripper must not treat a URL's protocol slashes as a comment"
    );

    // SENTINELS: the landed modules stay wired at the crate root and their
    // named surfaces stay in place.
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
// Task 589 — the secret scan for multiplatform-1 fixtures.
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so `SyNtH`-style markers match too. The `secret-scan: allow`
/// marker rides the same rule (the xtask scan spares those lines).
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "dummy", "canary", "never-log"];

/// True if a line carries a synthetic-value marker (or the scan-allow
/// marker).
fn line_is_marked_synthetic(line: &str) -> bool {
    if line.contains(concat!("secret-sc", "an: allow")) {
        return true;
    }
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-581" never matches the s/k needle)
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
/// with `concat!` (two or more fragments) so the needle list never matches
/// this file's own source (the cross-file audit rule).
const SECRET_NEEDLES: &[(&str, usize)] = &[
    (concat!("s", "k-"), 16),   // model-provider-style keys
    (concat!("xo", "xa-"), 16), // chat token families
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16), // workspace app tokens
    (concat!("gh", "p_"), 16),  // forge personal access tokens
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // forge-lab PATs
    (concat!("sh", "pat_"), 16), // shop PATs
    (concat!("A", "KIA"), 16),   // cloud access-key ids
    (concat!("A", "SIA"), 16),
    (concat!("hooks.chat.", "com/services/"), 8), // incoming-webhook URLs
    (concat!("-----", "BEGIN "), 4),              // PEM private-key blocks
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

/// Task 589: the crate's real fixtures — the flat V4-era set AND the
/// multiplatform-1 arc — plus this file's recorded wire bodies and the file
/// itself are credential-free. Proof order: (1) positive controls
/// (runtime-assembled, so no live-shaped literal exists in this file's
/// source); (2) negative controls + the marker convention; (3) the crate's
/// fixtures (real JSON, scanned clean); (4) this file's recorded bodies and
/// the file itself; (5) no environment reads (task 347 pins the cross-file
/// count).
#[test]
fn task589_secret_scan_for_multiplatform1_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled, so no live-shaped literal exists in
    // this file's source.
    let probe_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&probe_key).is_empty(),
        "the scanner must flag a credential-shaped key"
    );
    let probe_chat = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&probe_chat).is_empty(),
        "the scanner must flag a chat-family token"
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
        scan_text("keep sk-learn and task-581 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{probe_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The crate's real fixtures: the flat set AND the multiplatform-1
    // arc, enumerated, parsed, scanned.
    let mut paths = flat_fixture_paths();
    paths.extend(wave6_fixture_paths());
    assert!(
        paths.len() >= 4,
        "tests/fixtures/ (flat + wave6 dir) must be non-empty so this scan cannot pass \
         vacuously"
    );
    for path in &paths {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|e| panic!("secret scan: {} must be real JSON: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 589): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) This file's recorded wire bodies and the file itself: same rule.
    for body in [
        TG_SEND_OK_581,
        SL_SEND_OK_581,
        FORWARD_UPDATE_582,
        SL_SEND_OK_582,
        TG_OK_583,
        TG_RATE_LIMITED_583,
        TG_OK_LATER_583,
        DC_OK_583,
        DC_RATE_LIMITED_583,
        DC_OK_LATER_583,
        SL_OK_A_584,
        SL_OK_B_584,
        SL_OK_C_584,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "the recorded wire body must be credential-free (task 589)"
        );
    }
    let this = include_str!("wave6_multiplatform.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 589)"
    );

    // (5) No environment reads: task 347 pins the cross-file env-read
    // count at the documented guard reads in the earlier files.
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: task 347 pins the cross-file env-read count"
    );
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one compile-time manifest read: the crate root"
    );
}

// ---------------------------------------------------------------------------
// Task 590 — limits and residual risks, documented and pinned.
// ---------------------------------------------------------------------------

/// Task 590: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task590_limits_and_residual_risks_documented_and_pinned() {
    let this = include_str!("wave6_multiplatform.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 590)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 590)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "The router is caller-side",
        "Forwarding is caller-side",
        "The caps are caller-side",
        "Outage isolation is dispatch-level",
        "The multiplatform-1 fixture is committed",
        "No packet leaves the machine",
        "The crate's dev-deps are empty",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    // Case-insensitive: the docs prose capitalizes list items.
    let docs_lower = docs.to_lowercase();
    for anchor in [
        "the scripted loopback is in-memory only",
        "matrix outbound edit/delete carry no authorization header",
        "the caps' clock is the caller's",
        "the outage isolation is proven against connect-refused only",
        "the forwarded payload is text-only",
        "the fixture set is a snapshot",
        "the decision table is a snapshot",
    ] {
        assert!(
            docs_lower.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The absent surfaces the limits name stay absent: no router,
    // forward or cap member on the contract.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
        concat!("fn bro", "adcast"),
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the documented contract limit rotted: adapter.rs now has {needle:?}"
        );
    }
    //
    // (2) The scrub layer the redaction limit names is still real.
    assert!(
        adapter_src.contains(concat!("fn scrub_", "secret")) && adapter_src.contains("[REDACTED]"),
        "the documented scrub limit rotted: the scrub layer moved"
    );
    //
    // (3) The registry wiring the docs name: two real adapters register
    // (the full four-adapter walk is task 587's).
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("telegram registers");
    registry
        .register(Box::new(SlackAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("slack registers");
    assert_eq!(registry.len(), 2, "the docs' two-adapter wiring moved");
    //
    // (4) Dev-deps are still empty: the fs channel is the only cross-crate
    // access.
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev = toml.split("[dev-dependencies]").nth(1).unwrap_or("");
    assert!(
        dev.trim().is_empty(),
        "the documented empty-dev-deps limit rotted: dev-dependencies now declares {dev:?}"
    );
    //
    // (5) The fixture state the docs name: three flat files plus the
    // committed multiplatform-1 arc.
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the docs say the flat fixture set is three files; it moved — re-pin task 590"
    );
    assert_eq!(
        wave6_fixture_paths().len(),
        1,
        "the docs say the multiplatform-1 fixture is one committed arc; it moved — re-pin \
         task 590"
    );
    //
    // (6) The outage seam the docs name is still the unroutable loopback:
    // a real Transport refusal, typed, host-local.
    let outage = MatrixAdapter::new(UNROUTABLE);
    let err = outage
        .send(&plain_to("!w590:example.org", "seam probe"))
        .expect_err("the unroutable seam must still refuse");
    assert_eq!(classify(&err), "transport");
    //
    // (7) Exactly one compile-time manifest read: the crate root.
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "the docs' no-environment-reads limit moved"
    );
}
