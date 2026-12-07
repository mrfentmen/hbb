//! Platform hardening 6 — `hermes-platforms` (vibe.md V61, tasks 611–620),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave6_multiplatform.rs` (V58, tasks 581–590),
//! `tests/wave6_receipts.rs` (V57), `tests/wave6_webhooks.rs` (V56) and
//! `crates/hermes-batch/tests/wave6_batch.rs` (V55, tasks 551–560); same
//! house rules: the code under test is never replaced by a test double —
//! the only doubles in this file are the scripted loopback listeners,
//! defined here, while every probe runs the real adapters' real wire
//! paths, and a capability that does not exist is pinned as an
//! asserted-absent audit or an owned gap, never invented green. No packet
//! leaves the machine: every wire probe runs against a 127.0.0.1-only
//! scripted listener or the unroutable loopback port. Every scan needle is
//! assembled with `concat!` of two or more fragments so cross-file audits
//! and the xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter: Send + Sync` with exactly seven
//!   `&self` members (every member is callable through a shared handle —
//!   the thread-safe-reuse surface is the trait bound itself),
//!   `AdapterRegistry` (`&self` `get`, safe to share behind an `Arc` once
//!   built), the five `PlatformError` variants, `Credentials` +
//!   `load_credentials` (empty config yields `None`), `scrub_secret`.
//! - `src/telegram.rs` — blocking Bot-API client; `with_base_url` seam;
//!   ONE `client: reqwest::blocking::Client` field per adapter, built by
//!   the bare constructor in `with_base_url`; the token rides the URL
//!   path, so Transport errors embed it and the V23 scrub redacts it; 429
//!   maps `parameters.retry_after` onto `RateLimited` with a `Fixed`
//!   backoff.
//! - `src/discord.rs` — REST v10 client; same one-client-per-adapter
//!   shape; token in the `Authorization: Bot` header; 429 maps the body's
//!   `retry_after` (ceil) onto `RateLimited` with `reset_in_secs`.
//! - `src/slack.rs` — Web API client; same one-client-per-adapter shape;
//!   token in the `Authorization: Bearer` header; 429 metadata comes from
//!   the `Retry-After` HEADER (unlike the other adapters' body fields);
//!   HTTP-level 404 maps to `InvalidInput`, while the `ok:false` envelope
//!   maps `channel_not_found` to `NotFound` — a per-platform divergence
//!   this wave pins.
//! - `src/matrix.rs` — Client-Server r0 client; `new(homeserver)` IS the
//!   host seam (no `with_base_url` needed); carries the crate's ONLY
//!   explicit timeout bound (the per-request `.timeout(timeout + 5s)` on
//!   the sync route); outbound `send` carries no Authorization header (the
//!   wave-five residual risk, still present); `receive`/`upload_media`/
//!   `download_media` build their paths through `url()`, which already
//!   prepends `_matrix/client/r0/`, and then pass a SECOND
//!   `_matrix/client/r0/...` prefix — the doubled-prefix defect this wave
//!   pins on the recorded wire log.
//! - `src/platforms/*.rs` — 22 entry-only parity rows (`PLATFORM_NAME` +
//!   `register`); four of those names (telegram, discord, matrix, slack)
//!   also have real adapter bodies at the crate root.
//! - `CHANGELOG.md` — the repo-root integrator file; task 620 adds the
//!   platform-6 entry there AND pins it from this file.
//! - `Cargo.toml` — deps serde, sha2, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (the fs channel is the only cross-crate
//!   access).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests — a test that cannot compile is not written)
//!
//! 1. "platform-6" is this wave: vibe.md V61, tasks 611–620, platform
//!    hardening 6. Its fixtures are the committed corpus under
//!    `tests/fixtures/wave7_platforms/` (own subdirectory, per the batch-6
//!    convention; the flat fixture set stays exactly the three V4-era
//!    telegram updates).
//! 2. Task 611's "thread-safe client reuse": there is no shared or global
//!    client in the crate — EACH adapter instance builds its own
//!    `reqwest::blocking::Client` in its constructor. Reuse is therefore:
//!    one adapter (one client) shared across threads through the trait's
//!    `&self` members and the `Send + Sync` bound, proven here by
//!    concurrent send/receive through one shared `Arc<AdapterRegistry>`.
//! 3. Task 612's "connection pooling bounded": NO pool bound exists
//!    anywhere in this crate — no per-host idle cap, no idle timeout, no
//!    client builder, no connect timeout; the only explicit bound is
//!    matrix's per-request sync timeout. The pools are the HTTP stack's
//!    defaults (keep-alive reuse per client; idle connections unbounded
//!    per host). This wave pins the reality behaviorally (keep-alive reuse
//!    through one pooled connection per adapter client) and pins the
//!    missing bounding as an OWNED GAP (owner Buffy, vibe.md task 612) —
//!    never an invented builder. The workspace's bounding precedent
//!    (per-host idle cap + idle timeout) lives in `hermes-agent`'s
//!    auxiliary client — a different crate; noted here, not asserted
//!    (cross-crate rot risk).
//! 4. Task 616's audit is pinned under the house phrase "no-replacement"
//!    (the wave-6 precedent, task 588): the banned replacement-marker
//!    substring cannot appear in this file's source, and the audit is the
//!    same deferred-work needle set over the crate's sources, comments
//!    stripped and test-gated code excluded.
//! 5. Task 619's typed mapping: the per-platform error-mapping functions
//!    are private, so the WIRE is the public caller path — the corpus's
//!    recorded error responses are driven through the real send/login
//!    calls over the scripted loopback, plus the unroutable loopback seam
//!    for `Transport` and the pre-wire local refusals. All five typed
//!    variants are driven per adapter.
//! 6. This file reads NOTHING from the environment (rollup task 347 pins
//!    the cross-file env-read count), so its loopback probes carry no
//!    proxy guard: a proxied environment fails the probes LOUDLY at the
//!    hit-count assertions, the honest failure mode.
//!
//! ## THE PLATFORM-6 DECISION TABLE (task 614)
//!
//! Published here and pinned row-by-row by
//! `task614_platform6_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 611 | thread-safe client reuse | one client per adapter (each built by the adapter's constructor); reuse is the trait's `&self` members plus the `Send + Sync` bound, proven by concurrent send/receive through one shared `Arc<AdapterRegistry>` over per-platform scripted loopbacks: every concurrent send delivers its own receipt, every poll returns the recorded update, wire counts are exact and no server ever sees another platform's route |
//! | 612 | connection pooling bounded | the pooling that exists is the HTTP stack's default: keep-alive reuse is pinned live (sequential sends ride ONE pooled connection per adapter client, retained across another platform's burst); NO pool bound exists in the crate — the missing knobs are pinned absent by source scan and owned as a gap (Buffy, vibe.md task 612), with matrix's per-request sync timeout the only explicit bound |
//! | 613 | platform-6 fixtures replay without network | the platform-6 corpus (committed JSON under tests/fixtures/wave7_platforms/ with its command notes beside it) carries six recorded steps; they replay through the real adapters' wire paths (getUpdates, chat.postMessage, matrix r0 send, POST channels message, editMessageText, deleteMessage) over 127.0.0.1-only scripted listeners; every receipt equals the corpus body field-for-field and the flat fixture set is untouched |
//! | 614 | snapshot the platform-6 decision table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams (client census, fixture dirs, changelog markers, the unroutable seam, the impl census) |
//! | 615 | no adapter claims support without a real caller | the contract declares exactly seven `&self` members, exactly the four real adapters plus the cfg(test) audit double implement it, the 18 entry-only platforms refuse at the registry, an empty config yields credentials for none, every blocked surface refuses TYPED (driven here), and this file's replay/concurrency tests are the real callers named as cross-pins |
//! | 616 | no-replacement audit for platform-6 code | every crate source (comments stripped, test-gated code excluded) plus this file is free of deferred-work and scripted-replacement markers; the stripper and the cfg(test) split are proven load-bearing; the landed security and metrics surfaces stay wired |
//! | 617 | secret scan for platform-6 fixtures | the platform-6 corpus and its command notes, this file's recorded wire bodies and the file itself are credential-free; the scanner is proven with runtime-assembled positive controls and marker-spared negative controls; no environment reads |
//! | 618 | platform-6 limits and residual risks | documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test |
//! | 619 | adapter errors typed per platform | the corpus's nineteen recorded error responses are driven through each adapter's real wire path over the scripted loopback (the arming matrix login rides this file's own recorded constant, since fixture files may carry no credential-shaped key): all five typed variants surface per adapter, with each platform's OWN retry-after carrier (telegram body parameter, slack Retry-After header, discord body float, matrix retry_after_ms) and its OWN class divergences (slack's HTTP 404 is InvalidInput; matrix's errcode wins over the status code); the unroutable seam types every adapter's transport failures |
//! | 620 | changelog entry for the platform-6 edges | the entry is added to the repo-root CHANGELOG.md under [Unreleased], newest-first above the wave-five-b entry, naming this file and the fixture dir, with the pool-bounding gap owned — and pinned here so it cannot silently rot |
//!
//! ## ABSENT-BUT-PINNED (why no ignored gap test this wave)
//!
//! Unlike wave 4 (task 473), nothing here needed an ignored gap: the
//! pool-bounding absence (task 612) is observable as a source-audit
//! absence plus live keep-alive behavior, and every other surface this
//! wave names is real and driven, so all of this file's pins RUN. The day
//! any absent surface lands (a pool builder, a shared client, a
//! `with_base_url` on matrix), its pin fails loudly and the row must be
//! revisited.
//!
//! ## Limits (task 618)
//!
//! - One client per adapter instance: the crate has no shared or global
//!   client; two adapters never share a pool (pinned live: two adapter
//!   clients hold two distinct pooled connections against one server).
//! - The pool bound is reqwest's default: the crate configures no pool
//!   knob; the only explicit bound in the crate is matrix's per-request
//!   sync timeout; the bounding gap is owned (Buffy, vibe.md task 612).
//! - The reuse and mapping proofs are loopback-only: the scripted
//!   listeners replay recorded bodies; no real platform is involved.
//! - The platform-6 corpus is a committed snapshot: its bodies rot the
//!   moment the adapters' wire shapes change; the replay and mapping
//!   tests fail loudly then.
//! - The changelog entry is this wave's own edit to the repo-root file,
//!   pinned by this file's task-620 test; ownership of CHANGELOG.md stays
//!   with the integrator for later waves.
//! - The crate's dev-deps are empty: no test-only crates are reachable,
//!   and cross-crate pins stay fs-channel source audits.
//! - No packet leaves the machine; this file reads no environment
//!   variables (one compile-time manifest read only).
//!
//! ## Residual risks (task 618)
//!
//! - Idle connections are unbounded per host (the HTTP stack's default):
//!   a long-lived process cycling many hosts can accumulate idle sockets
//!   until the owned bounding gap lands.
//! - No explicit connect timeout exists on any adapter client; the
//!   blocking client's default total timeout (30s) is unpinned here —
//!   pinning it would need a hung peer and a 30-second sleep.
//! - Matrix outbound `send` carries no Authorization header (the
//!   wave-five residual risk, re-observed this wave); a real homeserver
//!   refuses it — the fix is a source change, out of scope for a
//!   test-only wave.
//! - Matrix `receive`/`upload_media`/`download_media` build their paths
//!   through `url()` and then pass a second `_matrix/client/r0` prefix:
//!   the doubled prefix is pinned verbatim on this file's recorded wire
//!   log; against a real homeserver those routes would refuse until
//!   fixed.
//! - The keep-alive reuse proof depends on the HTTP client's pooling
//!   behavior: a client change that disables reuse fails the pin loudly
//!   (the honest direction), but the pin then documents a behavior, not a
//!   contract.
//! - The corpus bodies are a snapshot; the decision table is a snapshot;
//!   the sentinels in tasks 614–617 catch the rot.
//! - Concurrent metrics snapshots are approximations by design (the
//!   crate's own doc); this file's concurrency pins read the wire logs,
//!   not the metrics, and so inherit none of that caveat.
//!
//! Task map: Task 611 — concurrent send/receive through the shared
//! adapters behind one `Arc<AdapterRegistry>` over per-platform loopbacks,
//! plus the one-client-per-adapter source pin (one test). Task 612 —
//! keep-alive pool reuse pinned live, the missing pool bounding pinned
//! absent and owned (one test). Task 613 — the platform-6 corpus replays
//! through the real wire paths without network (one test). Task 614 — the
//! platform-6 decision table, published and pinned (one test). Task 615 —
//! no adapter claims support without a real caller (one test). Task 616 —
//! the no-replacement audit over the crate's sources (one test). Task 617
//! — the secret scan for the platform-6 fixtures (one test). Task 618 —
//! limits and residual risks, documented and pinned (one test). Task 619
//! — per-platform typed error mapping driven over the wire plus the
//! unroutable seam (one test). Task 620 — the changelog entry added and
//! pinned (one test).

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, MediaId, MediaKind, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{RetryPolicy, TelegramAdapter, NAME};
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
/// (the marker convention spares it in the task-617 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "611000000:PlAnT-w7-test-only"; // secret-scan: allow (planted synthetic)

/// This wave's conversations (one per platform family).
const TG_CHAT_611: &str = "-61100";
const SL_CHAT_611: &str = "C61100";
const DC_CHAT_611: &str = "61130";
const MX_ROOM_611: &str = "!w611:example.org";
const TG_CHAT_613: &str = "-61300";
const SL_CHAT_613: &str = "C61300";
const DC_CHAT_613: &str = "61330";
const MX_ROOM_613: &str = "!w613:example.org";
const TG_CHAT_619: &str = "-61900";
const MX_ROOM_619: &str = "!w619:example.org";

/// The body the listeners serve once their script is exhausted: a counting
/// assertion fails loudly instead of silently draining the wrong slot.
const SCRIPT_EXHAUSTED_BODY: &str = r#"{"ok":false,"description":"wave7 script exhausted"}"#;

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-617 secret scan.
// ---------------------------------------------------------------------------

/// Task 611's telegram script: one send receipt and one getUpdates page.
const TG_SEND_OK_611: &str = r#"{"ok":true,"result":{"message_id":61111,"chat":{"id":-61100,"type":"supergroup"},"date":1700061111,"text":"concurrent probe"}}"#;
const TG_UPDATES_OK_611: &str = r#"{"ok":true,"result":[{"update_id":61190,"message":{"message_id":6190,"from":{"id":61,"is_bot":false,"first_name":"Ada"},"chat":{"id":-61100,"type":"supergroup"},"date":1700061190,"text":"concurrent poll"}}]}"#;

/// Task 611's slack, discord and matrix bodies.
const SL_SEND_OK_611: &str = r#"{"ok":true,"ts":"1700061111.000100","channel":"C61100"}"#;
const DC_SEND_OK_611: &str = r#"{"id":"61112","channel_id":"61130","content":"concurrent probe"}"#;
const MX_LOGIN_OK_611: &str = r#"{"user_id":"@w7:example.org","access_token":"synth-mx-w7-token"}"#;
const MX_SEND_OK_611: &str = r#"{"event_id":"$ev611:example.org"}"#;
const MX_SYNC_OK_611: &str = r#"{"rooms":{"join":{"!w611:example.org":{"timeline":{"events":[{"type":"m.room.message","event_id":"$ev6119:example.org","sender":"@ada:example.org","content":{"body":"concurrent poll"}}]}}}}}"#;

/// Task 612's shared-server bodies (one server, two adapter clients).
const TG_SEND_OK_612: &str = r#"{"ok":true,"result":{"message_id":61221,"chat":{"id":-61100,"type":"supergroup"},"date":1700061221,"text":"pool probe"}}"#;
const SL_SEND_OK_612: &str = r#"{"ok":true,"ts":"1700061221.000100","channel":"C61100"}"#;

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace root (the repo root, where CHANGELOG.md lives).
fn workspace_dir() -> PathBuf {
    crate_dir().join("..").join("..")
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
/// is audited (the adapters' test modules hold recorded fixtures).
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
/// platform-6 corpus lives in its own directory and does not move this pin
/// (task 613).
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

/// The platform-6 fixture files (sorted for determinism): everything under
/// `tests/fixtures/wave7_platforms/` — the corpus and its command notes.
fn wave7_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave7_platforms");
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

/// The platform-6 corpus, loaded fresh by each test that needs it.
fn load_corpus() -> Platform6Corpus {
    let paths = wave7_fixture_paths();
    let path = paths
        .iter()
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .unwrap_or_else(|| panic!("fixtures: the platform-6 corpus is missing"));
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("fixtures: the platform-6 corpus is real JSON")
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

/// The five classes every adapter must be able to surface (task 619).
const ALL_CLASSES: [&str; 5] = [
    "auth",
    "not_found",
    "rate_limited",
    "invalid_input",
    "transport",
];

// ---------------------------------------------------------------------------
// The scripted loopback listeners (the code under test is the REAL adapter;
// the listeners only replay recorded wire bodies). Bind 127.0.0.1:0 —
// host-local, ephemeral, nothing egresses. NO proxy guard: task 347 pins
// the environment-read count across the platform test files, so this file
// reads nothing from the environment; a proxied environment fails the
// probes LOUDLY at the hit-count assertions (the honest failure mode),
// never silently.
// ---------------------------------------------------------------------------

/// A request observed by a listener: the raw first line and the body.
#[derive(Debug, Clone)]
struct RequestRecord {
    request_line: String,
    body: String,
}

/// Extra response headers (the per-platform retry-after carriers).
type ExtraHeaders = Vec<(String, String)>;

/// A consumed script: one (status, body, extra headers) triple per request.
type Script = Vec<(u16, String, ExtraHeaders)>;

/// The shared request log a listener hands back to its test.
type WireLog = Arc<Mutex<Vec<RequestRecord>>>;

impl RequestRecord {
    fn path(&self) -> &str {
        self.request_line.split_whitespace().nth(1).unwrap_or("")
    }
}

/// Bind an ephemeral loopback listener that answers each connection on its
/// OWN thread (safe under concurrency) with the first route whose path
/// fragment the request line contains. Routes repeat: a route server serves
/// the same body to every matching request, so concurrent senders and
/// pollers interleave freely. Unmatched requests get a sentinel 599 so a
/// counting assertion fails loudly.
fn route_loopback(routes: Vec<(&'static str, u16, String)>) -> (String, Arc<AtomicUsize>, WireLog) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let routes: Arc<Vec<(&'static str, u16, String)>> = Arc::new(routes);
    let log: Arc<Mutex<Vec<RequestRecord>>> = Arc::new(Mutex::new(Vec::new()));
    let hits_thread = hits.clone();
    let log_thread = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(_) => break,
            };
            hits_thread.fetch_add(1, Ordering::SeqCst);
            let routes = routes.clone();
            let log = log_thread.clone();
            std::thread::spawn(move || {
                let record = drain_and_record(&mut stream);
                log.lock().expect("log lock").push(record.clone());
                let (status, body) = routes
                    .iter()
                    .find(|(fragment, _, _)| record.path().contains(fragment))
                    .map(|(_, s, b)| (*s, b.clone()))
                    .unwrap_or((599, SCRIPT_EXHAUSTED_BODY.to_string()));
                respond_and_close(&mut stream, status, &body, &[]);
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

/// Bind an ephemeral loopback listener that serves a CONSUMED script: each
/// connection gets the next (status, body, extra headers) triple, in order.
/// Scripts are driven sequentially (one request per send), so the order is
/// deterministic. The extra headers carry the per-platform retry-after
/// carriers (slack's `Retry-After`). Extra connections get a sentinel 599.
fn scripted_loopback(script: Script) -> (String, Arc<AtomicUsize>, WireLog) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<(u16, String, ExtraHeaders)>>> =
        Arc::new(Mutex::new(script.into()));
    let log: WireLog = Arc::new(Mutex::new(Vec::new()));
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
            let (status, body, extra) = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or((599, SCRIPT_EXHAUSTED_BODY.to_string(), Vec::new()));
            let record = drain_and_record(&mut stream);
            log_thread.lock().expect("log lock").push(record);
            respond_and_close(&mut stream, status, &body, &extra);
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

/// Bind an ephemeral loopback listener that KEEPS each connection alive:
/// one connection serves request after request (HTTP/1.1 keep-alive, no
/// `Connection: close`), so a client whose transport pools connections
/// rides one socket across sequential sends. Returns the base URL, the
/// ACCEPTED-connection counter, the served-request counter and the log.
fn keepalive_loopback(
    routes: Vec<(&'static str, u16, String)>,
) -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>, WireLog) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let connections = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(AtomicUsize::new(0));
    let routes: Arc<Vec<(&'static str, u16, String)>> = Arc::new(routes);
    let log: WireLog = Arc::new(Mutex::new(Vec::new()));
    let log_thread = log.clone();
    let requests_thread = requests.clone();
    let connections_thread = connections.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(_) => break,
            };
            connections_thread.fetch_add(1, Ordering::SeqCst);
            let routes = routes.clone();
            let log = log_thread.clone();
            let requests = requests_thread.clone();
            std::thread::spawn(move || {
                while let Some(record) = read_request(&mut stream) {
                    requests.fetch_add(1, Ordering::SeqCst);
                    log.lock().expect("log lock").push(record.clone());
                    let (status, body) = routes
                        .iter()
                        .find(|(fragment, _, _)| record.path().contains(fragment))
                        .map(|(_, s, b)| (*s, b.clone()))
                        .unwrap_or((599, SCRIPT_EXHAUSTED_BODY.to_string()));
                    let head = format!(
                        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                        reason_phrase(status),
                        body.len()
                    );
                    if stream.write_all(head.as_bytes()).is_err()
                        || stream.write_all(body.as_bytes()).is_err()
                        || stream.flush().is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    (
        format!("http://127.0.0.1:{port}"),
        connections,
        requests,
        log,
    )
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

fn respond_and_close(stream: &mut TcpStream, status: u16, body: &str, extra: &[(String, String)]) {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        reason_phrase(status),
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Read the request head plus exactly `Content-Length` body bytes before
/// acting, so the client's exchange is clean (a response written while a
/// request body is still unread can be lost to a connection reset), and
/// record the request line + body. Same contract as wave-4's drainer;
/// `None` means the peer closed the socket.
fn read_request(stream: &mut TcpStream) -> Option<RequestRecord> {
    let mut data: Vec<u8> = Vec::with_capacity(1024);
    let mut buf = [0u8; 2048];
    let head_end = loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return None,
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
    Some(RequestRecord {
        request_line,
        body: String::from_utf8_lossy(&body).to_string(),
    })
}

/// The close-per-connection drainer: one request, then the connection is
/// done. Same contract as wave-4's drainer; an already-closed socket yields
/// an empty record (the counting assertions fail loudly downstream).
fn drain_and_record(stream: &mut TcpStream) -> RequestRecord {
    read_request(stream).unwrap_or(RequestRecord {
        request_line: String::new(),
        body: String::new(),
    })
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

/// An outbound message with one media attachment (drives the adapters'
/// pre-wire typed refusals in task 619).
fn with_media(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![media_upload()],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// One media attachment (drives the upload paths in tasks 615 and 619).
fn media_upload() -> MediaUpload {
    MediaUpload {
        kind: MediaKind::Image,
        data: vec![1, 2, 3],
        filename: "synth-file-w7.png".into(),
    }
}

// ---------------------------------------------------------------------------
// Task 612's gap ledger entry (machine-readable half; serde-pinned)
// ---------------------------------------------------------------------------

/// One owned gap: what is missing, what reality IS, who owns the fix, and
/// the decision that pins the ownership.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct GapPin {
    gap: String,
    reality: String,
    owner: String,
    decision: String,
}

/// The connection-pool bounding gap (task 612): the crate configures no
/// pool knob on any adapter client; the pools are the HTTP stack's
/// defaults. The fix is a production change (a client builder), which a
/// test-only wave must not invent.
fn pool_bounding_gap() -> GapPin {
    GapPin {
        gap: concat!(
            "no connection-pool bounding is configured on any adapter client: ",
            "no per-host idle cap, no idle timeout, no connect timeout"
        )
        .into(),
        reality: concat!(
            "each of the four adapters builds its own blocking HTTP client from ",
            "the bare constructor: pooled by the client's defaults (keep-alive ",
            "reuse per client, idle connections unbounded per host), and matrix's ",
            "per-request sync timeout is the crate's only explicit bound"
        )
        .into(),
        owner: "Buffy".into(),
        decision: concat!(
            "vibe.md V61 task 612 — a production change is required; ",
            "this test-only wave pins the gap instead of inventing a builder"
        )
        .into(),
    }
}

// ---------------------------------------------------------------------------
// Task 614 — the platform-6 decision table (machine-readable half)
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

/// The machine-readable half of the docs table (task 614). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 611,
            decision: "thread-safe client reuse".into(),
            answer: "one client per adapter (each built by the adapter's constructor); reuse is \
                     the trait's &self members plus the Send + Sync bound, proven by concurrent \
                     send/receive through one shared Arc<AdapterRegistry> over per-platform \
                     scripted loopbacks: every concurrent send delivers its own receipt, every \
                     poll returns the recorded update, wire counts are exact and no server ever \
                     sees another platform's route"
                .into(),
            pinned_by: vec!["task611_shared_adapter_client_reuse_is_thread_safe".into()],
        },
        DecisionRow {
            task: 612,
            decision: "connection pooling bounded".into(),
            answer: "the pooling that exists is the HTTP stack's default: keep-alive reuse is \
                     pinned live (sequential sends ride ONE pooled connection per adapter \
                     client, retained across another platform's burst); NO pool bound exists in \
                     the crate — the missing knobs are pinned absent by source scan and owned as \
                     a gap (Buffy, vibe.md task 612), with matrix's per-request sync timeout the \
                     only explicit bound"
                .into(),
            pinned_by: vec!["task612_pool_reuse_pinned_live_and_bounding_gap_owned".into()],
        },
        DecisionRow {
            task: 613,
            decision: "platform-6 fixtures replay without network".into(),
            answer: "the platform-6 corpus (committed JSON under tests/fixtures/wave7_platforms/ \
                     with its command notes beside it) carries six recorded steps; they replay \
                     through the real adapters' wire paths (getUpdates, chat.postMessage, matrix \
                     r0 send, POST channels message, editMessageText, deleteMessage) over \
                     127.0.0.1-only scripted listeners; every receipt equals the corpus body \
                     field-for-field and the flat fixture set is untouched"
                .into(),
            pinned_by: vec![
                "task613_platform6_fixtures_replay_through_real_wire_paths_without_network".into(),
            ],
        },
        DecisionRow {
            task: 614,
            decision: "snapshot the platform-6 decision table".into(),
            answer: "this table: published in the module docs, mirrored in the machine-readable \
                     half, serde-pinned, and re-checked against the real seams (client census, \
                     fixture dirs, changelog markers, the unroutable seam, the impl census)"
                .into(),
            pinned_by: vec!["task614_platform6_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 615,
            decision: "no adapter claims support without a real caller".into(),
            answer: "the contract declares exactly seven &self members, exactly the four real \
                     adapters plus the cfg(test) audit double implement it, the 18 entry-only \
                     platforms refuse at the registry, an empty config yields credentials for \
                     none, every blocked surface refuses TYPED (driven here), and this file's \
                     replay/concurrency tests are the real callers named as cross-pins"
                .into(),
            pinned_by: vec!["task615_no_adapter_claims_support_without_a_real_caller".into()],
        },
        DecisionRow {
            task: 616,
            decision: "no-replacement audit for platform-6 code".into(),
            answer: "every crate source (comments stripped, test-gated code excluded) plus this \
                     file is free of deferred-work and scripted-replacement markers; the \
                     stripper and the cfg(test) split are proven load-bearing; the landed \
                     security and metrics surfaces stay wired"
                .into(),
            pinned_by: vec!["task616_no_replacement_audit_for_platform6_sources".into()],
        },
        DecisionRow {
            task: 617,
            decision: "secret scan for platform-6 fixtures".into(),
            answer: "the platform-6 corpus and its command notes, this file's recorded wire \
                     bodies and the file itself are credential-free; the scanner is proven with \
                     runtime-assembled positive controls and marker-spared negative controls; \
                     no environment reads"
                .into(),
            pinned_by: vec!["task617_secret_scan_for_platform6_fixtures".into()],
        },
        DecisionRow {
            task: 618,
            decision: "platform-6 limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and re-checked \
                     against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task618_limits_and_residual_risks_documented_and_pinned".into()],
        },
        DecisionRow {
            task: 619,
            decision: "adapter errors typed per platform".into(),
            answer: "the corpus's nineteen recorded error responses are driven through each \
                     adapter's real wire path over the scripted loopback (the arming matrix \
                     login rides this file's own recorded constant, since fixture files may \
                     carry no credential-shaped key): all five typed variants surface per \
                     adapter, with each platform's OWN retry-after carrier (telegram body \
                     parameter, slack Retry-After header, discord body float, matrix \
                     retry_after_ms) and its OWN class divergences (slack's HTTP 404 is \
                     InvalidInput; matrix's errcode wins over the status code); the unroutable \
                     seam types every adapter's transport failures"
                .into(),
            pinned_by: vec!["task619_adapter_errors_typed_per_platform".into()],
        },
        DecisionRow {
            task: 620,
            decision: "changelog entry for the platform-6 edges".into(),
            answer: "the entry is added to the repo-root CHANGELOG.md under [Unreleased], \
                     newest-first above the wave-five-b entry, naming this file and the fixture \
                     dir, with the pool-bounding gap owned — and pinned here so it cannot \
                     silently rot"
                .into(),
            pinned_by: vec!["task620_changelog_entry_for_the_platform6_edges".into()],
        },
    ]
}

// ---------------------------------------------------------------------------
// Task 611 — thread-safe client reuse through the shared adapters.
// ---------------------------------------------------------------------------

/// Task 611: ONE registry behind an `Arc`, the four REAL adapters
/// registered, and concurrent send/receive driven through the shared
/// handles: three sender threads per platform (two sends each) plus two
/// poller threads each on telegram and matrix. Every concurrent send
/// delivers its own receipt, every poll returns the recorded update, the
/// wire counts are exact, every server sees only its own platform's
/// routes, and the source still carries exactly one client per adapter
/// behind the `Send + Sync` contract.
#[test]
fn task611_shared_adapter_client_reuse_is_thread_safe() {
    let (tg_url, tg_hits, tg_log) = route_loopback(vec![
        ("getUpdates", 200, TG_UPDATES_OK_611.into()),
        ("sendMessage", 200, TG_SEND_OK_611.into()),
    ]);
    let (sl_url, sl_hits, sl_log) =
        route_loopback(vec![("chat.postMessage", 200, SL_SEND_OK_611.into())]);
    let (dc_url, dc_hits, dc_log) =
        route_loopback(vec![("/channels/", 200, DC_SEND_OK_611.into())]);
    let (mx_url, mx_hits, mx_log) = route_loopback(vec![
        ("login", 200, MX_LOGIN_OK_611.into()),
        ("/sync", 200, MX_SYNC_OK_611.into()),
        ("/send/m.room.message/", 200, MX_SEND_OK_611.into()),
    ]);
    for url in [&tg_url, &sl_url, &dc_url, &mx_url] {
        assert!(
            url.starts_with("http://127.0.0.1:"),
            "every leg is host-local: {url}"
        );
    }
    assert!(tg_url != sl_url && sl_url != dc_url && dc_url != mx_url);

    // Matrix logs in FIRST (the adapter is `&mut` until armed), on its own
    // loopback route server.
    let mut mx = MatrixAdapter::new(mx_url.as_str());
    let access = mx
        .login("@w7:example.org", "synth-mx-w7-password")
        .expect("matrix login over its loopback");
    assert_eq!(access, "synth-mx-w7-token");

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
    registry
        .register(Box::new(DiscordAdapter::with_base_url(
            SYNTH_TOKEN,
            dc_url.as_str(),
        )))
        .expect("discord registers");
    registry.register(Box::new(mx)).expect("matrix registers");
    assert_eq!(registry.len(), 4);
    // ONE shared handle: every thread below calls `&self` methods through
    // this Arc — the compile-time half of the reuse claim.
    let registry = Arc::new(registry);

    const SENDERS_PER_PLATFORM: usize = 3;
    const SENDS_PER_SENDER: usize = 2;
    const POLLS_PER_PLATFORM: usize = 2;

    let mut workers = Vec::new();
    for (platform, chat) in [
        ("telegram", TG_CHAT_611),
        ("slack", SL_CHAT_611),
        ("discord", DC_CHAT_611),
        ("matrix", MX_ROOM_611),
    ] {
        for t in 0..SENDERS_PER_PLATFORM {
            let registry = registry.clone();
            workers.push(std::thread::spawn(move || {
                let adapter = registry.get(platform).expect("the shared adapter");
                for s in 0..SENDS_PER_SENDER {
                    let text = format!("concurrent probe {platform} t{t}s{s}");
                    let receipt = adapter
                        .send(&plain_to(chat, &text))
                        .unwrap_or_else(|e| panic!("{platform} t{t}s{s} must deliver: {e:?}"));
                    assert_eq!(receipt.platform, platform, "the receipt names its platform");
                    assert!(!receipt.message_id.is_empty());
                }
            }));
        }
    }
    // Concurrent polls ride the SAME shared adapters as the senders.
    for platform in ["telegram", "matrix"] {
        for p in 0..POLLS_PER_PLATFORM {
            let registry = registry.clone();
            workers.push(std::thread::spawn(move || {
                let adapter = registry.get(platform).expect("the shared adapter");
                let inbound = adapter
                    .receive(Duration::from_secs(0))
                    .unwrap_or_else(|e| panic!("{platform} poll {p} must return: {e:?}"));
                assert_eq!(inbound.len(), 1, "{platform} poll {p}: one recorded update");
                assert_eq!(inbound[0].platform, platform);
                assert_eq!(inbound[0].text, "concurrent poll");
            }));
        }
    }
    for worker in workers {
        worker.join().expect("every concurrent worker succeeds");
    }

    // Exact wire counts: telegram 6 sends + 2 polls, matrix 1 login + 6
    // sends + 2 syncs, slack/discord 6 sends each.
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        8,
        "telegram: 6 sends + 2 polls"
    );
    assert_eq!(sl_hits.load(Ordering::SeqCst), 6, "slack: 6 sends");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 6, "discord: 6 sends");
    assert_eq!(
        mx_hits.load(Ordering::SeqCst),
        9,
        "matrix: 1 login + 6 sends + 2 syncs"
    );

    // Every concurrent send crossed the wire with its own text: all
    // distinct sender texts are in the recorded request bodies.
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let sl_requests = sl_log.lock().expect("log lock").clone();
    let dc_requests = dc_log.lock().expect("log lock").clone();
    let mx_requests = mx_log.lock().expect("log lock").clone();
    let send_texts_of = |records: &[RequestRecord], field: &str| -> Vec<String> {
        records
            .iter()
            .filter_map(|r| serde_json::from_str::<serde_json::Value>(&r.body).ok())
            .filter_map(|v| v[field].as_str().map(String::from))
            .collect()
    };
    for (platform, records, field) in [
        ("telegram", &tg_requests, "text"),
        ("slack", &sl_requests, "text"),
        ("discord", &dc_requests, "content"),
    ] {
        let texts = send_texts_of(records, field);
        assert_eq!(texts.len(), 6, "{platform}: six recorded send bodies");
        for t in 0..SENDERS_PER_PLATFORM {
            for s in 0..SENDS_PER_SENDER {
                let expected = format!("concurrent probe {platform} t{t}s{s}");
                assert!(
                    texts.contains(&expected),
                    "{platform}: the concurrent text {expected:?} never crossed the wire"
                );
            }
        }
    }

    // No cross-talk: each server only ever saw its own platform's routes.
    assert!(tg_requests.iter().all(|r| r.path().contains("/bot")));
    assert!(tg_requests
        .iter()
        .all(|r| r.path().contains("sendMessage") || r.path().contains("getUpdates")));
    assert!(sl_requests
        .iter()
        .all(|r| r.path().contains("chat.postMessage")));
    assert!(dc_requests.iter().all(|r| r.path().contains("/channels/")));
    assert!(mx_requests.iter().all(|r| r.path().contains("_matrix")));

    // The matrix poll's recorded path carries the REAL wire shape — the
    // doubled `_matrix/client/r0` prefix the adapter builds today (see the
    // residual risks): pinned verbatim so the day it is fixed, this pin
    // fails loudly and the docs row is revisited.
    let sync_paths: Vec<&str> = mx_requests
        .iter()
        .map(|r| r.path())
        .filter(|p| p.contains("sync"))
        .collect();
    assert_eq!(sync_paths.len(), 2, "two recorded sync polls");
    for path in &sync_paths {
        assert!(
            path.contains(concat!("r0//_mat", "rix/client/r0/sync")),
            "the doubled r0 prefix is the REAL matrix sync path today: {path}"
        );
    }

    // SOURCE: one client per adapter, and the reuse surface is real — the
    // trait bounds the shared handles and every member takes `&self`.
    for file in ["telegram.rs", "discord.rs", "slack.rs", "matrix.rs"] {
        let src = fs::read_to_string(crate_dir().join("src").join(file))
            .unwrap_or_else(|e| panic!("audit: cannot read src/{file}: {e}"));
        let code = code_only(&src);
        assert_eq!(
            code.matches(concat!("reqwest::blocking::Cl", "ient::new()"))
                .count(),
            1,
            "{file}: exactly one client, built in the constructor"
        );
        assert_eq!(
            code.matches(concat!("client: reqwest::blocking::C", "lient,"))
                .count(),
            1,
            "{file}: exactly one client field"
        );
    }
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(
        adapter_src.contains("pub trait PlatformAdapter: Send + Sync"),
        "the shared-handle claim rests on the Send + Sync bound"
    );
    let start = adapter_src
        .find("pub trait PlatformAdapter")
        .expect("the adapter contract");
    let end = start
        + adapter_src[start..]
            .find("pub struct MediaId")
            .expect("the item after the trait block");
    let trait_block = strip_line_comments(&adapter_src[start..end]);
    assert_eq!(
        trait_block.matches("&mut self").count(),
        0,
        "no member needs &mut self — every member is callable through a shared handle"
    );
}

// ---------------------------------------------------------------------------
// Task 612 — connection pooling: the reuse is real, the bound is absent.
// ---------------------------------------------------------------------------

/// Task 612: the pooling that exists is pinned LIVE — five sequential
/// telegram sends ride ONE pooled keep-alive connection (retained across a
/// three-send slack burst on the same server), and the two adapter clients
/// hold TWO distinct connections (per-adapter clients, never shared). The
/// bounding that does NOT exist is pinned as an owned gap: a source scan
/// proves no pool knob is configured anywhere in the crate, the gap ledger
/// row is serde-pinned with its owner and decision, and matrix's
/// per-request sync timeout is the crate's only explicit bound.
#[test]
fn task612_pool_reuse_pinned_live_and_bounding_gap_owned() {
    // ONE loopback server, TWO adapter clients: telegram and slack both
    // point at it; the routes tell the two wire shapes apart.
    let (url, connections, requests, log) = keepalive_loopback(vec![
        ("sendMessage", 200, TG_SEND_OK_612.into()),
        ("chat.postMessage", 200, SL_SEND_OK_612.into()),
    ]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());

    // Phase 1: five sequential telegram sends. If the client pools, they
    // all ride one socket.
    for _ in 0..5 {
        let receipt = tg
            .send(&plain_to(TG_CHAT_611, "pool probe"))
            .expect("pooled send delivers");
        assert_eq!(receipt.message_id, "61221");
    }
    assert_eq!(requests.load(Ordering::SeqCst), 5);
    assert_eq!(
        connections.load(Ordering::SeqCst),
        1,
        "five sequential sends must ride ONE pooled connection"
    );

    // Phase 2: a three-send slack burst — slack's client is a DIFFERENT
    // client, so it opens its OWN pooled connection.
    for _ in 0..3 {
        sl.send(&plain_to(SL_CHAT_611, "pool probe"))
            .expect("slack's pooled send delivers");
    }
    assert_eq!(requests.load(Ordering::SeqCst), 8);
    assert_eq!(
        connections.load(Ordering::SeqCst),
        2,
        "per-adapter clients: two adapters, two pools, never shared"
    );

    // Phase 3: telegram again — the IDLE connection from phase 1 was
    // retained by the pool and is reused (no third telegram connection).
    for _ in 0..2 {
        tg.send(&plain_to(TG_CHAT_611, "pool probe"))
            .expect("the retained connection serves again");
    }
    assert_eq!(requests.load(Ordering::SeqCst), 10);
    assert_eq!(
        connections.load(Ordering::SeqCst),
        2,
        "idle pooled connections are retained, not torn down"
    );

    // The recorded bodies are the two adapters' own shapes, nothing else.
    let records = log.lock().expect("log lock").clone();
    assert_eq!(records.len(), 10);
    assert_eq!(
        records
            .iter()
            .filter(|r| r.path().contains("sendMessage"))
            .count(),
        7,
        "seven telegram sends"
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r.path().contains("chat.postMessage"))
            .count(),
        3,
        "three slack sends"
    );

    // THE GAP (asserted-absent, owned): no pool knob exists anywhere in the
    // crate's production code.
    let knob_needles = [
        concat!("pool_max_idle_", "per_host"),
        concat!("pool_idle_", "timeout"),
        concat!("Cl", "ientBuilder"),
        concat!("connect_", "timeout"),
    ];
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in knob_needles {
            assert!(
                !code.contains(needle),
                "gap re-check (task 612): {} contains {needle:?} — the bounding gap landed; \
                 re-pin the row",
                path.display()
            );
        }
    }
    // The one explicit bound the crate DOES have: matrix's per-request
    // sync timeout, exactly once in production code.
    let matrix_code = code_only(
        &fs::read_to_string(crate_dir().join("src").join("matrix.rs"))
            .expect("matrix.rs is part of the audited tree"),
    );
    assert_eq!(
        matrix_code.matches(concat!(".time", "out(")).count(),
        1,
        "matrix's per-request sync timeout is the crate's only explicit bound"
    );

    // The gap ledger row: serde-pinned, owner-held, decision-referenced.
    let gap = pool_bounding_gap();
    let snapshot = serde_json::to_string(&gap).expect("the gap row serializes");
    let restored: GapPin = serde_json::from_str(&snapshot).expect("the gap row restores");
    assert_eq!(gap, restored);
    assert!(!gap.gap.is_empty() && !gap.reality.is_empty());
    assert_eq!(gap.owner, "Buffy", "the production fix is Buffy's to land");
    assert!(
        gap.decision.contains("task 612"),
        "the decision names its task"
    );
}

// ---------------------------------------------------------------------------
// Task 613 — the platform-6 corpus replays through the real wire paths.
// ---------------------------------------------------------------------------

/// The corpus types (serde-loaded from the committed JSON).
#[derive(Debug, Deserialize)]
struct Platform6Corpus {
    corpus: String,
    replay_steps: Vec<ReplayStep>,
    error_scripts: Vec<ErrorScript>,
}

#[derive(Debug, Deserialize)]
struct ReplayStep {
    step: u32,
    platform: String,
    kind: String,
    body: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct ErrorScript {
    platform: String,
    kind: String,
    status: u16,
    #[serde(default)]
    headers: HashMap<String, String>,
    body: serde_json::Value,
}

impl ErrorScript {
    fn extra_headers(&self) -> Vec<(String, String)> {
        self.headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// Task 613: the committed platform-6 corpus — six recorded steps covering
/// one full cross-platform arc — replays through the REAL adapters' wire
/// paths over 127.0.0.1-only scripted listeners, every receipt equal to the
/// corpus body field-for-field, the wire log exact, and the older fixture
/// sets untouched (the flat set still the three V4-era updates, the wave-6
/// arc still its single document).
#[test]
fn task613_platform6_fixtures_replay_through_real_wire_paths_without_network() {
    // (1) The older fixture sets are untouched: the flat set is still the
    // three V4-era telegram updates (task 475's pin, restated), the
    // wave-6 arc is still its single document.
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
    let wave6_dir = crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave6_multiplatform");
    let wave6_files: Vec<String> = fs::read_dir(&wave6_dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", wave6_dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        wave6_files,
        ["multiplatform6_arc.json".to_string()],
        "the wave-6 arc fixture moved — the wave-6 docs must be re-pinned consciously"
    );

    // (2) The platform-6 fixture dir: exactly the corpus and its command
    // notes (own subdirectory, per the batch-6 convention).
    let paths = wave7_fixture_paths();
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "platform6_commands.md".to_string(),
            "platform6_corpus.json".to_string(),
        ],
        "the platform-6 fixture dir holds exactly the corpus and its command notes"
    );

    // (3) Parse the corpus: six steps, numbered 1..=6, covering the arc's
    // (platform, kind) pairs.
    let corpus = load_corpus();
    assert!(
        corpus.corpus.contains("platform-6"),
        "the corpus must name its wave corpus: {}",
        corpus.corpus
    );
    assert_eq!(
        corpus.replay_steps.len(),
        6,
        "the arc is six recorded steps"
    );
    let step_numbers: Vec<u32> = corpus.replay_steps.iter().map(|s| s.step).collect();
    assert_eq!(
        step_numbers,
        [1, 2, 3, 4, 5, 6],
        "the arc's steps are numbered 1..=6 in order"
    );
    let expected_steps = [
        ("telegram", "inbound_update"),
        ("slack", "send_receipt"),
        ("matrix", "send_event"),
        ("discord", "send_receipt"),
        ("telegram", "edit_receipt"),
        ("telegram", "delete_ack"),
    ];
    for (platform, kind) in expected_steps {
        assert!(
            corpus
                .replay_steps
                .iter()
                .any(|s| s.platform == platform && s.kind == kind),
            "the arc must carry the {platform}/{kind} step"
        );
    }
    let step = |platform: &str, kind: &str| -> serde_json::Value {
        corpus
            .replay_steps
            .iter()
            .find(|s| s.platform == platform && s.kind == kind)
            .unwrap_or_else(|| panic!("the arc lacks the {platform}/{kind} step"))
            .body
            .clone()
    };
    let inbound = step("telegram", "inbound_update");
    let sl_receipt = step("slack", "send_receipt");
    let mx_event = step("matrix", "send_event");
    let dc_receipt = step("discord", "send_receipt");
    let tg_edit_receipt = step("telegram", "edit_receipt");
    let tg_delete_ack = step("telegram", "delete_ack");

    // (4) Replay through the REAL wire paths. The inbound update is wrapped
    // in the getUpdates envelope at serve time (task 475's pattern; the
    // fixture bytes stay untouched on disk).
    let (tg_url, tg_hits, tg_log) = route_loopback(vec![
        (
            "getUpdates",
            200,
            json!({"ok": true, "result": [inbound]}).to_string(),
        ),
        ("editMessageText", 200, tg_edit_receipt.to_string()),
        ("deleteMessage", 200, tg_delete_ack.to_string()),
    ]);
    let (sl_url, sl_hits, sl_log) =
        route_loopback(vec![("chat.postMessage", 200, sl_receipt.to_string())]);
    let (mx_url, mx_hits, _mx_log) =
        route_loopback(vec![("/send/m.room.message/", 200, mx_event.to_string())]);
    let (dc_url, dc_hits, dc_log) =
        route_loopback(vec![("/channels/", 200, dc_receipt.to_string())]);

    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());
    let mx = MatrixAdapter::new(mx_url.as_str());
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());

    // Step 1: the source update arrives over the real receive path, exactly
    // as the corpus recorded it.
    let received = tg.receive(Duration::from_secs(0)).expect("replay receive");
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].platform, NAME);
    assert_eq!(received[0].chat, TG_CHAT_613);
    assert_eq!(received[0].message_id, "6101");
    let inbound_text = received[0].text.clone();
    assert_eq!(inbound_text, "relay: the platform-6 arc is live");

    // Step 2: forward to slack — the receipt equals the corpus body.
    let forwarded = sl
        .send(&plain_to(SL_CHAT_613, &inbound_text))
        .expect("replay slack send");
    assert_eq!(
        forwarded.message_id,
        sl_receipt["ts"].as_str().expect("corpus ts"),
        "the corpus's slack receipt is what the wire returned"
    );
    assert_eq!(
        forwarded.chat,
        sl_receipt["channel"].as_str().expect("corpus channel"),
    );
    assert_eq!(forwarded.chat, SL_CHAT_613);

    // Step 3: the matrix leg — the event id equals the corpus body.
    let mx_sent = mx
        .send(&plain_to(MX_ROOM_613, &inbound_text))
        .expect("replay matrix send");
    assert_eq!(
        mx_sent.message_id,
        mx_event["event_id"].as_str().expect("corpus event_id"),
        "the corpus's matrix event id is what the wire returned"
    );
    assert_eq!(mx_sent.chat, MX_ROOM_613);

    // Step 4: the discord leg — the receipt equals the corpus body.
    let dc_sent = dc
        .send(&plain_to(DC_CHAT_613, &inbound_text))
        .expect("replay discord send");
    assert_eq!(
        dc_sent.message_id,
        dc_receipt["id"].as_str().expect("corpus id"),
        "the corpus's discord receipt is what the wire returned"
    );
    assert_eq!(
        dc_sent.chat,
        dc_receipt["channel_id"]
            .as_str()
            .expect("corpus channel_id"),
    );
    assert_eq!(dc_sent.chat, DC_CHAT_613);

    // Step 5: the edit home on telegram — the corpus edit receipt is what
    // the wire returned.
    let target = MessageRef {
        platform: NAME.into(),
        chat: received[0].chat.clone(),
        message_id: received[0].message_id.clone(),
    };
    let edited = tg
        .edit(
            &target,
            &plain_to(TG_CHAT_613, "relay ack: platform-6 replay verified"),
        )
        .expect("replay edit");
    assert_eq!(
        edited.message_id,
        tg_edit_receipt["result"]["message_id"]
            .as_i64()
            .expect("corpus edit receipt message id")
            .to_string(),
        "the corpus's edit receipt is what the wire returned"
    );
    assert_eq!(edited.chat, TG_CHAT_613);

    // Step 6: the delete ack.
    tg.delete(&target).expect("replay delete");

    // (5) The wire log: every step rode its own real endpoint and the
    // counts are exact — one wire request per arc step.
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        3,
        "telegram: receive + edit + delete"
    );
    assert_eq!(sl_hits.load(Ordering::SeqCst), 1, "slack: one send");
    assert_eq!(mx_hits.load(Ordering::SeqCst), 1, "matrix: one send");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1, "discord: one send");
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let sl_requests = sl_log.lock().expect("log lock").clone();
    let dc_requests = dc_log.lock().expect("log lock").clone();
    assert!(tg_requests[0].path().contains("getUpdates"));
    assert!(tg_requests[1].path().ends_with("editMessageText"));
    assert!(tg_requests[2].path().ends_with("deleteMessage"));
    assert!(sl_requests[0].path().contains("chat.postMessage"));
    assert!(dc_requests[0].path().contains("/channels/61330/messages"));
    // The replayed payloads crossed verbatim: the slack and discord sends
    // both carry the corpus update's text.
    assert!(sl_requests[0].body.contains(&inbound_text));
    assert!(dc_requests[0].body.contains(&inbound_text));
}

// ---------------------------------------------------------------------------
// Task 614 — the platform-6 decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 614: the decision table is a real snapshot — ten rows, ids 611–620
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams.
#[test]
fn task614_platform6_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave7_platforms.rs");

    // Shape: ten rows, ids exactly 611..=620, in order.
    assert_eq!(table.len(), 10, "platform-6 covers exactly tasks 611-620");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (611..=620).collect();
    assert_eq!(ids, expected, "the table must cover 611-620 in order");

    // Every row: non-empty cells, and every named pinning test really
    // exists in this file (the docs table and the executable pin cannot
    // drift).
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
        docs.contains("## THE PLATFORM-6 DECISION TABLE (task 614)"),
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
    // - the 611/612 rows: one client per adapter, no shared client, no
    //   pool knobs;
    let mut client_count = 0;
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let count = code_only(&raw)
            .matches(concat!("reqwest::blocking::Cl", "ient::new()"))
            .count();
        client_count += count;
    }
    assert_eq!(
        client_count, 4,
        "the 611/612 rows rotted: the client census moved (expected one per real adapter)"
    );
    //
    // - the 613 row: the replay inputs exist;
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the 613 row's flat-set pin moved"
    );
    assert_eq!(
        wave7_fixture_paths().len(),
        2,
        "the 613 row's corpus and command notes moved"
    );
    //
    // - the 615 row: the impl census is unchanged;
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
        "the 615 row's impl census moved: adapter.rs's cfg(test) double plus the four real \
         adapters"
    );
    //
    // - the 619 row: the unroutable seam still types transport failures;
    let outage = MatrixAdapter::new(UNROUTABLE);
    let err = outage
        .send(&plain_to("!w614:example.org", "seam probe"))
        .expect_err("the unroutable seam must still refuse");
    assert_eq!(classify(&err), "transport", "the 619 row's seam moved");
    //
    // - the 620 row: the changelog entry exists;
    let changelog = fs::read_to_string(workspace_dir().join("CHANGELOG.md"))
        .expect("the 620 row: CHANGELOG.md must be readable");
    assert!(
        changelog.contains("Vibe platform hardening 6 (V61, tasks 611–620)"),
        "the 620 row rotted: the platform-6 changelog entry moved"
    );
    //
    // - the 616 row: the audited surfaces stay wired.
    let security_src = fs::read_to_string(crate_dir().join("src").join("security.rs"))
        .expect("security.rs is part of the audited tree");
    assert!(
        security_src.contains("pub fn verify_hmac_sha256"),
        "the 616 row's security sentinel moved"
    );
    let metrics_src = fs::read_to_string(crate_dir().join("src").join("metrics.rs"))
        .expect("metrics.rs is part of the audited tree");
    assert!(
        metrics_src.contains("pub struct DeliveryMetrics"),
        "the 616 row's metrics sentinel moved"
    );
}

// ---------------------------------------------------------------------------
// Task 615 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Task 615: no adapter claims support it cannot honor. (1) The trait block
/// declares exactly the seven real `&self` members and the `Send + Sync`
/// bound, and none of the absent ones. (2) The impl census is exactly the
/// four real adapters plus the cfg(test) audit double, production impls
/// above their test gates. (3) The registry is the only caller path: the
/// four real adapters are wired and reachable by name, the 18 entry-only
/// platforms refuse with the named blocker, and an empty config yields
/// credentials for none of the 22 entries. (4) Every claimed-blocked
/// surface refuses TYPED, driven here (no wire touch — the refusals happen
/// before any request). (5) The real callers are this file's own running
/// tests, named as cross-pins.
#[test]
fn task615_no_adapter_claims_support_without_a_real_caller() {
    // (1) The trait block: exactly seven members, all `&self`, bound
    // `Send + Sync`, none absent.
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
         event (task 614)"
    );
    assert_eq!(
        trait_block.matches("&mut self").count(),
        0,
        "every member must stay callable through a shared handle (task 611's reuse claim)"
    );
    for absent in [
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn po", "ol("),
    ] {
        assert!(
            !trait_block.contains(absent),
            "the contract grew {absent:?} — re-pin the task-615 decision"
        );
    }

    // (2) The impl census: exactly the four real adapters plus the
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

    // (3) The registry is the only caller path. The entry claims first:
    // each entry registers exactly once and names its OWN constant.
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

    // No invented credential source: an empty config yields None for every
    // platform — credentials enter only through real config tables.
    let empty = json!({});
    for &(name, _) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "{name}: no env fallback or default token may exist"
        );
    }

    // (4) Every claimed-blocked surface refuses TYPED (driven, not
    // asserted from source). The slack and discord inbound paths are named
    // blockers; the slack and discord multipart upload flows are named
    // blockers; matrix refuses unauthenticated polls locally; telegram's
    // upload_media refuses typed (the Bot API has no standalone upload
    // method — media rides send() as real multipart). All drives run
    // against the unroutable seam or pre-wire, so no request escapes.
    match SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE).receive(Duration::from_secs(0)) {
        Err(PlatformError::Transport(msg)) => assert!(
            msg.contains("webhook endpoint"),
            "slack's inbound blocker must name its blocker, got {msg:?}"
        ),
        other => panic!("slack receive must refuse Transport, got {other:?}"),
    }
    match SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE).upload_media(&media_upload()) {
        Err(PlatformError::Transport(msg)) => assert!(
            msg.contains("not wired"),
            "slack's upload blocker must name its blocker, got {msg:?}"
        ),
        other => panic!("slack upload must refuse Transport, got {other:?}"),
    }
    let discord = DiscordAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    match discord.receive(Duration::from_secs(0)) {
        Err(PlatformError::Transport(msg)) => assert!(
            msg.contains("websocket"),
            "discord's inbound blocker must name its blocker, got {msg:?}"
        ),
        other => panic!("discord receive must refuse Transport, got {other:?}"),
    }
    match discord.upload_media(&media_upload()) {
        Err(PlatformError::Transport(msg)) => assert!(
            msg.contains("multipart"),
            "discord's upload blocker must name its blocker, got {msg:?}"
        ),
        other => panic!("discord upload must refuse Transport, got {other:?}"),
    }
    let matrix_local = MatrixAdapter::new(UNROUTABLE);
    match matrix_local.receive(Duration::from_secs(0)) {
        Err(PlatformError::Auth(msg)) => assert!(
            msg.contains("not logged in"),
            "matrix's unauthenticated poll refusal must name its cause, got {msg:?}"
        ),
        other => panic!("matrix receive without login must refuse Auth, got {other:?}"),
    }
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    let refused = telegram
        .upload_media(&media_upload())
        .expect_err("telegram's upload_media must refuse (no standalone Bot API upload)");
    assert!(
        matches!(
            &refused,
            PlatformError::InvalidInput(m)
                if m == "telegram: no standalone media upload; attach media to send()"
        ),
        "telegram's upload refusal must stay the shipped typed refusal, got {refused:?}"
    );

    // (5) The real callers are this file's own running tests — the
    // concurrency (611), replay (613) and mapping (619) drives — named
    // here so the rows' behavioral halves cannot be dropped without
    // losing their pins.
    let this = include_str!("wave7_platforms.rs");
    for cross_pin in [
        "fn task611_shared_adapter_client_reuse_is_thread_safe()",
        "fn task613_platform6_fixtures_replay_through_real_wire_paths_without_network()",
        "fn task619_adapter_errors_typed_per_platform()",
    ] {
        assert!(
            this.contains(cross_pin),
            "the 615 row's behavioral cross-pin moved: {cross_pin}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 616 — the no-replacement audit for platform-6 code.
// ---------------------------------------------------------------------------

/// The deferred-work needles (task 616), assembled from two or more
/// fragments each so this file's source never contains one itself. The
/// batch wave's `skip` needle is excluded here with cause: matrix.rs's
/// serde attribute legitimately carries `skip_serializing_if`, a real
/// serde option, not a deferred-work marker.
const DEFERRED_WORK_NEEDLES: &[&str] = &[
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
    concat!("pla", "ceholder"),
];

/// Task 616: every crate source (comments stripped, test-gated code
/// excluded) plus this file is free of deferred-work and
/// scripted-replacement markers — every path that exists is a real path —
/// the stripper and the cfg(test) split are proven load-bearing, and the
/// sentinels keep the landed surfaces (security, metrics) wired.
#[test]
fn task616_no_replacement_audit_for_platform6_sources() {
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

    // The crate's sources: comments stripped, test-gated code excluded.
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in DEFERRED_WORK_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-replacement audit (task 616): {} contains {needle:?} in non-comment code \
                 — every path that exists must be a real path",
                path.display()
            );
        }
    }

    // This file too: the whole raw source (needles are assembled, so the
    // joined words cannot appear here — the scan proves it stays that way).
    let this = include_str!("wave7_platforms.rs");
    let this_lower = this.to_lowercase();
    for needle in DEFERRED_WORK_NEEDLES {
        assert!(
            !this_lower.contains(needle),
            "no-replacement audit (task 616): this file contains {needle:?} — reword it"
        );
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
    assert!(
        metrics_src.contains("pub fn record_sent") && metrics_src.contains("pub fn snapshot"),
        "the landed metrics surfaces must stay in place"
    );
}

// ---------------------------------------------------------------------------
// Task 617 — the secret scan for platform-6 fixtures.
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so `PlAnT`-style markers match too. The `secret-scan: allow`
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
/// prefix at a token boundary (so "task-611" never matches a k-shaped
/// needle) followed by at least `min_len` token characters.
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
    for (colon, _) in text.match_indices(':') {
        let before = &text[..colon];
        let after = &text[colon + 1..];
        let digits = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits >= 8
            && after.starts_with(aa)
            && after
                .chars()
                .skip(2)
                .take_while(|c| c.is_ascii_alphanumeric())
                .count()
                >= 30
        {
            return true;
        }
    }
    false
}

/// The credential patterns the scan looks for. Every needle is assembled
/// with `concat!` (two or more fragments) so the needle list never matches
/// this file's own source (the cross-file audit rule).
const SECRET_NEEDLES: &[(&str, usize)] = &[
    (concat!("s", "k-"), 16),      // model-provider-style keys
    (concat!("sk-an", "t-"), 16),  // model-provider agent keys
    (concat!("sk_li", "ve_"), 16), // payment live keys
    (concat!("xo", "xa-"), 16),    // chat token families
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16), // workspace app tokens
    (concat!("gh", "p_"), 16),  // forge personal access tokens
    (concat!("gh", "o_"), 16),
    (concat!("gh", "s_"), 16),
    (concat!("gh", "u_"), 16),
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // forge-lab PATs
    (concat!("sh", "pat_"), 16), // shop PATs
    (concat!("np", "m_"), 16),   // registry tokens
    (concat!("A", "KIA"), 16),   // cloud access-key ids
    (concat!("A", "SIA"), 16),
    (concat!("A", "Iza"), 16),                    // service key ids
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

/// Task 617: the platform-6 fixtures (the corpus and its command notes),
/// this file's recorded wire bodies and the file itself are
/// credential-free. Proof order: (1) positive controls (runtime-assembled,
/// so no live-shaped literal exists in this file's source); (2) negative
/// controls + the marker convention; (3) the platform-6 fixture dir (the
/// corpus parsed as JSON, both files scanned as text); (4) this file's
/// recorded bodies and the file itself; (5) no environment reads.
#[test]
fn task617_secret_scan_for_platform6_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled, so no live-shaped literal exists
    // in this file's source.
    let token_run = "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6";
    let probes = [
        format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("sk-an", "t-"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("sk_li", "ve_"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"),
        format!("{}{}", concat!("gh", "p_"), "0123456789abcdef"),
        format!("{}{}", concat!("gh", "s_"), "0123456789abcdef"),
        format!("{}{}", concat!("np", "m_"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "KIA"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "Iza"), "0123456789abcdef"),
        format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"),
        format!("{}:{}{}", "12345678", concat!("A", "A"), token_run),
    ];
    for probe in &probes {
        assert!(
            !scan_text(probe).is_empty(),
            "the scanner must flag a credential-shaped probe (first 8 chars: {})",
            &probe[..probe.len().min(8)]
        );
    }

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-611 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{} planted synthetic", probes[0]);
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );
    let allowed = format!(
        "{} {} planted",
        probes[0],
        concat!("secret-sc", "an: allow")
    );
    assert!(
        scan_text(&allowed).is_empty(),
        "the scan-allow marker line is spared"
    );

    // (3) The platform-6 fixture dir: the corpus parses as real JSON, both
    // files scan clean.
    let paths = wave7_fixture_paths();
    assert_eq!(
        paths.len(),
        2,
        "the platform-6 fixture dir must hold the corpus and its command notes"
    );
    for path in &paths {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            serde_json::from_str::<serde_json::Value>(&text).unwrap_or_else(|e| {
                panic!("secret scan: {} must be real JSON: {e}", path.display())
            });
        }
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 617): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) This file's recorded wire bodies and the file itself: same rule.
    for body in [
        TG_SEND_OK_611,
        TG_UPDATES_OK_611,
        SL_SEND_OK_611,
        DC_SEND_OK_611,
        MX_LOGIN_OK_611,
        MX_SEND_OK_611,
        MX_SYNC_OK_611,
        TG_SEND_OK_612,
        SL_SEND_OK_612,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "the recorded wire body must be credential-free (task 617)"
        );
    }
    let this = include_str!("wave7_platforms.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 617)"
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
// Task 618 — limits and residual risks, documented and pinned.
// ---------------------------------------------------------------------------

/// Task 618: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task618_limits_and_residual_risks_documented_and_pinned() {
    let this = include_str!("wave7_platforms.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 618)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 618)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "One client per adapter instance",
        "The pool bound is reqwest's default",
        "The reuse and mapping proofs are loopback-only",
        "The platform-6 corpus is a committed snapshot",
        "The changelog entry is this wave's own edit",
        "The crate's dev-deps are empty",
        "No packet leaves the machine",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    // Case-insensitive: the docs prose capitalizes list items.
    let docs_lower = docs.to_lowercase();
    for anchor in [
        "idle connections are unbounded per host",
        "no explicit connect timeout exists",
        "matrix outbound `send` carries no authorization header",
        "doubled prefix is pinned verbatim",
        "the keep-alive reuse proof depends on",
        "the corpus bodies are a snapshot",
        "the decision table is a snapshot",
    ] {
        assert!(
            docs_lower.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The client census the limits name: one client per adapter, no
    // shared client, no pool knobs.
    let sources = collect_source_files();
    let mut client_count = 0;
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        client_count += code_only(&raw)
            .matches(concat!("reqwest::blocking::Cl", "ient::new()"))
            .count();
    }
    assert_eq!(
        client_count, 4,
        "the documented one-client-per-adapter limit moved"
    );
    for needle in [
        concat!("pool_max_idle_", "per_host"),
        concat!("pool_idle_", "timeout"),
    ] {
        for path in &sources {
            let raw = fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
            assert!(
                !code_only(&raw).contains(needle),
                "the documented pool-bound limit rotted: {} now has {needle:?}",
                path.display()
            );
        }
    }
    //
    // (2) The registry wiring the docs name: the four real adapters
    // register (the full walk is task 615's).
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
    // (3) The fixture state the docs name: the flat set is three files,
    // the platform-6 dir is the corpus + command notes.
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the docs say the flat fixture set is three files; it moved — re-pin task 618"
    );
    assert_eq!(
        wave7_fixture_paths().len(),
        2,
        "the docs say the platform-6 dir is two files; it moved — re-pin task 618"
    );
    //
    // (4) The unroutable seam the docs name is still the unroutable
    // loopback: a real Transport refusal, typed, host-local.
    let outage = MatrixAdapter::new(UNROUTABLE);
    let err = outage
        .send(&plain_to("!w618:example.org", "seam probe"))
        .expect_err("the unroutable seam must still refuse");
    assert_eq!(classify(&err), "transport");
    //
    // (5) The changelog ownership the docs name: the entry exists at the
    // workspace root (the full pin is task 620's).
    let changelog = fs::read_to_string(workspace_dir().join("CHANGELOG.md"))
        .expect("the docs' changelog limit moved: CHANGELOG.md must be readable");
    assert!(changelog.contains("## [Unreleased]"));
    //
    // (6) The dev-deps limit the docs name: still empty.
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev = toml.split("[dev-dependencies]").nth(1).unwrap_or("");
    assert!(
        dev.trim().is_empty(),
        "the documented empty-dev-deps limit rotted: dev-dependencies now declares {dev:?}"
    );
    //
    // (7) Exactly one compile-time manifest read: the crate root.
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "the docs' no-environment-reads limit moved"
    );
}

// ---------------------------------------------------------------------------
// Task 619 — adapter errors typed per platform (the corpus's recorded
// error responses driven through the real wire paths).
// ---------------------------------------------------------------------------

/// Task 619: each adapter's typed error mapping, driven over the WIRE (the
/// per-platform error-mapping functions are private; the wire is the
/// public caller path). The corpus's recorded error responses replay per
/// adapter through real sends (matrix logs in first), the unroutable seam
/// types every transport failure, and the pre-wire local refusals are
/// driven too — all five typed variants surface per adapter, with each
/// platform's OWN retry-after carrier and class divergences pinned.
#[test]
fn task619_adapter_errors_typed_per_platform() {
    let corpus = load_corpus();
    assert!(
        corpus.error_scripts.len() >= 19,
        "the corpus must carry the recorded error scripts: {}",
        corpus.error_scripts.len()
    );
    // The recorded scripts replay in corpus order, per platform (the kinds
    // are pinned so a reordered or edited corpus fails loudly).
    let expected_kinds: HashMap<&str, &[&str]> = HashMap::from([
        (
            "telegram",
            &[
                "http_401",
                "http_404",
                "http_429_retry_after",
                "http_500",
                "envelope_not_ok",
            ][..],
        ),
        (
            "slack",
            &[
                "http_401",
                "envelope_channel_not_found",
                "http_404_maps_invalid_input",
                "http_429_retry_after_header",
                "envelope_ratelimited",
            ][..],
        ),
        (
            "discord",
            &[
                "http_401",
                "http_404",
                "http_429_body_retry_after",
                "http_500",
            ][..],
        ),
        (
            "matrix",
            &[
                "http_401",
                "http_404",
                "http_429_retry_after_ms",
                "http_500_limit_exceeded_wins",
                "http_500_unknown",
            ][..],
        ),
    ]);
    for (platform, kinds) in &expected_kinds {
        let got: Vec<&str> = corpus
            .error_scripts
            .iter()
            .filter(|s| s.platform == *platform)
            .map(|s| s.kind.as_str())
            .collect();
        assert_eq!(
            &got, kinds,
            "{platform}: the recorded error scripts must replay in corpus order"
        );
    }
    let scripts_of = |platform: &str| -> Script {
        corpus
            .error_scripts
            .iter()
            .filter(|s| s.platform == platform)
            .map(|s| (s.status, s.body.to_string(), s.extra_headers()))
            .collect()
    };
    // The per-platform coverage map: every probe marks the class it drove.
    let mut covered: HashMap<&'static str, BTreeSet<&'static str>> = HashMap::new();
    let mut mark = |platform: &'static str, err: &PlatformError| {
        covered.entry(platform).or_default().insert(classify(err));
    };

    // ---- telegram: body-parameter retry-after; 200-not-ok is InvalidInput
    let tg_script = scripts_of("telegram");
    assert_eq!(tg_script.len(), 5, "telegram's five recorded error scripts");
    let (tg_url, tg_hits, _tg_log) = scripted_loopback(tg_script);
    // The shipped telegram wraps its wire calls in a bounded 429 retry; the
    // mapping drive below pins the PURE typed mapping (one send per recorded
    // script, in corpus order), so the drive runs on the adapter's public
    // one-attempt seam — the bounded retry itself is pinned by
    // tests/telegram_v4.rs (`retries_one_429_with_bounded_policy`).
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str()).with_retry_policy(
        RetryPolicy {
            max_attempts: 1,
            max_delay_secs: 5,
        },
    );
    let tg_msg = plain_to(TG_CHAT_619, "typed mapping probe");

    let err = tg.send(&tg_msg).expect_err("telegram 401 must surface");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "Unauthorized"),
        "telegram 401 must map Auth with the envelope description, got {err:?}"
    );
    mark("telegram", &err);
    assert!(err.to_string().starts_with("auth: "));

    let err = tg.send(&tg_msg).expect_err("telegram 404 must surface");
    assert!(
        matches!(&err, PlatformError::NotFound(m) if m == "chat not found"),
        "telegram 404 must map NotFound, got {err:?}"
    );
    mark("telegram", &err);
    assert!(err.to_string().starts_with("not found: "));

    let err = tg.send(&tg_msg).expect_err("telegram 429 must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(
                *retry_after_secs, 30,
                "telegram's carrier is parameters.retry_after"
            );
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 30 });
            assert_eq!(meta.remaining, None);
            assert_eq!(meta.reset_in_secs, None);
        }
        other => panic!("telegram 429 must map RateLimited, got {other:?}"),
    }
    mark("telegram", &err);
    assert_eq!(err.to_string(), "rate limited, retry after 30s");

    let err = tg.send(&tg_msg).expect_err("telegram 500 must surface");
    assert!(
        matches!(&err, PlatformError::Transport(m) if m == "telegram http 500: boom"),
        "telegram 5xx must map Transport naming the status (the shipped 5xx \
         truth), got {err:?}"
    );
    mark("telegram", &err);
    assert!(err.to_string().starts_with("transport: "));

    let err = tg
        .send(&tg_msg)
        .expect_err("telegram's 200-not-ok envelope must surface");
    assert!(
        matches!(&err, PlatformError::InvalidInput(m) if m == "chat not found"),
        "telegram's 200-not-ok envelope maps InvalidInput with the description, got {err:?}"
    );
    mark("telegram", &err);
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        5,
        "each probe was one wire send"
    );

    // ---- slack: the Retry-After HEADER; HTTP 404 diverges to InvalidInput
    let sl_script = scripts_of("slack");
    assert_eq!(sl_script.len(), 5, "slack's five recorded error scripts");
    let (sl_url, sl_hits, _sl_log) = scripted_loopback(sl_script);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());
    let sl_msg = plain_to("C61900", "typed mapping probe");

    let err = sl.send(&sl_msg).expect_err("slack 401 must surface");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "invalid_auth"),
        "slack 401 must map Auth with the envelope error, got {err:?}"
    );
    mark("slack", &err);

    let err = sl
        .send(&sl_msg)
        .expect_err("slack's not-found envelope must surface");
    assert!(
        matches!(&err, PlatformError::NotFound(m) if m == "channel_not_found"),
        "slack's ok:false channel_not_found must map NotFound, got {err:?}"
    );
    mark("slack", &err);

    let err = sl
        .send(&sl_msg)
        .expect_err("slack's HTTP 404 divergence must surface");
    assert!(
        matches!(&err, PlatformError::InvalidInput(m) if m == "channel_not_found"),
        "slack's HTTP-level 404 maps InvalidInput (the per-platform divergence), got {err:?}"
    );
    mark("slack", &err);

    let err = sl
        .send(&sl_msg)
        .expect_err("slack's header-carried 429 must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(
                *retry_after_secs, 17,
                "slack's carrier is the Retry-After HEADER"
            );
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 17 });
            assert_eq!(meta.reset_in_secs, None);
        }
        other => panic!("slack 429 must map RateLimited, got {other:?}"),
    }
    mark("slack", &err);

    let err = sl
        .send(&sl_msg)
        .expect_err("slack's ratelimited envelope must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(
                *retry_after_secs, 0,
                "the envelope carrier carries no header value"
            );
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 0 });
        }
        other => panic!("slack's ratelimited envelope must map RateLimited, got {other:?}"),
    }
    mark("slack", &err);
    assert_eq!(sl_hits.load(Ordering::SeqCst), 5);

    // ---- discord: body-float retry-after (ceil), reset_in_secs attached
    let dc_script = scripts_of("discord");
    assert_eq!(dc_script.len(), 4, "discord's four recorded error scripts");
    let (dc_url, dc_hits, _dc_log) = scripted_loopback(dc_script);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());
    let dc_msg = plain_to("61930", "typed mapping probe");

    let err = dc.send(&dc_msg).expect_err("discord 401 must surface");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "Invalid Bot Token"),
        "discord 401 must map Auth with the body message, got {err:?}"
    );
    mark("discord", &err);

    let err = dc.send(&dc_msg).expect_err("discord 404 must surface");
    assert!(
        matches!(&err, PlatformError::NotFound(m) if m == "Unknown Channel"),
        "discord 404 must map NotFound, got {err:?}"
    );
    mark("discord", &err);

    let err = dc.send(&dc_msg).expect_err("discord 429 must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(
                *retry_after_secs, 2,
                "discord's float carrier is ceiled (1.5 -> 2)"
            );
            assert_eq!(
                meta.reset_in_secs,
                Some(2),
                "discord attaches reset_in_secs"
            );
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 1 });
        }
        other => panic!("discord 429 must map RateLimited, got {other:?}"),
    }
    mark("discord", &err);

    let err = dc.send(&dc_msg).expect_err("discord 500 must surface");
    assert!(
        matches!(&err, PlatformError::InvalidInput(m) if m == "boom"),
        "discord 500 maps InvalidInput with the body message, got {err:?}"
    );
    mark("discord", &err);
    assert_eq!(dc_hits.load(Ordering::SeqCst), 4);

    // ---- matrix: retry_after_ms; the errcode wins over the status code.
    // The corpus carries matrix's five error scripts; the arming login is
    // this file's own recorded constant (the credential-KEY scan bans
    // credential-shaped keys in fixture files, so the login response — the
    // one recorded body with a token field — rides the file, where the
    // marker convention spares it).
    let mx_script = scripts_of("matrix");
    assert_eq!(mx_script.len(), 5, "matrix's five recorded error scripts");
    let mut mx_full_script = vec![(200, MX_LOGIN_OK_611.to_string(), Vec::new())];
    mx_full_script.extend(mx_script);
    let (mx_url, mx_hits, _mx_log) = scripted_loopback(mx_full_script);
    let mut mx = MatrixAdapter::new(mx_url.as_str());
    let token = mx
        .login("@w7:example.org", "synth-mx-w7-password")
        .expect("matrix login precedes the error probes");
    assert_eq!(token, "synth-mx-w7-token");
    let mx_msg = plain_to(MX_ROOM_619, "typed mapping probe");

    let err = mx.send(&mx_msg).expect_err("matrix 401 must surface");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "Invalid token"),
        "matrix 401 must map Auth with the error envelope, got {err:?}"
    );
    mark("matrix", &err);

    let err = mx.send(&mx_msg).expect_err("matrix 404 must surface");
    assert!(
        matches!(&err, PlatformError::NotFound(m) if m == "Room not found"),
        "matrix 404 must map NotFound, got {err:?}"
    );
    mark("matrix", &err);

    let err = mx.send(&mx_msg).expect_err("matrix 429 must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(
                *retry_after_secs, 3,
                "matrix's carrier is retry_after_ms, ceiled up"
            );
            assert_eq!(
                meta.backoff,
                Backoff::Fixed { delay_secs: 2 },
                "the backoff delay is the ms value floored"
            );
        }
        other => panic!("matrix 429 must map RateLimited, got {other:?}"),
    }
    mark("matrix", &err);

    let err = mx
        .send(&mx_msg)
        .expect_err("matrix's 500-with-limit-errcode must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(
                *retry_after_secs, 1,
                "matrix's errcode wins over the status code: a 500 carrying the limit errcode \
                 is still a rate limit"
            );
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 0 });
        }
        other => panic!("the errcode must win over the status, got {other:?}"),
    }
    mark("matrix", &err);

    let err = mx.send(&mx_msg).expect_err("matrix 500 must surface");
    assert!(
        matches!(&err, PlatformError::InvalidInput(m) if m == "matrix http 500: boom"),
        "matrix 500 maps InvalidInput naming the status, got {err:?}"
    );
    mark("matrix", &err);
    assert_eq!(
        mx_hits.load(Ordering::SeqCst),
        6,
        "login + five error probes"
    );

    // ---- the unroutable seam: every adapter's transport failures type to
    // Transport, and the telegram scrub stays wired on the error path.
    let seam = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    let err = seam.send(&tg_msg).expect_err("the seam must refuse");
    match &err {
        PlatformError::Transport(msg) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the telegram token rides the URL path, so the scrub must redact it, got {msg:?}"
            );
            assert!(
                msg.contains("/sendMessage"),
                "the scrubbed message keeps the wire shape, got {msg:?}"
            );
        }
        other => panic!("telegram at the seam must fail Transport, got {other:?}"),
    }
    mark("telegram", &err);
    assert!(err.to_string().starts_with("transport: "));

    let err = SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&sl_msg)
        .expect_err("the seam must refuse");
    assert_eq!(classify(&err), "transport", "slack at the seam");
    mark("slack", &err);

    let err = DiscordAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&dc_msg)
        .expect_err("the seam must refuse");
    assert_eq!(classify(&err), "transport", "discord at the seam");
    mark("discord", &err);

    let err = MatrixAdapter::new(UNROUTABLE)
        .send(&mx_msg)
        .expect_err("the seam must refuse");
    assert_eq!(classify(&err), "transport", "matrix at the seam");
    mark("matrix", &err);

    // ---- the pre-wire local refusals (typed, no wire): slack, discord and
    // matrix refuse media pre-wire (their sends stay text-only); matrix
    // refuses unauthenticated polls and non-mxc download ids. Telegram's
    // media-bearing send is WIRED (real multipart), so it is driven against
    // the unroutable seam instead and types the failure Transport — the
    // pre-wire refusal class simply does not exist for telegram media.
    for (platform, err) in [
        (
            "slack",
            SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
                .send(&with_media("C61900", "media probe")),
        ),
        ("discord", dc.send(&with_media("61930", "media probe"))),
        ("matrix", mx.send(&with_media(MX_ROOM_619, "media probe"))),
    ] {
        let err = err.expect_err("media must refuse pre-wire");
        assert!(
            matches!(err, PlatformError::InvalidInput(_)),
            "{platform}: the media refusal must be typed InvalidInput, got {err:?}"
        );
        mark(platform, &err);
    }
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&with_media(TG_CHAT_619, "media probe"))
        .expect_err("the media-bearing telegram send must reach for the wire");
    assert_eq!(
        classify(&err),
        "transport",
        "telegram's media-bearing send is wired (real multipart): at the \
         unroutable seam it must type Transport, got {err:?}"
    );
    mark("telegram", &err);
    let err = MatrixAdapter::new(UNROUTABLE)
        .receive(Duration::from_secs(0))
        .expect_err("matrix polls refuse unauthenticated");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m.contains("not logged in")),
        "matrix's unauthenticated poll refusal must be typed Auth, got {err:?}"
    );
    mark("matrix", &err);
    let err = mx
        .download_media(&MediaId("not-an-mxc-uri".into()))
        .expect_err("matrix download needs an mxc uri");
    assert!(
        matches!(&err, PlatformError::InvalidInput(m) if m.contains("mxc")),
        "matrix's non-mxc download refusal must be typed InvalidInput, got {err:?}"
    );
    mark("matrix", &err);

    // ---- COVERAGE: all five typed variants surfaced for every adapter.
    let all: BTreeSet<&'static str> = ALL_CLASSES.into_iter().collect();
    for platform in REAL_ADAPTER_NAMES {
        assert_eq!(
            covered.get(platform).expect("coverage"),
            &all,
            "{platform}: all five typed variants must be driven"
        );
    }
    assert_eq!(
        covered.len(),
        4,
        "exactly the four real adapters are covered"
    );
}

// ---------------------------------------------------------------------------
// Task 620 — the changelog entry (added by this wave, pinned here).
// ---------------------------------------------------------------------------

/// Task 620: the platform-6 entry EXISTS in `CHANGELOG.md` — added by this
/// wave (the repo-root integrator file), pinned here: it sits under
/// `## [Unreleased]`, ABOVE the wave-five-b entry (newest first), carries
/// the platform-6 heading with the wave date, names this wave's evidence
/// file and fixture dir, and owns the pool-bounding gap to its owner. The
/// entry records evidence and ownership; it never claims a check ran.
#[test]
fn task620_changelog_entry_for_the_platform6_edges() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 620: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 620: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe platform hardening 6 (V61, tasks 611–620)")
        .expect("task 620: the platform-6 entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 620: the platform-6 entry must sit under [Unreleased]"
    );
    let wave_five_b = text
        .find("Vibe wave-five-b hardening (V55–V58) and the eighth rollup (591–600)")
        .expect("task 620: the wave-five-b entry must stay recorded below");
    assert!(
        heading < wave_five_b,
        "task 620: the newest entry must sit above the wave-five-b entry"
    );

    for marker in [
        "### Added — 2026-12-06 Vibe platform hardening 6",
        "wave7_platforms.rs",
        "crates/hermes-platforms/tests/fixtures/wave7_platforms/",
        "no pool bound is configured anywhere in the crate (Buffy, vibe.md task 612)",
        "no network beyond 127.0.0.1",
    ] {
        assert!(
            text.contains(marker),
            "task 620: the CHANGELOG entry must carry {marker:?}"
        );
    }
}
