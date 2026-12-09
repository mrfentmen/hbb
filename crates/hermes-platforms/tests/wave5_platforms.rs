//! Platform hardening 5 — `hermes-platforms` (vibe.md V52, tasks 521–530),
//! as integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/wave4_platforms.rs` (V47, tasks 471–480),
//! `tests/wave4_messaging.rs` (V48, tasks 481–490),
//! `tests/wave3_platforms.rs` (V42, tasks 421–430) and
//! `crates/hermes-batch/tests/wave5_trajectory.rs` (V51, tasks 511–520);
//! same house rules: the code under test is never replaced by a test
//! double — the only double in this file is the scripted loopback listener,
//! defined here, and the multi-conversation send path is a caller-side loop
//! over the REAL `send` (the contract has no broadcast member) — and a
//! capability that does not exist is pinned as an asserted-absent audit or
//! a documented drop, never invented green. No packet leaves the machine:
//! every wire probe runs against a 127.0.0.1-only scripted listener or the
//! unroutable loopback port. Every scan needle is assembled with `concat!`
//! of two or more fragments so cross-file audits and the xtask scans can
//! never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter` (exactly seven members: name /
//!   send / edit / delete / receive / upload_media / download_media; NO
//!   broadcast and NO reaction member), the five `PlatformError` variants,
//!   `AdapterRegistry` (name-keyed, keys derived from `adapter.name()`;
//!   duplicates rejected as `InvalidInput`; unknown names
//!   `NotFound("adapter: <name>")`), `Credentials` + `load_credentials`
//!   (an empty config yields `None`; expiry is the wire's Auth refusal).
//! - `src/telegram.rs` — the polling adapter: blocking Bot-API client,
//!   `with_base_url` test seam; `send` → `sendMessage`, `edit` →
//!   `editMessageText`, `delete` → `deleteMessage`; the wire type
//!   `TgUpdate` parses ONLY `message`, so `edited_message` and
//!   `message_reaction` updates normalize to nothing.
//! - `src/discord.rs` — REST v10 client; `edit` rides
//!   `PATCH /channels/{id}/messages/{mid}`, `delete` rides `DELETE`;
//!   `receive` and `upload_media` are the named Transport blockers.
//! - `src/matrix.rs` — Client-Server r0 client; `edit` is a NEW
//!   `PUT /rooms/{id}/send/m.room.message/{txn}` event carrying
//!   `m.new_content` plus an `m.replace` relation; `delete` is
//!   `PUT /rooms/{id}/redact/{event}/{txn}` with the reason
//!   `"deleted by hbb"`; inbound `/sync` maps only `m.room.message`
//!   timeline events (`m.room.redaction` and `m.reaction` drop).
//! - `src/slack.rs` — Web API client; `edit` → `chat.update`, `delete` →
//!   `chat.deleteMessage`; `receive` and `upload_media` are the named
//!   Transport blockers.
//! - `src/platforms/*.rs` — 22 entry-only parity rows (`PLATFORM_NAME` +
//!   `register`); four of those names (telegram, discord, matrix, slack)
//!   also have real adapter bodies at the crate root.
//! - `Cargo.toml` — deps serde, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (the fs channel is the only cross-crate
//!   access).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into fake tests — a test that cannot compile is not written)
//!
//! 1. Task 521's "broadcast to many conversations": the adapter contract
//!    has NO broadcast member (exactly seven members; wave-4 messaging's
//!    correction 5 pinned the same for V48). The broadcast is caller-side
//!    BY CONSTRUCTION: one send per conversation over the real send path,
//!    with per-conversation delivery counts and per-item typed error
//!    capture (task 521).
//! 2. Task 522's "edited-message propagation": OUTBOUND edits are real on
//!    all four adapters over the wire; INBOUND edit propagation is not
//!    wired — telegram's wire type parses only `message`, so an
//!    `edited_message` update normalizes to nothing; matrix edit events
//!    surface as NEW UNLINKED messages (the `m.relates_to` relation is
//!    dropped, the convention body rides verbatim, `m.new_content` is
//!    ignored); discord/slack inbound are the named blockers. Both halves
//!    are pinned as they are (task 522).
//! 3. Task 523's "deleted-message tombstones": OUTBOUND deletes are real
//!    on all four adapters; no tombstone exists — the normalized contract
//!    carries no deletion marker, inbound deletion events (matrix
//!    `m.room.redaction`) are dropped, and the crate ships no local
//!    tombstone store. A successful delete returns `Ok(())` and nothing
//!    else; tombstone bookkeeping is caller-side by design (task 523).
//! 4. Task 524's "reaction events best-effort": no reaction surface exists
//!    anywhere in the crate (source-audited; the contract has no reaction
//!    member and no adapter parses reaction payloads). Best-effort today
//!    is the honest drop: reaction-shaped wire events (telegram
//!    `message_reaction` updates, matrix `m.reaction` timeline events)
//!    normalize to nothing WITHOUT an error, and the poll stays alive for
//!    the updates that follow (task 524).
//! 5. Task 525's "fixtures": platform-5 added NO committed fixture files —
//!    `tests/fixtures/` still holds exactly the three V4-era telegram
//!    updates (task 475 pins the count). The wave-5 corpus is this file's
//!    recorded wire bodies; it replays through the REAL adapters' wire
//!    paths (send → edit → delete per adapter) over the loopback (task
//!    525), the wave-4 messaging precedent (correction 7 there).
//! 6. This file reads NOTHING from the environment (rollup task 347 pins
//!    the cross-file env-read count), so its loopback probes carry no
//!    proxy guard: a proxied environment fails the probes LOUDLY at the
//!    hit-count assertions, the honest failure mode.
//! 7. Matrix outbound `edit`/`delete` ride unauthenticated PUTs (the
//!    bearer token is attached only in `receive`/`upload_media`/
//!    `download_media`); the loopback answers regardless, so the
//!    normalized-output pins hold — a real homeserver would refuse with
//!    M_MISSING_TOKEN. The fix is a source change, out of scope for a
//!    test-only wave (documented under residual risks).
//!
//! ## THE PLATFORM-5 DECISION TABLE (task 526)
//!
//! Published here and pinned row-by-row by
//! `task526_platform5_decision_table_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 521 | broadcast to many conversations | no broadcast member on the contract (audited); the broadcast is caller-side: one send per conversation over the real send path against a scripted loopback, deliveries counted per conversation, per-item typed error capture, a mid-fan-out failure stops nothing |
//! | 522 | edited-message propagation | outbound edits are real on all four adapters over the wire (telegram editMessageText, discord PATCH channel message, slack chat.update, matrix m.replace); inbound edit propagation is not wired: telegram drops edited_message updates, matrix edits surface as new unlinked messages, discord and slack inbound are the named blockers |
//! | 523 | deleted-message tombstones | outbound deletes are real on all four adapters (deleteMessage, DELETE channel message, chat.deleteMessage, redact); no tombstone exists: the contract carries no deletion marker, matrix redaction events are dropped inbound, a successful delete returns Ok(()) and nothing else; tombstone bookkeeping is caller-side by design |
//! | 524 | reaction events best-effort | no reaction surface exists anywhere (no contract member, no parse path); reaction-shaped wire events are dropped best-effort: telegram message_reaction updates and matrix m.reaction events normalize to nothing without an error and the poll stays alive |
//! | 525 | platform-5 fixtures replay | no committed fixture files added (the crate's set stays the three V4-era telegram updates, task 475 pins the count); the wave-5 corpus is this file's recorded wire bodies and replays through the real adapters' wire paths over the 127.0.0.1 loopback; zero packets leave the machine |
//! | 526 | snapshot the platform-5 decision table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams |
//! | 527 | support claims for reaction and broadcast | no adapter claims reaction or broadcast support: the contract's trait block declares exactly seven members, no src code parses reactions or broadcasts, the impl census is unchanged (four real adapters plus the cfg(test) audit double), entry-only platforms refuse at the registry, and an empty config yields credentials for none |
//! | 528 | no-replacement audit for platform-5 code | every crate source (comments stripped, test-gated code excluded) is free of deferred-work and scripted-replacement markers; the stripper and the cfg(test) split are proven load-bearing; the landed security and metrics surfaces stay wired |
//! | 529 | the fixture secret scan | the crate's fixtures and this file are credential-free; the scanner is proven with runtime-assembled positive controls and marker-spared negative controls; no environment reads |
//! | 530 | limits and residual risks | documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test |
//!
//! ## ABSENT-BUT-PINNED (why no `#[ignore]`d gap test this wave)
//!
//! Unlike wave 4 (task 473), nothing here needed an ignored gap: every
//! absent capability (a broadcast member, inbound edit propagation,
//! tombstones, reaction surfacing) is observable as a typed refusal, a
//! documented drop or a source-audit absence, so all of this file's pins
//! RUN. The build conditions live in the decision-table rows and the
//! audits; the day any absent surface lands, its pin fails loudly and the
//! row must be revisited.
//!
//! ## Limits (task 530)
//!
//! - The broadcast is caller-side: one loop over the conversations, one
//!   send each, sequential, no concurrency; the loop stops for nothing
//!   (per-item capture) and deliveries are counted per conversation.
//! - The edit and delete surfaces are the four adapters' real wire paths
//!   over plain HTTP/1.1 loopback: no TLS, no multipart, no webhooks, no
//!   proxies; nothing egresses the machine.
//! - Inbound edit propagation is not wired: telegram drops
//!   edited_message updates; matrix edits surface as new unlinked
//!   messages; discord and slack inbound are the named blockers.
//! - No tombstone: delete returns Ok(()) and nothing else; the contract
//!   carries no deletion marker and the crate ships no local store.
//! - Reactions are dropped best-effort: no reaction surface exists
//!   anywhere; the drop is silent.
//! - No committed fixture files were added: the crate's fixture set stays
//!   the three V4-era telegram updates.
//! - This file reads no environment variables (task 347 pins the
//!   cross-file env-read count at the documented guard reads in the
//!   earlier files).
//! - The crate's dev-deps are empty: no test-only crates are reachable,
//!   and cross-crate pins stay fs-channel source audits.
//! - These tests are written and statically reviewed here; running them is
//!   deferred — agent execution disabled (RULES §0.1), owned by CI
//!   (RULES §4).
//!
//! ## Residual risks (task 530)
//!
//! - Matrix outbound edit/delete carry no Authorization header (a real
//!   homeserver refuses; the loopback answers regardless — the fix is a
//!   source change, out of scope for a test-only wave, the wave-two 5xx
//!   precedent).
//! - Matrix receive/upload/download double-prefix their wire paths (the
//!   wave-4 documented defect, still present): the sync-side pins ride
//!   the loopback, which answers regardless of path.
//! - The reaction drop is silent: a caller that needs delivery
//!   confirmation for reaction-shaped events cannot distinguish "dropped"
//!   from "absent" without the task-527 sentinels.
//! - The tombstone absence is a design decision, not a defect: a caller
//!   wanting delete bookkeeping builds it above delete's Ok(()) — nothing
//!   in the crate reminds them; the decision-table row is the reminder.
//! - The broadcast loop is sequential: a slow conversation delays the
//!   conversations behind it; no concurrency is pinned.
//! - Slack's private event parser maps any message-typed event to a plain
//!   message, deletion subtypes included — the deletion is not flagged;
//!   that path sits behind the named webhook blocker and is unreachable
//!   from integration tests (noted from source reading, pinned nowhere).
//! - The scripted loopback is in-memory only: it proves the adapters'
//!   wire behavior, not a real platform.
//! - The decision table is a snapshot: a row rots the moment the named
//!   surface changes; the sentinels in tasks 526–528 catch that.
//!
//! Task map: Task 521 — the caller-side broadcast over the real send path
//! against a scripted loopback, deliveries counted per conversation, a
//! mid-fan-out failure isolated (one test). Task 522 — the four adapters'
//! real edit paths over the wire, then the inbound half: telegram drops
//! edited_message updates and matrix edits surface as new unlinked
//! messages (two tests). Task 523 — the four adapters' real delete paths
//! over the wire, then the tombstone absence: no contract marker, no local
//! store, matrix redaction dropped inbound (two tests). Task 524 —
//! reaction-shaped wire events dropped best-effort on the two live inbound
//! paths, the poll stays alive, and no reaction surface exists in src (one
//! test). Task 525 — no committed fixture files added, and the wave-5
//! corpus replays through the real wire paths without network (one test).
//! Task 526 — the decision table, published and pinned (one test). Task
//! 527 — no adapter claims reaction or broadcast support (one test). Task
//! 528 — the no-replacement audit over the platform-5 sources (one test).
//! Task 529 — the secret scan for the platform-5 fixtures (one test).
//! Task 530 — limits and residual risks, documented and pinned (one test).

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, InboundMessage, MessageRef, OutboundMessage,
    PlatformAdapter, PlatformError, ReplyRef,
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
/// an adapter must be CONSTRUCTED without any possibility of wire traffic
/// (registration never sends).
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-529 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "521000000:SyNtH-w5-test-only";

/// Task 521's payload for the fan-out.
const BROADCAST_TEXT: &str = "broadcast fan-out probe (one payload, per-conversation sends)";

/// Task 522's shared conversation shapes (one per platform family).
const TG_CHAT_522: &str = "-52100";
const DC_CHAT_522: &str = "52130";
const SL_CHAT_522: &str = "C52100";
const MX_ROOM_522: &str = "!e522:example.org";
const MX_EVENT_522: &str = "$send522:example.org";
const MX_EDIT_522: &str = "$edit522:example.org";

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-529 secret scan.
// ---------------------------------------------------------------------------

/// Task 521's broadcast script: three deliveries and one bad chat (400 →
/// the adapter's typed InvalidInput).
const BCAST_OK_A: &str = r#"{"ok":true,"result":{"message_id":52111,"chat":{"id":-52101,"type":"supergroup"},"date":1700052111,"text":"broadcast fan-out probe (one payload, per-conversation sends)"}}"#;
const CHAT_NOT_FOUND_BODY: &str =
    r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#;
const BCAST_OK_C: &str = r#"{"ok":true,"result":{"message_id":52113,"chat":{"id":-52103,"type":"supergroup"},"date":1700052113,"text":"broadcast fan-out probe (one payload, per-conversation sends)"}}"#;
const BCAST_OK_D: &str = r#"{"ok":true,"result":{"message_id":52114,"chat":{"id":-52104,"type":"supergroup"},"date":1700052114,"text":"broadcast fan-out probe (one payload, per-conversation sends)"}}"#;

/// Task 522/525's telegram arc: the send receipt, the edit receipt (new
/// message id, same chat) and the delete ack.
const TG_SEND_OK_522: &str = r#"{"ok":true,"result":{"message_id":52121,"chat":{"id":-52100,"type":"supergroup"},"date":1700052211,"text":"the original"}}"#;
const OK_TG_EDIT: &str = r#"{"ok":true,"result":{"message_id":52221,"chat":{"id":-52100,"type":"supergroup"},"date":1700052221,"text":"the edited text"}}"#;
const OK_TG_DELETE: &str = r#"{"ok":true,"result":true}"#;

/// Task 522/525's discord arc: REST v10 message envelopes (id required,
/// channel_id echoed back).
const OK_DC_SEND: &str = r#"{"id":"52131","channel_id":"52130","content":"the original"}"#;
const OK_DC_EDIT: &str = r#"{"id":"52221","channel_id":"52130","content":"the edited text"}"#;
const OK_DC_DELETE: &str = r#"{"id":"52221","channel_id":"52130"}"#;

/// Task 522/525's slack arc: flat Web-API envelopes (ok, ts, channel).
const OK_SL_SEND: &str = r#"{"ok":true,"ts":"1700052100.000100","channel":"C52100"}"#;
const OK_SL_EDIT: &str = r#"{"ok":true,"ts":"1700052221.000100","channel":"C52100"}"#;
const OK_SL_DELETE: &str = r#"{"ok":true,"ts":"1700052321.000100","channel":"C52100"}"#;

/// Task 522/525's matrix arc: event-id receipts for send, edit (a NEW event)
/// and redact.
const OK_MX_SEND: &str = r#"{"event_id":"$send522:example.org"}"#;
const OK_MX_EDIT: &str = r#"{"event_id":"$edit522:example.org"}"#;
const OK_MX_DELETE: &str = r#"{"event_id":"$redact523:example.org"}"#;

/// Task 522's telegram inbound half: an edited_message-only poll — the
/// upstream edit that must NOT surface as a message today.
const EDITED_ONLY_POLL_TG: &str = r#"{"ok":true,"result":[{"update_id":52220,"edited_message":{"message_id":52222,"chat":{"id":-52100,"type":"supergroup"},"date":1700052202,"text":"edited, not new"}}]}"#;

/// Task 522/523/524's matrix seam: a login response and the sync bodies.
/// The login values are planted synthetic fixtures.
const MATRIX_LOGIN_522: &str = r#"{"user_id":"@wave5:example.org","access_token":"syt_wave5_522"}"#; // secret-scan: allow (planted synthetic)
const MATRIX_LOGIN_PASSWORD_522: &str = "wave5-522-password"; // secret-scan: allow (planted synthetic)

/// Task 522's matrix edit sync: the original message, then the edit event —
/// an m.room.message carrying the convention body, m.new_content and an
/// m.replace relation to the original.
const MATRIX_EDIT_SYNC: &str = r#"{"rooms":{"join":{"!e522:example.org":{"timeline":{"events":[
    {"type":"m.room.message","event_id":"$e522a:example.org","sender":"@ada:example.org","origin_server_ts":1700052200,"content":{"msgtype":"m.text","body":"original"}},
    {"type":"m.room.message","event_id":"$e522b:example.org","sender":"@ada:example.org","origin_server_ts":1700052201,"content":{"msgtype":"m.text","body":"* edited text","m.new_content":{"msgtype":"m.text","body":"edited text"},"m.relates_to":{"rel_type":"m.replace","event_id":"$e522a:example.org"}}}]}}}}}"#;

/// Task 523's matrix redaction sync: the message, then the deletion event
/// that must not surface as a tombstone.
const MATRIX_REDACT_SYNC: &str = r#"{"rooms":{"join":{"!r523:example.org":{"timeline":{"events":[
    {"type":"m.room.message","event_id":"$r523a:example.org","sender":"@ada:example.org","origin_server_ts":1700052300,"content":{"msgtype":"m.text","body":"before the redaction"}},
    {"type":"m.room.redaction","event_id":"$r523b:example.org","sender":"@ada:example.org","origin_server_ts":1700052301,"redacts":"$r523a:example.org","content":{"reason":"gone"}}]}}}}}"#;

/// Task 524's matrix reaction sync: an m.reaction annotation event (dropped)
/// and the message that proves the poll stays alive.
const MATRIX_REACTION_SYNC: &str = r#"{"rooms":{"join":{"!x524:example.org":{"timeline":{"events":[
    {"type":"m.reaction","event_id":"$x524r:example.org","sender":"@ada:example.org","origin_server_ts":1700052400,"content":{"m.relates_to":{"rel_type":"m.annotation","event_id":"$x524m:example.org","key":"👍"}}}]}}}}}"#;
const MATRIX_NORMAL_SYNC_524: &str = r#"{"rooms":{"join":{"!x524:example.org":{"timeline":{"events":[
    {"type":"m.room.message","event_id":"$x524m:example.org","sender":"@ada:example.org","origin_server_ts":1700052401,"content":{"msgtype":"m.text","body":"alive after the drop"}}]}}}}}"#;

/// Task 524's telegram reaction polls: a message_reaction update (Bot API
/// 7+ shape, dropped) and the message that proves the poll stays alive.
const REACTION_POLL_TG: &str = r#"{"ok":true,"result":[{"update_id":52410,"message_reaction":{"chat":{"id":-52100,"type":"supergroup"},"message_id":52400,"user":{"id":7,"is_bot":false,"first_name":"Ada"},"date":1700052400,"old_reaction":[],"new_reaction":[{"type":"emoji","emoji":"👍"}]}}]}"#;
const NORMAL_POLL_TG: &str = r#"{"ok":true,"result":[{"update_id":52411,"message":{"message_id":52401,"from":{"id":7},"chat":{"id":-52100,"type":"supergroup"},"date":1700052401,"text":"alive after the drop"}}]}"#;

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
                    r#"{"ok":false,"description":"wave5 script exhausted"}"#.to_string(),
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
// Task 527 helpers — the 22 platform entries (each pair taken from the SAME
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

/// A telegram-shaped target pointing at the wave-5 conversation.
fn tg_target(message_id: &str) -> MessageRef {
    MessageRef {
        platform: platforms::telegram::PLATFORM_NAME.into(),
        chat: TG_CHAT_522.into(),
        message_id: message_id.into(),
    }
}

// ---------------------------------------------------------------------------
// Task 526 — the platform-5 decision table (machine-readable half)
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

/// The machine-readable half of the docs table (task 526). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 521,
            decision: "broadcast to many conversations".into(),
            answer: "no broadcast member on the contract (audited); the broadcast is caller-side: \
                     one send per conversation over the real send path against a scripted \
                     loopback, deliveries counted per conversation, per-item typed error \
                     capture, a mid-fan-out failure stops nothing"
                .into(),
            pinned_by: vec![
                "task521_broadcast_fans_out_per_conversation_over_the_real_send_path".into(),
            ],
        },
        DecisionRow {
            task: 522,
            decision: "edited-message propagation".into(),
            answer: "outbound edits are real on all four adapters over the wire (telegram \
                     editMessageText, discord PATCH channel message, slack chat.update, matrix \
                     m.replace); inbound edit propagation is not wired: telegram drops \
                     edited_message updates, matrix edits surface as new unlinked messages, \
                     discord and slack inbound are the named blockers"
                .into(),
            pinned_by: vec![
                "task522_edits_propagate_over_the_real_edit_paths_of_all_four_adapters".into(),
                "task522_inbound_edit_propagation_is_dropped_or_unlinked_today".into(),
            ],
        },
        DecisionRow {
            task: 523,
            decision: "deleted-message tombstones".into(),
            answer: "outbound deletes are real on all four adapters (deleteMessage, DELETE \
                     channel message, chat.deleteMessage, redact); no tombstone exists: the \
                     contract carries no deletion marker, matrix redaction events are dropped \
                     inbound, a successful delete returns Ok(()) and nothing else; tombstone \
                     bookkeeping is caller-side by design"
                .into(),
            pinned_by: vec![
                "task523_deletes_reach_the_wire_for_all_four_adapters".into(),
                "task523_no_tombstone_exists_in_contract_or_inbound_paths".into(),
            ],
        },
        DecisionRow {
            task: 524,
            decision: "reaction events best-effort".into(),
            answer: "no reaction surface exists anywhere (no contract member, no parse path); \
                     reaction-shaped wire events are dropped best-effort: telegram \
                     message_reaction updates and matrix m.reaction events normalize to nothing \
                     without an error and the poll stays alive"
                .into(),
            pinned_by: vec!["task524_reaction_shaped_wire_events_are_dropped_best_effort".into()],
        },
        DecisionRow {
            task: 525,
            decision: "platform-5 fixtures replay".into(),
            answer: "no committed fixture files added (the crate's set stays the three V4-era \
                     telegram updates, task 475 pins the count); the wave-5 corpus is this \
                     file's recorded wire bodies and replays through the real adapters' wire \
                     paths over the 127.0.0.1 loopback; zero packets leave the machine"
                .into(),
            pinned_by: vec![
                "task525_platform5_corpus_replays_through_the_real_wire_paths_without_network"
                    .into(),
            ],
        },
        DecisionRow {
            task: 526,
            decision: "snapshot the platform-5 decision table".into(),
            answer: "this table: published in the module docs, mirrored in the machine-readable \
                     half, serde-pinned, and re-checked against the real seams"
                .into(),
            pinned_by: vec!["task526_platform5_decision_table_published_and_pinned".into()],
        },
        DecisionRow {
            task: 527,
            decision: "support claims for reaction and broadcast".into(),
            answer: "no adapter claims reaction or broadcast support: the contract's trait block \
                     declares exactly seven members, no src code parses reactions or broadcasts, \
                     the impl census is unchanged (four real adapters plus the cfg(test) audit \
                     double), entry-only platforms refuse at the registry, and an empty config \
                     yields credentials for none"
                .into(),
            pinned_by: vec!["task527_no_adapter_claims_reaction_or_broadcast_support".into()],
        },
        DecisionRow {
            task: 528,
            decision: "no-replacement audit for platform-5 code".into(),
            answer: "every crate source (comments stripped, test-gated code excluded) is free of \
                     deferred-work and scripted-replacement markers; the stripper and the \
                     cfg(test) split are proven load-bearing; the landed security and metrics \
                     surfaces stay wired"
                .into(),
            pinned_by: vec!["task528_platform5_sources_carry_no_deferred_work_markers".into()],
        },
        DecisionRow {
            task: 529,
            decision: "the fixture secret scan".into(),
            answer: "the crate's fixtures and this file are credential-free; the scanner is \
                     proven with runtime-assembled positive controls and marker-spared negative \
                     controls; no environment reads"
                .into(),
            pinned_by: vec!["task529_secret_scan_for_platform5_fixtures".into()],
        },
        DecisionRow {
            task: 530,
            decision: "limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and re-checked \
                     against the real APIs by the pinning test"
                .into(),
            pinned_by: vec!["task530_limits_and_residual_risks_documented_and_pinned".into()],
        },
    ]
}

// ---------------------------------------------------------------------------
// Task 521 — broadcast to many conversations, over the real send path.
// ---------------------------------------------------------------------------

/// The caller-side multi-conversation send path (task 521): one send per
/// conversation, in input order, with per-item capture. The contract has no
/// broadcast member, so this loop IS the broadcast — the wave-4 messaging
/// precedent, driven here against the real adapter and the loopback.
fn deliver_to_each_chat<'a>(
    adapter: &dyn PlatformAdapter,
    conversations: &[&'a str],
    text: &str,
) -> Vec<(&'a str, Result<MessageRef, PlatformError>)> {
    conversations
        .iter()
        .map(|chat| {
            let msg = plain_to(chat, text);
            (*chat, adapter.send(&msg))
        })
        .collect()
}

/// Task 521: one payload, four conversations, over the REAL send path.
/// Deliveries are counted per conversation; the bad conversation's typed
/// refusal is captured and the loop continues; every delivery goes to ITS
/// OWN conversation with the SAME payload; and the contract still has no
/// broadcast member (the static pin at the end).
#[test]
fn task521_broadcast_fans_out_per_conversation_over_the_real_send_path() {
    let (url, hits, log) = scripted_loopback(vec![
        (200, BCAST_OK_A.into()),
        (400, CHAT_NOT_FOUND_BODY.into()),
        (200, BCAST_OK_C.into()),
        (200, BCAST_OK_D.into()),
    ]);
    assert!(
        url.starts_with("http://127.0.0.1:"),
        "the fan-out is host-local: {url}"
    );
    let adapter = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());

    let conversations = ["-52101", "-52102", "-52103", "-52104"];
    let outcomes = deliver_to_each_chat(&adapter, &conversations, BROADCAST_TEXT);

    // One send per conversation — the failure did not stop the loop.
    assert_eq!(outcomes.len(), 4, "one outcome per conversation");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        4,
        "one send per conversation — the failure at conversation 2 must not stop the loop"
    );

    // Deliveries counted per conversation: exactly one attempt each, three
    // delivered, one typed refusal captured.
    let delivered: Vec<&str> = outcomes
        .iter()
        .filter(|(_, r)| r.is_ok())
        .map(|(c, _)| *c)
        .collect();
    assert_eq!(
        delivered,
        ["-52101", "-52103", "-52104"],
        "conversation 2 must be the only refusal, and the loop must have continued past it"
    );
    // The captured refusal is TYPED (exhaustive classifier, no wildcard):
    // the wire's 400 maps to InvalidInput naming the bad chat.
    let bad = outcomes[1]
        .1
        .as_ref()
        .expect_err("conversation 2 must be the captured refusal");
    assert_eq!(
        classify(bad),
        "invalid_input",
        "the refusal class is typed, got {bad:?}"
    );
    assert!(
        matches!(bad, PlatformError::InvalidInput(msg) if msg.contains("chat not found")),
        "the bad conversation's failure is captured with the wire's reason: {bad:?}"
    );

    // Each delivery went to ITS OWN conversation with the SAME payload.
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(requests.len(), 4);
    for (chat, record) in conversations.iter().zip(requests.iter()) {
        assert!(
            record.path().ends_with("/sendMessage"),
            "expected a sendMessage request, saw {:?}",
            record.request_line
        );
        let body: serde_json::Value = serde_json::from_str(&record.body).expect("real JSON body");
        assert_eq!(
            body["chat_id"].as_i64(),
            chat.parse::<i64>().ok(),
            "each delivery went to its own conversation"
        );
        assert_eq!(
            body["text"].as_str(),
            Some(BROADCAST_TEXT),
            "the same payload rode every send"
        );
    }

    // The receipts name the platform and the conversation they delivered to.
    for (chat, outcome) in outcomes.iter().filter(|(_, r)| r.is_ok()) {
        let receipt = outcome.as_ref().expect("delivered");
        assert_eq!(receipt.platform, NAME, "the receipt names the platform");
        assert_eq!(receipt.chat, *chat, "the receipt names its conversation");
    }

    // STATIC: the contract has no broadcast member — the day one appears,
    // this row's decision must be revisited (wave-4 messaging pinned the
    // same; the needle is assembled so this file is never flagged).
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    assert!(
        !adapter_src.contains(concat!("fn broad", "cast")),
        "the adapter contract grew a broadcast member — re-pin the task-521 decision"
    );
}

// ---------------------------------------------------------------------------
// Task 522 — edited-message propagation, outbound and inbound.
// ---------------------------------------------------------------------------

/// Task 522 (outbound): the REAL edit paths of all four adapters, driven
/// over the loopback. Each edit targets the send's OWN receipt, rides its
/// documented wire method/path/body, and returns a normalized receipt —
/// telegram's `editMessageText`, discord's `PATCH /channels/{id}/messages`,
/// slack's `chat.update`, matrix's `m.replace` new_content send.
#[test]
fn task522_edits_propagate_over_the_real_edit_paths_of_all_four_adapters() {
    let text = "the original";
    let edited = "the edited text";

    // Telegram: editMessageText, body carries the target message id.
    let (url, hits, log) =
        scripted_loopback(vec![(200, TG_SEND_OK_522.into()), (200, OK_TG_EDIT.into())]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = tg
        .send(&plain_to(TG_CHAT_522, text))
        .expect("telegram send");
    assert_eq!(
        sent,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT_522.into(),
            message_id: "52121".into(),
        }
    );
    let receipt = tg
        .edit(&sent, &plain_to(TG_CHAT_522, edited))
        .expect("telegram edit");
    assert_eq!(
        receipt,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT_522.into(),
            message_id: "52221".into(),
        },
        "the edit's receipt is the wire's new message id in the same conversation"
    );
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(requests[1].path().ends_with("/editMessageText"));
    let body: serde_json::Value = serde_json::from_str(&requests[1].body).expect("real JSON body");
    assert_eq!(
        body["message_id"].as_i64(),
        Some(52121),
        "the edit targets the sent message"
    );
    assert_eq!(body["text"].as_str(), Some(edited));

    // Discord: PATCH /channels/{id}/messages/{mid}.
    let (url, hits, log) =
        scripted_loopback(vec![(200, OK_DC_SEND.into()), (200, OK_DC_EDIT.into())]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = dc.send(&plain_to(DC_CHAT_522, text)).expect("discord send");
    assert_eq!(
        sent,
        MessageRef {
            platform: "discord".into(),
            chat: DC_CHAT_522.into(),
            message_id: "52131".into(),
        }
    );
    let receipt = dc
        .edit(&sent, &plain_to(DC_CHAT_522, edited))
        .expect("discord edit");
    assert_eq!(
        receipt,
        MessageRef {
            platform: "discord".into(),
            chat: DC_CHAT_522.into(),
            message_id: "52221".into(),
        }
    );
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(
        requests[1].request_line.starts_with("PATCH "),
        "discord edits ride PATCH, saw {:?}",
        requests[1].request_line
    );
    assert!(
        requests[1]
            .path()
            .contains("/channels/52130/messages/52131"),
        "the edit targets the sent message, saw {:?}",
        requests[1].request_line
    );
    let body: serde_json::Value = serde_json::from_str(&requests[1].body).expect("real JSON body");
    assert_eq!(body["content"].as_str(), Some(edited));

    // Slack: chat.update, body carries the ts.
    let (url, hits, log) =
        scripted_loopback(vec![(200, OK_SL_SEND.into()), (200, OK_SL_EDIT.into())]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = sl.send(&plain_to(SL_CHAT_522, text)).expect("slack send");
    assert_eq!(
        sent,
        MessageRef {
            platform: "slack".into(),
            chat: SL_CHAT_522.into(),
            message_id: "1700052100.000100".into(),
        }
    );
    let receipt = sl
        .edit(&sent, &plain_to(SL_CHAT_522, edited))
        .expect("slack edit");
    assert_eq!(
        receipt,
        MessageRef {
            platform: "slack".into(),
            chat: SL_CHAT_522.into(),
            message_id: "1700052221.000100".into(),
        }
    );
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(requests[1].path().contains("/chat.update"));
    let body: serde_json::Value = serde_json::from_str(&requests[1].body).expect("real JSON body");
    assert_eq!(
        body["ts"].as_str(),
        Some("1700052100.000100"),
        "the edit targets the sent message's ts"
    );
    assert_eq!(body["text"].as_str(), Some(edited));

    // Matrix: a NEW PUT send event carrying m.new_content and the m.replace
    // relation to the original event.
    let (url, hits, log) =
        scripted_loopback(vec![(200, OK_MX_SEND.into()), (200, OK_MX_EDIT.into())]);
    let mx = MatrixAdapter::new(url.as_str());
    let sent = mx.send(&plain_to(MX_ROOM_522, text)).expect("matrix send");
    assert_eq!(sent.message_id, MX_EVENT_522);
    let receipt = mx
        .edit(&sent, &plain_to(MX_ROOM_522, edited))
        .expect("matrix edit");
    assert_eq!(receipt.message_id, MX_EDIT_522, "an edit is a NEW event id");
    assert_eq!(receipt.chat, MX_ROOM_522);
    let requests = log.lock().expect("log lock").clone();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(
        requests[1].request_line.starts_with("PUT "),
        "matrix edits ride a PUT send, saw {:?}",
        requests[1].request_line
    );
    assert!(
        requests[1].path().contains("/send/m.room.message/"),
        "the edit rides the send endpoint, saw {:?}",
        requests[1].request_line
    );
    assert!(
        requests[1].body.contains("m.relates_to"),
        "the edit must carry the relation: {}",
        requests[1].body
    );
    assert!(
        requests[1].body.contains("\"rel_type\":\"m.replace\""),
        "the relation must be m.replace: {}",
        requests[1].body
    );
    assert!(
        requests[1].body.contains("m.new_content"),
        "the edit must carry the new content: {}",
        requests[1].body
    );
    assert!(
        requests[1].body.contains(MX_EVENT_522),
        "the relation must point at the original event: {}",
        requests[1].body
    );
}

/// Task 522 (inbound): upstream edits do NOT propagate as edits today.
/// Telegram's wire type parses only `message`, so an edited_message-only
/// update normalizes to nothing; matrix edit events are m.room.message
/// events, so they DO surface — but as NEW UNLINKED messages (the
/// m.relates_to relation is dropped, the convention body rides verbatim,
/// m.new_content is ignored). Discord and slack inbound are the named
/// blockers (pinned by task 477's fail-closed matrix).
#[test]
fn task522_inbound_edit_propagation_is_dropped_or_unlinked_today() {
    // Telegram: the edited_message-only poll.
    let (url, hits, log) = scripted_loopback(vec![(200, EDITED_ONLY_POLL_TG.into())]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let inbound = tg
        .receive(Duration::from_secs(0))
        .expect("the poll itself succeeds");
    assert!(
        inbound.is_empty(),
        "the edited_message update must not surface as a message"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(log.lock().expect("log lock")[0]
        .request_line
        .contains("getUpdates"));

    // Matrix: the edit event surfaces as a new unlinked message.
    let (url, hits, _log) = scripted_loopback(vec![
        (200, MATRIX_LOGIN_522.into()),
        (200, MATRIX_EDIT_SYNC.into()),
    ]);
    let mut mx = MatrixAdapter::new(url.as_str());
    mx.login("@wave5:example.org", MATRIX_LOGIN_PASSWORD_522)
        .expect("login over the loopback");
    let inbound = mx.receive(Duration::from_secs(0)).expect("sync");
    assert_eq!(inbound.len(), 2, "the original and the edit both surface");
    let original = inbound
        .iter()
        .find(|m| m.message_id == "$e522a:example.org")
        .expect("the original event");
    assert_eq!(original.text, "original");
    let edit = inbound
        .iter()
        .find(|m| m.message_id == "$e522b:example.org")
        .expect("the edit event");
    assert_eq!(
        edit.text, "* edited text",
        "the convention body rides verbatim; m.new_content is ignored"
    );
    assert!(
        edit.reply.is_none(),
        "the edit arrives UNLINKED — no relation is carried, so linking is caller-side today"
    );
    assert_eq!(edit.chat, MX_ROOM_522);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------
// Task 523 — deleted-message tombstones, outbound and absent inbound.
// ---------------------------------------------------------------------------

/// Task 523 (outbound): the REAL delete paths of all four adapters, driven
/// over the loopback. Each delete targets a real receipt, rides its
/// documented wire method/path/body, and returns Ok(()) — telegram's
/// `deleteMessage`, discord's `DELETE /channels/{id}/messages/{mid}`,
/// slack's `chat.deleteMessage`, matrix's `redact`.
#[test]
fn task523_deletes_reach_the_wire_for_all_four_adapters() {
    // Telegram: deleteMessage.
    let (url, hits, log) = scripted_loopback(vec![(200, OK_TG_DELETE.into())]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    tg.delete(&tg_target("52121")).expect("telegram delete");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let requests = log.lock().expect("log lock").clone();
    assert!(requests[0].path().ends_with("/deleteMessage"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).expect("real JSON body");
    assert_eq!(
        body["message_id"].as_i64(),
        Some(52121),
        "the delete targets the sent message"
    );

    // Discord: DELETE /channels/{id}/messages/{mid}.
    let (url, hits, log) = scripted_loopback(vec![(200, OK_DC_DELETE.into())]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    dc.delete(&MessageRef {
        platform: "discord".into(),
        chat: DC_CHAT_522.into(),
        message_id: "52131".into(),
    })
    .expect("discord delete");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let requests = log.lock().expect("log lock").clone();
    assert!(
        requests[0].request_line.starts_with("DELETE "),
        "discord deletes ride DELETE, saw {:?}",
        requests[0].request_line
    );
    assert!(
        requests[0]
            .path()
            .contains("/channels/52130/messages/52131"),
        "the delete targets the sent message, saw {:?}",
        requests[0].request_line
    );

    // Slack: chat.deleteMessage.
    let (url, hits, log) = scripted_loopback(vec![(200, OK_SL_DELETE.into())]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    sl.delete(&MessageRef {
        platform: "slack".into(),
        chat: SL_CHAT_522.into(),
        message_id: "1700052100.000100".into(),
    })
    .expect("slack delete");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let requests = log.lock().expect("log lock").clone();
    assert!(requests[0].path().contains("/chat.deleteMessage"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).expect("real JSON body");
    assert_eq!(body["channel"].as_str(), Some(SL_CHAT_522));
    assert_eq!(
        body["ts"].as_str(),
        Some("1700052100.000100"),
        "the delete targets the sent message's ts"
    );

    // Matrix: redact, with the adapter's fixed reason.
    let (url, hits, log) = scripted_loopback(vec![(200, OK_MX_DELETE.into())]);
    let mx = MatrixAdapter::new(url.as_str());
    mx.delete(&MessageRef {
        platform: "matrix".into(),
        chat: MX_ROOM_522.into(),
        message_id: MX_EVENT_522.into(),
    })
    .expect("matrix delete");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let requests = log.lock().expect("log lock").clone();
    assert!(
        requests[0].request_line.starts_with("PUT "),
        "matrix deletes ride a PUT redact, saw {:?}",
        requests[0].request_line
    );
    assert!(
        requests[0].path().contains("/redact/"),
        "the delete rides the redact endpoint, saw {:?}",
        requests[0].request_line
    );
    assert!(
        requests[0].body.contains("deleted by hbb"),
        "the redact body carries the adapter's reason: {}",
        requests[0].body
    );
}

/// Task 523 (the absent half): no tombstone exists. (1) The normalized
/// contract carries no deletion marker — the InboundMessage key set is
/// exactly the seven real fields. (2) No tombstone type or store exists in
/// the crate's production code (source-audited). (3) Inbound deletion
/// events are dropped: matrix's m.room.redaction does not map to an inbound
/// message. A caller wanting delete bookkeeping builds it above delete's
/// Ok(()) — caller-side by design, the decision-table row is the record.
#[test]
fn task523_no_tombstone_exists_in_contract_or_inbound_paths() {
    // (1) The contract's key set: exactly the seven real fields, none of
    // them a deletion marker.
    let sample = InboundMessage {
        platform: "telegram".into(),
        chat: TG_CHAT_522.into(),
        message_id: "52321".into(),
        from: "7".into(),
        text: "sample".into(),
        media: vec![],
        reply: None,
    };
    let value = serde_json::to_value(&sample).expect("InboundMessage serializes");
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("InboundMessage serializes to an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    let mut expected = [
        "chat",
        "from",
        "media",
        "message_id",
        "platform",
        "reply",
        "text",
    ];
    expected.sort_unstable();
    assert_eq!(
        keys, expected,
        "the normalized contract's field set moved — re-pin task 523"
    );
    for needle in [concat!("dele", "te"), concat!("tomb", "stone")] {
        assert!(
            !keys.iter().any(|key| key.contains(needle)),
            "the contract grew a deletion marker ({needle:?}) — re-pin task 523"
        );
    }

    // (2) STATIC: no tombstone vocabulary exists in the crate's production
    // code (the needles are assembled so this file is never flagged).
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        assert!(
            !code.contains(concat!("tomb", "stone")),
            "the crate grew tombstone bookkeeping — re-pin task 523: {}",
            path.display()
        );
    }

    // (3) Inbound deletion events are dropped: the redaction is not a
    // message and not a tombstone — it simply does not surface.
    let (url, hits, _log) = scripted_loopback(vec![
        (200, MATRIX_LOGIN_522.into()),
        (200, MATRIX_REDACT_SYNC.into()),
    ]);
    let mut mx = MatrixAdapter::new(url.as_str());
    mx.login("@wave5:example.org", MATRIX_LOGIN_PASSWORD_522)
        .expect("login over the loopback");
    let inbound = mx.receive(Duration::from_secs(0)).expect("sync");
    assert_eq!(inbound.len(), 1, "only the m.room.message maps");
    assert_eq!(inbound[0].message_id, "$r523a:example.org");
    assert!(
        !inbound.iter().any(|m| m.message_id == "$r523b:example.org"),
        "the redaction must be dropped, not surfaced as a tombstone"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------
// Task 524 — reaction events, best-effort: dropped, and the poll stays
// alive.
// ---------------------------------------------------------------------------

/// Task 524: no reaction surface exists anywhere in the crate, and the
/// best-effort behavior is the honest drop. On the two LIVE inbound paths:
/// a telegram message_reaction update normalizes to nothing (the wire type
/// parses only `message`) and a matrix m.reaction timeline event is not an
/// m.room.message — both WITHOUT an error, and the next poll delivers
/// normally, so the drop cannot wedge the adapter. STATIC: no reaction
/// vocabulary exists in the crate's production code (the full
/// support-claims audit is task 527; these are the tripwires).
#[test]
fn task524_reaction_shaped_wire_events_are_dropped_best_effort() {
    // Telegram: the reaction poll, then the normal poll.
    let (url, hits, log) = scripted_loopback(vec![
        (200, REACTION_POLL_TG.into()),
        (200, NORMAL_POLL_TG.into()),
    ]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let after_reaction = tg
        .receive(Duration::from_secs(0))
        .expect("the reaction poll succeeds — a drop, not an error");
    assert!(
        after_reaction.is_empty(),
        "the message_reaction update must not surface"
    );
    let next = tg
        .receive(Duration::from_secs(0))
        .expect("the next poll still delivers");
    assert_eq!(
        next.len(),
        1,
        "the poll stays alive for the updates that follow"
    );
    assert_eq!(next[0].text, "alive after the drop");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    for record in log.lock().expect("log lock").iter() {
        assert!(
            record.request_line.contains("getUpdates"),
            "expected a getUpdates poll, saw {:?}",
            record.request_line
        );
    }

    // Matrix: the reaction sync, then the normal sync.
    let (url, hits, _log) = scripted_loopback(vec![
        (200, MATRIX_LOGIN_522.into()),
        (200, MATRIX_REACTION_SYNC.into()),
        (200, MATRIX_NORMAL_SYNC_524.into()),
    ]);
    let mut mx = MatrixAdapter::new(url.as_str());
    mx.login("@wave5:example.org", MATRIX_LOGIN_PASSWORD_522)
        .expect("login over the loopback");
    let after_reaction = mx
        .receive(Duration::from_secs(0))
        .expect("the reaction sync succeeds — a drop, not an error");
    assert!(
        after_reaction.is_empty(),
        "the m.reaction event must not surface"
    );
    let next = mx
        .receive(Duration::from_secs(0))
        .expect("the next sync still delivers");
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].message_id, "$x524m:example.org");
    assert_eq!(next[0].text, "alive after the drop");
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    // STATIC: no reaction vocabulary in production code.
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Grounded exception (CI run 48222498932): the Block Kit renderer
        // emits Slack's schema-required `emoji` flag. It is wire output, not
        // a reaction surface; every other file stays denied.
        for needle in [concat!("re", "action"), concat!("e", "moji")] {
            if file == "slack_block_kit.rs" && needle == "emoji" {
                continue;
            }
            assert!(
                !code.contains(needle),
                "the crate grew a reaction surface ({needle:?}) — re-pin task 524: {}",
                path.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 525 — the wave-5 corpus replays without network.
// ---------------------------------------------------------------------------

/// Task 525: no committed fixture files were added (the crate's set stays
/// the three V4-era telegram updates, task 475 pins the count), and the
/// wave-5 corpus — this file's recorded wire bodies — replays through the
/// REAL adapters' wire paths: send → edit → delete per adapter, every body
/// from this file, every probe host-local. Zero packets leave the machine.
#[test]
fn task525_platform5_corpus_replays_through_the_real_wire_paths_without_network() {
    // (1) The committed fixture set is still exactly the three V4-era
    // files: platform-5 added NO committed fixture files (the wave-4
    // messaging precedent). Update this pin and the docs consciously if
    // that ever changes.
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
        [
            "telegram_update_photo_message.json".to_string(),
            "telegram_update_reply_to_message.json".to_string(),
            "telegram_update_text_message.json".to_string(),
        ],
        "the committed fixture set moved — platform-5's docs say the wave added no committed \
         fixtures; re-pin consciously"
    );

    // (2) The wave-5 corpus replays through the real wire paths, adapter by
    // adapter: send → edit → delete, receipts pinned field by field.
    //
    // Telegram.
    let (url, hits, log) = scripted_loopback(vec![
        (200, TG_SEND_OK_522.into()),
        (200, OK_TG_EDIT.into()),
        (200, OK_TG_DELETE.into()),
    ]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = tg
        .send(&plain_to(TG_CHAT_522, "the original"))
        .expect("replay send");
    let receipt = tg
        .edit(&sent, &plain_to(TG_CHAT_522, "the edited text"))
        .expect("replay edit");
    let receipt_id = receipt.message_id.clone();
    tg.delete(&sent).expect("replay delete");
    assert_eq!(
        sent,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT_522.into(),
            message_id: "52121".into(),
        }
    );
    assert_eq!(receipt_id, "52221");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "one wire request per corpus step"
    );
    let requests = log.lock().expect("log lock").clone();
    for (needle, record) in [
        ("/sendMessage", &requests[0]),
        ("/editMessageText", &requests[1]),
        ("/deleteMessage", &requests[2]),
    ] {
        assert!(
            record.path().ends_with(needle),
            "expected {needle}, saw {:?}",
            record.request_line
        );
    }

    // Slack.
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_SL_SEND.into()),
        (200, OK_SL_EDIT.into()),
        (200, OK_SL_DELETE.into()),
    ]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = sl
        .send(&plain_to(SL_CHAT_522, "the original"))
        .expect("replay send");
    let receipt = sl
        .edit(&sent, &plain_to(SL_CHAT_522, "the edited text"))
        .expect("replay edit");
    let receipt_id = receipt.message_id.clone();
    sl.delete(&sent).expect("replay delete");
    assert_eq!(
        sent,
        MessageRef {
            platform: "slack".into(),
            chat: SL_CHAT_522.into(),
            message_id: "1700052100.000100".into(),
        }
    );
    assert_eq!(receipt_id, "1700052221.000100");
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    let requests = log.lock().expect("log lock").clone();
    for (needle, record) in [
        ("/chat.postMessage", &requests[0]),
        ("/chat.update", &requests[1]),
        ("/chat.deleteMessage", &requests[2]),
    ] {
        assert!(
            record.path().contains(needle),
            "expected {needle}, saw {:?}",
            record.request_line
        );
    }

    // Discord.
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_DC_SEND.into()),
        (200, OK_DC_EDIT.into()),
        (200, OK_DC_DELETE.into()),
    ]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = dc
        .send(&plain_to(DC_CHAT_522, "the original"))
        .expect("replay send");
    let receipt = dc
        .edit(&sent, &plain_to(DC_CHAT_522, "the edited text"))
        .expect("replay edit");
    let receipt_id = receipt.message_id.clone();
    dc.delete(&sent).expect("replay delete");
    assert_eq!(
        sent,
        MessageRef {
            platform: "discord".into(),
            chat: DC_CHAT_522.into(),
            message_id: "52131".into(),
        }
    );
    assert_eq!(receipt_id, "52221");
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    let requests = log.lock().expect("log lock").clone();
    assert!(requests[1].request_line.starts_with("PATCH "));
    assert!(requests[2].request_line.starts_with("DELETE "));
    for (needle, record) in [
        ("/channels/52130/messages", &requests[0]),
        ("/messages/52131", &requests[1]),
        ("/messages/52131", &requests[2]),
    ] {
        assert!(
            record.path().contains(needle),
            "expected {needle}, saw {:?}",
            record.request_line
        );
    }

    // Matrix.
    let (url, hits, log) = scripted_loopback(vec![
        (200, OK_MX_SEND.into()),
        (200, OK_MX_EDIT.into()),
        (200, OK_MX_DELETE.into()),
    ]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let mx = MatrixAdapter::new(url.as_str());
    let sent = mx
        .send(&plain_to(MX_ROOM_522, "the original"))
        .expect("replay send");
    let receipt = mx
        .edit(&sent, &plain_to(MX_ROOM_522, "the edited text"))
        .expect("replay edit");
    let receipt_id = receipt.message_id.clone();
    mx.delete(&sent).expect("replay delete");
    assert_eq!(sent.message_id, MX_EVENT_522);
    assert_eq!(receipt_id, MX_EDIT_522);
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    let requests = log.lock().expect("log lock").clone();
    for record in requests.iter() {
        assert!(
            record.request_line.starts_with("PUT "),
            "the matrix corpus rides PUTs, saw {:?}",
            record.request_line
        );
    }
    assert!(requests[0].path().contains("/send/m.room.message/"));
    assert!(requests[1].path().contains("/send/m.room.message/"));
    assert!(requests[2].path().contains("/redact/"));
}

// ---------------------------------------------------------------------------
// Task 526 — the platform-5 decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 526: the decision table is a real snapshot — ten rows, ids 521–530
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams.
#[test]
fn task526_platform5_decision_table_published_and_pinned() {
    let table = decision_table();
    let this = include_str!("wave5_platforms.rs");

    // Shape: ten rows, ids exactly 521..=530, in order.
    assert_eq!(table.len(), 10, "platform-5 covers exactly tasks 521-530");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (521..=530).collect();
    assert_eq!(ids, expected, "the table must cover 521-530 in order");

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
        docs.contains("## THE PLATFORM-5 DECISION TABLE (task 526)"),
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
    // - the 521 row: the contract still has no broadcast member;
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(
        adapter_src.contains("pub trait PlatformAdapter")
            && !adapter_src.contains(concat!("fn broad", "cast")),
        "the 521 row rotted: the contract grew a broadcast member"
    );
    //
    // - the 522 rows: the four edit surfaces are real;
    let telegram_src = fs::read_to_string(crate_dir().join("src").join("telegram.rs"))
        .expect("telegram.rs is part of the audited tree");
    assert!(
        telegram_src.contains("\"editMessageText\""),
        "the 522 row: telegram's edit surface moved"
    );
    let discord_src = fs::read_to_string(crate_dir().join("src").join("discord.rs"))
        .expect("discord.rs is part of the audited tree");
    assert!(
        discord_src.contains("client.patch"),
        "the 522 row: discord's edit surface moved"
    );
    let slack_src = fs::read_to_string(crate_dir().join("src").join("slack.rs"))
        .expect("slack.rs is part of the audited tree");
    assert!(
        slack_src.contains("\"chat.update\""),
        "the 522 row: slack's edit surface moved"
    );
    let matrix_src = fs::read_to_string(crate_dir().join("src").join("matrix.rs"))
        .expect("matrix.rs is part of the audited tree");
    assert!(
        matrix_src.contains("\"m.replace\""),
        "the 522 row: matrix's edit surface moved"
    );
    //
    // - the 523 rows: the four delete surfaces are real and no tombstone
    //   vocabulary exists;
    assert!(telegram_src.contains("\"deleteMessage\""));
    assert!(slack_src.contains("\"chat.deleteMessage\""));
    assert!(discord_src.contains("client.delete"));
    assert!(matrix_src.contains("/redact/"));
    for raw in [
        &adapter_src,
        &telegram_src,
        &discord_src,
        &slack_src,
        &matrix_src,
    ] {
        assert!(
            !code_only(raw)
                .to_lowercase()
                .contains(concat!("tomb", "stone")),
            "the 523 row rotted: tombstone vocabulary appeared"
        );
    }
    //
    // - the 524 row: no reaction vocabulary (the task-524 tripwire, at the
    //   table level);
    for (name, raw) in [
        ("src/discord.rs", &discord_src),
        ("src/slack.rs", &slack_src),
        ("src/matrix.rs", &matrix_src),
        ("src/telegram.rs", &telegram_src),
    ] {
        let code = code_only(raw).to_lowercase();
        for needle in [concat!("re", "action"), concat!("e", "moji")] {
            assert!(
                !code.contains(needle),
                "the 524 row rotted: {name} now contains {needle:?}"
            );
        }
    }
    //
    // - the 525 row: the replay inputs exist;
    assert!(
        !fixture_paths().is_empty(),
        "the 525 row's committed replay inputs vanished"
    );
    //
    // - the 527 row: the impl census is unchanged.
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
        "the 527 row's impl census moved: adapter.rs's cfg(test) double plus the four real \
         adapters"
    );
}

// ---------------------------------------------------------------------------
// Task 527 — no adapter claims reaction or broadcast support.
// ---------------------------------------------------------------------------

/// Task 527: no adapter claims support it cannot honor, for the two
/// surfaces this wave asks about. (1) The trait block declares exactly the
/// seven real members and none of the absent ones. (2) No reaction or
/// broadcast vocabulary exists in ANY crate source's production code. (3)
/// The impl census is exactly the four real adapters plus the cfg(test)
/// audit double. (4) The registry is the only caller path: the four real
/// adapters are wired and reachable by name, the 18 entry-only platforms
/// refuse with the named blocker, and an empty config yields credentials
/// for none of the 22 entries. (5) The behavioral half (reaction-shaped
/// wire events drop) is task 524's pin, named here as the live cross-pin.
#[test]
fn task527_no_adapter_claims_reaction_or_broadcast_support() {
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
         event (task 526)"
    );
    for absent in [
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn send", "_many"),
        concat!("fn fan", "out"),
    ] {
        assert!(
            !trait_block.contains(absent),
            "the contract grew {absent:?} — re-pin the task-527 decision"
        );
    }

    // (2) No reaction or broadcast vocabulary in ANY production code.
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Grounded exception (CI run 48222498932): the Block Kit renderer
        // emits Slack's schema-required `emoji` flag and `broadcast` mention
        // element. They are wire output, not adapter claims; every other
        // file and needle stays denied.
        for needle in [
            concat!("bro", "adcast"),
            concat!("re", "action"),
            concat!("e", "moji"),
        ] {
            if file == "slack_block_kit.rs" && matches!(needle, "broadcast" | "emoji") {
                continue;
            }
            assert!(
                !code.contains(needle),
                "no-claims audit (task 527): {} contains {needle:?} in non-comment code",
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

    // (6) The behavioral cross-pin: the drop pins live in
    // task524_reaction_shaped_wire_events_are_dropped_best_effort (same
    // file, running) — named here so the row's behavioral half cannot be
    // dropped from the table without losing its pin.
    let this = include_str!("wave5_platforms.rs");
    assert!(
        this.contains("fn task524_reaction_shaped_wire_events_are_dropped_best_effort()"),
        "the 527 row's behavioral cross-pin moved"
    );
}

// ---------------------------------------------------------------------------
// Task 528 — the no-replacement audit for platform-5 code.
// ---------------------------------------------------------------------------

/// The deferred-work needles (task 528), assembled from two or more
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

/// Task 528: every crate source (comments stripped, test-gated code
/// excluded) is free of deferred-work and scripted-replacement markers —
/// every path that exists is a real path — the stripper and the cfg(test)
/// split are proven load-bearing, and the sentinels keep the landed
/// surfaces (security, metrics) wired.
#[test]
fn task528_platform5_sources_carry_no_deferred_work_markers() {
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
                "no-replacement audit (task 528): {} contains {needle:?} in non-comment code \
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
// Task 529 — the secret scan for platform-5 fixtures.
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
    if line.contains("secret-scan: allow") {
        return true;
    }
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-521" never matches the s/k needle)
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

/// Task 529: the crate's real `tests/fixtures/`, this file's recorded wire
/// bodies, and the file itself are credential-free. Proof order: (1)
/// positive controls (runtime-assembled, so no live-shaped literal exists
/// in this file); (2) negative controls + the marker convention; (3) the
/// crate's fixtures (real JSON, scanned clean); (4) this file's recorded
/// bodies and the file itself; (5) no environment reads (task 347 pins the
/// cross-file count).
#[test]
fn task529_secret_scan_for_platform5_fixtures() {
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
        scan_text("keep sk-learn and task-521 and 12:34 in prose").is_empty(),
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
            "secret scan (task 529): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) This file's recorded wire bodies and the file itself: same rule.
    for body in [
        BCAST_OK_A,
        CHAT_NOT_FOUND_BODY,
        BCAST_OK_C,
        BCAST_OK_D,
        TG_SEND_OK_522,
        OK_TG_EDIT,
        OK_TG_DELETE,
        OK_DC_SEND,
        OK_DC_EDIT,
        OK_DC_DELETE,
        OK_SL_SEND,
        OK_SL_EDIT,
        OK_SL_DELETE,
        OK_MX_SEND,
        OK_MX_EDIT,
        OK_MX_DELETE,
        EDITED_ONLY_POLL_TG,
        MATRIX_LOGIN_522,
        MATRIX_EDIT_SYNC,
        MATRIX_REDACT_SYNC,
        MATRIX_REACTION_SYNC,
        MATRIX_NORMAL_SYNC_524,
        REACTION_POLL_TG,
        NORMAL_POLL_TG,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "the recorded wire body must be credential-free (task 529)"
        );
    }
    let this = include_str!("wave5_platforms.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 529)"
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
        "exactly one env! use: the compile-time CARGO_MANIFEST_DIR"
    );
}

// ---------------------------------------------------------------------------
// Task 530 — limits and residual risks, documented and pinned.
// ---------------------------------------------------------------------------

/// Task 530: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task530_limits_and_residual_risks_documented_and_pinned() {
    let this = include_str!("wave5_platforms.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 530)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 530)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "The broadcast is caller-side",
        "The edit and delete surfaces are the four adapters' real wire paths",
        "Inbound edit propagation is not wired",
        "No tombstone",
        "Reactions are dropped best-effort",
        "No committed fixture files were added",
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
        "no authorization header",
        "double-prefix their wire paths",
        "the reaction drop is silent",
        "the tombstone absence is a design decision",
        "the broadcast loop is sequential",
        "the scripted loopback is in-memory only",
        "the decision table is a snapshot",
    ] {
        assert!(
            docs_lower.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The absent surfaces the limits name stay absent: no broadcast or
    // reaction member on the contract.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn send", "_many"),
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the documented contract limit rotted: adapter.rs now has {needle:?}"
        );
    }
    //
    // (2) The four real adapters still register (the docs' wiring claim);
    // the other 18 names still refuse at the registry (the full walk is
    // task 527's).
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
    assert_eq!(registry.len(), 4, "the docs' four-adapter wiring moved");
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
    // (4) The committed fixture set the docs name is still the three
    // V4-era updates.
    assert_eq!(
        fixture_paths().len(),
        3,
        "the docs say the crate's fixture set is three files; it moved — re-pin task 530"
    );
    //
    // (5) The reaction drop and the edit surface the docs name are still
    // real (two live probes, host-local).
    let (url, hits, _log) = scripted_loopback(vec![
        (200, REACTION_POLL_TG.into()),
        (200, OK_TG_EDIT.into()),
    ]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let dropped = tg
        .receive(Duration::from_secs(0))
        .expect("the reaction drop");
    assert!(dropped.is_empty(), "the reaction drop moved");
    let edited = tg
        .edit(
            &tg_target("52121"),
            &plain_to(TG_CHAT_522, "the edited text"),
        )
        .expect("the edit surface");
    assert_eq!(edited.message_id, "52221");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}
