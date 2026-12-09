//! Messaging hardening 6 — `hermes-platforms` (vibe.md V62, tasks 621–630),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave5_messaging.rs` (V53, tasks 531–540) and the
//! wave-six trio `tests/wave6_webhooks.rs` (V56), `tests/wave6_receipts.rs`
//! (V57) and `tests/wave6_multiplatform.rs` (V58), plus
//! `crates/hermes-batch/tests/wave6_batch.rs` (V55); same house rules: the
//! code under test is never replaced by a test double — the only doubles in
//! this file are the scripted loopback listeners and the caller-side
//! expiring-outbox and pin books, defined here, while every wire call runs
//! the real adapters — and a capability that does not exist is pinned as an
//! asserted-absent audit or a documented drop, never invented green. No
//! packet leaves the machine: every wire probe runs against a 127.0.0.1-only
//! scripted listener or the unroutable loopback port. Every scan needle is
//! assembled with `concat!` of two or more fragments so cross-file audits
//! and the xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter` (exactly seven members: name /
//!   send / edit / delete / receive / upload_media / download_media; NO
//!   ephemeral, pin or history member), `MessageRef` (exactly `platform` +
//!   `chat` + `message_id` — the anchor identity every pin book would key
//!   on), `OutboundMessage` / `InboundMessage` / `ReplyRef` / `ThreadRef`,
//!   the five `PlatformError` variants, `AdapterRegistry` (name-keyed; the
//!   crate's one list surface), `scrub_secret` — the V23 redaction layer,
//!   `pub(crate)`, wired into every adapter's Transport path.
//! - `src/telegram.rs` — blocking Bot-API client, `with_base_url` seam;
//!   `edit` → `editMessageText` with `{chat_id, message_id, text}` (the id
//!   re-parsed to an integer, so a bad anchor is typed `InvalidInput`);
//!   `delete` → `deleteMessage`.
//! - `src/slack.rs` — Web API client; `edit` → `chat.update` with
//!   `{channel, ts, text}`; `verify_signature` rides the private
//!   `SIGNATURE_MAX_AGE_SECS = 300` staleness window — the crate's one real
//!   expiring gate, one-sided (older-than rejected; future accepted).
//! - `src/discord.rs` — REST v10 client; `edit` →
//!   `PATCH /channels/{chat}/messages/{id}` with `{content}`.
//! - `src/matrix.rs` — Client-Server r0 client; `edit` → a NEW
//!   `m.room.message` event whose body carries the `* ` prefix,
//!   `m.new_content` and an `m.relates_to` of `m.replace` — the one
//!   protocol shape that preserves edit history server-side (the relation
//!   graph), read back by no API in this crate.
//! - `src/security.rs` — `RetryPolicy` (the bounded backoff curve: 5
//!   attempts, 1 s base, 60 s cap — the crate's real retry window),
//!   `verify_webhook_timestamp` (the two-sided replay window taking `now`
//!   as a parameter), `DeadLetter`, `idempotency_key`, the 1 MiB caps.
//! - `src/platforms/*.rs` — 22 entry-only parity rows; four of those names
//!   also have real adapter bodies at the crate root.
//! - `Cargo.toml` — deps serde, reqwest (blocking), serde_json, thiserror,
//!   sha2; dev-deps EMPTY.
//! - `tests/fixtures/wave7_messaging/` — this wave's recorded edit arc (see
//!   task 623); the flat fixture set stays exactly the three V4-era
//!   telegram updates (tasks 475 / 585 count only the flat dir).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests — a test that cannot compile is not written)
//!
//! 1. Task 621's "ephemeral messages expiring": the crate has NO ephemeral
//!    or TTL surface of any kind (source-audited: zero ephemeral/expiry
//!    vocabulary in non-test code; the message contract carries no expiry
//!    field; no sweeper exists). The real time-adjacent surfaces this tree
//!    knows — task 534's finding, carried forward — are the V23 scrub (the
//!    error-path redaction), the `RetryPolicy` windows, the slack signature
//!    staleness window and the webhook replay window. Task 621 pins the
//!    absence with sentinels, pins all four real surfaces live, and covers
//!    expiring messages as a caller-side outbox over the real send path.
//! 2. Task 622's "pinned messages listed": no pin, unpin or pins-list API
//!    exists anywhere in the crate (source-audited). The real anchor
//!    surfaces are (a) the typed `MessageRef` the adapters mint on send and
//!    consume on edit/delete, (b) the name-keyed `AdapterRegistry` — the
//!    crate's one list surface (adapters, not messages), and (c) the caller
//!    side: a pin book fed by real receipts. Task 622 pins the absence and
//!    exercises all three real halves.
//! 3. Task 629's "edit history preserved typed": edit HISTORY preservation
//!    is absent — `edit` is a full-text replacement per adapter (telegram
//!    `editMessageText`, slack `chat.update`, discord PATCH, matrix
//!    `m.replace`), no adapter returns or stores past revisions, and no
//!    read-back API exists. The one protocol shape that preserves history
//!    server-side is matrix's relation graph (`m.relates_to` of `m.replace`
//!    plus `m.new_content`) — pinned from the wire, with the read-back
//!    absence pinned from the source. The task's words are covered by
//!    pinning that truth, not by inventing a revision store.
//! 4. Task 623's "messaging-6 fixtures": this wave COMMITS the recorded
//!    edit arc — one JSON document plus the batch-6 commands markdown under
//!    `tests/fixtures/wave7_messaging/`. Only `.json` files are parsed as
//!    JSON by the audit scans; the flat fixture set is untouched.
//! 5. This file reads NOTHING from the environment (the rollup's task-347
//!    and task-597 pins count the cross-file environment reads at exactly
//!    the two documented proxy-guard files), so its loopback probes carry
//!    no proxy guard: a proxied environment fails the probes LOUDLY at the
//!    hit-count assertions, the honest failure mode.
//! 6. Matrix outbound calls carry no Authorization header (the wave-five
//!    documented defect, still present); every matrix leg here is
//!    loopback-fed, so no pin rides that defect, and the residual risk
//!    stays documented in the wave-five files.
//!
//! ## THE MESSAGING-6 DECISION TABLE (task 624)
//!
//! Published here and pinned row-by-row by
//! `task624_messaging6_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 621 | ephemeral messages expiring | no ephemeral/TTL surface exists in the crate (source-audited); the real time-adjacent surfaces are pinned live — the V23 scrub, the RetryPolicy backoff windows, the slack signature staleness window (300 s, one-sided) and the two-sided webhook replay window with the boundary exactly at tolerance — and expiring messages are a caller-side outbox over the real send path: expired items drop without touching the wire |
//! | 622 | pinned messages listed | no pin/unpin/pins-list surface exists (source-audited); the real anchors are the typed MessageRef identities the adapters mint (send receipts) and consume (edit/delete), the name-keyed AdapterRegistry is the crate's one list surface (adapters, not messages), and the pin book is a caller-side dedup + insertion-order list fed by real receipts |
//! | 623 | messaging-6 fixtures replay without network | the messaging-6 fixture is the recorded five-step edit arc (one committed JSON document plus its commands markdown under tests/fixtures/wave7_messaging/, the batch-6 convention); the flat three-file set is untouched (tasks 475 and 585 count only the flat dir); the arc replays through the real adapters' edit wire paths over four 127.0.0.1 loopbacks; zero packets leave the machine |
//! | 624 | snapshot the messaging-6 decision table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams |
//! | 625 | verify no platform test touches the live network | the whole platform tests tree (this file included) carries no complete vendor URL, no websocket scheme, no dial/udp/spawn primitive; every URL-literal host in code is the loopback except the three pinned documentation strings (the two parity hints and the stripper sample); this file carries only split-literal needles |
//! | 626 | no-replacement audit for messaging-6 code | the seven messaging sources (adapter, telegram, slack, discord, matrix, security, metrics), comments stripped and test gates cut, are free of deferred-work and scripted-replacement markers; the stripper and the cfg(test) split are proven load-bearing; the landed surfaces stay wired |
//! | 627 | secret scan for messaging-6 fixtures | the whole fixtures tree (the flat set, the wave-six dirs, the messaging-6 arc) is credential-free and key-shape-clean, with only .json files parsed as JSON; the scanner is proven with runtime-assembled positive controls and marked-synthetic negative controls; this file is clean and reads no environment variables |
//! | 628 | document messaging-6 limits and residual risks | documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test |
//! | 629 | verify edit history preserved typed | edit history preservation is pinned ABSENT (no revision store, no read-back API); the real typed truth re-pinned per adapter: edit propagates outbound typed (telegram editMessageText, slack chat.update, discord PATCH, matrix m.replace with m.new_content); each edit is a full-text replacement — the wire carries only the new text; the matrix relation is the one protocol shape that preserves history server-side, read back by no API in this crate |
//! | 630 | changelog entry for the messaging-6 edges | the entry exists in the repo-root CHANGELOG.md under [Unreleased], above the wave-five-b entry, newest first, naming this file, its fixture dir and the pinned gaps; it records evidence and ownership and never claims a check ran |
//!
//! ## ABSENT-BUT-PINNED (why no ignored gap test this wave)
//!
//! Unlike wave 4 (task 473), nothing here needed an ignored gap: every
//! absent capability (an ephemeral/TTL surface, a pins API, an edit-history
//! read-back) is observable as a source-audit absence plus the real closest
//! surfaces pinned live, so all of this file's pins RUN. The day any absent
//! surface lands, its sentinel fails loudly and the row must be revisited.
//!
//! ## Limits (task 628)
//!
//! - The ephemeral surface is caller-side (task 621): the crate has no TTL
//!   type, no expiry field and no sweeper; the outbox's clock is the
//!   caller's virtual instant (the test never sleeps) and a real deployment
//!   needs a monotonic source.
//! - The slack staleness window is the crate's one real expiring gate and
//!   it is one-sided (task 621): older-than rejected, future accepted; the
//!   two-sided window lives in `security::verify_webhook_timestamp` and a
//!   receiver must compose both layers.
//! - The pin book is trust-based and memory-only (task 622): no
//!   persistence, no platform sync, and a pin that exists only
//!   platform-side is invisible here.
//! - The registry inventory lists adapters, not messages (task 622):
//!   nothing in the crate lists messages of any kind.
//! - The fixture arc is a snapshot (task 623): it rots the moment an
//!   adapter's edit wire shape changes; the replay fails loudly then.
//! - The decision table is a snapshot (task 624): the sentinels in tasks
//!   621, 622 and 629 catch the named surfaces' movements.
//! - The no-live-network audit is source-oriented (task 625): it proves the
//!   test tree never names a live vendor endpoint and never carries a dial
//!   primitive; every listener this file binds is 127.0.0.1:0.
//! - The no-replacement audit is code-only (task 626): comments are
//!   stripped and test-gated code excluded; a needle inside a future block
//!   comment fails loudly (the safe direction).
//! - The secret scan is line-oriented and marker-spared (task 627): a
//!   credential on a marked line is by definition synthetic; only `.json`
//!   fixture files are parsed as JSON.
//! - Edit history preservation is protocol-side only (task 629): matrix's
//!   relation graph keeps it server-side; telegram, slack and discord edit
//!   in place with no history by wire design, and the crate reads no
//!   history back.
//! - The changelog pin is a snapshot (task 630): the integrator owns the
//!   file at merge time.
//! - The crate's dev-deps are empty: no test-only crates are reachable, and
//!   cross-crate pins stay fs-channel source audits. No packet leaves the machine; this file reads no environment variables.
//!
//! ## Residual risks (task 628)
//!
//! - A future-dated slack delivery passes the adapter window (task 621;
//!   the wave-six finding, still true) — the composition is the receiver's
//!   duty and only the composed pair is a complete replay gate.
//! - The caller-side outbox drops expired items silently (task 621): the
//!   drop is observable only in the book's own counter, never on any
//!   platform surface.
//! - The pin book's dedup keys on (chat, message_id) per platform (task
//!   622): a cross-platform pin store would need the platform field in the
//!   key; this wave's book is single-platform by construction.
//! - The scripted loopback is in-memory only (task 623): it proves the
//!   adapters' wire behavior, not a real platform.
//! - The tests-dir scan is a snapshot (task 625): a new test file that dials
//!   out must be re-audited consciously; this wave's own file is in the
//!   scanned tree.
//! - The marker audit trusts the allow marker (task 626): a line carrying
//!   both a marker and a real deferral would pass; no such line exists
//!   today.
//! - The scan cannot see shapeless credentials (task 627): a random hex
//!   run with no provider prefix is invisible by design; the fixture
//!   corpora hold only synthetic ids.
//! - An edit that lands after the original is gone surfaces the platform's typed error (task
//!   629); the crate cannot distinguish "edited after delete" from "never existed" beyond the
//!   typed class.
//! - The changelog entry records evidence and ownership only (task 630):
//!   it never claims a check ran (RULES §0.1).
//!
//! Task map: Task 621 — the ephemeral surface pinned absent, the four real
//! time-adjacent surfaces live, the caller-side expiring outbox over the
//! real send path (one test). Task 622 — the pins surface pinned absent,
//! the typed anchor contract live, the registry inventory and the
//! caller-side pin book (one test). Task 623 — the messaging-6 fixture arc
//! replays through the real edit wire paths without network (one test).
//! Task 624 — the decision table, published and pinned (one test). Task
//! 625 — no platform test touches the live network (one test). Task 626 —
//! the no-replacement audit over the messaging-6 sources (one test). Task
//! 627 — the secret scan for the messaging-6 fixtures (one test). Task 628
//! — limits and residual risks, documented and pinned (one test). Task 629
//! — edit history pinned absent, edit propagation re-pinned typed per
//! adapter (one test). Task 630 — the changelog entry for the messaging-6
//! edges, added and pinned (one test).

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hermes_platforms::adapter::{
    AdapterRegistry, MessageRef, OutboundMessage, PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::security::RetryPolicy;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::{
    verify_webhook_timestamp, MAX_INBOUND_MESSAGE_BYTES, MAX_OUTBOUND_MESSAGE_BYTES,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// Shared constants
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally, and
/// the real adapters map that to [`PlatformError::Transport`]. Used wherever
/// an adapter must be CONSTRUCTED (registration never sends) or where an
/// outage must be guaranteed.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-627 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "621000000:SyNtH-w7-messaging-only"; // secret-scan: allow (planted synthetic)

/// The synthetic signing secret for the slack staleness probes (no provider
/// prefix by construction; the HMAC under it is computed, never recorded).
const SYNTH_SIGNING_SECRET: &str = "w7-messaging-signing-secret-synthetic";

/// This wave's conversations (one per platform family).
const TG_CHAT: &str = "-62100";
const SL_CHAT: &str = "C62100";
const DC_CHAT: &str = "62130";
const MX_ROOM: &str = "!w7m6:example.org";

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-627 secret scan.
// ---------------------------------------------------------------------------

/// Task 621's outbox receipt: one telegram sendMessage receipt.
const TG_OK_621_A: &str = r#"{"ok":true,"result":{"message_id":62111,"chat":{"id":-62100,"type":"supergroup"},"date":1700062111,"text":"outbox probe"}}"#;

/// Task 622's pin-book receipts: three telegram sends (three anchors) plus
/// the edit receipt and the delete ack that consume one anchor.
const TG_OK_622_A: &str = r#"{"ok":true,"result":{"message_id":62211,"chat":{"id":-62100,"type":"supergroup"},"date":1700062211,"text":"pin book one"}}"#;
const TG_OK_622_B: &str = r#"{"ok":true,"result":{"message_id":62212,"chat":{"id":-62100,"type":"supergroup"},"date":1700062212,"text":"pin book two"}}"#;
const TG_OK_622_C: &str = r#"{"ok":true,"result":{"message_id":62213,"chat":{"id":-62100,"type":"supergroup"},"date":1700062213,"text":"pin book three"}}"#;
const TG_EDIT_OK_622: &str = r#"{"ok":true,"result":{"message_id":62212,"chat":{"id":-62100,"type":"supergroup"},"date":1700062214,"text":"pin book two, edited"}}"#;
const TG_DELETE_OK_622: &str = r#"{"ok":true,"result":true}"#;

/// Task 629's edit-propagation receipts: one per adapter.
const TG_EDIT_OK_629: &str = r#"{"ok":true,"result":{"message_id":62911,"chat":{"id":-62900,"type":"supergroup"},"date":1700062911,"text":"second revision text"}}"#;
const SL_EDIT_OK_629: &str = r#"{"ok":true,"ts":"1700062911.000629","channel":"C62100"}"#;
const DC_EDIT_OK_629: &str =
    r#"{"id":"62941","channel_id":"62130","content":"second revision text"}"#;
const MX_EDIT_OK_629: &str = r#"{"event_id":"$62951w7m6:example.org"}"#;

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace root (two levels up from the crate).
fn workspace_dir() -> PathBuf {
    crate_dir().join("..").join("..")
}

/// The seven messaging sources this wave audits (task 626's set): the
/// adapter contract, the four real adapters, and the security/metrics
/// modules the messaging paths lean on.
fn messaging_source_paths() -> Vec<PathBuf> {
    [
        "adapter.rs",
        "telegram.rs",
        "slack.rs",
        "discord.rs",
        "matrix.rs",
        "security.rs",
        "metrics.rs",
    ]
    .iter()
    .map(|name| crate_dir().join("src").join(name))
    .collect()
}

/// The crate's FLAT fixture files (sorted for determinism): task 475's set,
/// three V4-era telegram updates. Subdirectories are not listed — this
/// wave's fixture lives in its own directory and does not move this pin
/// (task 585's precedent).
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

/// The messaging-6 fixture files (sorted for determinism): everything under
/// `tests/fixtures/wave7_messaging/` — the recorded edit arc JSON plus its
/// commands markdown (the batch-6 convention).
fn wave7_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave7_messaging");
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

/// Every file under `dir`, recursively, in sorted order (the fixtures walk).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|e| panic!("walk: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("walk: readable entry").path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
    out.sort();
}

/// Every `.rs` file directly under `tests/`, sorted (the tests-dir
/// inventory for the no-live-network audit).
fn test_rs_files() -> Vec<PathBuf> {
    let dir = crate_dir().join("tests");
    let mut files = Vec::new();
    let entries =
        fs::read_dir(&dir).unwrap_or_else(|e| panic!("tests: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("tests: readable entry").path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    files.sort();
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

/// The production half of one source file (comments stripped, test gate
/// cut) — the task-626 audit's view.
fn production_half(path: &Path) -> String {
    let raw =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let code = strip_line_comments(&raw);
    match code.find("#[cfg(test)]") {
        Some(cut) => code[..cut].to_string(),
        None => code,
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
// The scripted loopback listener (the code under test is the REAL adapter;
// the listener only replays recorded wire bodies). Binds 127.0.0.1:0 —
// host-local, ephemeral, nothing egresses. NO proxy guard: the rollup's
// task-347/task-597 pins count the environment reads across the platform
// test files, so this file reads nothing from the environment; a proxied
// environment fails the probes LOUDLY at the hit-count assertions (the
// honest failure mode), never silently.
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
                    r#"{"ok":false,"description":"wave7 script exhausted"}"#.to_string(),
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
/// record the request line + body. Same contract as the wave-4/6 drainers.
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
// The fixture double (the wave-6 webhooks precedent): the REAL sha2-backed
// HMAC this file re-derives the slack signatures with. Not the code under
// test — nothing in the crate calls it — a fixture builder; slack.rs carries
// its own private HMAC, and the crate's public verifier
// (`security::verify_hmac_sha256`) is the checked cross-check in task 621.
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

/// Slack's documented v0 scheme: sign `v0:{timestamp}:{body}` with
/// HMAC-SHA-256 keyed by the signing secret; the header value is `v0=<hex>`.
fn slack_v0_signature(secret: &str, timestamp: &str, body: &str) -> String {
    let base = format!("v0:{timestamp}:{body}");
    format!("v0={}", hmac_sha256_hex(secret.as_bytes(), base.as_bytes()))
}

/// The real clock's unix seconds (the staleness window's own input; the
/// margins around the window's 300 s boundary are minutes wide, so no tick
/// can flip a pinned outcome).
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs()
}

// ---------------------------------------------------------------------------
// Task 621's caller-side expiring outbox (the crate owns NO ephemeral/TTL
// surface — the sentinel in the test pins that): messages parked with an
// expiry instant on the CALLER'S virtual clock; deliver sends only the
// unexpired through the REAL adapter and drops the expired before the wire.
// ---------------------------------------------------------------------------

/// One parked message: its expiry instant and the message itself.
struct Parked {
    expires_at: u64,
    message: OutboundMessage,
}

/// The caller-side expiring outbox: park, then deliver at a virtual `now`.
/// An item whose `expires_at` has passed is dropped — never sent — and
/// counted; everything else rides the real send path in insertion order.
struct ExpiringOutbox {
    parked: Vec<Parked>,
    dropped: usize,
}

impl ExpiringOutbox {
    fn new() -> Self {
        Self {
            parked: Vec::new(),
            dropped: 0,
        }
    }

    fn park(&mut self, expires_at: u64, message: OutboundMessage) {
        self.parked.push(Parked {
            expires_at,
            message,
        });
    }

    /// Deliver at virtual time `now`: every expired item drops BEFORE the
    /// wire (counted, never sent); every unexpired item is sent through the
    /// real adapter and CONSUMED (a delivered message leaves the outbox —
    /// the next deliver sees only what is still parked).
    fn deliver(
        &mut self,
        adapter: &dyn PlatformAdapter,
        now: u64,
    ) -> Vec<Result<MessageRef, PlatformError>> {
        let mut outcomes = Vec::new();
        for item in std::mem::take(&mut self.parked) {
            if item.expires_at <= now {
                self.dropped += 1;
            } else {
                outcomes.push(adapter.send(&item.message));
            }
        }
        outcomes
    }
}

// ---------------------------------------------------------------------------
// Task 622's caller-side pin book (the crate owns NO pins surface — the
// sentinel in the test pins that): anchors recorded from REAL receipts,
// deduped, listed in insertion order.
// ---------------------------------------------------------------------------

/// The caller-side pin book: one platform's anchors, deduped by
/// (chat, message_id), listed in insertion order. Trust-based by design —
/// it records exactly the receipts it is fed (see the residual risks).
#[derive(Default)]
struct PinBook {
    entries: Vec<(String, String)>,
}

impl PinBook {
    /// Record an anchor; returns false (and changes nothing) when the same
    /// (chat, message_id) pair is already in the book.
    fn record(&mut self, receipt: &MessageRef) -> bool {
        let key = (receipt.chat.clone(), receipt.message_id.clone());
        if self.entries.contains(&key) {
            return false;
        }
        self.entries.push(key);
        true
    }

    /// The book's contents, in insertion order.
    fn list(&self) -> &[(String, String)] {
        &self.entries
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Task 624 — the messaging-6 decision table (machine-readable half)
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

/// The machine-readable half of the docs table (task 624). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 621,
            decision: "ephemeral messages expiring".into(),
            answer: "no ephemeral/TTL surface exists in the crate (source-audited); the real \
                     time-adjacent surfaces are pinned live — the V23 scrub, the RetryPolicy \
                     backoff windows, the slack signature staleness window (300 s, one-sided) \
                     and the two-sided webhook replay window with the boundary exactly at \
                     tolerance — and expiring messages are a caller-side outbox over the real \
                     send path: expired items drop without touching the wire"
                .into(),
            pinned_by: vec![
                "task621_ephemeral_surface_pinned_absent_real_time_adjacent_surfaces_live".into(),
            ],
        },
        DecisionRow {
            task: 622,
            decision: "pinned messages listed".into(),
            answer: "no pin/unpin/pins-list surface exists (source-audited); the real anchors \
                     are the typed MessageRef identities the adapters mint (send receipts) and \
                     consume (edit/delete), the name-keyed AdapterRegistry is the crate's one \
                     list surface (adapters, not messages), and the pin book is a caller-side \
                     dedup + insertion-order list fed by real receipts"
                .into(),
            pinned_by: vec!["task622_pinned_messages_pinned_absent_anchor_contract_live".into()],
        },
        DecisionRow {
            task: 623,
            decision: "messaging-6 fixtures replay without network".into(),
            answer: "the messaging-6 fixture is the recorded five-step edit arc (one committed \
                     JSON document plus its commands markdown under \
                     tests/fixtures/wave7_messaging/, the batch-6 convention); the flat \
                     three-file set is untouched (tasks 475 and 585 count only the flat dir); \
                     the arc replays through the real adapters' edit wire paths over four \
                     127.0.0.1 loopbacks; zero packets leave the machine"
                .into(),
            pinned_by: vec!["task623_messaging6_fixtures_replay_without_network".into()],
        },
        DecisionRow {
            task: 624,
            decision: "snapshot the messaging-6 decision table".into(),
            answer: "this table: published in the module docs, mirrored in the machine-readable \
                     half, serde-pinned, and re-checked against the real seams"
                .into(),
            pinned_by: vec!["task624_messaging6_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 625,
            decision: "verify no platform test touches the live network".into(),
            answer: "the whole platform tests tree (this file included) carries no complete \
                     vendor URL, no websocket scheme, no dial/udp/spawn primitive; every \
                     URL-literal host in code is the loopback except the three pinned \
                     documentation strings (the two parity hints and the stripper sample); \
                     this file carries only split-literal needles"
                .into(),
            pinned_by: vec!["task625_no_platform_test_touches_the_live_network".into()],
        },
        DecisionRow {
            task: 626,
            decision: "no-replacement audit for messaging-6 code".into(),
            answer: "the seven messaging sources (adapter, telegram, slack, discord, matrix, \
                     security, metrics), comments stripped and test gates cut, are free of \
                     deferred-work and scripted-replacement markers; the stripper and the \
                     cfg(test) split are proven load-bearing; the landed surfaces stay wired"
                .into(),
            pinned_by: vec!["task626_no_replacement_audit_for_messaging6_sources".into()],
        },
        DecisionRow {
            task: 627,
            decision: "secret scan for messaging-6 fixtures".into(),
            answer: "the whole fixtures tree (the flat set, the wave-six dirs, the messaging-6 \
                     arc) is credential-free and key-shape-clean, with only .json files parsed \
                     as JSON; the scanner is proven with runtime-assembled positive controls \
                     and marked-synthetic negative controls; this file is clean and reads no \
                     environment variables"
                .into(),
            pinned_by: vec!["task627_secret_scan_for_messaging6_fixtures".into()],
        },
        DecisionRow {
            task: 628,
            decision: "document messaging-6 limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and re-checked \
                     against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task628_messaging6_limits_and_residual_risks_hold".into()],
        },
        DecisionRow {
            task: 629,
            decision: "verify edit history preserved typed".into(),
            answer: "edit history preservation is pinned ABSENT (no revision store, no \
                     read-back API); the real typed truth re-pinned per adapter: edit \
                     propagates outbound typed (telegram editMessageText, slack chat.update, \
                     discord PATCH, matrix m.replace with m.new_content); each edit is a \
                     full-text replacement — the wire carries only the new text; the matrix \
                     relation is the one protocol shape that preserves history server-side, \
                     read back by no API in this crate"
                .into(),
            pinned_by: vec!["task629_edit_history_pinned_absent_edit_propagation_typed".into()],
        },
        DecisionRow {
            task: 630,
            decision: "changelog entry for the messaging-6 edges".into(),
            answer: "the entry exists in the repo-root CHANGELOG.md under [Unreleased], above \
                     the wave-five-b entry, newest first, naming this file, its fixture dir \
                     and the pinned gaps; it records evidence and ownership and never claims \
                     a check ran"
                .into(),
            pinned_by: vec!["task630_changelog_entry_for_the_messaging6_edges".into()],
        },
    ]
}
// ---------------------------------------------------------------------------
// Task 621 — ephemeral messages expiring (surface pinned absent; the real
// time-adjacent surfaces live; the caller-side outbox over the real path).
// ---------------------------------------------------------------------------

/// Task 621: the crate has NO ephemeral/TTL surface — pinned by source
/// sentinels over the seven messaging sources and by the contract's exact
/// member census. The real time-adjacent surfaces are pinned live: the
/// slack signature staleness window (the crate's one real expiring gate),
/// the two-sided webhook replay window with the boundary exactly at
/// tolerance, the RetryPolicy backoff windows, and the V23 scrub on the
/// error path. Expiring messages are then real, caller-side: the expiring
/// outbox parks messages with expiry instants on a virtual clock and drops
/// the expired BEFORE the wire, while the unexpired ride the real send path.
#[test]
fn task621_ephemeral_surface_pinned_absent_real_time_adjacent_surfaces_live() {
    // (1) THE CRATE OWNS NONE: zero ephemeral/TTL vocabulary in the
    // messaging sources' non-test code.
    for path in messaging_source_paths() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("eph", "emeral"),
            concat!("tt", "l("),
            concat!("tt", "l_"),
            concat!("expi", "ry"),
            concat!("expi", "res_at"),
            concat!("self_d", "estruct"),
            concat!("time_to_li", "ve"),
        ] {
            assert!(
                !code.contains(needle),
                "SENTINEL (task 621): {} now contains {needle:?} — an ephemeral/expiry \
                 surface landed in the messaging layer; re-pin the task-621 decision row",
                path.display()
            );
        }
    }

    // (2) The message contract carries no expiry field: `OutboundMessage`
    // is exactly chat + text + media + reply (compile-pinned by this very
    // call's construction — a new field breaks the build, the honest trip).

    // (3) REAL WINDOW #1 — the slack signature staleness window: the crate's
    // one real expiring gate. Live on the real clock with tick-safe margins:
    // 240 s-old is inside the 300 s window, 360 s-old is expired, and (the
    // one-sidedness finding, still true) a future timestamp passes.
    let slack = SlackAdapter::new(SYNTH_TOKEN).with_signing_secret(SYNTH_SIGNING_SECRET);
    let secs = now_secs();
    let inside = (secs - 240).to_string();
    slack
        .verify_signature(
            &inside,
            "{body}",
            &slack_v0_signature(SYNTH_SIGNING_SECRET, &inside, "{body}"),
        )
        .expect("a 240 s-old delivery is inside the staleness window");
    let outside = (secs - 360).to_string();
    let expired = slack.verify_signature(
        &outside,
        "{body}",
        &slack_v0_signature(SYNTH_SIGNING_SECRET, &outside, "{body}"),
    );
    assert!(
        matches!(&expired, Err(PlatformError::Auth(msg)) if msg.contains("stale")),
        "a 360 s-old delivery must be expired as Auth (stale), got {expired:?}"
    );
    let future = (secs + 3600).to_string();
    slack
        .verify_signature(
            &future,
            "{body}",
            &slack_v0_signature(SYNTH_SIGNING_SECRET, &future, "{body}"),
        )
        .expect("the one-sided window finding still holds (future passes)");

    // (4) REAL WINDOW #2 — the two-sided webhook replay gate: `now` is a
    // parameter, so the boundary is deterministic — exactly at tolerance is
    // fresh, one second beyond either side is stale.
    let base = 1_700_062_100u64;
    let fixed_now = UNIX_EPOCH + Duration::from_secs(base);
    let tolerance = Duration::from_secs(300);
    assert!(verify_webhook_timestamp(base - 300, tolerance, fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base + 300, tolerance, fixed_now).is_ok());
    let stale = verify_webhook_timestamp(base - 301, tolerance, fixed_now).unwrap_err();
    assert!(matches!(
        stale,
        PlatformError::InvalidInput(msg) if msg == "stale webhook timestamp"
    ));
    let future_skew = verify_webhook_timestamp(base + 301, tolerance, fixed_now).unwrap_err();
    assert!(matches!(
        future_skew,
        PlatformError::InvalidInput(msg) if msg == "stale webhook timestamp"
    ));

    // (5) REAL WINDOW #3 — the RetryPolicy backoff windows: the default
    // curve is monotone, bounded at 60 s, and carries exactly 5 attempts —
    // the crate's real retry-window surface.
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(2), Duration::from_secs(4));
    assert_eq!(policy.delay_for(6), Duration::from_secs(60));
    assert_eq!(policy.delay_for(100), Duration::from_secs(60));
    let mut previous = Duration::ZERO;
    for attempt in 0..=31u32 {
        let delay = policy.delay_for(attempt);
        assert!(delay >= previous, "the curve is monotone");
        assert!(delay <= Duration::from_secs(60), "the curve is bounded");
        previous = delay;
    }

    // (6) REAL BOUNDARY — the V23 scrub: a telegram Transport error embeds
    // the request URL (which carries the token) and the scrub layer
    // replaces the token with the redaction marker.
    let dead = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    match dead.send(&plain_to(TG_CHAT, "scrub probe")) {
        Err(PlatformError::Transport(msg)) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the scrub layer must redact the token from the error path, got {msg:?}"
            );
            assert!(
                msg.contains("/sendMessage"),
                "the scrubbed message keeps the wire shape (method), got {msg:?}"
            );
        }
        other => panic!("expected a Transport refusal, got {other:?}"),
    }

    // (7) THE CALLER-SIDE SEAM: the expiring outbox over the REAL adapter.
    // Three messages parked with expiry instants; at t=100 two are already
    // expired and drop BEFORE the wire while the survivor delivers; then a
    // freshly parked message whose expiry has passed drops too, and the
    // wire total never moves.
    let (url, hits, log) = scripted_loopback(vec![(200, TG_OK_621_A.into())]);
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    assert!(url.starts_with("http://127.0.0.1:"), "host-local only");

    let mut outbox = ExpiringOutbox::new();
    outbox.park(50, plain_to(TG_CHAT, "expires at t+50, probe one"));
    outbox.park(50, plain_to(TG_CHAT, "expires at t+50, probe two"));
    outbox.park(300, plain_to(TG_CHAT, "expires at t+300, survivor"));

    let outcomes = outbox.deliver(&telegram, 100);
    assert_eq!(outcomes.len(), 1, "the unexpired survivor delivers");
    let receipt = outcomes[0].as_ref().expect("the survivor delivers");
    assert_eq!(receipt.platform, "telegram");
    assert_eq!(receipt.chat, TG_CHAT);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "exactly one wire send happened"
    );
    assert_eq!(outbox.dropped, 2, "the two expired messages dropped");
    assert!(
        outbox.parked.is_empty(),
        "a delivered message leaves the outbox (consumed, not re-queued)"
    );

    // A freshly parked message whose expiry has already passed: dropped at
    // the next deliver, still without touching the wire.
    outbox.park(150, plain_to(TG_CHAT, "expires at t+150, late arrival"));
    let outcomes = outbox.deliver(&telegram, 200);
    assert!(
        outcomes.is_empty(),
        "the expired late arrival must not deliver"
    );
    assert_eq!(outbox.dropped, 3, "the late arrival dropped, counted");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "an expired message must NEVER touch the wire"
    );
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].path().ends_with("/sendMessage"),
        "only a real send reached the listener, saw {requests:?}"
    );

    // (8) STATIC: the contract still declares exactly seven members and none
    // of the absent ones — the day an ephemeral member appears, this row's
    // decision must be revisited (needles assembled per house rules).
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
    assert_eq!(
        trait_block.matches("fn ").count(),
        7,
        "the contract must declare exactly seven members — a new member is a decision-table \
         event (task 624)"
    );
    for absent in [
        concat!("fn eph", "emeral"),
        concat!("fn ex", "pire"),
        concat!("fn pin", "_"),
    ] {
        assert!(
            !trait_block.contains(absent),
            "the contract grew {absent:?} — re-pin the task-621 decision"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 622 — pinned messages listed (surface pinned absent; the typed anchor
// contract live; the registry inventory; the caller-side pin book).
// ---------------------------------------------------------------------------

/// Task 622: no pin, unpin or pins-list API exists in the crate — pinned by
/// source sentinels over the messaging sources. The real halves are pinned
/// live: (a) the typed `MessageRef` anchors the adapters mint on send and
/// consume on edit/delete — exact wire bodies; (b) the name-keyed
/// `AdapterRegistry`, the crate's one list surface (adapters, not
/// messages); (c) the caller-side pin book fed by real receipts, deduped,
/// listed in insertion order.
#[test]
fn task622_pinned_messages_pinned_absent_anchor_contract_live() {
    // (1) THE CRATE OWNS NONE: zero pins vocabulary in the messaging
    // sources' non-test code.
    for path in messaging_source_paths() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("un", "pin"),
            concat!("pin", "ned"),
            concat!("pi", "n_"),
            concat!("fn pi", "n("),
            concat!("pins_a", "dd"),
            concat!("pins_l", "ist"),
        ] {
            assert!(
                !code.contains(needle),
                "SENTINEL (task 622): {} now contains {needle:?} — a pins surface landed in \
                 the messaging layer; re-pin the task-622 decision row",
                path.display()
            );
        }
    }

    // (2) THE ANCHOR CONTRACT: the adapters mint typed MessageRef anchors on
    // send and consume exactly those anchors on edit/delete. One telegram
    // loopback scripts the whole story: three sends (three anchors), one
    // edit, one delete — all through the anchor, wire bodies pinned.
    let (url, hits, log) = scripted_loopback(vec![
        (200, TG_OK_622_A.into()),
        (200, TG_OK_622_B.into()),
        (200, TG_OK_622_C.into()),
        (200, TG_EDIT_OK_622.into()),
        (200, TG_DELETE_OK_622.into()),
    ]);
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());

    let mut book = PinBook::default();
    for text in ["pin book one", "pin book two", "pin book three"] {
        let receipt = telegram
            .send(&plain_to(TG_CHAT, text))
            .expect("the send delivers");
        assert_eq!(receipt.platform, "telegram");
        assert_eq!(receipt.chat, TG_CHAT);
        assert!(
            book.record(&receipt),
            "each receipt mints a fresh anchor: {receipt:?}"
        );
    }
    assert_eq!(book.len(), 3, "three anchors recorded");
    assert!(!book.is_empty());
    let listed: Vec<(String, String)> = book.list().to_vec();
    assert_eq!(
        listed,
        vec![
            (TG_CHAT.to_string(), "62211".to_string()),
            (TG_CHAT.to_string(), "62212".to_string()),
            (TG_CHAT.to_string(), "62213".to_string()),
        ],
        "the book lists the anchors in insertion order (the crate cannot do this — \
         the sentinel above pins that)"
    );
    // Re-adding the same anchor dedups, in place.
    let duplicate = MessageRef {
        platform: "telegram".into(),
        chat: TG_CHAT.into(),
        message_id: "62212".into(),
    };
    assert!(
        !book.record(&duplicate),
        "a repeated anchor must dedup, not duplicate"
    );
    assert_eq!(book.len(), 3);

    // The anchor CONSUMES: the edit and the delete take exactly the recorded
    // anchor (chat + message_id), typed, with the wire bodies pinned.
    let anchor = MessageRef {
        platform: "telegram".into(),
        chat: TG_CHAT.into(),
        message_id: "62212".into(),
    };
    let edited = telegram
        .edit(&anchor, &plain_to(TG_CHAT, "pin book two, edited"))
        .expect("the anchor edits");
    assert_eq!(edited.message_id, "62212", "telegram edits in place");
    telegram.delete(&anchor).expect("the anchor deletes");

    assert_eq!(
        hits.load(Ordering::SeqCst),
        5,
        "three sends + edit + delete"
    );
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 5);
    assert!(requests[0].path().ends_with("/sendMessage"));
    assert!(requests[3].path().ends_with("/editMessageText"));
    assert!(requests[4].path().ends_with("/deleteMessage"));
    let edit_body: serde_json::Value =
        serde_json::from_str(&requests[3].body).expect("real JSON body");
    assert_eq!(edit_body["message_id"].as_i64(), Some(62212));
    assert_eq!(edit_body["chat_id"].as_i64(), Some(-62100));
    assert_eq!(edit_body["text"].as_str(), Some("pin book two, edited"));
    let delete_body: serde_json::Value =
        serde_json::from_str(&requests[4].body).expect("real JSON body");
    assert_eq!(delete_body["message_id"].as_i64(), Some(62212));

    // (3) THE REGISTRY IS THE ONE LIST SURFACE: adapters, not messages. The
    // four real adapters list with intact name chains; an unregistered
    // platform name refuses with the registry's typed NotFound.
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
    assert_eq!(registry.len(), 4, "the inventory: four real adapters");
    for name in ["telegram", "discord", "matrix", "slack"] {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("{name}: expected in the inventory, got {e:?}"));
        assert_eq!(adapter.name(), name, "the name chain must be intact");
    }
    match registry.get("feishu") {
        Err(PlatformError::NotFound(msg)) => assert!(
            msg.contains("feishu") && msg.contains("adapter"),
            "the refusal must name the missing adapter, got {msg:?}"
        ),
        other => panic!("expected the registry's NotFound, got {:?}", other.err()),
    }
}

// ---------------------------------------------------------------------------
// Task 623 — the messaging-6 fixtures replay without network.
// ---------------------------------------------------------------------------

/// One recorded step of the messaging-6 edit arc fixture.
#[derive(Debug, Deserialize)]
struct ArcStep {
    step: u32,
    platform: String,
    kind: String,
    body: serde_json::Value,
}

/// The committed messaging-6 fixture: the recorded edit arc.
#[derive(Debug, Deserialize)]
struct ArcFixture {
    corpus: String,
    wave: String,
    steps: Vec<ArcStep>,
}

/// Task 623: the messaging-6 fixture is the recorded five-step edit arc,
/// committed under `tests/fixtures/wave7_messaging/` (the batch-6
/// convention: one JSON corpus plus its human-readable commands markdown,
/// of which only the `.json` file is parsed). The flat fixture set stays
/// exactly the three V4-era telegram updates (tasks 475 / 585 count only
/// the flat dir). The arc replays through the REAL adapters' edit wire
/// paths — telegram receive + edit, slack edit, discord edit, matrix edit —
/// over four 127.0.0.1 loopbacks, with every request body pinned against
/// the fixture. Zero packets leave the machine.
#[test]
fn task623_messaging6_fixtures_replay_without_network() {
    // (1) The flat fixture set is still exactly the three V4-era files:
    // platform-6 added nothing there (tasks 475 / 585, restated).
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
        "the flat fixture set moved — tasks 475 / 585 and the wave-7 docs must be re-pinned \
         consciously"
    );

    // (2) The messaging-6 fixture dir: exactly two files — the JSON corpus
    // and the commands markdown (the batch-6 convention). Only the .json
    // file is parsed as JSON by the audit scans.
    let wave7 = wave7_fixture_paths();
    assert_eq!(
        wave7.len(),
        2,
        "the messaging-6 fixture dir holds the corpus and its commands markdown"
    );
    let corpus_path = wave7
        .iter()
        .find(|p| {
            p.file_name()
                .expect("named")
                .to_string_lossy()
                .ends_with(".json")
        })
        .unwrap_or_else(|| panic!("the corpus JSON is missing from the wave7 fixture dir"))
        .clone();
    assert!(
        corpus_path
            .file_name()
            .expect("named")
            .to_string_lossy()
            .ends_with("messaging6_edit_arc.json"),
        "the arc fixture moved: {}",
        corpus_path.display()
    );
    let commands_path = wave7
        .iter()
        .find(|p| {
            p.file_name()
                .expect("named")
                .to_string_lossy()
                .ends_with(".md")
        })
        .unwrap_or_else(|| panic!("the commands markdown is missing from the wave7 fixture dir"));
    let commands = fs::read_to_string(commands_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", commands_path.display()));
    assert!(
        commands.contains("cargo test -p hermes-platforms --test wave7_messaging"),
        "the commands markdown must pin the offline command (the batch-6 convention)"
    );

    // (3) Parse the arc: five steps, indexed by (platform, kind) so a
    // reordered or edited fixture fails loudly.
    let raw = fs::read_to_string(&corpus_path)
        .unwrap_or_else(|e| panic!("replay: cannot read {}: {e}", corpus_path.display()));
    let arc: ArcFixture = serde_json::from_str(&raw).expect("the arc fixture is real JSON");
    assert!(
        arc.corpus.contains("messaging-6"),
        "the fixture must name its wave corpus: {}",
        arc.corpus
    );
    assert_eq!(arc.wave, "V62", "the fixture names its wave");
    assert_eq!(arc.steps.len(), 5, "the arc is five recorded steps");
    let expected_steps = [
        ("telegram", "inbound_update"),
        ("telegram", "edit_receipt"),
        ("slack", "edit_receipt"),
        ("discord", "edit_receipt"),
        ("matrix", "edit_receipt"),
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
    let tg_edit_receipt = step("telegram", "edit_receipt");
    let sl_edit_receipt = step("slack", "edit_receipt");
    let dc_edit_receipt = step("discord", "edit_receipt");
    let mx_edit_receipt = step("matrix", "edit_receipt");
    let inbound_text = inbound["message"]["text"]
        .as_str()
        .expect("the arc's update carries text")
        .to_string();
    let edited_text = "edited: the messaging-6 arc is live";

    // (4) Replay the arc through the REAL edit wire paths, one loopback per
    // platform. The inbound update is wrapped in the getUpdates envelope at
    // serve time (the wave-5 pattern; the fixture bytes stay untouched).
    let tg_script = vec![
        (200, format!("{{\"ok\":true,\"result\":[{inbound}]}}")),
        (200, tg_edit_receipt.to_string()),
    ];
    let (tg_url, tg_hits, tg_log) = scripted_loopback(tg_script);
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![(200, sl_edit_receipt.to_string())]);
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![(200, dc_edit_receipt.to_string())]);
    let (mx_url, mx_hits, mx_log) = scripted_loopback(vec![(200, mx_edit_receipt.to_string())]);
    for url in [&tg_url, &sl_url, &dc_url, &mx_url] {
        assert!(
            url.starts_with("http://127.0.0.1:"),
            "the replay is host-local: {url}"
        );
    }
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());
    let mx = MatrixAdapter::new(mx_url.as_str());

    // Step 1: the source update arrives over the real receive path, exactly
    // as the fixture recorded it.
    let received = tg.receive(Duration::from_secs(0)).expect("replay receive");
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].platform, "telegram");
    assert_eq!(received[0].chat, TG_CHAT);
    assert_eq!(received[0].text, inbound_text);
    assert_eq!(received[0].message_id, "62100");

    // Step 2: the telegram edit — the anchor from the received update, the
    // receipt from the fixture.
    let tg_anchor = MessageRef {
        platform: "telegram".into(),
        chat: TG_CHAT.into(),
        message_id: "62100".into(),
    };
    let tg_edited = tg
        .edit(&tg_anchor, &plain_to(TG_CHAT, edited_text))
        .expect("replay telegram edit");
    assert_eq!(
        tg_edit_receipt["result"]["message_id"].as_i64(),
        Some(62101),
        "the fixture's edit receipt is what the wire returned"
    );
    assert_eq!(tg_edited.message_id, "62101");
    assert_eq!(tg_edited.chat, TG_CHAT);

    // Step 3: the slack edit on its own anchor.
    let sl_anchor = MessageRef {
        platform: "slack".into(),
        chat: SL_CHAT.into(),
        message_id: "1700062100.000621".into(),
    };
    let sl_edited = sl
        .edit(&sl_anchor, &plain_to(SL_CHAT, edited_text))
        .expect("replay slack edit");
    assert_eq!(
        sl_edit_receipt["ts"].as_str(),
        Some("1700062101.000621"),
        "the fixture's edit receipt is what the wire returned"
    );
    assert_eq!(sl_edited.message_id, "1700062101.000621");

    // Step 4: the discord edit on its own anchor.
    let dc_anchor = MessageRef {
        platform: "discord".into(),
        chat: DC_CHAT.into(),
        message_id: "62340".into(),
    };
    let dc_edited = dc
        .edit(&dc_anchor, &plain_to(DC_CHAT, edited_text))
        .expect("replay discord edit");
    assert_eq!(
        dc_edit_receipt["id"].as_str(),
        Some("62341"),
        "the fixture's edit receipt is what the wire returned"
    );
    assert_eq!(dc_edited.message_id, "62341");

    // Step 5: the matrix edit on its own anchor — the m.replace shape.
    let mx_anchor = MessageRef {
        platform: "matrix".into(),
        chat: MX_ROOM.into(),
        message_id: "$orig621:example.org".into(),
    };
    let mx_edited = mx
        .edit(&mx_anchor, &plain_to(MX_ROOM, edited_text))
        .expect("replay matrix edit");
    assert_eq!(
        mx_edit_receipt["event_id"].as_str(),
        Some("$62951w7m6:example.org"),
        "the fixture's edit receipt is what the wire returned"
    );
    assert_eq!(mx_edited.message_id, "$62951w7m6:example.org");

    // (5) The wire log: every step rode its own real endpoint, the bodies
    // match the fixture's receipts, and the counts are exact.
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        2,
        "telegram: receive + edit"
    );
    assert_eq!(sl_hits.load(Ordering::SeqCst), 1, "slack: edit");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1, "discord: edit");
    assert_eq!(mx_hits.load(Ordering::SeqCst), 1, "matrix: edit");
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let sl_requests = sl_log.lock().expect("log lock").clone();
    let dc_requests = dc_log.lock().expect("log lock").clone();
    let mx_requests = mx_log.lock().expect("log lock").clone();
    assert!(
        tg_requests[0].path().contains("/getUpdates"),
        "expected the getUpdates poll, saw {:?}",
        tg_requests[0].request_line
    );
    assert!(tg_requests[1].path().ends_with("/editMessageText"));
    let tg_body: serde_json::Value =
        serde_json::from_str(&tg_requests[1].body).expect("real JSON body");
    assert_eq!(tg_body["message_id"].as_i64(), Some(62100));
    assert_eq!(tg_body["chat_id"].as_i64(), Some(-62100));
    assert_eq!(tg_body["text"].as_str(), Some(edited_text));
    assert!(sl_requests[0].path().contains("/chat.update"));
    let sl_body: serde_json::Value =
        serde_json::from_str(&sl_requests[0].body).expect("real JSON body");
    assert_eq!(sl_body["channel"].as_str(), Some(SL_CHAT));
    assert_eq!(sl_body["ts"].as_str(), Some("1700062100.000621"));
    assert_eq!(sl_body["text"].as_str(), Some(edited_text));
    assert!(
        dc_requests[0]
            .path()
            .ends_with("/channels/62130/messages/62340"),
        "the discord edit rides the message PATCH path, saw {:?}",
        dc_requests[0].request_line
    );
    let dc_body: serde_json::Value =
        serde_json::from_str(&dc_requests[0].body).expect("real JSON body");
    assert_eq!(dc_body["content"].as_str(), Some(edited_text));
    assert!(
        mx_requests[0].path().contains("/send/m.room.message/"),
        "the matrix edit rides the send event path, saw {:?}",
        mx_requests[0].request_line
    );
    let mx_body: serde_json::Value =
        serde_json::from_str(&mx_requests[0].body).expect("real JSON body");
    assert_eq!(
        mx_body["body"].as_str(),
        Some("* edited: the messaging-6 arc is live")
    );
    assert_eq!(
        mx_body["m.new_content"]["body"].as_str(),
        Some(edited_text),
        "the edited text rides m.new_content"
    );
    assert_eq!(
        mx_body["m.relates_to"]["rel_type"].as_str(),
        Some("m.replace"),
        "the edit relation is m.replace"
    );
    assert_eq!(
        mx_body["m.relates_to"]["event_id"].as_str(),
        Some("$orig621:example.org"),
        "the relation points at the anchor's event id"
    );
}

// ---------------------------------------------------------------------------
// Task 624 — the messaging-6 decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 624: the decision table is a real snapshot — ten rows, ids 621–630
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams.
#[test]
fn task624_messaging6_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave7_messaging.rs");

    // Shape: ten rows, ids exactly 621..=630, in order.
    assert_eq!(table.len(), 10, "messaging-6 covers exactly tasks 621-630");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (621..=630).collect();
    assert_eq!(ids, expected, "the table must cover 621-630 in order");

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
                test.starts_with(&format!("task{}", row.task)),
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
        docs.contains("## THE MESSAGING-6 DECISION TABLE (task 624)"),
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
    // - the 621/622 rows: the absent vocabulary is still absent and the
    //   real windows still exist;
    for path in messaging_source_paths() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("eph", "emeral"),
            concat!("expi", "ry"),
            concat!("un", "pin"),
        ] {
            assert!(
                !code.contains(needle),
                "the 621/622 rows rotted: {} contains {needle:?}",
                path.display()
            );
        }
    }
    let slack_src = fs::read_to_string(crate_dir().join("src").join("slack.rs"))
        .expect("slack.rs is part of the audited tree");
    assert!(
        slack_src.contains("SIGNATURE_MAX_AGE_SECS"),
        "the 621 row rotted: the slack staleness window moved"
    );
    let security_src = fs::read_to_string(crate_dir().join("src").join("security.rs"))
        .expect("security.rs is part of the audited tree");
    assert!(
        security_src.contains("pub fn verify_webhook_timestamp"),
        "the 621 row rotted: the two-sided replay window moved"
    );
    //
    // - the 623 row: the replay inputs exist (flat set untouched, the
    //   messaging-6 dir populated);
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the 623 row's flat-fixture half moved"
    );
    assert_eq!(
        wave7_fixture_paths().len(),
        2,
        "the 623 row's messaging-6 fixture half moved"
    );
    //
    // - the 625 row: this file carries only split-literal vendor needles;
    for host in [
        concat!("api.telegram.or", "g"),
        concat!("discord.co", "m"),
        concat!("slack.co", "m"),
        concat!("matrix.or", "g"),
    ] {
        assert!(
            !this.contains(host),
            "the 625 row rotted: this file carries a joined vendor host literal"
        );
    }
    //
    // - the 626 row: the audit is non-vacuous (the marker set detects its
    //   own assembled needles in a control string);
    let marker = concat!("de", "ferred");
    let control = format!("control {marker} marker");
    assert!(
        control.contains(marker),
        "the 626 row's scanner must be live"
    );
    //
    // - the 629 row: the edit member is declared once per adapter file and
    //   the matrix relation shape is still the wire shape;
    for file in ["telegram.rs", "slack.rs", "discord.rs", "matrix.rs"] {
        let raw = fs::read_to_string(crate_dir().join("src").join(file))
            .unwrap_or_else(|e| panic!("audit: cannot read {file}: {e}"));
        let code = code_only(&raw);
        assert_eq!(
            code.matches("fn edit(").count(),
            1,
            "{file}: the typed edit member moved"
        );
    }
    let matrix_src = fs::read_to_string(crate_dir().join("src").join("matrix.rs"))
        .expect("matrix.rs is part of the audited tree");
    assert!(
        matrix_src.contains(concat!("m.repla", "ce")) && matrix_src.contains("m.new_content"),
        "the 629 row rotted: the matrix relation shape moved"
    );
    //
    // - the 630 row: the changelog entry exists (the full pin is task
    //   630's); here only the heading's presence is re-checked.
    let changelog = fs::read_to_string(workspace_dir().join("CHANGELOG.md"))
        .expect("the repo-root CHANGELOG.md is readable");
    assert!(
        changelog.contains("Vibe messaging hardening 6"),
        "the 630 row rotted: the changelog entry moved"
    );
}

// ---------------------------------------------------------------------------
// Task 625 — no platform test touches the live network.
// ---------------------------------------------------------------------------

/// The URL-literal host extractor (the wave files' shared shape): every
/// `http://` / `https://` occurrence's host run, up to the first
/// path/port/quote/space character.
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

/// Task 625: the whole platform tests tree (this file included) carries no
/// complete vendor base URL, no websocket scheme, no dial/udp/spawn
/// primitive, and every URL-literal host in code is the loopback except the
/// three pinned documentation strings. The scanner is proven with a
/// runtime-assembled positive control, and this file carries only
/// split-literal vendor needles.
#[test]
fn task625_no_platform_test_touches_the_live_network() {
    // The tests-dir inventory, this file included and pinned into it so the
    // scan cannot pass vacuously.
    let files = test_rs_files();
    assert!(
        files.len() >= 23,
        "the sibling inventory must be non-trivial, found {}",
        files.len()
    );
    let names: Vec<String> = files
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    for required in [
        "wave7_messaging.rs",
        "wave6_multiplatform.rs",
        "wave5_messaging.rs",
    ] {
        assert!(
            names.iter().any(|n| n == required),
            "scan guard: {required} must be in the tests-dir inventory"
        );
    }

    // The canonical vendor hosts, assembled so this file's own source never
    // carries one complete.
    let scheme = concat!("htt", "ps://");
    let tg_host = concat!("api.telegram.or", "g");
    let dc_host = concat!("discord.co", "m");
    let sl_host = concat!("slack.co", "m");
    let sl_hook_prefix = concat!("hooks.slack.co", "m");
    let mx_host = concat!("matrix.or", "g");

    let mut slack_total = 0usize;
    let mut hooked_total = 0usize;
    let mut all_hosts: Vec<String> = Vec::new();
    for path in &files {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));

        // No complete vendor BASE URL anywhere — not even in comments.
        for host in [tg_host, dc_host, sl_host, mx_host] {
            let base = format!("{scheme}{host}");
            assert!(
                !raw.contains(&base),
                "{} references the live base URL {base:?} — no platform test may name a \
                 live vendor endpoint",
                path.display()
            );
        }
        assert!(
            !raw.contains(concat!("ws", "s://")),
            "{} contains a websocket URL — the gateway blocker must stay named, not dialed",
            path.display()
        );

        // No live vendor host name in CODE (comments stripped): the four
        // hosts. Slack's carve-out: its only allowed occurrences sit inside
        // the hooks-slack webhook-needle family (scanner needles, never
        // client targets).
        let code = strip_line_comments(&raw).to_lowercase();
        for host in [tg_host, dc_host, mx_host] {
            assert!(
                !code.contains(host),
                "no-live-network audit (task 625): {} carries the live host {host:?} in code",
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
                "no-live-network audit (task 625): {} contains {needle:?}",
                path.display()
            );
        }

        // Every URL-literal host in code lands in the collector for the
        // allowlist check below.
        all_hosts.extend(url_hosts(&strip_line_comments(&raw)));
    }
    assert!(
        slack_total >= 1 && slack_total == hooked_total,
        "the webhook-needle family must still exist (and stay fully hooked) for this \
         audit to be non-vacuous"
    );

    // The URL-literal host allowlist (task 537's inventory, re-pinned): the
    // loopback everywhere, plus the pinned documentation strings and the
    // loopback-bound placeholders (telegram_v4's spawned listener binds
    // 127.0.0.1:0 and formats its base from the resolved `addr`; wave2's
    // `{LOOPBACK_HOST}` placeholder is the same shape).
    assert!(
        !all_hosts.is_empty(),
        "the test tree must contain its loopback URLs"
    );
    assert!(
        all_hosts.iter().all(|h| {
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
        "unexpected non-loopback URL host in the test tree: {all_hosts:?}"
    );
    assert_eq!(
        all_hosts.iter().filter(|h| *h == "github.com").count(),
        1,
        "the buzz install hint (parity string, never a client target)"
    );
    assert_eq!(
        all_hosts.iter().filter(|h| *h == "raft.build").count(),
        1,
        "the raft install hint (parity string, never a client target)"
    );
    assert_eq!(
        all_hosts.iter().filter(|h| *h == "host").count(),
        2,
        "the rollup stripper's synthetic sample"
    );
    assert!(
        all_hosts.iter().filter(|h| *h == "127.0.0.1").count() >= 20,
        "the scripted listeners and the unroutable probe must still be loopback"
    );

    // This file's own listener: bound to the loopback by construction —
    // pinned behaviorally here (the bind's resolved address is the
    // loopback), so this wave's claim is not just textual.
    let (probe_url, _probe_hits, _probe_log) = scripted_loopback(vec![(200, "{}".to_string())]);
    assert!(
        probe_url.starts_with("http://127.0.0.1:"),
        "this file's listener is host-local: {probe_url}"
    );

    // The scanner is live: a runtime-assembled URL is detected (positive
    // control); the assembled needle never appears in this source.
    let planted_host = format!("{scheme}{}", "dial-me.example");
    assert_eq!(
        url_hosts(&planted_host),
        vec!["dial-me.example".to_string()],
        "positive control: the host extractor must flag an assembled URL"
    );

    // Self-discipline proof: this file carries only the SPLIT halves — no
    // complete vendor host literal anywhere in its own source.
    let this = include_str!("wave7_messaging.rs");
    for host in [tg_host, dc_host, sl_host, mx_host, sl_hook_prefix] {
        assert!(
            !this.contains(host),
            "this file must carry only split-literal host needles, never a joined one"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 626 — the no-replacement audit for messaging-6 code.
// ---------------------------------------------------------------------------

/// The deferred-work and scripted-replacement needles (task 626), assembled
/// from two or more fragments each so this file's source never contains one
/// itself.
const REPLACEMENT_NEEDLES: &[&str] = &[
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("stand", "in"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
    concat!("du", "mmy"),
    concat!("pla", "ceholder"),
];

/// Task 626: the seven messaging sources (comments stripped, test-gated
/// code excluded) are free of deferred-work and scripted-replacement
/// markers — every path that exists is a real path — the stripper and the
/// cfg(test) split are proven load-bearing, and the landed surfaces stay
/// wired. A marker is allowed only on a line carrying the audit's allow
/// marker; today none exists in production code.
#[test]
fn task626_no_replacement_audit_for_messaging6_sources() {
    let sources = messaging_source_paths();
    assert_eq!(
        sources.len(),
        7,
        "the messaging-6 audit set is the seven messaging sources"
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

    // The line-wise marker audit over each production half.
    let skip = concat!("no-repla", "cement: allow");
    for path in &sources {
        let code = production_half(path);
        for (n, line) in code.lines().enumerate() {
            let lower = line.to_ascii_lowercase();
            for marker in REPLACEMENT_NEEDLES {
                if lower.contains(marker) {
                    assert!(
                        line.contains(skip),
                        "no-replacement audit (task 626): {}:{} contains {marker:?} — every \
                         messaging path that exists must be a real path: {}",
                        path.display(),
                        n + 1,
                        line.trim()
                    );
                }
            }
        }
    }

    // The needle assembly is non-vacuous: each fragment pair reassembles to
    // the real word, and the scanner detects it in a control string.
    for needle in REPLACEMENT_NEEDLES {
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
        adapter_src.contains(concat!("fn scrub_", "secret")) && adapter_src.contains("[REDACTED]"),
        "the V23 scrub layer must stay wired into the adapter contract"
    );
}

// ---------------------------------------------------------------------------
// Task 627 — the secret scan for messaging-6 fixtures.
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so `SyNtH`-style markers match too. The `secret-scan: allow`
/// marker rides the same rule (the xtask scan spares those lines).
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "canary", "never-log"];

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
/// prefix at a token boundary (so "task-621" never matches the s/k needle)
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
    (concat!("gh", "o_"), 16),
    (concat!("gh", "s_"), 16),
    (concat!("gh", "u_"), 16),
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // forge-lab PATs
    (concat!("sh", "pat_"), 16), // shop PATs
    (concat!("s", "k-ant-"), 16),
    (concat!("s", "k_live_"), 16),
    (concat!("A", "KIA"), 16), // cloud access-key ids
    (concat!("A", "SIA"), 16),
    (concat!("A", "Iza"), 16),                    // web-service key ids
    (concat!("np", "m_"), 16),                    // registry tokens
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

/// The fixture JSON keys that would mark a fixture credential-shaped
/// (assembled so this file's source never carries one complete).
const CREDENTIAL_KEY_NEEDLES: &[&str] = &[
    concat!("to", "ken"),
    concat!("sec", "ret"),
    concat!("pass", "word"),
    concat!("au", "th"),
    concat!("api_", "key"),
    concat!("cr", "ed"),
];

/// Collect every object key in a JSON value (recursively), lowercased.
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

/// Task 627: the whole fixtures tree — the flat V4-era set, the wave-six
/// recorded corpora, and the messaging-6 arc — plus this file's recorded
/// wire bodies and the file itself are credential-free. Proof order: (1)
/// positive controls (runtime-assembled, so no live-shaped literal exists
/// in this file's source); (2) negative controls + the marker convention;
/// (3) the fixtures (every .json file real JSON, scanned clean, no
/// credential-shaped key); (4) this file's recorded bodies and the file
/// itself; (5) no environment reads.
#[test]
fn task627_secret_scan_for_messaging6_fixtures() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled, so no live-shaped literal exists in
    // this file's source.
    let probe_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&probe_key).is_empty(),
        "the scanner must flag a credential-shaped key"
    );
    let probe_chat = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&probe_chat).is_empty(),
        "the scanner must flag a chat-family token"
    );
    let probe_forge = format!("{}{}", concat!("gh", "p_"), "0123456789abcdefghij"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&probe_forge).is_empty(),
        "the scanner must flag a forge personal-access token"
    );
    let probe_cloud = format!("{}{}", concat!("A", "KIA"), "3EXAMPLE7EXAMPLE"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&probe_cloud).is_empty(),
        "the scanner must flag a cloud access-key id"
    );
    let probe_header = format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&probe_header).is_empty(),
        "the scanner must flag a header credential"
    );
    let aa_prefix = concat!("A", "A");
    let token_run = "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6"; // secret-scan: allow (planted synthetic)
    let probe_bot = format!("{}:{}{}", "12345678", aa_prefix, token_run); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_text(&probe_bot).is_empty(),
        "the scanner must flag a Bot-API-shaped token"
    );

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-621 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{probe_key} planted synthetic"); // secret-scan: allow (planted synthetic)
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The whole fixtures tree, walked recursively: every file must be
    // scanned; every .json file must additionally be real JSON with no
    // credential-shaped key. The batch-6 convention puts a human-readable
    // commands markdown beside the corpora: only `.json` files are parsed
    // as JSON, and every file is still scanner-clean above.
    let fixtures_dir = crate_dir().join("tests").join("fixtures");
    let mut fixture_files = Vec::new();
    files_under(&fixtures_dir, &mut fixture_files);
    assert!(
        fixture_files.len() >= 9,
        "scan guard: expected the flat set, the wave-six corpora and the messaging-6 arc \
         (found {})",
        fixture_files.len()
    );
    assert!(
        fixture_files
            .iter()
            .any(|p| p.file_name().expect("named").to_string_lossy() == "messaging6_edit_arc.json"),
        "scan guard: the messaging-6 corpus must be covered"
    );
    for path in &fixture_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 627): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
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
                    "secret scan (task 627): {} carries credential-shaped key {key:?} — \
                     fixtures must hold synthetic fields only",
                    path.display()
                );
            }
        }
    }

    // (4) This file's recorded wire bodies and the file itself: same rule.
    for body in [
        TG_OK_621_A,
        TG_OK_622_A,
        TG_OK_622_B,
        TG_OK_622_C,
        TG_EDIT_OK_622,
        TG_DELETE_OK_622,
        TG_EDIT_OK_629,
        SL_EDIT_OK_629,
        DC_EDIT_OK_629,
        MX_EDIT_OK_629,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "the recorded wire body must be credential-free (task 627)"
        );
    }
    let this = include_str!("wave7_messaging.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 627)"
    );

    // (5) No environment reads: the rollup's task-347/task-597 pins count
    // the cross-file environment reads at exactly the two guard files.
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: the rollup's cross-file pin counts them"
    );
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one compile-time manifest read: the crate root"
    );
}

// ---------------------------------------------------------------------------
// Task 628 — messaging-6 limits + residual risks (documented in this file's
// module docs; the test keeps the claims from rotting).
// ---------------------------------------------------------------------------

/// Task 628: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task628_messaging6_limits_and_residual_risks_hold() {
    let this = include_str!("wave7_messaging.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 628)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 628)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "The ephemeral surface is caller-side (task 621)",
        "The slack staleness window is the crate's one real expiring gate",
        "The pin book is trust-based and memory-only (task 622)",
        "The registry inventory lists adapters, not messages (task 622)",
        "The fixture arc is a snapshot (task 623)",
        "The decision table is a snapshot (task 624)",
        "The no-live-network audit is source-oriented (task 625)",
        "The no-replacement audit is code-only (task 626)",
        "The secret scan is line-oriented and marker-spared (task 627)",
        "Edit history preservation is protocol-side only (task 629)",
        "The changelog pin is a snapshot (task 630)",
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
        "a future-dated slack delivery passes the adapter window",
        "the caller-side outbox drops expired items silently",
        "the pin book's dedup keys on (chat, message_id) per platform",
        "the scripted loopback is in-memory only",
        "the tests-dir scan is a snapshot",
        "the marker audit trusts the allow marker",
        "the scan cannot see shapeless credentials",
        "an edit that lands after the original is gone surfaces the platform's typed error",
        "the changelog entry records evidence and ownership only",
    ] {
        assert!(
            docs_lower.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The absent surfaces the limits name stay absent: no ephemeral,
    // pins or edit-history vocabulary in the messaging sources.
    for path in messaging_source_paths() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("eph", "emeral"),
            concat!("expi", "ry"),
            concat!("pin", "ned"),
            concat!("revisi", "on"),
        ] {
            assert!(
                !code.contains(needle),
                "the documented contract limit rotted: {} now has {needle:?}",
                path.display()
            );
        }
    }
    //
    // (2) The documented RetryPolicy window is the real curve.
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(2), Duration::from_secs(4));
    assert_eq!(policy.delay_for(6), Duration::from_secs(60));
    //
    // (3) The documented caps are the crate's real caps.
    assert_eq!(MAX_INBOUND_MESSAGE_BYTES, 1_048_576);
    assert_eq!(MAX_OUTBOUND_MESSAGE_BYTES, 1_048_576);
    //
    // (4) The documented slack window: the constant is 300 s in the source
    // (its value is checked live with tick-safe margins in task 621; here
    // the source half is pinned so the constant cannot move silently).
    let slack_src = fs::read_to_string(crate_dir().join("src").join("slack.rs"))
        .expect("slack.rs is part of the audited tree");
    let window_needle = concat!("SIGNATURE_MAX_AGE_SECS: i64 = ", "300");
    assert!(
        slack_src.contains(window_needle),
        "the documented 300 s staleness window moved"
    );
    //
    // (5) The documented two-sided window: boundary fresh, stale and future
    // rejected (deterministic — `now` is a parameter).
    let base = 1_700_062_800u64;
    let fixed_now = UNIX_EPOCH + Duration::from_secs(base);
    let tolerance = Duration::from_secs(300);
    assert!(verify_webhook_timestamp(base - 300, tolerance, fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base + 300, tolerance, fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base - 301, tolerance, fixed_now).is_err());
    assert!(verify_webhook_timestamp(base + 301, tolerance, fixed_now).is_err());
    //
    // (6) The fixture state the docs name: three flat files, two
    // messaging-6 files.
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the docs say the flat fixture set is three files; it moved — re-pin task 628"
    );
    assert_eq!(
        wave7_fixture_paths().len(),
        2,
        "the docs say the messaging-6 fixture dir is two files; it moved — re-pin task 628"
    );
    //
    // (7) The unroutable seam the docs name is still the loopback: a real
    // Transport refusal, typed, host-local.
    let outage = MatrixAdapter::new(UNROUTABLE);
    let err = outage
        .send(&plain_to(MX_ROOM, "seam probe"))
        .expect_err("the unroutable seam must still refuse");
    assert_eq!(classify(&err), "transport");
    //
    // (8) Exactly one compile-time manifest read: the crate root.
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "the docs' no-environment-reads limit moved"
    );
}

// ---------------------------------------------------------------------------
// Task 629 — edit history preserved typed (pinned ABSENT; the real typed
// edit propagation re-pinned per adapter).
// ---------------------------------------------------------------------------

/// Task 629: edit history preservation does not exist in this crate — no
/// revision store, no read-back API, no history vocabulary — pinned by
/// source sentinels. The real typed truth is re-pinned live per adapter:
/// `edit` propagates outbound typed on all four adapters (telegram
/// `editMessageText`, slack `chat.update`, discord PATCH, matrix
/// `m.replace`), each edit is a FULL-TEXT replacement — the wire carries
/// only the new text, never a delta — and the matrix relation (`m.replace`
/// plus `m.new_content`) is the one protocol shape that preserves history
/// server-side, read back by no API in this crate.
#[test]
fn task629_edit_history_pinned_absent_edit_propagation_typed() {
    // (1) THE CRATE KEEPS NO HISTORY: zero edit-history vocabulary in the
    // messaging sources' non-test code.
    for path in messaging_source_paths() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("edit_hi", "story"),
            concat!("revisi", "on"),
            concat!("edited_ti", "mestamp"),
            concat!("histo", "ry"),
            concat!("previ", "ous_text"),
            concat!("pa", "st_ver"),
        ] {
            assert!(
                !code.contains(needle),
                "SENTINEL (task 629): {} now contains {needle:?} — an edit-history surface \
                 landed in the messaging layer; re-pin the task-629 decision row",
                path.display()
            );
        }
    }

    // (2) TELEGRAM: the typed edit rides editMessageText — chat_id + the
    // integer message_id from the anchor + the FULL new text. Two
    // consecutive edits on one anchor: each body carries ONLY its own text,
    // no delta, no prior revision.
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![
        (200, TG_EDIT_OK_629.into()),
        (200, TG_EDIT_OK_629.into()),
    ]);
    let telegram = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    let tg_anchor = MessageRef {
        platform: "telegram".into(),
        chat: "-62900".into(),
        message_id: "62910".into(),
    };
    let first = telegram
        .edit(&tg_anchor, &plain_to("-62900", "first revision text"))
        .expect("the first edit delivers");
    assert_eq!(first.message_id, "62911", "telegram edits in place");
    let second = telegram
        .edit(&tg_anchor, &plain_to("-62900", "second revision text"))
        .expect("the second edit delivers");
    assert_eq!(second.message_id, "62911");
    assert_eq!(tg_hits.load(Ordering::SeqCst), 2);
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let first_body: serde_json::Value =
        serde_json::from_str(&tg_requests[0].body).expect("real JSON body");
    let second_body: serde_json::Value =
        serde_json::from_str(&tg_requests[1].body).expect("real JSON body");
    assert_eq!(first_body["text"].as_str(), Some("first revision text"));
    assert_eq!(second_body["text"].as_str(), Some("second revision text"));
    assert!(
        !second_body.to_string().contains("first revision"),
        "the second edit's wire body carries ONLY its own full text — no revision history \
         crosses the crate"
    );
    assert_eq!(second_body["message_id"].as_i64(), Some(62910));

    // (3) SLACK: the typed edit rides chat.update — channel + the ts anchor
    // + the full new text. Same full-replacement proof.
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![
        (200, SL_EDIT_OK_629.into()),
        (200, SL_EDIT_OK_629.into()),
    ]);
    let slack = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());
    let sl_anchor = MessageRef {
        platform: "slack".into(),
        chat: SL_CHAT.into(),
        message_id: "1700062910.000629".into(),
    };
    let sl_first = slack
        .edit(&sl_anchor, &plain_to(SL_CHAT, "first revision text"))
        .expect("the first slack edit delivers");
    assert_eq!(sl_first.message_id, "1700062911.000629");
    let sl_second = slack
        .edit(&sl_anchor, &plain_to(SL_CHAT, "second revision text"))
        .expect("the second slack edit delivers");
    assert_eq!(sl_second.message_id, "1700062911.000629");
    assert_eq!(sl_hits.load(Ordering::SeqCst), 2);
    let sl_requests = sl_log.lock().expect("log lock").clone();
    let sl_first_body: serde_json::Value =
        serde_json::from_str(&sl_requests[0].body).expect("real JSON body");
    let sl_second_body: serde_json::Value =
        serde_json::from_str(&sl_requests[1].body).expect("real JSON body");
    assert_eq!(sl_first_body["text"].as_str(), Some("first revision text"));
    assert_eq!(
        sl_second_body["text"].as_str(),
        Some("second revision text")
    );
    assert!(
        !sl_second_body.to_string().contains("first revision"),
        "the second slack edit's wire body carries only the new text"
    );

    // (4) DISCORD: the typed edit rides PATCH /channels/{chat}/messages/{id}
    // with {content} — the anchor's chat and id in the path, the full text
    // in the body.
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![(200, DC_EDIT_OK_629.into())]);
    let discord = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());
    let dc_anchor = MessageRef {
        platform: "discord".into(),
        chat: "62130".into(),
        message_id: "62940".into(),
    };
    let dc_edited = discord
        .edit(&dc_anchor, &plain_to("62130", "second revision text"))
        .expect("the discord edit delivers");
    assert_eq!(dc_edited.message_id, "62941");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1);
    let dc_requests = dc_log.lock().expect("log lock").clone();
    assert!(
        dc_requests[0]
            .path()
            .ends_with("/channels/62130/messages/62940"),
        "the discord edit rides the message PATCH path, saw {:?}",
        dc_requests[0].request_line
    );
    let dc_body: serde_json::Value =
        serde_json::from_str(&dc_requests[0].body).expect("real JSON body");
    assert_eq!(dc_body["content"].as_str(), Some("second revision text"));

    // (5) MATRIX: the typed edit is a NEW m.room.message event whose body is
    // the "* " fallback, with m.new_content carrying the edited text and
    // m.relates_to pointing at the anchor — the one protocol shape that
    // PRESERVES history server-side (the relation graph). The crate sends
    // the relation; it reads NO history back (receive maps only body text).
    let (mx_url, mx_hits, mx_log) = scripted_loopback(vec![(200, MX_EDIT_OK_629.into())]);
    let matrix = MatrixAdapter::new(mx_url.as_str());
    let mx_anchor = MessageRef {
        platform: "matrix".into(),
        chat: MX_ROOM.into(),
        message_id: "$orig629:example.org".into(),
    };
    let mx_edited = matrix
        .edit(&mx_anchor, &plain_to(MX_ROOM, "second revision text"))
        .expect("the matrix edit delivers");
    assert_eq!(mx_edited.message_id, "$62951w7m6:example.org");
    assert_eq!(mx_hits.load(Ordering::SeqCst), 1);
    let mx_requests = mx_log.lock().expect("log lock").clone();
    assert!(
        mx_requests[0].path().contains("/send/m.room.message/"),
        "the matrix edit rides the send event path, saw {:?}",
        mx_requests[0].request_line
    );
    let mx_body: serde_json::Value =
        serde_json::from_str(&mx_requests[0].body).expect("real JSON body");
    assert_eq!(mx_body["body"].as_str(), Some("* second revision text"));
    assert_eq!(
        mx_body["m.new_content"]["body"].as_str(),
        Some("second revision text")
    );
    assert_eq!(
        mx_body["m.relates_to"]["rel_type"].as_str(),
        Some("m.replace")
    );
    assert_eq!(
        mx_body["m.relates_to"]["event_id"].as_str(),
        Some("$orig629:example.org")
    );

    // (6) STATIC: the relation shape is pinned from the source too (the
    // serde renames), and the trait's edit member is exactly one per
    // adapter file (re-checked here so this test stands alone).
    let matrix_src = fs::read_to_string(crate_dir().join("src").join("matrix.rs"))
        .expect("matrix.rs is part of the audited tree");
    let code = code_only(&matrix_src);
    assert!(
        code.contains(concat!("m.repla", "ce")),
        "the m.replace relation must stay the wire shape"
    );
    assert!(
        code.contains("m.new_content") && code.contains("m.relates_to"),
        "the edit event's new-content and relation fields must stay"
    );
    for file in ["telegram.rs", "slack.rs", "discord.rs", "matrix.rs"] {
        let raw = fs::read_to_string(crate_dir().join("src").join(file))
            .unwrap_or_else(|e| panic!("audit: cannot read {file}: {e}"));
        assert_eq!(
            code_only(&raw).matches("fn edit(").count(),
            1,
            "{file}: the typed edit member moved"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 630 — the changelog entry for the messaging-6 edges, added and pinned.
// ---------------------------------------------------------------------------

/// Task 630: the messaging-6 entry EXISTS in the repo-root `CHANGELOG.md` —
/// added by this wave, pinned here: it sits under `## [Unreleased]`, ABOVE
/// the wave-five-b entry (newest first), carries the messaging-6 heading
/// with today's date, names this wave's file and fixture dir plus the gaps
/// it pins; and the entry records evidence and ownership, never claiming a
/// check ran (RULES §0.1).
#[test]
fn task630_changelog_entry_for_the_messaging6_edges() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 630: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 630: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe messaging hardening 6 (V62, tasks 621–630)")
        .expect("task 630: the messaging-6 entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 630: the messaging-6 entry must sit under [Unreleased]"
    );
    let wave_five_b = text
        .find("Vibe wave-five-b hardening (V55–V58) and the eighth rollup (591–600)")
        .expect("task 630: the wave-five-b entry must stay recorded below");
    assert!(
        heading < wave_five_b,
        "task 630: the newest entry must sit above the wave-five-b entry"
    );

    for marker in [
        "### Added — 2026-12-06 Vibe messaging hardening 6 (V62, tasks 621–630)",
        "wave7_messaging.rs",
        "crates/hermes-platforms/tests/fixtures/wave7_messaging/",
        "ephemeral",
        "pinned messages",
        "edit history",
        "no network beyond 127.0.0.1",
    ] {
        assert!(
            text.contains(marker),
            "task 630: the CHANGELOG entry must carry {marker:?}"
        );
    }

    // The entry's own body (from its heading to the next `### ` heading)
    // names all ten task numbers and stays evidence-and-ownership prose: it
    // never claims a check ran.
    let body_start = heading;
    let body_end = text[body_start..]
        .find("\n### ")
        .map(|i| body_start + i)
        .unwrap_or(text.len());
    let entry_body = &text[body_start..body_end];
    for subject in [
        "621", "622", "623", "624", "625", "626", "627", "628", "629", "630",
    ] {
        assert!(
            entry_body.contains(subject),
            "task 630: the entry body must name task {subject}"
        );
    }
    for claim in ["cargo test", "gate green", "all passing"] {
        assert!(
            !entry_body.contains(claim),
            "task 630: the entry must not claim a check ran ({claim:?})"
        );
    }
}
