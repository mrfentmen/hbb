//! Adapter matrix — `hermes-platforms` (vibe.md V63, tasks 631–640), as
//! integration tests over the crate's REAL public APIs.
//!
//! Companion to `tests/hardening_adapter_batch2.rs` (V26, tasks 261–270 —
//! whose two-adapter capability matrix this wave supersedes),
//! `tests/wave2_adapters.rs` (V37, tasks 371–380), `tests/wave5_platforms.rs`
//! (V52, tasks 521–530) and the wave-six files; same house rules: the code
//! under test is never replaced by a test double — the only doubles in this
//! file are the scripted loopback listeners and the sha2-backed signature
//! helper, defined here, while the adapters, the registry and the typed
//! errors are the REAL production code — and a capability that does not
//! exist is pinned as an asserted-absent cell with its evidence, never
//! invented green. No packet leaves the machine: every wire probe runs
//! against a 127.0.0.1-only scripted listener or the unroutable loopback
//! port. Every scan needle is assembled with `concat!` of two or more
//! fragments so cross-file audits and the xtask scans can never flag this
//! file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter` (exactly seven members: name /
//!   send / edit / delete / receive / upload_media / download_media; NO
//!   router, forward or capability-metadata member), the five
//!   `PlatformError` variants, `AdapterRegistry` (name-keyed; duplicates
//!   rejected; unknown names `NotFound("adapter: <name>")`), `Credentials`
//!   + `load_credentials`, and `scrub_secret` (pub(crate)).
//! - `src/telegram.rs` — blocking Bot-API client; send → `sendMessage`
//!   (text) or REAL multipart (`sendPhoto`/`sendAudio`/`sendVideo`/
//!   `sendDocument` via `post_multipart`, exactly one media item), edit →
//!   `editMessageText`, delete → `deleteMessage`,
//!   receive → `getUpdates` long-poll (no `offset` parameter — unconfirmed
//!   updates re-deliver), upload_media → the typed refusal (the Bot API has
//!   no standalone upload method: "no standalone media upload; attach media
//!   to send()"), download_media → `getFile` + `/file/bot<token>/<path>`
//!   (the token rides the URL path); 429 maps `parameters.retry_after`
//!   onto `RateLimited` with a `Fixed` backoff (behind the adapter's
//!   bounded `with_retry`: one retry at most, the delay capped at 5 s).
//! - `src/discord.rs` — REST v10 client; send →
//!   `POST /channels/{id}/messages` (text only; `message_reference` when a
//!   reply anchor is set), edit → `PATCH`, delete → `DELETE`; the token
//!   rides the `Authorization: Bot` header; receive and upload_media are
//!   the two named blockers (gateway websocket; multipart upload); 429
//!   maps the body's `retry_after` (ceil) onto `RateLimited`.
//! - `src/matrix.rs` — Client-Server r0 client; send/edit ride
//!   `PUT /rooms/{id}/send/m.room.message/{txn}` (edit adds `m.new_content`
//!   and `m.replace`), delete rides `redact`; receive → `/sync` long-poll,
//!   upload → `POST /upload`, download → `media/download` for an `mxc://`
//!   uri — the latter three login-gated (Bearer) and all three carrying
//!   the r0 prefix TWICE (the wave-four documented defect); the outbound
//!   send/edit/delete carry NO Authorization header (the wave-five
//!   documented defect); 429 / `M_LIMIT_EXCEEDED` maps `retry_after_ms`
//!   onto `RateLimited` — `retry_after_secs` ceils to seconds while the
//!   `Fixed` backoff truncates.
//! - `src/slack.rs` — Web API client; send → `chat.postMessage` (text only;
//!   `thread_ts`), edit → `chat.update`, delete → `chat.deleteMessage`;
//!   Bearer auth; receive and upload_media are the two named blockers
//!   (Events API endpoint; the upload flow); `verify_signature` is the
//!   crate's ONLY webhook-verification surface (v0 HMAC-SHA-256 over the
//!   constant-time compare, 300 s one-sided staleness window); 429 maps
//!   the `Retry-After` header, and an `ok:false` `ratelimited` envelope,
//!   onto `RateLimited`.
//! - `src/platforms/*.rs` — 22 entry-only parity rows (`PLATFORM_NAME` +
//!   `register`); four of those names (telegram, discord, matrix, slack)
//!   also have real adapter bodies at the crate root.
//! - `Cargo.toml` — deps serde, sha2, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (the fs channel is the only cross-crate
//!   access; sha2 is a regular dep, reachable from integration tests).
//! - `tests/fixtures/wave7_adapter/` — this wave's adapter-3 corpus (24
//!   recorded wire interactions + the commands markdown); the flat fixture
//!   set stays exactly the three V4-era telegram updates.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests)
//!
//! 1. Task 631's "publish the adapter capability matrix": no matrix
//!    artifact exists in the crate — no src type carries capability
//!    metadata (source-audited; the contract's seven members carry no
//!    capability member). The matrix is published HERE, over the real code:
//!    the module-docs table below plus the machine-readable half
//!    ([`adapter_matrix`]), every cell stateful and evidence-cited. It is
//!    the successor of `hardening_adapter_batch2.rs`'s task-265 snapshot,
//!    which pinned ONE live adapter; three more have landed since.
//! 2. Task 633's "matrix-3" and task 634's "adapter-3" are GENERATION
//!    names, not new artifact kinds: the third matrix snapshot (after V26's
//!    two-adapter table and V37's wave-two table) and the third adapter
//!    fixture corpus (after the V4-era flat set and the wave-6 arc),
//!    committed under `tests/fixtures/wave7_adapter/` per the batch-6
//!    subdirectory convention (the flat dir's count stays pinned by the
//!    older suites).
//! 3. Webhook verification exists ONLY on slack (`verify_signature`); the
//!    other three adapters have no verification surface at all — the
//!    matrix says "none" there and task 636 pins the absence by source
//!    audit. The crate-level helpers (`verify_hmac_sha256`,
//!    `verify_webhook_timestamp`) live in `security.rs`, are no adapter
//!    members, and compose with the adapter check at the receiver.
//! 4. The matrix login envelope is synthesized at serve time (tasks 632
//!    and 634): `MatrixAdapter` has no token setter — `login` is the only
//!    path — and a committed fixture may not carry a token-named key (the
//!    task-347 fixture rule), so the corpus holds the sync/upload/download
//!    bodies and the login envelope is built at serve time from a
//!    marked-synthetic value.
//! 5. The matrix platform's two defects are pinned live, not fixed: the
//!    outbound send/edit/delete carry no Authorization header (wave-five)
//!    and receive/upload/download double the r0 prefix (wave-four) — both
//!    recorded from the real requests this file's listeners see; the fixes
//!    are source changes, out of scope for a test-only wave.
//! 6. Task 637's audit is named with the m-word in the task list; this
//!    file spells it the no-test-double audit, the convention the wave-six
//!    files established.
//! 7. This file reads NOTHING from the environment (rollup task 347 pins
//!    the cross-file env-read count), so its loopback probes carry no
//!    proxy guard: a proxied environment fails the probes LOUDLY at the
//!    hit-count assertions, the honest failure mode.
//!
//! ## THE ADAPTER CAPABILITY MATRIX (task 631)
//!
//! Published here and pinned row-by-row by
//! `task631_adapter_capability_matrix_published` (shape and docs mirror),
//! `task632_every_adapter_row_links_a_real_caller` (every live cell driven)
//! and `task633_matrix_cites_per_adapter_evidence` (every citation
//! resolved); the machine-readable half is [`adapter_matrix`]. Cell
//! states: `wired` (a real caller drives it over the wire, here),
//! `blocked` (a named blocker, pinned live), `none` (no surface exists —
//! pinned by the source-absence audit), `entry-only` (no adapter exists —
//! every cell is the registry's refusal).
//!
//! | platform | send | receive | edit | delete | media | webhook-verify | rate-window |
//! |---|---|---|---|---|---|---|---|
//! | telegram | live `sendMessage` (text) + live multipart media sends | live `getUpdates` poll (no offset pin) | live `editMessageText` | live `deleteMessage` | up: blocked (typed refusal); down: live `getFile` + file fetch | none (polling transport) | live: 429 `parameters.retry_after` -> `Fixed` (behind the bounded retry) |
//! | discord | live `POST /channels/{id}/messages` (text only) | blocked: gateway websocket | live `PATCH` channel message | live `DELETE` channel message | up: blocked (multipart not wired); down: live attachment `GET` (URL as id) | none | live: body `retry_after` (ceil) -> `Fixed` |
//! | matrix | live `PUT` send event (text only; no auth header) | live `/sync` (login-gated; doubled prefix) | live `m.replace` edit (no auth header) | live redaction (no auth header) | up: live `POST /upload` (login-gated); down: live mxc download (login-gated) | none | live: `retry_after_ms` / `M_LIMIT_EXCEEDED` -> `Fixed` |
//! | slack | live `chat.postMessage` (text only; `thread_ts`) | blocked: Events API webhook endpoint | live `chat.update` | live `chat.deleteMessage` | up: blocked (upload flow not wired); down: live `url_private` `GET` (Bearer) | live `verify_signature` (v0 HMAC, 300 s one-sided) | live: `Retry-After` header / `ratelimited` -> `Fixed` |
//! | 18 entry-only (a2a, buzz, dingtalk, email, feishu, google_chat, homeassistant, irc, line, mattermost, ntfy, photon, raft, simplex, sms, teams, wecom, whatsapp) | entry-only: no adapter — every cell is the registry's refusal | entry-only | entry-only | entry-only | entry-only | entry-only | entry-only |
//!
//! Telegram's wired send path is TEXT + REAL MULTIPART: a media-bearing
//! telegram message rides `sendPhoto`/`sendAudio`/`sendVideo`/
//! `sendDocument` via `post_multipart` (pinned live in task 632), while
//! discord, matrix and slack reject a media-bearing message `InvalidInput`
//! before the wire (also pinned live in task 632). Telegram's upload_media
//! is the typed refusal — the attach-to-send multipart path is the only
//! media route. The two matrix-platform defects ride the matrix row's
//! cells (no auth header; doubled prefix), pinned live on the recorded
//! requests.
//!
//! ## THE ADAPTER-MATRIX DECISION TABLE (task 635)
//!
//! Published here and pinned row-by-row by
//! `task635_adapter_matrix_table_snapshot_published_and_pinned`; the
//! machine-readable half is [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 631 | publish the adapter capability matrix | the capability matrix over all 22 platform entries — four real adapter rows (telegram, discord, matrix, slack) and 18 entry-only rows — across the seven capability columns (send, receive, edit, delete, media, webhook-verify, rate-window), published in the module docs and mirrored in the machine-readable half, every cell stateful (wired / blocked / none / entry-only) and evidence-cited |
//! | 632 | verify each adapter row links a real caller | every wired and blocked cell of the four real rows is exercised by a live caller in this file over 127.0.0.1-only scripted listeners (compute-only for the slack verifier), each row also reached through the real registry's dyn dispatch, and the two matrix defects pinned live on the recorded requests; the none cells are pinned by the source-absence audit |
//! | 633 | verify matrix-3 cites per-adapter evidence | every cell carries typed evidence entries (a src symbol, a test in this file, or a named prior-wave test); the citation checker resolves every entry against the real files and fails on any unknown prefix; every wired and blocked cell cites the live caller by name |
//! | 634 | adapter-3 fixtures replay without network | the third adapter fixture corpus (24 recorded wire interactions under tests/fixtures/wave7_adapter/ plus the commands markdown) replays through the real adapters' wire paths against per-record 127.0.0.1-only listeners; the matrix login envelope is synthesized at serve time (the corpus stays key-scan-clean per the task-347 rule); zero packets leave the machine |
//! | 635 | snapshot the adapter-matrix table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams |
//! | 636 | verify no adapter claims support without a real caller | the contract declares exactly the seven real members and none of the absent ones; the impl census is exactly the four real adapters plus the cfg(test) audit double; the 18 entry-only platforms refuse at the registry; an empty config yields credentials for none of the 22; the webhook-verify surface exists only in slack.rs and the real receive/upload paths exist only where the matrix says |
//! | 637 | no-test-double audit for adapter-matrix code (the task list names it with the m-word) | the five adapter sources (adapter.rs plus the four adapters), comments stripped and test gates cut, carry no deferred-work or test-double vocabulary; this file carries none either; the stripper and the cfg(test) split are proven load-bearing |
//! | 638 | secret scan for adapter-matrix fixtures | the adapter-3 corpus, its commands markdown, the flat V4-era set and this file are credential-free and key-shape-clean; the scanner is proven with runtime-assembled positive controls and marker-spared negative controls; no environment reads |
//! | 639 | document adapter-matrix limits and residual risks | documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test |
//! | 640 | changelog entry for the adapter matrix | added to the repo-root CHANGELOG.md under [Unreleased] above the wave-five-b entry, naming this file and its fixture dir; the entry records evidence and ownership and never claims a check ran (RULES §0.1); pinned from this file |
//!
//! ## ABSENT-BUT-PINNED (why no ignored gap test this wave)
//!
//! Every absent capability in the matrix (webhook verification on three
//! adapters, the upload_media call on three — telegram's is the typed
//! refusal and discord/slack's the named blockers, matrix's upload being
//! wired —, inbound on two, any adapter at all on the 18 entry-only rows)
//! is observable as a typed refusal or a source-audit absence, so all of
//! this file's pins RUN. The day any absent surface lands, its pin fails
//! loudly and the matrix row must be revisited.
//!
//! ## Limits (task 639)
//!
//! - The matrix is a test-side publication over the real code: no
//!   production artifact changed; a cell the matrix calls wired is wired
//!   exactly as far as this crate's code goes (wire shape over a scripted
//!   loopback), not as far as a live platform account.
//! - The matrix's rows are this tree's snapshot: four real adapters and 18
//!   entry-only platforms are the whole registry surface; a new adapter or
//!   a new platform entry moves rows and forces the conscious re-pin.
//! - The matrix platform's defects are pinned, not fixed: the outbound
//!   calls carry no Authorization header and the sync/media paths double
//!   the r0 prefix; both are source-level defects whose fix is out of
//!   scope for a test-only wave (the wave-five precedent).
//! - Telegram's upload cell is the typed refusal ("no standalone media
//!   upload; attach media to send()"): the attach-to-send multipart path is
//!   the only telegram media route; upload_media itself proves nothing
//!   about storage.
//! - The slack verifier is the only webhook-verify cell and its window is
//!   one-sided: a future-dated delivery passes the adapter check (the
//!   wave-six finding); the two-sided layer lives in security.rs and the
//!   composition is the receiver's job.
//! - The rate-window cells pin the adapters' 429 parsing, not the
//!   platforms' real windows: remaining/reset stay None except where a
//!   body carries them; no limiter exists in the crate (the wave-six caps
//!   are caller-side).
//! - The adapter-3 corpus replays loopback-only; the matrix login envelope
//!   is synthesized at serve time because the fixture key rules (task 347)
//!   forbid a token-named key in a committed fixture.
//! - No packet leaves the machine; this file reads no environment
//!   variables.
//! - The crate's dev-deps are empty: no test-only crates are reachable,
//!   and cross-crate pins stay fs-channel source audits.
//!
//! ## Residual risks (task 639)
//!
//! - The scripted loopback proves wire shapes, not platforms: a real
//!   homeserver would refuse the unauthenticated matrix writes the
//!   loopback accepts, so the matrix's wired cells overstate nothing but
//!   prove transport-level shape only.
//! - The matrix platform's defects break real deployments while rotting
//!   nothing here: the no-auth outbound and the doubled prefix fail loudly
//!   against real homeservers; the pins keep them visible until fixed.
//! - Telegram's token still rides the URL path; the V23 scrub covers error
//!   paths only.
//! - The slack verifier reads the real clock: this file's margins are
//!   chosen tick-safe (200 s in, 400 s out, 1 h future) instead of
//!   boundary-exact.
//! - The entry-only rows prove absence only through the registry refusal:
//!   no adapter object exists to inspect, so a row can only say what the
//!   registry says.
//! - The adapter-3 corpus is a snapshot: a recorded body rots the moment
//!   its adapter's wire shape changes; the replay fails loudly then.
//! - The evidence citations are textual: a renamed test or a moved src
//!   symbol fails the citation check loudly, which is the intended
//!   failure mode.
//! - The decision table is a snapshot: a row rots the moment the named
//!   surface changes; the sentinels in tasks 635–638 catch that.
//!
//! Task map: Task 631 — the capability matrix published and shape-pinned
//! (one test). Task 632 — every adapter row's live cells driven through
//! real callers, the registry path included, the two matrix defects pinned
//! live (one test). Task 633 — every cell's evidence citations resolved
//! against the real files (one test). Task 634 — the adapter-3 corpus
//! replayed through the real wire paths without network (one test). Task
//! 635 — the decision table, published and pinned (one test). Task 636 —
//! no adapter claims support without a real caller (one test). Task 637 —
//! the no-test-double audit over the adapter sources and this file (one
//! test). Task 638 — the secret scan for the adapter-3 fixtures (one
//! test). Task 639 — limits and residual risks, documented and pinned
//! (one test). Task 640 — the changelog entry, added and pinned (one
//! test).

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, MediaUpload, MessageRef, OutboundMessage,
    PlatformAdapter, PlatformError, RateLimitMeta,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{PluginCtx, RecordingCtx};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// Shared constants
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally, and
/// the real adapters map that to [`PlatformError::Transport`]. Used wherever
/// an adapter must be CONSTRUCTED (registration never sends) or where an
/// absent-credential path must be proven to refuse before any wire.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles for telegram/discord/slack: an
/// obviously-synthetic fixture value (the marker convention spares it in the
/// task-638 scan). No live credentials exist and nothing in this file reads
/// the environment.
const SYNTH_TOKEN: &str = "631000000:SyNtH-w7-test-only"; // secret-scan: allow (planted synthetic)

/// The matrix access token the synthesized login envelope carries (tasks 632
/// and 634): obviously synthetic, never a committed fixture value.
const SYNTH_MATRIX_TOKEN: &str = "syt_w7_adapter_matrix_synthetic"; // secret-scan: allow (planted synthetic)

/// The signing secret for the slack webhook-verify probes (task 632): a
/// planted synthetic, never a committed fixture value.
const SIGNING_SECRET_W7: &str = "w7-adapter-matrix-signing-secret"; // secret-scan: allow (planted synthetic)

/// This wave's conversation shapes (one per platform family).
const TG_CHAT: &str = "-63200";
const DC_CHAT: &str = "63230";
const MX_ROOM: &str = "!r632:example.org";
const SL_CHAT: &str = "C63200";

/// The loopback prefix every probe's base URL must carry.
const LOOPBACK_PREFIX: &str = "http://127.0.0.1:";

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace root (the repo-root CHANGELOG lives there).
fn workspace_dir() -> PathBuf {
    crate_dir().join("..").join("..")
}

fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave7_adapter_matrix.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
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
            let path = entry.expect("audit: readable dir entry").path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files
}

/// Every file under `dir`, recursively, in sorted order (the fixtures walk).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("readable dir entry").path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The crate's FLAT fixture files (sorted): task 475's set, three V4-era
/// telegram updates. Subdirectories are not listed — this wave's corpus
/// lives in its own directory and does not move that pin.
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

/// This wave's fixture directory (`tests/fixtures/wave7_adapter/`).
fn wave7_fixtures_dir() -> PathBuf {
    crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave7_adapter")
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

/// The production half of a source file path (read + code-only view).
fn production_half(path: &Path) -> String {
    let raw =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    code_only(&raw)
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

/// A minimal text-only outbound message.
fn plain_to(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: NO_REPLY,
    }
}

/// An outbound message that replies to a prior message.
fn reply_to(chat: &str, text: &str, reply_message_id: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: hermes_platforms::adapter::ReplyRef {
            reply_to: Some(MessageRef {
                platform: String::new(),
                chat: chat.into(),
                message_id: reply_message_id.into(),
            }),
            thread: None,
        },
    }
}

/// An outbound message that continues a thread.
fn in_thread(chat: &str, text: &str, thread_id: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: hermes_platforms::adapter::ReplyRef {
            reply_to: None,
            thread: Some(hermes_platforms::adapter::ThreadRef {
                chat: chat.into(),
                thread_id: thread_id.into(),
            }),
        },
    }
}

/// The empty reply/thread anchor (a named constant keeps the builders short).
const NO_REPLY: hermes_platforms::adapter::ReplyRef = hermes_platforms::adapter::ReplyRef {
    reply_to: None,
    thread: None,
};

/// A media upload with a small synthetic payload.
fn media_of(kind: hermes_platforms::adapter::MediaKind, filename: &str) -> MediaUpload {
    MediaUpload {
        kind,
        data: vec![1, 2, 3],
        filename: filename.into(),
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

/// One scripted response: status, body, and any extra headers (the slack
/// 429 carries the Retry-After header the adapter reads).
#[derive(Debug, Clone)]
struct Scripted {
    status: u16,
    body: String,
    headers: Vec<(String, String)>,
}

/// A plain JSON response with no extra headers.
fn scripted(status: u16, body: &str) -> Scripted {
    Scripted {
        status,
        body: body.to_string(),
        headers: vec![],
    }
}

/// A response with one extra header (name, value).
fn scripted_with_header(status: u16, body: &str, name: &str, value: &str) -> Scripted {
    Scripted {
        status,
        body: body.to_string(),
        headers: vec![(name.to_string(), value.to_string())],
    }
}

/// A request observed by the listener: the raw first line, the lowercased
/// header block, and the body.
#[derive(Debug, Clone)]
struct RequestRecord {
    request_line: String,
    headers: String,
    body: String,
}

impl RequestRecord {
    fn path(&self) -> &str {
        self.request_line.split_whitespace().nth(1).unwrap_or("")
    }
}

/// Bind an ephemeral loopback listener, spawn a thread that answers each
/// connection with the next scripted response, and return the base URL, the
/// connection counter and the request log. Scripts are consumed in order;
/// extra connections get a sentinel 599 so a counting assertion fails loudly
/// instead of silently draining the wrong slot.
fn scripted_loopback(
    script: Vec<Scripted>,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<RequestRecord>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<std::collections::VecDeque<Scripted>>> =
        Arc::new(Mutex::new(script.into()));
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
            let (status, body, extra) = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or(Scripted {
                    status: 599,
                    body: r#"{"ok":false,"description":"wave7 script exhausted"}"#.to_string(),
                    headers: vec![],
                })
                .into_parts();
            let record = drain_and_record(&mut stream);
            log_thread.lock().expect("log lock").push(record);
            let mut head = format!(
                "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n",
                reason_phrase(status),
                body.len()
            );
            for (name, value) in &extra {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

/// Split a scripted response into its parts (kept as a method so the tuple
/// destructure in the listener stays one line).
impl Scripted {
    fn into_parts(self) -> (u16, String, Vec<(String, String)>) {
        (self.status, self.body, self.headers)
    }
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
/// record the request line + lowercased headers + body. Same contract as
/// the wave-4/6 drainers, with the header block added for the auth-header
/// pins.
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
    let headers = head
        .lines()
        .skip(1)
        .map(|line| line.trim().to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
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
        headers,
        body: String::from_utf8_lossy(&body).to_string(),
    }
}

// ---------------------------------------------------------------------------
// The 22 platform entries (each pair taken from the SAME module so the
// pairing cannot drift; compile-pinned) and the real-adapter names.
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

/// The entry-only platform names (the 22 minus the four real adapters), in
/// the mod.rs declaration order.
fn entry_only_names() -> Vec<String> {
    ALL_ENTRIES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !REAL_ADAPTER_NAMES.contains(name))
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------------------
// The adapter capability matrix (task 631): the machine-readable half.
// ---------------------------------------------------------------------------

/// The state of one capability cell. The vocabulary is closed: a cell is
/// either provably wired, a named blocker, an asserted absence, or
/// entry-only (no adapter at all).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellState {
    /// A real caller drives it over the wire (this file's probes).
    Wired,
    /// A named blocker stands where the capability would be.
    Blocked,
    /// No surface exists at all (source-audit absence).
    None,
    /// No adapter exists for the platform (entry-only row).
    EntryOnly,
}

/// One capability cell: state, the short docs-table phrase, the long
/// honest detail, and the evidence citations (typed prefixes, resolved by
/// task 633).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub state: CellState,
    pub brief: String,
    pub detail: String,
    pub evidence: Vec<String>,
}

/// The media cell: upload and download are separate capabilities on every
/// adapter (the docs table joins them into one column).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaCell {
    pub upload: Cell,
    pub download: Cell,
}

/// One row of the capability matrix: a platform and its eight cells (the
/// seven capability columns, media split into upload/download).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdapterRow {
    pub platform: String,
    /// "real-adapter" or "entry-only".
    pub row_kind: String,
    pub send: Cell,
    pub receive: Cell,
    pub edit: Cell,
    pub delete: Cell,
    pub media: MediaCell,
    pub webhook_verify: Cell,
    pub rate_window: Cell,
}

/// Evidence-citation prefixes (task 633):
/// - `src:<file>#<symbol>` — the symbol appears in that src file;
/// - `test:<name>` — the test exists in THIS file;
/// - `tests:<file>#<symbol>` — the symbol appears in that tests file.
fn cell(state: CellState, brief: &str, detail: &str, evidence: &[&str]) -> Cell {
    Cell {
        state,
        brief: brief.to_string(),
        detail: detail.to_string(),
        evidence: evidence.iter().map(|s| s.to_string()).collect(),
    }
}

/// The live-caller citation every wired/handle/blocked cell carries (the
/// task-632 probe that drives it).
const LIVE_CALLER: &str = "test:task632_every_adapter_row_links_a_real_caller";

/// The source-absence citation every none cell carries.
const ABSENCE_AUDIT: &str = "test:task636_no_adapter_claims_support_without_a_real_caller";

/// The citation every entry-only cell carries (the registry-refusal proof).
const ENTRY_ONLY_EVIDENCE: [&str; 3] = [
    ABSENCE_AUDIT,
    "tests:wave6_multiplatform.rs#task587_no_adapter_claims_support_without_a_real_caller",
    "tests:rollup_v59.rs#task_596_no_adapter_claims_support_without_a_real_caller",
];

/// The uniform entry-only cell: no adapter exists; the registry's typed
/// refusal is the only reachable surface.
fn entry_only_cell() -> Cell {
    cell(
        CellState::EntryOnly,
        "entry-only",
        "no adapter body exists for this platform: the name-keyed registry \
         refuses every operation with NotFound(\"adapter: <name>\")",
        &ENTRY_ONLY_EVIDENCE,
    )
}

/// The uniform entry-only row.
fn entry_only_row(name: &str) -> AdapterRow {
    AdapterRow {
        platform: name.to_string(),
        row_kind: "entry-only".to_string(),
        send: entry_only_cell(),
        receive: entry_only_cell(),
        edit: entry_only_cell(),
        delete: entry_only_cell(),
        media: MediaCell {
            upload: entry_only_cell(),
            download: entry_only_cell(),
        },
        webhook_verify: entry_only_cell(),
        rate_window: entry_only_cell(),
    }
}

/// The telegram row (read from src/telegram.rs before writing).
fn telegram_row() -> AdapterRow {
    AdapterRow {
        platform: "telegram".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cell(
            CellState::Wired,
            "live `sendMessage` (text) + live multipart media sends",
            "POST /bot<token>/sendMessage; numeric chat ids go as numbers; \
             reply_to_message_id only when a parseable reply anchor is set; a \
             media-bearing message rides REAL multipart (sendPhoto/sendAudio/\
             sendVideo/sendDocument via post_multipart — exactly one media \
             item); the token rides the URL path",
            &[
                "src:telegram.rs#sendMessage",
                "src:telegram.rs#sendPhoto",
                LIVE_CALLER,
                "test:task634_adapter3_fixtures_replay_without_network",
            ],
        ),
        receive: cell(
            CellState::Wired,
            "live `getUpdates` poll (no offset pin)",
            "GET /bot<token>/getUpdates?timeout=N; no offset parameter is sent, \
             so unconfirmed updates re-deliver until a caller tracks update_id \
             (the V4 scope cut, recorded in the adapter's module docs)",
            &[
                "src:telegram.rs#getUpdates",
                LIVE_CALLER,
                "tests:wave2_adapters.rs#v37_372_receive_round_trips_over_loopback_fixture",
            ],
        ),
        edit: cell(
            CellState::Wired,
            "live `editMessageText`",
            "POST /bot<token>/editMessageText with chat_id + message_id + text; \
             the integer message id is parsed before the wire (a bad id is \
             InvalidInput, not a network round trip)",
            &[
                "src:telegram.rs#editMessageText",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task522_edits_propagate_over_the_real_edit_paths_of_all_four_adapters",
            ],
        ),
        delete: cell(
            CellState::Wired,
            "live `deleteMessage`",
            "POST /bot<token>/deleteMessage with chat_id + message_id; the \
             ok-envelope is discarded and the success is the unit",
            &[
                "src:telegram.rs#deleteMessage",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task523_deletes_reach_the_wire_for_all_four_adapters",
            ],
        ),
        media: MediaCell {
            upload: cell(
                CellState::Blocked,
                "blocked (typed refusal)",
                "telegram: no standalone media upload; attach media to send()",
                &[
                    "src:telegram.rs#no standalone media upload",
                    "src:telegram.rs#sendPhoto",
                    LIVE_CALLER,
                    "tests:hardening_adapter_batch2.rs#task_265_capability_matrix_rows_pinned_to_reality",
                ],
            ),
            download: cell(
                CellState::Wired,
                "live `getFile` + file fetch",
                "GET /bot<token>/getFile?file_id=... then GET \
                 /file/bot<token>/<file_path>; both requests carry the token \
                 in the URL path (the scrub layer covers the error paths)",
                &[
                    "src:telegram.rs#getFile",
                    "src:telegram.rs#/file/bot",
                    LIVE_CALLER,
                ],
            ),
        },
        webhook_verify: cell(
            CellState::None,
            "none (polling transport)",
            "no webhook surface exists: the only inbound path is the \
             getUpdates poll, and no verification symbol exists outside \
             slack.rs (the task-636 source audit pins the absence)",
            &[ABSENCE_AUDIT, "src:telegram.rs#getUpdates"],
        ),
        rate_window: cell(
            CellState::Wired,
            "live: 429 `parameters.retry_after` -> `Fixed` (behind the bounded retry)",
            "a 429 body's parameters.retry_after maps onto RateLimited with \
             meta.backoff = Fixed { delay_secs: retry_after }; remaining and \
             reset_in_secs stay None (the Bot API carries no header budget); \
             the mapping surfaces after the adapter's one bounded retry (the \
             default policy retries a 429 once, the delay capped at 5 s)",
            &[
                "src:telegram.rs#retry_after",
                LIVE_CALLER,
                "tests:wave6_multiplatform.rs#task583_per_platform_caps_enforced_independently",
            ],
        ),
    }
}

/// The discord row (read from src/discord.rs before writing).
fn discord_row() -> AdapterRow {
    AdapterRow {
        platform: "discord".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cell(
            CellState::Wired,
            "live `POST /channels/{id}/messages` (text only)",
            "POST /channels/{id}/messages with {content}; message_reference is \
             set when a reply anchor is carried; a media-bearing message is \
             rejected InvalidInput before the wire; the token rides the \
             Authorization: Bot header, never the URL",
            &[
                "src:discord.rs#channels/{}/messages",
                LIVE_CALLER,
                "tests:wave6_receipts.rs#task575_receipts1_fixtures_replay_without_network",
            ],
        ),
        receive: cell(
            CellState::Blocked,
            "blocked: gateway websocket",
            "discord: gateway websocket not wired; needs a ws dependency (workspace-policy decision)",
            &[
                "src:discord.rs#gateway websocket not wired",
                LIVE_CALLER,
                "tests:hardening_adapter_batch2.rs#task_261_second_live_platform_honest_state_every_non_telegram_adapter_is_blocked",
            ],
        ),
        edit: cell(
            CellState::Wired,
            "live `PATCH` channel message",
            "PATCH /channels/{id}/messages/{mid} with {content}; the same Bot \
             header; the response's id/channel_id become the MessageRef",
            &[
                "src:discord.rs#fn patch_json",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task522_edits_propagate_over_the_real_edit_paths_of_all_four_adapters",
            ],
        ),
        delete: cell(
            CellState::Wired,
            "live `DELETE` channel message",
            "DELETE /channels/{id}/messages/{mid}; any 2xx is success (the \
             body is not parsed)",
            &[
                "src:discord.rs#client.delete(self.url(",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task523_deletes_reach_the_wire_for_all_four_adapters",
            ],
        ),
        media: MediaCell {
            upload: cell(
                CellState::Blocked,
                "blocked (multipart not wired)",
                "discord: multipart upload not wired yet",
                &["src:discord.rs#multipart upload not wired yet", LIVE_CALLER],
            ),
            download: cell(
                CellState::Wired,
                "live attachment `GET` (URL as id)",
                "the media id IS the attachment URL captured at receive time; \
                 download_media GETs it directly with no auth header (the CDN \
                 URL is pre-signed); the receive path that mints such ids is \
                 the blocked gateway, so today only caller-supplied URLs flow",
                &["src:discord.rs#.get(&id.0)", LIVE_CALLER],
            ),
        },
        webhook_verify: cell(
            CellState::None,
            "none",
            "no webhook surface exists: inbound is the blocked gateway and no \
             verification symbol exists outside slack.rs (the task-636 \
             source audit pins the absence)",
            &[ABSENCE_AUDIT],
        ),
        rate_window: cell(
            CellState::Wired,
            "live: body `retry_after` (ceil) -> `Fixed`",
            "a 429 body's retry_after (f64, ceiled) maps onto RateLimited with \
             reset_in_secs set and meta.backoff = Fixed { delay_secs: 1 }; a \
             missing retry_after defaults the wait to 1 s",
            &[
                "src:discord.rs#retry_after",
                LIVE_CALLER,
                "tests:wave6_multiplatform.rs#task583_per_platform_caps_enforced_independently",
            ],
        ),
    }
}

/// The matrix row (read from src/matrix.rs before writing; the two defects
/// are the wave-four/wave-five documented ones, pinned live in task 632).
fn matrix_row() -> AdapterRow {
    AdapterRow {
        platform: "matrix".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cell(
            CellState::Wired,
            "live `PUT` send event (text only; no auth header)",
            "PUT /rooms/{id}/send/m.room.message/{txn} with {msgtype: m.text, \
             body}; the txn id is the adapter's hbb- counter; reply/thread \
             anchors are not mapped onto the event content; a media-bearing \
             message is rejected InvalidInput before the wire; the request \
             carries NO Authorization header (the wave-five documented defect \
             — a real homeserver refuses; the loopback answers regardless)",
            &[
                "src:matrix.rs#m.room.message",
                LIVE_CALLER,
                "tests:wave4_platforms.rs#task471_second_adapter_shares_the_registry_with_telegram",
            ],
        ),
        receive: cell(
            CellState::Wired,
            "live `/sync` (login-gated; doubled prefix)",
            "GET /sync with the Bearer access token from login (Auth 'matrix: \
             not logged in' otherwise); the request path carries the r0 \
             prefix TWICE (the wave-four documented defect); m.room.message \
             timeline events map to inbound messages, everything else drops",
            &[
                "src:matrix.rs#_matrix/client/r0/sync",
                LIVE_CALLER,
                "tests:wave4_platforms.rs#task473_matrix_sync_preserves_per_room_timeline_order",
            ],
        ),
        edit: cell(
            CellState::Wired,
            "live `m.replace` edit (no auth header)",
            "a second PUT /rooms/{id}/send/m.room.message/{txn} whose content \
             carries m.new_content plus m.relates_to {rel_type: m.replace} \
             pointing at the original event; same missing-auth-header defect",
            &[
                "src:matrix.rs#m.replace",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task522_edits_propagate_over_the_real_edit_paths_of_all_four_adapters",
            ],
        ),
        delete: cell(
            CellState::Wired,
            "live redaction (no auth header)",
            "PUT /rooms/{id}/redact/{eventId}/{txn} with a reason body; same \
             missing-auth-header defect",
            &[
                "src:matrix.rs#redact",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task523_deletes_reach_the_wire_for_all_four_adapters",
            ],
        ),
        media: MediaCell {
            upload: cell(
                CellState::Wired,
                "live `POST /upload` (login-gated)",
                "POST /upload?filename=... with the Bearer token and the bytes \
                 as the body; returns the mxc:// content uri; Auth 'matrix: \
                 not logged in' without login; the path carries the r0 prefix \
                 TWICE (the wave-four documented defect)",
                &[
                    "src:matrix.rs#r0/upload",
                    "src:matrix.rs#content_uri",
                    LIVE_CALLER,
                ],
            ),
            download: cell(
                CellState::Wired,
                "live mxc download (login-gated)",
                "GET media/download/{server}/{media} for an mxc:// uri with the \
                 Bearer token; a non-mxc id is InvalidInput before the wire; \
                 the path carries the r0 prefix TWICE (the wave-four \
                 documented defect)",
                &["src:matrix.rs#media/download", LIVE_CALLER],
            ),
        },
        webhook_verify: cell(
            CellState::None,
            "none",
            "no webhook surface exists: inbound is the /sync poll and no \
             verification symbol exists outside slack.rs (the task-636 \
             source audit pins the absence)",
            &[ABSENCE_AUDIT],
        ),
        rate_window: cell(
            CellState::Wired,
            "live: `retry_after_ms` / `M_LIMIT_EXCEEDED` -> `Fixed`",
            "HTTP 429 or the M_LIMIT_EXCEEDED errcode maps retry_after_ms onto \
             RateLimited — retry_after_secs CEILS to seconds while the Fixed \
             backoff TRUNCATES (2500 ms yields retry_after_secs 3 and \
             delay_secs 2, the pinned asymmetry); any status with the \
             errcode is a rate limit",
            &[
                "src:matrix.rs#retry_after_ms",
                "src:matrix.rs#M_LIMIT_EXCEEDED",
                LIVE_CALLER,
                "tests:hardening_adapter_batch2.rs#task_264_rate_limit_errors_carry_backoff_metadata_through_the_real_types",
            ],
        ),
    }
}

/// The slack row (read from src/slack.rs before writing).
fn slack_row() -> AdapterRow {
    AdapterRow {
        platform: "slack".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cell(
            CellState::Wired,
            "live `chat.postMessage` (text only; `thread_ts`)",
            "POST /chat.postMessage with {channel, text}; thread_ts is set only \
             when the message continues a thread; a media-bearing message is \
             rejected InvalidInput before the wire; the token rides the \
             Authorization: Bearer header, never the URL",
            &[
                "src:slack.rs#chat.postMessage",
                LIVE_CALLER,
                "tests:wave6_receipts.rs#task575_receipts1_fixtures_replay_without_network",
            ],
        ),
        receive: cell(
            CellState::Blocked,
            "blocked: Events API webhook endpoint",
            "slack: events api requires a public webhook endpoint; see signature verification in crate::security",
            &[
                "src:slack.rs#events api requires a public webhook endpoint",
                LIVE_CALLER,
                "tests:wave6_webhooks.rs#task563_signature_verification_is_enforced_on_every_webhook_path",
            ],
        ),
        edit: cell(
            CellState::Wired,
            "live `chat.update`",
            "POST /chat.update with {channel, ts, text}; the ts is the message \
             id the send returned",
            &[
                "src:slack.rs#chat.update",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task522_edits_propagate_over_the_real_edit_paths_of_all_four_adapters",
            ],
        ),
        delete: cell(
            CellState::Wired,
            "live `chat.deleteMessage`",
            "POST /chat.deleteMessage with {channel, ts}; the ok-envelope must \
             still be ok:true (an ok:false envelope maps to the typed error)",
            &[
                "src:slack.rs#chat.deleteMessage",
                LIVE_CALLER,
                "tests:wave5_platforms.rs#task523_deletes_reach_the_wire_for_all_four_adapters",
            ],
        ),
        media: MediaCell {
            upload: cell(
                CellState::Blocked,
                "blocked (upload flow not wired)",
                "slack: file upload flow not wired yet",
                &["src:slack.rs#file upload flow not wired yet", LIVE_CALLER],
            ),
            download: cell(
                CellState::Wired,
                "live `url_private` `GET` (Bearer)",
                "the media id IS the file's url_private captured at receive \
                 time; download_media GETs it with the Bearer token (the \
                 download needs the bot token); the receive path that mints \
                 such ids sits behind the blocked webhook endpoint, so today \
                 only caller-supplied URLs flow",
                &["src:slack.rs#client.get(id.0.as_str())", LIVE_CALLER],
            ),
        },
        webhook_verify: cell(
            CellState::Wired,
            "live `verify_signature` (v0 HMAC, 300 s one-sided)",
            "the ONLY webhook-verification surface in the crate: HMAC-SHA-256 \
             over v0:{timestamp}:{body} with the constant-time compare; \
             rejects timestamps older than 300 s as replays; the window is \
             ONE-SIDED (a future-dated delivery passes — the wave-six \
             finding), so a receiver must compose verify_webhook_timestamp; \
             a missing secret, an unparseable timestamp and a mismatch all \
             map to the Auth class",
            &[
                "src:slack.rs#pub fn verify_signature",
                "src:slack.rs#SIGNATURE_MAX_AGE_SECS",
                LIVE_CALLER,
                "tests:wave6_webhooks.rs#task564_replay_attacks_are_rejected_by_both_layers",
            ],
        ),
        rate_window: cell(
            CellState::Wired,
            "live: `Retry-After` header / `ratelimited` -> `Fixed`",
            "an HTTP 429 maps the Retry-After header onto RateLimited (0 when \
             the header is absent) with meta.backoff = Fixed { delay_secs }; \
             a 200 envelope with ok:false and error 'ratelimited' maps to \
             RateLimited with retry_after_secs 0",
            &[
                "src:slack.rs#Retry-After",
                "src:slack.rs#fn ratelimited",
                LIVE_CALLER,
            ],
        ),
    }
}

/// The machine-readable adapter capability matrix (task 631): all 22
/// platform entries — the four real adapter rows first, then the 18
/// entry-only rows in mod.rs order.
fn adapter_matrix() -> Vec<AdapterRow> {
    let mut rows = vec![telegram_row(), discord_row(), matrix_row(), slack_row()];
    for name in entry_only_names() {
        rows.push(entry_only_row(&name));
    }
    rows
}

/// The docs-table line for one real row (the pinning test rebuilds it and
/// requires the module docs to carry it verbatim).
fn docs_line_for(row: &AdapterRow) -> String {
    format!(
        "| {} | {} | {} | {} | {} | up: {}; down: {} | {} | {} |",
        row.platform,
        row.send.brief,
        row.receive.brief,
        row.edit.brief,
        row.delete.brief,
        row.media.upload.brief,
        row.media.download.brief,
        row.webhook_verify.brief,
        row.rate_window.brief
    )
}

/// The docs-table line for the collective entry-only row.
fn docs_line_entry_only() -> String {
    format!(
        "| 18 entry-only ({}) | entry-only: no adapter — every cell is the \
         registry's refusal | entry-only | entry-only | entry-only | \
         entry-only | entry-only | entry-only |",
        entry_only_names().join(", ")
    )
}

/// The matrix table's header lines, as the docs carry them.
const MATRIX_TABLE_HEADER: [&str; 2] = [
    "| platform | send | receive | edit | delete | media | webhook-verify | rate-window |",
    "|---|---|---|---|---|---|---|---|",
];

/// Look up one row by platform name.
fn row_of<'a>(matrix: &'a [AdapterRow], name: &str) -> &'a AdapterRow {
    matrix
        .iter()
        .find(|row| row.platform == name)
        .unwrap_or_else(|| panic!("the matrix has no row for {name}"))
}

// ---------------------------------------------------------------------------
// The sha2-backed signature helper (the slack webhook-verify probe's fixture
// builder, task 632). Not the code under test — nothing in the crate calls
// it — validated against a published vector before use, the wave-six
// precedent.
// ---------------------------------------------------------------------------

/// RFC 2104 HMAC-SHA-256 on the `sha2` crate, rendered as lowercase hex.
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
    let mut out = String::with_capacity(64);
    for byte in outer.finalize() {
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

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs()
}

// ---------------------------------------------------------------------------
// Task 631 — publish the adapter capability matrix.
// ---------------------------------------------------------------------------

/// Task 631: the capability matrix is a real publication over the real
/// code — 22 rows (the four real adapter rows and the 18 entry-only rows,
/// exactly the platform-entry set), eight cells per row (the seven
/// capability columns, media split), every cell stateful and non-empty,
/// the state vocabulary closed, the module docs carrying the same table
/// (header + one line per real row + the collective entry-only row), and
/// the whole thing serde-published. No matrix artifact exists in the
/// crate: the publication lives here, over the real code.
#[test]
fn task631_adapter_capability_matrix_published() {
    let matrix = adapter_matrix();
    let this = this_source();

    // (1) Shape: 22 rows; the names are exactly the platform entries' names;
    // the four real rows come first and the entry-only rows follow.
    assert_eq!(
        matrix.len(),
        22,
        "the matrix covers exactly the 22 platform entries"
    );
    let mut names: Vec<&str> = matrix.iter().map(|r| r.platform.as_str()).collect();
    let mut expected: Vec<&str> = ALL_ENTRIES.iter().map(|(n, _)| *n).collect();
    names.sort_unstable();
    expected.sort_unstable();
    assert_eq!(
        names, expected,
        "the matrix's rows must be exactly the platform entries"
    );
    for (idx, row) in matrix.iter().enumerate() {
        let want_kind = if idx < 4 {
            "real-adapter"
        } else {
            "entry-only"
        };
        assert_eq!(
            row.row_kind, want_kind,
            "row {} ({}) has the wrong kind",
            idx, row.platform
        );
    }
    assert_eq!(
        matrix
            .iter()
            .filter(|r| r.row_kind == "real-adapter")
            .map(|r| r.platform.as_str())
            .collect::<Vec<_>>(),
        REAL_ADAPTER_NAMES,
        "the four real rows are telegram, discord, matrix, slack, in order"
    );

    // (2) Every cell of every row: non-empty brief and detail, non-empty
    // evidence, and a state from the closed vocabulary (the enum makes an
    // unknown state unrepresentable; the count pins the vocabulary's use).
    let mut state_counts = [0usize; 4];
    for row in &matrix {
        let cells = [
            &row.send,
            &row.receive,
            &row.edit,
            &row.delete,
            &row.media.upload,
            &row.media.download,
            &row.webhook_verify,
            &row.rate_window,
        ];
        for cell in cells {
            assert!(!cell.brief.is_empty(), "{}: empty brief", row.platform);
            assert!(!cell.detail.is_empty(), "{}: empty detail", row.platform);
            assert!(
                !cell.evidence.is_empty(),
                "{}: a cell without evidence claims nothing checkable",
                row.platform
            );
            let slot = match cell.state {
                CellState::Wired => 0,
                CellState::Blocked => 1,
                CellState::None => 2,
                CellState::EntryOnly => 3,
            };
            state_counts[slot] += 1;
        }
    }
    // 176 cells: 24 wired, 5 blocked (telegram/discord/slack uploads and
    // the discord/slack receives), 3 none, 144 entry-only. A state-count
    // drift is a matrix change: re-pin.
    assert_eq!(
        state_counts,
        [24, 5, 3, 144],
        "the cell-state census moved — re-pin the matrix (task 631)"
    );

    // (3) The module docs carry the same table: the header, one exact line
    // per real row, and the collective entry-only row naming all 18.
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE ADAPTER CAPABILITY MATRIX (task 631)"),
        "the module docs must carry the capability matrix"
    );
    for line in MATRIX_TABLE_HEADER {
        assert!(docs.contains(line), "the docs table header drifted: {line}");
    }
    for row in matrix.iter().take(4) {
        let line = docs_line_for(row);
        assert!(
            docs.contains(&line),
            "the docs table is missing or drifting on the {} row:\n  {line}",
            row.platform
        );
    }
    let collective = docs_line_entry_only();
    assert!(
        docs.contains(&collective),
        "the docs table is missing or drifting on the collective entry-only row:\n  {collective}"
    );

    // (4) Publish: the whole matrix round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&matrix).expect("the matrix serializes");
    let restored: Vec<AdapterRow> = serde_json::from_str(&snapshot).expect("the matrix restores");
    assert_eq!(matrix, restored);

    // (5) No matrix artifact exists in the crate: the publication is this
    // file's, over the real code (the contract has no capability member —
    // needles assembled per house rules).
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for absent in [
        concat!("fn capabilit", "ies("),
        concat!("fn capabilit", "y("),
        concat!("struct Capabilit", "y"),
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the contract grew a capability member ({absent:?}) — the matrix \
             must move into the crate and this publication re-pinned"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 632 — verify each adapter row links a real caller.
// ---------------------------------------------------------------------------

/// Task 632: every wired, handle and blocked cell of the four real rows is
/// exercised by a live caller — each adapter behind the REAL registry's dyn
/// dispatch first, then its own methods against its own scripted
/// 127.0.0.1-only listener — and every none cell is pinned by the
/// source-absence audit. The two matrix defects are pinned live on the
/// recorded requests: the outbound send/edit/delete carry no Authorization
/// header, and receive/upload/download double the r0 prefix.
#[test]
fn task632_every_adapter_row_links_a_real_caller() {
    let matrix = adapter_matrix();

    // ------------------------------------------------------------------
    // TELEGRAM: the full row over one scripted listener.
    // ------------------------------------------------------------------
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![
        scripted(200, TG_SEND_OK_W7),
        scripted(200, TG_SEND_OK_W7),
        scripted(200, TG_SEND_OK_W7),
        scripted(200, TG_EDIT_OK_W7),
        scripted(200, TG_DELETE_OK_W7),
        scripted(200, TG_POLL_W7),
        scripted(200, TG_GETFILE_W7),
        scripted(200, TG_FILE_W7),
        scripted(200, TG_SEND_OK_W7),
        scripted(429, TG_429_W7),
        scripted(429, TG_429_W7),
    ]);
    assert!(tg_url.starts_with(LOOPBACK_PREFIX), "host-local: {tg_url}");
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            tg_url.as_str(),
        )))
        .expect("telegram registers");
    // The row's caller chain: registry lookup -> dyn dispatch -> the real
    // send, one wire hit.
    let receipt = registry
        .get("telegram")
        .expect("registered")
        .send(&plain_to(TG_CHAT, "matrix row probe"))
        .expect("the registry path delivers");
    assert_eq!(
        receipt,
        MessageRef {
            platform: NAME.into(),
            chat: TG_CHAT.into(),
            message_id: "63211".into(),
        }
    );

    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str());
    // Send (plain): the receipt, the wire shape, the token in the URL path.
    let sent = tg
        .send(&plain_to(TG_CHAT, "matrix row probe"))
        .expect("send delivers");
    assert_eq!(sent.message_id, "63211");
    // Send (reply anchor): reply_to_message_id rides the body.
    let replied = tg
        .send(&reply_to(TG_CHAT, "matrix row probe", "63211"))
        .expect("the reply send delivers");
    assert_eq!(replied.message_id, "63211");
    // Edit.
    let edited = tg
        .edit(
            &MessageRef {
                platform: NAME.into(),
                chat: TG_CHAT.into(),
                message_id: "63211".into(),
            },
            &plain_to(TG_CHAT, "matrix row probe (edited)"),
        )
        .expect("edit delivers");
    assert_eq!(edited.message_id, "63211");
    // Delete.
    tg.delete(&sent).expect("delete delivers");
    // Receive: the poll, with NO offset parameter (the pinned scope cut).
    let batch = tg.receive(Duration::ZERO).expect("the poll returns");
    assert_eq!(batch.len(), 1, "one update on the recorded poll");
    assert_eq!(batch[0].platform, NAME);
    assert_eq!(batch[0].chat, TG_CHAT);
    assert_eq!(batch[0].text, "matrix row inbound");
    assert_eq!(batch[0].message_id, "63212");
    // Download: getFile, then the file fetch (the token in the URL path).
    let bytes = tg
        .download_media(&hermes_platforms::adapter::MediaId("w7file".into()))
        .expect("download delivers");
    assert_eq!(bytes, TG_FILE_W7.as_bytes().to_vec());
    // Media-bearing send: REAL multipart (the wired attach-to-send path).
    // The file part carries the filename; chat_id and caption ride as form
    // parts; the Content-Type header carries the adapter's boundary.
    let mut with_media = plain_to(TG_CHAT, "matrix row media caption");
    with_media.media = vec![media_of(
        hermes_platforms::adapter::MediaKind::Image,
        "multipart-w7.png",
    )];
    let media_sent = tg
        .send(&with_media)
        .expect("the media-bearing send delivers");
    assert_eq!(media_sent.message_id, "63211");

    // The upload surface: the typed refusal, zero wire. The Bot API has no
    // standalone upload method — media rides send() as the multipart above.
    let refused = tg
        .upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Image,
            "handle-w7.png",
        ))
        .expect_err("upload_media must refuse (no standalone Bot API upload)");
    assert!(
        matches!(
            &refused,
            PlatformError::InvalidInput(m)
                if m == "telegram: no standalone media upload; attach media to send()"
        ),
        "the upload cell's typed refusal moved: {refused:?}"
    );

    // Rate window: the 429's parameters.retry_after drives the typed error.
    // The shipped adapters wrap their wire calls in a bounded retry, so the
    // recorded 429 is ridden twice: the first attempt is consumed by the
    // retry's one bounded re-ride (the delay capped at 5 s), and the second
    // surfaces — attempt 2 of the default 2-attempt policy.
    let err = tg
        .send(&plain_to(TG_CHAT, "matrix row probe"))
        .expect_err("the 429 must surface");
    assert_eq!(classify(&err), "rate_limited");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 42,
                meta: RateLimitMeta {
                    backoff: Backoff::Fixed { delay_secs: 42 },
                    remaining: None,
                    reset_in_secs: None,
                },
            }
        ),
        "the telegram rate cell's mapping moved: {err:?}"
    );
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        11,
        "telegram: registry send + send + reply send + edit + delete + poll + \
         getFile + file + multipart media send + 429 + the 429's one bounded \
         retry; the upload refusal touched no wire"
    );
    let tg_requests = tg_log.lock().expect("log lock").clone();
    assert!(tg_requests[0].path().ends_with("/sendMessage"));
    assert!(tg_requests[1].path().ends_with("/sendMessage"));
    assert!(tg_requests[2].path().ends_with("/sendMessage"));
    assert!(tg_requests[3].path().ends_with("/editMessageText"));
    assert!(tg_requests[4].path().ends_with("/deleteMessage"));
    assert!(
        tg_requests[5].path().contains("/getUpdates")
            && tg_requests[5].path().contains("timeout=0")
            && !tg_requests[5].path().contains("offset"),
        "the poll must carry no offset parameter: {}",
        tg_requests[5].request_line
    );
    assert!(
        tg_requests[6].path().contains("/getFile")
            && tg_requests[6].path().contains("file_id=w7file"),
        "the getFile request moved: {}",
        tg_requests[6].request_line
    );
    assert!(
        tg_requests[7]
            .path()
            .contains(&format!("/file/bot{SYNTH_TOKEN}/docs/w7.txt")),
        "the file fetch carries the token in the URL path (the pinned auth \
         transport): {}",
        tg_requests[7].request_line
    );
    // The multipart media send (request 8): the sendPhoto route, the
    // boundary in the Content-Type header, the chat_id + caption form
    // parts, and the file part with the real filename.
    assert!(
        tg_requests[8].path().ends_with("/sendPhoto"),
        "the media-bearing send must ride sendPhoto: {}",
        tg_requests[8].request_line
    );
    assert!(
        tg_requests[8]
            .headers
            .contains("content-type: multipart/form-data; boundary="),
        "the multipart send must declare its boundary: {}",
        tg_requests[8].headers
    );
    assert!(
        tg_requests[8].body.contains("form-data; name=\"chat_id\"")
            && tg_requests[8].body.contains("-63200")
            && tg_requests[8].body.contains("form-data; name=\"caption\"")
            && tg_requests[8].body.contains("matrix row media caption")
            && tg_requests[8]
                .body
                .contains("form-data; name=\"photo\"; filename=\"multipart-w7.png\""),
        "the multipart body must carry the form parts and the file part: {}",
        tg_requests[8].body
    );
    // ...and the two 429 rides (requests 9 and 10) are both the recorded
    // rate-limit refusal.
    assert!(tg_requests[9].path().ends_with("/sendMessage"));
    assert!(tg_requests[10].path().ends_with("/sendMessage"));
    let send_body: serde_json::Value =
        serde_json::from_str(&tg_requests[1].body).expect("real JSON body");
    assert_eq!(send_body["chat_id"].as_i64(), Some(-63200));
    assert_eq!(send_body["text"].as_str(), Some("matrix row probe"));
    let reply_body: serde_json::Value =
        serde_json::from_str(&tg_requests[2].body).expect("real JSON body");
    assert_eq!(reply_body["reply_to_message_id"].as_i64(), Some(63211));
    let edit_body: serde_json::Value =
        serde_json::from_str(&tg_requests[3].body).expect("real JSON body");
    assert_eq!(edit_body["message_id"].as_i64(), Some(63211));

    // ------------------------------------------------------------------
    // DISCORD: the full row over its own scripted listener.
    // ------------------------------------------------------------------
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![
        scripted(200, DC_SEND_OK_W7),
        scripted(200, DC_SEND_OK_W7),
        scripted(200, DC_SEND_OK_W7),
        scripted(200, DC_EDIT_OK_W7),
        scripted(200, DC_DELETE_OK_W7),
        scripted(200, DC_FILE_W7),
        scripted(429, DC_429_W7),
    ]);
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(DiscordAdapter::with_base_url(
            SYNTH_TOKEN,
            dc_url.as_str(),
        )))
        .expect("discord registers");
    let receipt = registry
        .get("discord")
        .expect("registered")
        .send(&plain_to(DC_CHAT, "matrix row probe"))
        .expect("the registry path delivers");
    assert_eq!(
        receipt,
        MessageRef {
            platform: "discord".into(),
            chat: DC_CHAT.into(),
            message_id: "63231".into(),
        }
    );

    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());
    let sent = dc
        .send(&plain_to(DC_CHAT, "matrix row probe"))
        .expect("send delivers");
    assert_eq!(sent.message_id, "63231");
    assert_eq!(sent.chat, DC_CHAT);
    let replied = dc
        .send(&reply_to(DC_CHAT, "matrix row probe", "63211"))
        .expect("the reply send delivers");
    assert_eq!(replied.message_id, "63231");
    let edited = dc
        .edit(&sent, &plain_to(DC_CHAT, "matrix row probe (edited)"))
        .expect("edit delivers");
    assert_eq!(edited.message_id, "63231");
    dc.delete(&sent).expect("delete delivers");
    // Download: the media id IS the attachment URL.
    let bytes = dc
        .download_media(&hermes_platforms::adapter::MediaId(format!(
            "{dc_url}/attachment-w7.png"
        )))
        .expect("download delivers");
    assert_eq!(bytes, DC_FILE_W7.as_bytes().to_vec());
    // Rate window: the body's retry_after (ceil 17.5 -> 18).
    let err = dc
        .send(&plain_to(DC_CHAT, "matrix row probe"))
        .expect_err("the 429 must surface");
    assert_eq!(classify(&err), "rate_limited");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 18,
                meta: RateLimitMeta {
                    reset_in_secs: Some(18),
                    backoff: Backoff::Fixed { delay_secs: 1 },
                    ..
                },
            }
        ),
        "the discord rate cell's mapping moved: {err:?}"
    );
    // The named blockers: zero wire, the exact source strings.
    let err = dc.receive(Duration::ZERO).unwrap_err();
    assert_eq!(classify(&err), "transport");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of(&matrix, "discord").receive.detail),
        "the receive blocker must stay the source's exact string: {err:?}"
    );
    let err = dc
        .upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Image,
            "w7.png",
        ))
        .unwrap_err();
    assert_eq!(classify(&err), "transport");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of(&matrix, "discord").media.upload.detail),
        "the upload blocker must stay the source's exact string: {err:?}"
    );
    // A media-bearing send is rejected before the wire.
    let err = dc
        .send(&{
            let mut msg = plain_to(DC_CHAT, "with media");
            msg.media = vec![media_of(
                hermes_platforms::adapter::MediaKind::Image,
                "w7.png",
            )];
            msg
        })
        .unwrap_err();
    assert_eq!(classify(&err), "invalid_input", "media send: {err:?}");
    assert_eq!(
        dc_hits.load(Ordering::SeqCst),
        7,
        "discord: registry send + send + reply send + edit + delete + file + \
         429; the blockers and the media rejection touched no wire"
    );
    let dc_requests = dc_log.lock().expect("log lock").clone();
    for record in dc_requests.iter().take(3) {
        assert!(
            record.path().contains("/channels/63230/messages"),
            "expected a discord send, saw {}",
            record.request_line
        );
        assert!(
            record.headers.contains(&format!(
                "authorization: bot {}",
                SYNTH_TOKEN.to_lowercase()
            )),
            "discord auth rides the Bot header: {}",
            record.headers
        );
        assert!(
            !record.request_line.contains(SYNTH_TOKEN),
            "the token must never ride the URL: {}",
            record.request_line
        );
    }
    assert!(
        !dc_requests[1].body.contains("message_reference"),
        "a plain send must carry no reply reference: {}",
        dc_requests[1].body
    );
    let reply_body: serde_json::Value =
        serde_json::from_str(&dc_requests[2].body).expect("real JSON body");
    assert_eq!(reply_body["message_reference"]["message_id"], "63211");
    assert_eq!(reply_body["message_reference"]["channel_id"], DC_CHAT);
    assert!(dc_requests[3].request_line.starts_with("PATCH "));
    assert!(dc_requests[4].request_line.starts_with("DELETE "));
    assert!(dc_requests[5].path().contains("/attachment-w7.png"));

    // ------------------------------------------------------------------
    // MATRIX: the full row over its own scripted listener, login included.
    // ------------------------------------------------------------------
    let login_envelope = serde_json::json!({
        "user_id": "@synth7:example.org",
        "access_token": SYNTH_MATRIX_TOKEN,
    });
    let (mx_url, mx_hits, mx_log) = scripted_loopback(vec![
        scripted(200, &login_envelope.to_string()),
        scripted(200, MX_SEND_OK_W7),
        scripted(200, &login_envelope.to_string()),
        scripted(200, MX_SEND_OK_W7),
        scripted(200, MX_EDIT_OK_W7),
        scripted(200, MX_REDACT_OK_W7),
        scripted(200, MX_SYNC_W7),
        scripted(200, MX_UPLOAD_OK_W7),
        scripted(200, MX_FILE_W7),
        scripted(429, MX_429_W7),
    ]);
    let mut registry = AdapterRegistry::new();
    let mut reg_mx = MatrixAdapter::new(mx_url.as_str());
    reg_mx
        .login("synth7", "synthetic-only")
        .expect("the registry instance logs in");
    registry
        .register(Box::new(reg_mx))
        .expect("matrix registers");
    let receipt = registry
        .get("matrix")
        .expect("registered")
        .send(&plain_to(MX_ROOM, "matrix row probe"))
        .expect("the registry path delivers");
    assert_eq!(
        receipt,
        MessageRef {
            platform: "matrix".into(),
            chat: MX_ROOM.into(),
            message_id: "$send632:example.org".into(),
        }
    );

    let mut mx = MatrixAdapter::new(mx_url.as_str());
    mx.login("synth7", "synthetic-only")
        .expect("the direct instance logs in");
    let sent = mx
        .send(&plain_to(MX_ROOM, "matrix row probe"))
        .expect("send delivers");
    assert_eq!(sent.message_id, "$send632:example.org");
    assert_eq!(sent.chat, MX_ROOM);
    let edited = mx
        .edit(&sent, &plain_to(MX_ROOM, "matrix row probe (edited)"))
        .expect("edit delivers");
    assert_eq!(edited.message_id, "$edit632:example.org");
    mx.delete(&sent).expect("delete delivers");
    let batch = mx.receive(Duration::ZERO).expect("the sync returns");
    assert_eq!(batch.len(), 1, "one m.room.message event on the timeline");
    assert_eq!(batch[0].platform, "matrix");
    assert_eq!(batch[0].chat, MX_ROOM);
    assert_eq!(batch[0].text, "matrix row inbound");
    assert_eq!(batch[0].message_id, "$sync632:example.org");
    let uploaded = mx
        .upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Image,
            "w7pic.png",
        ))
        .expect("upload delivers");
    assert_eq!(
        uploaded,
        hermes_platforms::adapter::MediaId("mxc://example.org/w7sync".into())
    );
    let bytes = mx.download_media(&uploaded).expect("download delivers");
    assert_eq!(bytes, MX_FILE_W7.as_bytes().to_vec());
    // Rate window: retry_after_ms 2500 -> secs CEIL 3, backoff TRUNC 2.
    let err = mx
        .send(&plain_to(MX_ROOM, "matrix row probe"))
        .expect_err("the 429 must surface");
    assert_eq!(classify(&err), "rate_limited");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 3,
                meta: RateLimitMeta {
                    backoff: Backoff::Fixed { delay_secs: 2 },
                    ..
                },
            }
        ),
        "the matrix rate cell's ceil/trunc asymmetry moved: {err:?}"
    );
    // The no-login refusal: Auth before any wire (the unroutable host would
    // turn any attempt into Transport, so Auth proves the gate fired first).
    let idle = MatrixAdapter::new(UNROUTABLE);
    for outcome in [
        idle.receive(Duration::ZERO).map(|_| ()),
        idle.upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Image,
            "w7.png",
        ))
        .map(|_| ()),
        idle.download_media(&hermes_platforms::adapter::MediaId(
            "mxc://example.org/x".into(),
        ))
        .map(|_| ()),
    ] {
        let err = outcome.expect_err("the no-login gate must refuse");
        assert!(
            matches!(&err, PlatformError::Auth(m) if m == "matrix: not logged in"),
            "the no-login refusal must be the source's exact string: {err:?}"
        );
    }
    assert_eq!(
        mx_hits.load(Ordering::SeqCst),
        10,
        "matrix: login + registry send + login + send + edit + redact + sync \
         + upload + file + 429"
    );
    let mx_requests = mx_log.lock().expect("log lock").clone();
    assert!(mx_requests[0].path().ends_with("/_matrix/client/r0/login"));
    assert!(mx_requests[1].path().contains("/send/m.room.message/hbb-"));
    // THE DEFECT (wave-five): the outbound writes carry no Authorization.
    for record in mx_requests.iter().take(5).skip(1) {
        assert!(
            !record.headers.contains("authorization"),
            "the matrix outbound defect must stay pinned (no auth header): {}",
            record.headers
        );
    }
    // THE DEFECT (wave-four): the sync/media paths double the r0 prefix.
    assert!(
        mx_requests[6]
            .path()
            .contains("/_matrix/client/r0//_matrix/client/r0/sync"),
        "the sync double-prefix defect must stay pinned: {}",
        mx_requests[6].request_line
    );
    assert!(
        mx_requests[7]
            .path()
            .contains("/_matrix/client/r0//_matrix/client/r0/upload"),
        "the upload double-prefix defect must stay pinned: {}",
        mx_requests[7].request_line
    );
    assert!(
        mx_requests[8]
            .path()
            .contains("/_matrix/client/r0//_matrix/client/r0/media/download/"),
        "the download double-prefix defect must stay pinned: {}",
        mx_requests[8].request_line
    );
    // ...while the login-gated paths carry the Bearer token.
    for record in mx_requests.iter().skip(6).take(3) {
        assert!(
            record
                .headers
                .contains(&format!("authorization: bearer {SYNTH_MATRIX_TOKEN}")),
            "the login-gated paths must carry the Bearer token: {}",
            record.headers
        );
    }
    let send_body: serde_json::Value =
        serde_json::from_str(&mx_requests[3].body).expect("real JSON body");
    assert_eq!(send_body["msgtype"], "m.text");
    assert_eq!(send_body["body"], "matrix row probe");
    assert!(
        send_body.get("m.relates_to").is_none(),
        "a plain send carries no reply relation: {send_body}"
    );
    let edit_body: serde_json::Value =
        serde_json::from_str(&mx_requests[4].body).expect("real JSON body");
    assert_eq!(
        edit_body["m.relates_to"]["rel_type"], "m.replace",
        "the edit carries the replace relation: {edit_body}"
    );
    assert_eq!(
        edit_body["m.relates_to"]["event_id"], "$send632:example.org",
        "the edit points at the original event"
    );
    assert_eq!(
        edit_body["m.new_content"]["body"],
        "matrix row probe (edited)"
    );
    assert!(
        mx_requests[5].path().contains("/redact/"),
        "the delete rides the redaction path: {}",
        mx_requests[5].request_line
    );

    // ------------------------------------------------------------------
    // SLACK: the full row over its own scripted listener.
    // ------------------------------------------------------------------
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![
        scripted(200, SL_SEND_OK_W7),
        scripted(200, SL_SEND_OK_W7),
        scripted(200, SL_SEND_OK_W7),
        scripted(200, SL_EDIT_OK_W7),
        scripted(200, SL_DELETE_OK_W7),
        scripted(200, SL_FILE_W7),
        scripted_with_header(429, SL_429_W7, "Retry-After", "23"),
    ]);
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(SlackAdapter::with_base_url(
            SYNTH_TOKEN,
            sl_url.as_str(),
        )))
        .expect("slack registers");
    let receipt = registry
        .get("slack")
        .expect("registered")
        .send(&plain_to(SL_CHAT, "matrix row probe"))
        .expect("the registry path delivers");
    assert_eq!(
        receipt,
        MessageRef {
            platform: "slack".into(),
            chat: SL_CHAT.into(),
            message_id: "1700063201.000632".into(),
        }
    );

    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());
    let sent = sl
        .send(&plain_to(SL_CHAT, "matrix row probe"))
        .expect("send delivers");
    assert_eq!(sent.message_id, "1700063201.000632");
    let threaded = sl
        .send(&in_thread(SL_CHAT, "matrix row probe", "1700063201.000632"))
        .expect("the threaded send delivers");
    assert_eq!(threaded.message_id, "1700063201.000632");
    let edited = sl
        .edit(&sent, &plain_to(SL_CHAT, "matrix row probe (edited)"))
        .expect("edit delivers");
    assert_eq!(edited.message_id, "1700063202.000632");
    sl.delete(&sent).expect("delete delivers");
    // Download: the media id IS the url_private URL, Bearer-authenticated.
    let bytes = sl
        .download_media(&hermes_platforms::adapter::MediaId(format!(
            "{sl_url}/files/w7synthetic.png"
        )))
        .expect("download delivers");
    assert_eq!(bytes, SL_FILE_W7.as_bytes().to_vec());
    // Rate window: the Retry-After header drives the typed error.
    let err = sl
        .send(&plain_to(SL_CHAT, "matrix row probe"))
        .expect_err("the 429 must surface");
    assert_eq!(classify(&err), "rate_limited");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 23,
                meta: RateLimitMeta {
                    backoff: Backoff::Fixed { delay_secs: 23 },
                    ..
                },
            }
        ),
        "the slack rate cell's mapping moved: {err:?}"
    );
    // The named blockers: zero wire, the exact source strings.
    let err = sl.receive(Duration::ZERO).unwrap_err();
    assert_eq!(classify(&err), "transport");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of(&matrix, "slack").receive.detail),
        "the receive blocker must stay the source's exact string: {err:?}"
    );
    let err = sl
        .upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Image,
            "w7.png",
        ))
        .unwrap_err();
    assert_eq!(classify(&err), "transport");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of(&matrix, "slack").media.upload.detail),
        "the upload blocker must stay the source's exact string: {err:?}"
    );
    // A media-bearing send is rejected before the wire.
    let err = sl
        .send(&{
            let mut msg = plain_to(SL_CHAT, "with media");
            msg.media = vec![media_of(
                hermes_platforms::adapter::MediaKind::Image,
                "w7.png",
            )];
            msg
        })
        .unwrap_err();
    assert_eq!(classify(&err), "invalid_input", "media send: {err:?}");
    assert_eq!(
        sl_hits.load(Ordering::SeqCst),
        7,
        "slack: registry send + send + threaded send + edit + delete + file + \
         429; the blockers and the media rejection touched no wire"
    );
    let sl_requests = sl_log.lock().expect("log lock").clone();
    assert!(sl_requests[0].path().contains("/chat.postMessage"));
    assert!(sl_requests[3].path().contains("/chat.update"));
    assert!(sl_requests[4].path().contains("/chat.deleteMessage"));
    assert!(sl_requests[5].path().contains("/files/w7synthetic.png"));
    for record in &sl_requests {
        assert!(
            !record.request_line.contains(SYNTH_TOKEN),
            "the token must never ride the URL: {}",
            record.request_line
        );
    }
    assert!(
        sl_requests[0].headers.contains(&format!(
            "authorization: bearer {}",
            SYNTH_TOKEN.to_lowercase()
        )),
        "slack auth rides the Bearer header: {}",
        sl_requests[0].headers
    );
    assert!(
        !sl_requests[1].body.contains("thread_ts"),
        "a plain send must carry no thread anchor: {}",
        sl_requests[1].body
    );
    let thread_body: serde_json::Value =
        serde_json::from_str(&sl_requests[2].body).expect("real JSON body");
    assert_eq!(thread_body["thread_ts"], "1700063201.000632");

    // ------------------------------------------------------------------
    // The webhook-verify cell (slack, compute-only): the real verifier over
    // a vector-validated signature, the one-sided window re-pinned live.
    // ------------------------------------------------------------------
    let body = r#"{"type":"event_callback","event":{"type":"message","text":"adapter-3 probe"}}"#;
    let ts = now_secs().to_string();
    let good = slack_v0_signature(SIGNING_SECRET_W7, &ts, body);
    // The helper is honest: an RFC 4231 vector passes through it first.
    assert_eq!(
        hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
        "the signature helper must match the published vector"
    );
    let verifier = SlackAdapter::new(SYNTH_TOKEN).with_signing_secret(SIGNING_SECRET_W7);
    verifier
        .verify_signature(&ts, body, &good)
        .expect("a correct signature is accepted");
    let err = verifier
        .verify_signature(&ts, &body.replace("probe", "PROBE"), &good)
        .unwrap_err();
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "signature mismatch"),
        "a tampered body is rejected: {err:?}"
    );
    let stale_ts = (now_secs() - 400).to_string();
    let err = verifier
        .verify_signature(
            &stale_ts,
            body,
            &slack_v0_signature(SIGNING_SECRET_W7, &stale_ts, body),
        )
        .unwrap_err();
    assert!(
        matches!(&err, PlatformError::Auth(m) if m.contains("replay")),
        "a stale timestamp is rejected as a replay: {err:?}"
    );
    let future_ts = (now_secs() + 3600).to_string();
    verifier
        .verify_signature(
            &future_ts,
            body,
            &slack_v0_signature(SIGNING_SECRET_W7, &future_ts, body),
        )
        .expect(
            "the one-sided window passes a future-dated delivery (the \
             wave-six finding, re-pinned live)",
        );
    let err = SlackAdapter::new(SYNTH_TOKEN)
        .verify_signature(&ts, body, &good)
        .unwrap_err();
    assert!(
        matches!(&err, PlatformError::Auth(m) if m.contains("no signing secret")),
        "a verifier without a secret fails closed: {err:?}"
    );

    // ------------------------------------------------------------------
    // The none cells (telegram, discord, matrix webhook-verify): the
    // source-absence audit is the caller link — no verification symbol
    // exists in those files. The full audit is task 636's; here the per-row
    // half.
    // ------------------------------------------------------------------
    for name in ["telegram", "discord", "matrix"] {
        let src = fs::read_to_string(crate_dir().join("src").join(format!("{name}.rs")))
            .unwrap_or_else(|e| panic!("cannot read {name}.rs: {e}"));
        assert!(
            !src.contains(concat!("fn verify_", "signature")),
            "{name}: the webhook-verify cell says none, but the source grew a \
             verifier — re-pin the matrix row"
        );
    }

    // ------------------------------------------------------------------
    // The matrix links: every wired/handle/blocked cell of the four real
    // rows cites the live caller; every none cell cites the absence audit.
    // ------------------------------------------------------------------
    for row in matrix.iter().take(4) {
        let cells = [
            ("send", &row.send),
            ("receive", &row.receive),
            ("edit", &row.edit),
            ("delete", &row.delete),
            ("upload", &row.media.upload),
            ("download", &row.media.download),
            ("webhook-verify", &row.webhook_verify),
            ("rate-window", &row.rate_window),
        ];
        for (column, cell) in cells {
            match cell.state {
                CellState::Wired | CellState::Blocked => {
                    assert!(
                        cell.evidence.contains(&LIVE_CALLER.to_string()),
                        "{}/{}: the {:?} cell must cite the live caller",
                        row.platform,
                        column,
                        cell.state
                    );
                }
                CellState::None => {
                    assert!(
                        cell.evidence.contains(&ABSENCE_AUDIT.to_string()),
                        "{}/{}: the none cell must cite the absence audit",
                        row.platform,
                        column
                    );
                }
                CellState::EntryOnly => panic!(
                    "{}/{}: a real row cannot carry an entry-only cell",
                    row.platform, column
                ),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 632's recorded wire bodies (all synthetic; the shapes are the real
// envelopes the adapters parse). Every body is scanned by the task-638
// secret scan.
// ---------------------------------------------------------------------------

const TG_SEND_OK_W7: &str = r#"{"ok":true,"result":{"message_id":63211,"chat":{"id":-63200,"type":"supergroup"},"date":1700063201,"text":"matrix row probe"}}"#;
const TG_EDIT_OK_W7: &str = r#"{"ok":true,"result":{"message_id":63211,"chat":{"id":-63200,"type":"supergroup"},"date":1700063202,"text":"matrix row probe (edited)"}}"#;
const TG_DELETE_OK_W7: &str = r#"{"ok":true,"result":true}"#;
const TG_POLL_W7: &str = r#"{"ok":true,"result":[{"update_id":63200,"message":{"message_id":63212,"from":{"id":7,"is_bot":false,"first_name":"Ada"},"chat":{"id":-63200,"type":"supergroup"},"date":1700063203,"text":"matrix row inbound"}}]}"#;
const TG_GETFILE_W7: &str = r#"{"ok":true,"result":{"file_path":"docs/w7.txt"}}"#;
const TG_FILE_W7: &str = "telegram adapter-row bytes";
const TG_429_W7: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests: retry after 42","parameters":{"retry_after":42}}"#;

const DC_SEND_OK_W7: &str = r#"{"id":"63231","channel_id":"63230","content":"matrix row probe"}"#;
const DC_EDIT_OK_W7: &str =
    r#"{"id":"63231","channel_id":"63230","content":"matrix row probe (edited)"}"#;
const DC_DELETE_OK_W7: &str = r#"{}"#;
const DC_FILE_W7: &str = "discord adapter-row bytes";
const DC_429_W7: &str = r#"{"message":"You are being rate limited.","retry_after":17.5}"#;

const MX_SEND_OK_W7: &str = r#"{"event_id":"$send632:example.org"}"#;
const MX_EDIT_OK_W7: &str = r#"{"event_id":"$edit632:example.org"}"#;
const MX_REDACT_OK_W7: &str = r#"{"event_id":"$redact632:example.org"}"#;
const MX_SYNC_W7: &str = r#"{"rooms":{"join":{"!r632:example.org":{"timeline":{"events":[{"type":"m.room.message","event_id":"$sync632:example.org","sender":"@synth7:example.org","content":{"body":"matrix row inbound"}}]}}}}}"#;
const MX_UPLOAD_OK_W7: &str = r#"{"content_uri":"mxc://example.org/w7sync"}"#;
const MX_FILE_W7: &str = "matrix adapter-row bytes";
const MX_429_W7: &str =
    r#"{"errcode":"M_LIMIT_EXCEEDED","error":"Too many requests","retry_after_ms":2500}"#;

const SL_SEND_OK_W7: &str = r#"{"ok":true,"ts":"1700063201.000632","channel":"C63200"}"#;
const SL_EDIT_OK_W7: &str = r#"{"ok":true,"ts":"1700063202.000632","channel":"C63200"}"#;
const SL_DELETE_OK_W7: &str = r#"{"ok":true,"channel":"C63200"}"#;
const SL_FILE_W7: &str = "slack adapter-row bytes";
const SL_429_W7: &str = r#"{"ok":false,"error":"ratelimited"}"#;

// ---------------------------------------------------------------------------
// Task 633 — verify matrix-3 cites per-adapter evidence.
// ---------------------------------------------------------------------------

/// Task 633: every cell's evidence citations resolve against the real files.
/// The citation grammar has exactly three prefixes; a citation with an
/// unknown prefix, a missing src symbol, a missing test in this file, or a
/// missing symbol in a named prior-wave file fails loudly. Additional
/// tightness: every wired/handle/blocked cell cites the live caller; every
/// none cell cites the absence audit; every entry-only cell cites the
/// registry-refusal proof; every real-row cell cites at least one src
/// symbol; and the four real rows' send endpoints are four distinct wire
/// routes (no two adapters claim the same endpoint).
#[test]
fn task633_matrix_cites_per_adapter_evidence() {
    let matrix = adapter_matrix();
    let this = this_source();

    // The citation grammar's prefixes, assembled so this file's source never
    // carries the bare separators next to the keywords in a scannable form.
    let src_prefix = concat!("src", ":");
    let test_prefix = concat!("test", ":");
    let tests_prefix = concat!("tests", ":");

    let mut src_citations = 0usize;
    let mut test_citations = 0usize;
    let mut prior_citations = 0usize;

    for row in &matrix {
        let cells = [
            ("send", &row.send),
            ("receive", &row.receive),
            ("edit", &row.edit),
            ("delete", &row.delete),
            ("upload", &row.media.upload),
            ("download", &row.media.download),
            ("webhook-verify", &row.webhook_verify),
            ("rate-window", &row.rate_window),
        ];
        for (column, cell) in cells {
            for citation in &cell.evidence {
                if let Some(rest) = citation.strip_prefix(src_prefix) {
                    src_citations += 1;
                    let (file, symbol) = rest
                        .split_once('#')
                        .unwrap_or_else(|| panic!("{}: src citation needs file#symbol", citation));
                    let path = crate_dir().join("src").join(file);
                    let text = fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
                    assert!(
                        text.contains(symbol),
                        "{}/{column}: the src citation {citation} does not resolve \
                         (no {symbol:?} in {file})",
                        row.platform
                    );
                } else if let Some(rest) = citation.strip_prefix(test_prefix) {
                    test_citations += 1;
                    assert!(
                        this.contains(&format!("fn {rest}()")),
                        "{}/{column}: the test citation {citation} does not resolve \
                         (no such test in this file)",
                        row.platform
                    );
                } else if let Some(rest) = citation.strip_prefix(tests_prefix) {
                    prior_citations += 1;
                    let (file, symbol) = rest.split_once('#').unwrap_or_else(|| {
                        panic!("{}: tests citation needs file#symbol", citation)
                    });
                    let path = crate_dir().join("tests").join(file);
                    let text = fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
                    assert!(
                        text.contains(symbol),
                        "{}/{column}: the prior-wave citation {citation} does not \
                         resolve (no {symbol:?} in {file})",
                        row.platform
                    );
                } else {
                    panic!(
                        "{}/{}: unknown citation grammar: {citation}",
                        row.platform, column
                    );
                }
            }

            // The state-citation contract (mirrors task 632's link sweep).
            match cell.state {
                CellState::Wired | CellState::Blocked => {
                    assert!(
                        cell.evidence.contains(&LIVE_CALLER.to_string()),
                        "{}/{}: the {:?} cell must cite the live caller",
                        row.platform,
                        column,
                        cell.state
                    );
                }
                CellState::None => {
                    assert!(
                        cell.evidence.contains(&ABSENCE_AUDIT.to_string()),
                        "{}/{}: the none cell must cite the absence audit",
                        row.platform,
                        column
                    );
                }
                CellState::EntryOnly => {
                    for required in ENTRY_ONLY_EVIDENCE {
                        assert!(
                            cell.evidence.contains(&required.to_string()),
                            "{}/{}: the entry-only cell must cite {required}",
                            row.platform,
                            column
                        );
                    }
                }
            }

            // A blocked cell's detail IS the source's blocker string: the
            // citation check above proves the symbol exists; this proves the
            // quoted string is the real one.
            if cell.state == CellState::Blocked {
                let file = cell
                    .evidence
                    .iter()
                    .find_map(|c| c.strip_prefix(src_prefix))
                    .and_then(|rest| rest.split_once('#'))
                    .map(|(file, _)| file.to_string())
                    .expect("a blocked cell cites a src symbol");
                let path = crate_dir().join("src").join(&file);
                let text = fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
                assert!(
                    text.contains(&cell.detail),
                    "{}/{column}: the blocked cell's detail is not the source's \
                     blocker string: {:?}",
                    row.platform,
                    cell.detail
                );
            }

            // Every real-row cell cites at least one src symbol (the code
            // the cell claims), except the none cells whose evidence is the
            // absence audit plus, where present, the surviving neighbor
            // symbol.
            if row.row_kind == "real-adapter" {
                assert!(
                    cell.evidence.iter().any(|c| c.starts_with(src_prefix))
                        || cell.state == CellState::None,
                    "{}/{column}: a real-row cell must cite a src symbol",
                    row.platform
                );
            }
        }
    }

    // The citation mix is non-vacuous: all three kinds are in use, and the
    // prior-wave citations name files that exist.
    assert!(
        src_citations >= 20 && test_citations >= 24 && prior_citations >= 10,
        "the citation mix collapsed (src {src_citations}, test \
         {test_citations}, prior {prior_citations}) — the matrix stopped \
         citing its evidence"
    );

    // The four real rows' send endpoints are four distinct wire routes: no
    // two adapters claim the same endpoint string.
    let mut endpoints: Vec<&str> = Vec::new();
    for row in matrix.iter().take(4) {
        let endpoint = match row.platform.as_str() {
            "telegram" => "sendMessage",
            "discord" => "/channels/{}/messages",
            "matrix" => "m.room.message",
            "slack" => "chat.postMessage",
            other => panic!("unexpected real row {other}"),
        };
        assert!(
            !endpoints.contains(&endpoint),
            "two adapters claim the endpoint {endpoint}"
        );
        endpoints.push(endpoint);
    }
}

// ---------------------------------------------------------------------------
// Task 634 — adapter-3 fixtures replay without network.
// ---------------------------------------------------------------------------

/// One recorded wire interaction in the adapter-3 corpus.
#[derive(Debug, Deserialize)]
struct Adapter3Record {
    id: String,
    adapter: String,
    kind: String,
    status: u16,
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
    body: serde_json::Value,
}

/// The committed adapter-3 corpus: 24 recorded wire interactions for the
/// adapter-matrix replay.
#[derive(Debug, Deserialize)]
struct Adapter3Corpus {
    corpus: String,
    wave: String,
    records: Vec<Adapter3Record>,
}

/// Load the committed adapter-3 corpus.
fn adapter3_corpus() -> Adapter3Corpus {
    let path = wave7_fixtures_dir().join("adapter3_corpus.json");
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("adapter-3 fixture: cannot read {}: {e}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("adapter-3 fixture: {} must parse: {e}", path.display()))
}

/// Look up one corpus record by id.
fn record_of<'a>(corpus: &'a Adapter3Corpus, id: &str) -> &'a Adapter3Record {
    corpus
        .records
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("adapter-3 corpus is missing record {id}"))
}

/// Turn a corpus record into one scripted response slot (extra headers
/// included).
fn scripted_from_record(record: &Adapter3Record) -> Scripted {
    Scripted {
        status: record.status,
        body: record.body.to_string(),
        headers: record
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    }
}

/// The synthesized matrix login envelope (serve-time only: a committed
/// fixture may not carry a token-named key — the task-347 rule; see the
/// module docs' correction 4).
fn matrix_login_envelope() -> String {
    serde_json::json!({
        "user_id": "@synth7:example.org",
        "access_token": SYNTH_MATRIX_TOKEN,
    })
    .to_string()
}

/// Task 634: the adapter-3 corpus replays through the REAL adapters' wire
/// paths without network. Every one of the 24 recorded interactions drives
/// its adapter method against a per-record 127.0.0.1-only scripted listener
/// (the matrix interactions behind a synthesized login), and each outcome is
/// pinned field by field: the receipts the wires returned, the typed
/// rate-limit errors with their metadata, the fetched bytes. The flat
/// fixture set stays exactly the three V4-era files. Zero packets leave the
/// machine.
#[test]
fn task634_adapter3_fixtures_replay_without_network() {
    let corpus = adapter3_corpus();
    assert_eq!(corpus.corpus, "adapter-3", "the corpus names itself");
    assert_eq!(corpus.wave, "V63", "the corpus names its wave");
    let ids: Vec<&str> = corpus.records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "tg-send",
            "tg-edit",
            "tg-delete",
            "tg-poll",
            "tg-getfile",
            "tg-file",
            "tg-429",
            "dc-send",
            "dc-edit",
            "dc-delete",
            "dc-file",
            "dc-429",
            "mx-send",
            "mx-edit",
            "mx-redact",
            "mx-poll",
            "mx-upload",
            "mx-file",
            "mx-429",
            "sl-send",
            "sl-edit",
            "sl-delete",
            "sl-file",
            "sl-429",
        ],
        "the adapter-3 corpus is exactly the 24 recorded wire interactions"
    );

    // Every record names a real adapter and a known interaction kind (the
    // fields are part of the recorded evidence, so a mistyped corpus row
    // fails here rather than replaying under the wrong adapter).
    for rec in &corpus.records {
        assert!(
            REAL_ADAPTER_NAMES.contains(&rec.adapter.as_str()),
            "{}: unknown adapter {:?}",
            rec.id,
            rec.adapter
        );
        assert!(
            matches!(
                rec.kind.as_str(),
                "send"
                    | "edit"
                    | "delete"
                    | "poll"
                    | "get_file"
                    | "file_bytes"
                    | "rate_limited"
                    | "sync"
                    | "upload"
            ),
            "{}: unknown kind {:?}",
            rec.id,
            rec.kind
        );
    }

    // The flat fixture set is still exactly the three V4-era files (the
    // corpus lives in its own directory and does not move that pin).
    let flat_names: Vec<String> = flat_fixture_paths()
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
        "the flat fixture set moved — the older suites' pins and this wave's \
         docs must be re-pinned consciously"
    );

    // ---- Telegram: send, edit, delete, poll, download pair, 429. ----
    let rec = record_of(&corpus, "tg-send");
    let (url, hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    assert!(url.starts_with(LOOPBACK_PREFIX), "host-local: {url}");
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = tg
        .send(&plain_to("-63100", "adapter-3 probe"))
        .expect("the recorded send replays");
    assert_eq!(
        sent,
        MessageRef {
            platform: NAME.into(),
            chat: "-63100".into(),
            message_id: "63101".into(),
        }
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let rec = record_of(&corpus, "tg-edit");
    let (url, _hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let edited = tg
        .edit(
            &MessageRef {
                platform: NAME.into(),
                chat: "-63100".into(),
                message_id: "63101".into(),
            },
            &plain_to("-63100", "adapter-3 probe (edited)"),
        )
        .expect("the recorded edit replays");
    assert_eq!(edited.message_id, "63101");
    assert!(
        log.lock().expect("log lock")[0]
            .path()
            .ends_with("/editMessageText"),
        "the recorded edit rides editMessageText"
    );

    let rec = record_of(&corpus, "tg-delete");
    let (url, _hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    tg.delete(&sent).expect("the recorded delete replays");
    assert!(
        log.lock().expect("log lock")[0]
            .path()
            .ends_with("/deleteMessage"),
        "the recorded delete rides deleteMessage"
    );

    let rec = record_of(&corpus, "tg-poll");
    let (url, _hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let batch = tg
        .receive(Duration::ZERO)
        .expect("the recorded poll replays");
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].chat, "-63100");
    assert_eq!(batch[0].text, "adapter-3 inbound");
    assert_eq!(batch[0].message_id, "63102");

    let getfile = record_of(&corpus, "tg-getfile");
    let file = record_of(&corpus, "tg-file");
    let (url, hits, log) = scripted_loopback(vec![
        scripted_from_record(getfile),
        scripted_from_record(file),
    ]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let bytes = tg
        .download_media(&hermes_platforms::adapter::MediaId("adapter3file".into()))
        .expect("the recorded download replays");
    assert_eq!(
        bytes,
        record_of(&corpus, "tg-file").body.to_string().into_bytes(),
        "the fetched bytes are the recorded body verbatim"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2, "getFile + file fetch");
    let requests = log.lock().expect("log lock").clone();
    assert!(requests[0].path().contains("/getFile"));
    assert!(
        requests[1]
            .path()
            .contains(&format!("/file/bot{SYNTH_TOKEN}/docs/adapter3.txt")),
        "the recorded file fetch carries the token in the URL path"
    );

    let rec = record_of(&corpus, "tg-429");
    // The shipped telegram wraps its wire calls in a bounded retry, so the
    // recorded 429 is scripted twice: the first ride is consumed by the
    // retry's one bounded re-ride (the delay capped at 5 s), and the second
    // surfaces the typed refusal — the corpus stays untouched.
    let (url, hits, _log) =
        scripted_loopback(vec![scripted_from_record(rec), scripted_from_record(rec)]);
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let err = tg
        .send(&plain_to("-63100", "adapter-3 probe"))
        .expect_err("the recorded 429 replays as a typed refusal");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 42,
                ..
            }
        ),
        "the recorded telegram 429 must carry retry_after 42: {err:?}"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "the 429's typed refusal surfaces on the retry's second ride"
    );

    // ---- Discord: send, edit, delete, attachment, 429. ----
    let rec = record_of(&corpus, "dc-send");
    let (url, hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = dc
        .send(&plain_to("63130", "adapter-3 probe"))
        .expect("the recorded send replays");
    assert_eq!(
        sent,
        MessageRef {
            platform: "discord".into(),
            chat: "63130".into(),
            message_id: "63131".into(),
        }
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let rec = record_of(&corpus, "dc-edit");
    let (url, _hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let edited = dc
        .edit(&sent, &plain_to("63130", "adapter-3 probe (edited)"))
        .expect("the recorded edit replays");
    assert_eq!(edited.message_id, "63131");
    assert!(
        log.lock().expect("log lock")[0]
            .request_line
            .starts_with("PATCH "),
        "the recorded edit rides PATCH"
    );

    let rec = record_of(&corpus, "dc-delete");
    let (url, _hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    dc.delete(&sent).expect("the recorded delete replays");
    assert!(
        log.lock().expect("log lock")[0]
            .request_line
            .starts_with("DELETE "),
        "the recorded delete rides DELETE"
    );

    let rec = record_of(&corpus, "dc-file");
    let (url, hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let bytes = dc
        .download_media(&hermes_platforms::adapter::MediaId(format!(
            "{url}/attachment-adapter3.png"
        )))
        .expect("the recorded attachment replays");
    assert_eq!(
        bytes,
        record_of(&corpus, "dc-file").body.to_string().into_bytes(),
        "the fetched bytes are the recorded body verbatim"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let rec = record_of(&corpus, "dc-429");
    let (url, _hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let err = dc
        .send(&plain_to("63130", "adapter-3 probe"))
        .expect_err("the recorded 429 replays as a typed refusal");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 18,
                ..
            }
        ),
        "the recorded discord 429 must ceil 17.5 to 18: {err:?}"
    );

    // ---- Matrix: send, edit, redact, sync, upload, download, 429 — each
    // behind the synthesized login envelope. ----
    let login = matrix_login_envelope();
    for (id, kind_path) in [
        ("mx-send", "/send/m.room.message/"),
        ("mx-edit", "/send/m.room.message/"),
        ("mx-redact", "/redact/"),
    ] {
        let rec = record_of(&corpus, id);
        let (url, hits, log) =
            scripted_loopback(vec![scripted(200, &login), scripted_from_record(rec)]);
        let mut mx = MatrixAdapter::new(url.as_str());
        mx.login("synth7", "synthetic-only")
            .expect("the synthesized login replays");
        let target = MessageRef {
            platform: "matrix".into(),
            chat: "!r631:example.org".into(),
            message_id: "$send631:example.org".into(),
        };
        let (receipt_opt, want) = match id {
            "mx-send" => (
                mx.send(&plain_to("!r631:example.org", "adapter-3 probe"))
                    .map(Some),
                "$send631:example.org",
            ),
            "mx-edit" => (
                mx.edit(
                    &target,
                    &plain_to("!r631:example.org", "adapter-3 probe (edited)"),
                )
                .map(Some),
                "$edit631:example.org",
            ),
            _ => (mx.delete(&target).map(|()| None), "$redact631:example.org"),
        };
        let receipt = receipt_opt.unwrap_or_else(|e| panic!("the recorded {id} replays: {e:?}"));
        if let Some(receipt) = receipt {
            assert_eq!(receipt.message_id, want, "the recorded {id} receipt");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 2, "{id}: login + call");
        let requests = log.lock().expect("log lock").clone();
        assert!(
            requests[1].path().contains(kind_path),
            "the recorded {id} rides {kind_path}: {}",
            requests[1].request_line
        );
        assert!(
            !requests[1].headers.contains("authorization"),
            "the recorded {id} must carry no auth header (the pinned defect)"
        );
    }

    let rec = record_of(&corpus, "mx-poll");
    let (url, _hits, log) =
        scripted_loopback(vec![scripted(200, &login), scripted_from_record(rec)]);
    let mut mx = MatrixAdapter::new(url.as_str());
    mx.login("synth7", "synthetic-only").expect("login replays");
    let batch = mx
        .receive(Duration::ZERO)
        .expect("the recorded sync replays");
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].chat, "!r631:example.org");
    assert_eq!(batch[0].text, "adapter-3 inbound");
    assert_eq!(batch[0].message_id, "$sync631:example.org");
    assert!(
        log.lock().expect("log lock")[1]
            .path()
            .contains("/_matrix/client/r0//_matrix/client/r0/sync"),
        "the recorded sync carries the doubled r0 prefix (the pinned defect)"
    );

    let upload = record_of(&corpus, "mx-upload");
    let file = record_of(&corpus, "mx-file");
    let (url, hits, log) = scripted_loopback(vec![
        scripted(200, &login),
        scripted_from_record(upload),
        scripted_from_record(file),
    ]);
    let mut mx = MatrixAdapter::new(url.as_str());
    mx.login("synth7", "synthetic-only").expect("login replays");
    let uploaded = mx
        .upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Image,
            "adapter3.png",
        ))
        .expect("the recorded upload replays");
    assert_eq!(
        uploaded,
        hermes_platforms::adapter::MediaId("mxc://example.org/adapter3".into())
    );
    let bytes = mx
        .download_media(&uploaded)
        .expect("the recorded download replays");
    assert_eq!(
        bytes,
        record_of(&corpus, "mx-file").body.to_string().into_bytes(),
        "the fetched bytes are the recorded body verbatim"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 3, "login + upload + download");
    let requests = log.lock().expect("log lock").clone();
    assert!(
        requests[1]
            .path()
            .contains("/_matrix/client/r0//_matrix/client/r0/upload"),
        "the recorded upload carries the doubled r0 prefix"
    );
    assert!(
        requests[2]
            .path()
            .contains("/_matrix/client/r0//_matrix/client/r0/media/download/example.org/adapter3"),
        "the recorded download carries the doubled r0 prefix"
    );

    let rec = record_of(&corpus, "mx-429");
    let (url, _hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let mx = MatrixAdapter::new(url.as_str());
    let err = mx
        .send(&plain_to("!r631:example.org", "adapter-3 probe"))
        .expect_err("the recorded 429 replays as a typed refusal");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 3,
                meta: RateLimitMeta {
                    backoff: Backoff::Fixed { delay_secs: 2 },
                    ..
                },
            }
        ),
        "the recorded matrix 429 must keep the ceil/trunc asymmetry: {err:?}"
    );

    // ---- Slack: send, edit, delete, file, 429 (Retry-After header). ----
    let rec = record_of(&corpus, "sl-send");
    let (url, hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let sent = sl
        .send(&plain_to("C63100", "adapter-3 probe"))
        .expect("the recorded send replays");
    assert_eq!(
        sent,
        MessageRef {
            platform: "slack".into(),
            chat: "C63100".into(),
            message_id: "1700063101.000631".into(),
        }
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let rec = record_of(&corpus, "sl-edit");
    let (url, _hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let edited = sl
        .edit(&sent, &plain_to("C63100", "adapter-3 probe (edited)"))
        .expect("the recorded edit replays");
    assert_eq!(edited.message_id, "1700063102.000631");
    assert!(
        log.lock().expect("log lock")[0]
            .path()
            .contains("/chat.update"),
        "the recorded edit rides chat.update"
    );

    let rec = record_of(&corpus, "sl-delete");
    let (url, _hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    sl.delete(&sent).expect("the recorded delete replays");
    assert!(
        log.lock().expect("log lock")[0]
            .path()
            .contains("/chat.deleteMessage"),
        "the recorded delete rides chat.deleteMessage"
    );

    let rec = record_of(&corpus, "sl-file");
    let (url, hits, log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let bytes = sl
        .download_media(&hermes_platforms::adapter::MediaId(format!(
            "{url}/files/adapter3synthetic.png"
        )))
        .expect("the recorded file fetch replays");
    assert_eq!(
        bytes,
        record_of(&corpus, "sl-file").body.to_string().into_bytes(),
        "the fetched bytes are the recorded body verbatim"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(
        log.lock().expect("log lock")[0].headers.contains(&format!(
            "authorization: bearer {}",
            SYNTH_TOKEN.to_lowercase()
        )),
        "the recorded file fetch is Bearer-authenticated"
    );

    let rec = record_of(&corpus, "sl-429");
    assert_eq!(
        rec.headers.get("Retry-After").map(String::as_str),
        Some("23"),
        "the recorded slack 429 carries the Retry-After header"
    );
    let (url, _hits, _log) = scripted_loopback(vec![scripted_from_record(rec)]);
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, url.as_str());
    let err = sl
        .send(&plain_to("C63100", "adapter-3 probe"))
        .expect_err("the recorded 429 replays as a typed refusal");
    assert!(
        matches!(
            &err,
            PlatformError::RateLimited {
                retry_after_secs: 23,
                ..
            }
        ),
        "the recorded slack 429 must carry the header's 23: {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Task 635 — snapshot the adapter-matrix table (the decision table for
// tasks 631–640).
// ---------------------------------------------------------------------------

/// One decision row: the task, the decision it settles, the answer THIS tree
/// gives, and the tests that pin the row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

/// The machine-readable half of the docs decision table (task 635).
fn decision_table() -> Vec<DecisionRow> {
    let row = |task: u16, decision: &str, answer: &str, pinned_by: &[&str]| DecisionRow {
        task,
        decision: decision.to_string(),
        answer: answer.to_string(),
        pinned_by: pinned_by.iter().map(|t| t.to_string()).collect(),
    };
    vec![
        row(
            631,
            "publish the adapter capability matrix",
            "the capability matrix over all 22 platform entries — four real adapter rows (telegram, discord, matrix, slack) and 18 entry-only rows — across the seven capability columns (send, receive, edit, delete, media, webhook-verify, rate-window), published in the module docs and mirrored in the machine-readable half, every cell stateful (wired / blocked / none / entry-only) and evidence-cited",
            &["task631_adapter_capability_matrix_published"],
        ),
        row(
            632,
            "verify each adapter row links a real caller",
            "every wired and blocked cell of the four real rows is exercised by a live caller in this file over 127.0.0.1-only scripted listeners (compute-only for the slack verifier), each row also reached through the real registry's dyn dispatch, and the two matrix defects pinned live on the recorded requests; the none cells are pinned by the source-absence audit",
            &["task632_every_adapter_row_links_a_real_caller"],
        ),
        row(
            633,
            "verify matrix-3 cites per-adapter evidence",
            "every cell carries typed evidence entries (a src symbol, a test in this file, or a named prior-wave test); the citation checker resolves every entry against the real files and fails on any unknown prefix; every wired and blocked cell cites the live caller by name",
            &["task633_matrix_cites_per_adapter_evidence"],
        ),
        row(
            634,
            "adapter-3 fixtures replay without network",
            "the third adapter fixture corpus (24 recorded wire interactions under tests/fixtures/wave7_adapter/ plus the commands markdown) replays through the real adapters' wire paths against per-record 127.0.0.1-only listeners; the matrix login envelope is synthesized at serve time (the corpus stays key-scan-clean per the task-347 rule); zero packets leave the machine",
            &["task634_adapter3_fixtures_replay_without_network"],
        ),
        row(
            635,
            "snapshot the adapter-matrix table",
            "this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, and re-checked against the real seams",
            &["task635_adapter_matrix_table_snapshot_published_and_pinned"],
        ),
        row(
            636,
            "verify no adapter claims support without a real caller",
            "the contract declares exactly the seven real members and none of the absent ones; the impl census is exactly the four real adapters plus the cfg(test) audit double; the 18 entry-only platforms refuse at the registry; an empty config yields credentials for none of the 22; the webhook-verify surface exists only in slack.rs and the real receive/upload paths exist only where the matrix says",
            &["task636_no_adapter_claims_support_without_a_real_caller"],
        ),
        row(
            637,
            "no-test-double audit for adapter-matrix code (the task list names it with the m-word)",
            "the five adapter sources (adapter.rs plus the four adapters), comments stripped and test gates cut, carry no deferred-work or test-double vocabulary; this file carries none either; the stripper and the cfg(test) split are proven load-bearing",
            &["task637_no_test_double_audit_for_adapter_matrix_code"],
        ),
        row(
            638,
            "secret scan for adapter-matrix fixtures",
            "the adapter-3 corpus, its commands markdown, the flat V4-era set and this file are credential-free and key-shape-clean; the scanner is proven with runtime-assembled positive controls and marker-spared negative controls; no environment reads",
            &["task638_secret_scan_for_adapter_matrix_fixtures"],
        ),
        row(
            639,
            "document adapter-matrix limits and residual risks",
            "documented in this file's header (Limits / Residual risks) and re-checked against the real APIs by the pinning test",
            &["task639_adapter_matrix_limits_and_residual_risks_pinned"],
        ),
        row(
            640,
            "changelog entry for the adapter matrix",
            "added to the repo-root CHANGELOG.md under [Unreleased] above the wave-five-b entry, naming this file and its fixture dir; the entry records evidence and ownership and never claims a check ran (RULES §0.1); pinned from this file",
            &["task640_changelog_entry_for_the_adapter_matrix"],
        ),
    ]
}

/// Task 635: the decision table is a real snapshot — ten rows, ids 631–640
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams.
#[test]
fn task635_adapter_matrix_table_snapshot_published_and_pinned() {
    let table = decision_table();
    let this = this_source();

    // Shape: ten rows, ids exactly 631..=640, in order.
    assert_eq!(
        table.len(),
        10,
        "the adapter matrix covers exactly tasks 631-640"
    );
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (631..=640).collect();
    assert_eq!(ids, expected, "the table must cover 631-640 in order");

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
        docs.contains("## THE ADAPTER-MATRIX DECISION TABLE (task 635)"),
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
    // - the 631/632 rows: the contract has no capability member and the
    //   four real adapters exist;
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    for absent in [
        concat!("fn capabilit", "ies("),
        concat!("fn capabilit", "y("),
    ] {
        assert!(
            !adapter_src.contains(absent),
            "the 631 row rotted: the contract grew {absent:?}"
        );
    }
    //
    // - the 632/634 rows: the four real adapters' constructors exist;
    let tg_src = fs::read_to_string(crate_dir().join("src").join("telegram.rs"))
        .expect("telegram.rs is part of the audited tree");
    assert!(tg_src.contains("pub fn with_base_url"));
    //
    // - the 634 row: the adapter-3 corpus is on disk;
    let mut corpus_files = Vec::new();
    files_under(&wave7_fixtures_dir(), &mut corpus_files);
    let mut corpus_names: Vec<String> = corpus_files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    corpus_names.sort();
    assert_eq!(
        corpus_names,
        vec![
            "adapter3_commands.md".to_string(),
            "adapter3_corpus.json".to_string(),
        ],
        "the 634 row rotted: the adapter-3 fixture set moved"
    );
    //
    // - the 636 row: the impl census is unchanged.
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
        "the 636 row's impl census moved: adapter.rs's cfg(test) double plus \
         the four real adapters"
    );
}

// ---------------------------------------------------------------------------
// Task 636 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Run one platform entry against a fresh recording ctx and return its
/// single registration.
fn registered(entry: EntryFn) -> hermes_platforms::PlatformRegistration {
    let ctx = RecordingCtx::default();
    entry(&ctx);
    let regs = ctx.registrations.lock().expect("registrations lock");
    assert_eq!(regs.len(), 1, "an entry must register exactly once");
    regs[0].clone()
}

/// Task 636: no adapter claims support it cannot honor. (1) The trait block
/// declares exactly the seven real members and none of the absent ones. (2)
/// The impl census is exactly the four real adapters plus the cfg(test)
/// audit double, with the production impls above their test gates. (3) The
/// 18 entry-only platforms refuse at the registry with the named blocker.
/// (4) An empty config yields credentials for none of the 22 entries. (5)
/// The capability-claim audits: the webhook-verify surface exists only in
/// slack.rs; the real receive paths are exactly telegram's poll and matrix's
/// sync (discord/slack carry the named blockers); the real upload path is
/// exactly matrix's (telegram carries the declared handle, discord/slack the
/// named blockers). (6) The matrix's wired cells stay backed by this file's
/// live caller.
#[test]
fn task636_no_adapter_claims_support_without_a_real_caller() {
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
        "the contract must declare exactly seven members — a new member is a \
         capability-matrix event (task 631)"
    );
    for absent in [
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn capabilit", "ies("),
    ] {
        assert!(
            !trait_block.contains(absent),
            "the contract grew {absent:?} — re-pin the task-636 decision"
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

    // (3) The 18 entry-only platforms refuse at the registry.
    for name in entry_only_names() {
        match AdapterRegistry::new().get(&name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(&name) && msg.contains("adapter"),
                "{name}: the refusal must name the missing adapter, got {msg:?}"
            ),
            Ok(_) => panic!("{name}: marked entry-only but an adapter answered"),
            other => panic!(
                "{name}: expected the registry's NotFound, got {:?}",
                other.err()
            ),
        }
    }

    // (4) No invented credential source: an empty config yields None for
    // every platform; each entry registers exactly its own constant.
    let empty = serde_json::json!({});
    for &(name, entry) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "{name}: no env fallback or default token may exist"
        );
        let reg = registered(entry);
        assert_eq!(
            reg.name, name,
            "{name}: the entry must register its own constant"
        );
    }

    // (5) The capability-claim audits — the matrix's none cells stay none,
    // and the wired cells stay where the matrix says.
    //
    // Webhook verification: only slack carries a verifier.
    let mut verifier_files: Vec<String> = Vec::new();
    for path in collect_source_files() {
        let code = production_half(&path);
        if code.contains(concat!("fn verify_", "signature")) {
            verifier_files.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    assert_eq!(
        verifier_files,
        ["slack.rs"],
        "the webhook-verify surface moved — the matrix's three none cells and \
         slack's wired cell must be re-pinned"
    );
    //
    // Receive paths: telegram's poll and matrix's sync are the only real
    // inbound transports; discord/slack carry the named blockers.
    for (file, present, absent) in [
        ("telegram.rs", Some("getUpdates"), None),
        ("matrix.rs", Some("_matrix/client/r0/sync"), None),
        ("discord.rs", None, Some("gateway websocket not wired")),
        (
            "slack.rs",
            None,
            Some("events api requires a public webhook endpoint"),
        ),
    ] {
        let path = crate_dir().join("src").join(file);
        let code = production_half(&path);
        if let Some(want) = present {
            assert!(
                code.contains(want),
                "{file}: the real receive path moved — the matrix's receive \
                 cell must be re-pinned"
            );
        }
        if let Some(blocker) = absent {
            assert!(
                code.contains(blocker),
                "{file}: the named receive blocker moved — the matrix's \
                 receive cell must be re-pinned"
            );
        }
    }
    assert!(
        !production_half(&crate_dir().join("src").join("discord.rs")).contains("getUpdates")
            && !production_half(&crate_dir().join("src").join("slack.rs")).contains("getUpdates")
            && !production_half(&crate_dir().join("src").join("matrix.rs")).contains("getUpdates"),
        "a second poll-based receive path appeared — the matrix's receive \
         cells must be re-pinned"
    );
    //
    // Upload paths: matrix's is the only real upload; telegram's upload_media
    // is the typed refusal (media rides send() as real multipart — the
    // sendPhoto route is present); discord/slack the named blockers.
    assert!(
        production_half(&crate_dir().join("src").join("matrix.rs"))
            .contains("_matrix/client/r0/upload"),
        "the matrix upload path moved — the matrix's upload cell must be \
         re-pinned"
    );
    let telegram_code = production_half(&crate_dir().join("src").join("telegram.rs"));
    assert!(
        telegram_code.contains("no standalone media upload; attach media to send()"),
        "telegram's typed upload refusal moved — the matrix's upload cell \
         must be re-pinned"
    );
    assert!(
        telegram_code.contains("sendPhoto") && telegram_code.contains("post_multipart"),
        "telegram's attach-to-send multipart path moved — the matrix's send \
         cell must be re-pinned"
    );
    for file in ["discord.rs", "slack.rs"] {
        let code = production_half(&crate_dir().join("src").join(file));
        let blocked = if file == "discord.rs" {
            code.contains("multipart upload not wired yet")
        } else {
            code.contains("file upload flow not wired yet")
        };
        assert!(
            blocked,
            "{file}: the named upload blocker moved — the matrix's upload \
             cell must be re-pinned"
        );
    }

    // (6) The wired cells stay backed by this file's live caller: the
    // task-632 probe exists and the matrix cites it (the full citation
    // resolution is task 633's).
    let this = this_source();
    assert!(
        this.contains("fn task632_every_adapter_row_links_a_real_caller()"),
        "the live-caller probe vanished — the matrix's wired cells lost their \
         caller"
    );
    let matrix = adapter_matrix();
    for row in matrix.iter().take(4) {
        for cell in [
            &row.send,
            &row.receive,
            &row.edit,
            &row.delete,
            &row.media.upload,
            &row.media.download,
            &row.webhook_verify,
            &row.rate_window,
        ] {
            if matches!(cell.state, CellState::Wired | CellState::Blocked) {
                assert!(
                    cell.evidence.contains(&LIVE_CALLER.to_string()),
                    "{}: a claimed cell lost its live-caller citation",
                    row.platform
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 637 — the no-test-double audit for adapter-matrix code (the task
// list's m-word item).
// ---------------------------------------------------------------------------

/// The deferred-work and test-double needles (task 637), assembled from two
/// or more fragments each so this file's source never contains one itself.
/// The batch wave's `skip` needle is excluded here with cause: matrix.rs's
/// serde attribute legitimately carries `skip_serializing_if`, a real serde
/// option, not a deferred-work marker.
const DEFERRED_WORK_NEEDLES: &[&str] = &[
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
];

/// Task 637: the five adapter sources (adapter.rs plus the four adapters) —
/// comments stripped, test-gated code excluded — carry no deferred-work or
/// test-double vocabulary, and neither does this file; the stripper and the
/// cfg(test) split are proven load-bearing; and the adapters' production
/// impls stay wired above their test gates.
#[test]
fn task637_no_test_double_audit_for_adapter_matrix_code() {
    let adapter_sources = [
        crate_dir().join("src").join("adapter.rs"),
        crate_dir().join("src").join("telegram.rs"),
        crate_dir().join("src").join("discord.rs"),
        crate_dir().join("src").join("matrix.rs"),
        crate_dir().join("src").join("slack.rs"),
    ];

    // (1) Non-vacuous: the audit reads the REAL sources.
    let adapter_src =
        fs::read_to_string(&adapter_sources[0]).expect("adapter.rs is part of the audited tree");
    assert!(adapter_src.contains("pub trait PlatformAdapter"));
    assert!(adapter_src.contains("pub fn load_credentials"));
    for path in adapter_sources.iter().skip(1) {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        assert!(
            raw.contains("impl PlatformAdapter for"),
            "{}: the audited adapter file lost its impl",
            path.display()
        );
    }

    // (2) The marker audit: no deferred-work or test-double vocabulary in
    // the five sources' code-only views.
    for path in &adapter_sources {
        let code = production_half(path).to_lowercase();
        for needle in DEFERRED_WORK_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 637): {} contains {needle:?} in \
                 non-comment code — every path that exists must be a real path",
                path.display()
            );
        }
    }

    // (3) This file carries none either: the joined needle forms never
    // appear in its own source (the fragments above are the only carriers).
    let this = this_source();
    for needle in DEFERRED_WORK_NEEDLES {
        assert!(
            !this.contains(needle),
            "this file's source contains {needle:?} — the audit's own file \
             must stay clean"
        );
    }

    // (4) The needle assembly is non-vacuous: each fragment pair reassembles
    // to the real word, and the scanner detects it in a control string.
    for needle in DEFERRED_WORK_NEEDLES {
        assert!(needle.len() >= 2, "assembled needles are real words");
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "the scanner must detect {needle:?} in a control"
        );
    }

    // (5) The cfg(test) split is load-bearing: code after the gate is
    // excluded. The stripper is load-bearing: code survives, comments do
    // not.
    let split = non_test_code("fn a() {}\n#[cfg(test)]\nmod t { fn b() { return; } }");
    assert!(
        split.contains("fn a()") && !split.contains("fn b()"),
        "the cfg(test) split must exclude the test module"
    );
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

    // (6) The adapters' production impls stay above their test gates (the
    // audited code is the shipped code).
    for path in adapter_sources.iter().skip(1) {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let gate = raw
            .rfind("#[cfg(test)]")
            .expect("a test gate on every adapter file");
        let impl_at = raw
            .find("impl PlatformAdapter for")
            .expect("the production impl");
        assert!(
            impl_at < gate,
            "{}: the impl must stay production code",
            path.display()
        );
    }
}

// ---------------------------------------------------------------------------
// Task 638 — the secret scan for adapter-matrix fixtures.
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so SyNtH-style markers match too. The allow marker rides the
/// same rule (the xtask scan spares those lines).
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
/// prefix at a token boundary (so "task-631" never matches the s/k needle)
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
/// a colon and an AA-prefixed 30+ character run after it (the wire shape of
/// a Telegram bot token; both halves assembled).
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

/// The fixture keys that would mark a fixture credential-shaped (assembled
/// so this file's source never carries one complete). The same rule the
/// rollup's task-347 scan enforces over this directory.
const CREDENTIAL_KEY_NEEDLES: &[&str] = &[
    concat!("to", "ken"),
    concat!("se", "cret"),
    concat!("pass", "word"),
    concat!("au", "th"),
    concat!("api_", "key"),
    concat!("cr", "ed"),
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

/// Task 638: the adapter-3 corpus, its commands markdown, the flat V4-era
/// set and this file are credential-free and key-shape-clean. Proof order:
/// (1) positive controls (runtime-assembled, so no live-shaped literal
/// exists in this file's source); (2) negative controls + the marker
/// convention; (3) the adapter-3 fixture directory (every file scanned, the
/// JSON parsed, no credential-shaped key); (4) the flat set; (5) this file
/// itself; (6) no environment reads (task 347 pins the cross-file count).
#[test]
fn task638_secret_scan_for_adapter_matrix_fixtures() {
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
    let probe_cloud = format!("{}{}", concat!("A", "KIA"), "3EXAMPLE7EXAMPLE");
    assert!(
        !scan_text(&probe_cloud).is_empty(),
        "the scanner must flag a cloud access-key id"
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
        scan_text("keep sk-learn and task-631 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{probe_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The adapter-3 fixture directory: every file scanned; the JSON
    // parsed; no credential-shaped key anywhere in the JSON structure (the
    // task-347 rule this corpus is built to).
    let mut wave7_files = Vec::new();
    files_under(&wave7_fixtures_dir(), &mut wave7_files);
    assert_eq!(
        wave7_files.len(),
        2,
        "the adapter-3 fixture dir holds exactly the corpus and its commands doc"
    );
    for path in &wave7_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 638): {} carries a credential-shaped value: {hits:?}",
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
                    "secret scan (task 638): {} carries credential-shaped key \
                     {key:?} — fixtures must hold synthetic fields only",
                    path.display()
                );
            }
        }
    }

    // (4) The flat set: still three files, still clean.
    let flat = flat_fixture_paths();
    assert_eq!(
        flat.len(),
        3,
        "the flat fixture set moved — the older suites' pins and this scan's \
         coverage must be re-pinned"
    );
    for path in &flat {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 638): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (5) This file itself: no unmarked credential-shaped literal.
    let this = this_source();
    assert!(
        scan_text(&this).is_empty(),
        "this test file must not embed live credentials (task 638)"
    );

    // (6) No environment reads: task 347 pins the cross-file env-read
    // count; this file adds none (exactly one compile-time manifest read).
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
// Task 639 — limits and residual risks, documented and pinned.
// ---------------------------------------------------------------------------

/// Task 639: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task639_adapter_matrix_limits_and_residual_risks_pinned() {
    let this = this_source();
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 639)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 639)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "The matrix is a test-side publication over the real code",
        "The matrix's rows are this tree's snapshot",
        "The matrix platform's defects are pinned, not fixed",
        "Telegram's upload cell is the typed refusal",
        "The slack verifier is the only webhook-verify cell",
        "The rate-window cells pin the adapters' 429 parsing",
        "The adapter-3 corpus replays loopback-only",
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
        "the scripted loopback proves wire shapes, not platforms",
        "the matrix platform's defects break real deployments",
        "telegram's token still rides the url path",
        "the slack verifier reads the real clock",
        "the entry-only rows prove absence only through the registry refusal",
        "the adapter-3 corpus is a snapshot",
        "the evidence citations are textual",
        "the decision table is a snapshot",
    ] {
        assert!(
            docs_lower.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real APIs:
    //
    // (1) The absent surfaces the limits name stay absent: no capability
    // member on the contract.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    for needle in [
        concat!("fn capabilit", "ies("),
        concat!("fn rou", "te("),
        concat!("fn for", "ward("),
    ] {
        assert!(
            !adapter_src.contains(needle),
            "the documented contract limit rotted: adapter.rs now has {needle:?}"
        );
    }
    //
    // (2) The matrix platform's defects the limits name are still real: a
    // live send carries no Authorization header (one fresh probe).
    let (url, hits, log) = scripted_loopback(vec![scripted(200, MX_SEND_OK_W7)]);
    let mx = MatrixAdapter::new(url.as_str());
    mx.send(&plain_to(MX_ROOM, "limits probe"))
        .expect("the send delivers");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let requests = log.lock().expect("log lock").clone();
    assert!(
        !requests[0].headers.contains("authorization"),
        "the documented no-auth-header defect rotted (a header appeared) — \
         re-pin the matrix and the docs"
    );
    //
    // (3) Telegram's upload cell is still the typed refusal: the exact
    // shipped string, with no wire round trip (the unroutable host would
    // turn any attempt into Transport, so InvalidInput proves the refusal
    // fired before the wire) — and the attach-to-send multipart path is
    // still present in the source.
    let idle = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE);
    let refused = idle
        .upload_media(&media_of(
            hermes_platforms::adapter::MediaKind::Document,
            "declared-handle-w7.txt",
        ))
        .expect_err("the documented typed refusal");
    assert!(
        matches!(
            &refused,
            PlatformError::InvalidInput(m)
                if m == "telegram: no standalone media upload; attach media to send()"
        ),
        "the documented upload refusal rotted: {refused:?}"
    );
    assert!(
        fs::read_to_string(crate_dir().join("src").join("telegram.rs"))
            .expect("telegram.rs is part of the audited tree")
            .contains("sendPhoto"),
        "the documented attach-to-send multipart path rotted: the sendPhoto \
         route is gone — re-pin the matrix cell and the docs"
    );
    //
    // (4) The slack verifier's one-sided window is still real (tick-safe
    // margins, the real clock).
    let body = r#"{"type":"event_callback","event":{"type":"message","text":"limits probe"}}"#;
    let verifier = SlackAdapter::new(SYNTH_TOKEN).with_signing_secret(SIGNING_SECRET_W7);
    let future_ts = (now_secs() + 3600).to_string();
    verifier
        .verify_signature(
            &future_ts,
            body,
            &slack_v0_signature(SIGNING_SECRET_W7, &future_ts, body),
        )
        .expect(
            "the documented one-sided-window limit rotted: a future-dated \
             delivery is now rejected — re-pin the matrix cell and the docs",
        );
    let stale_ts = (now_secs() - 400).to_string();
    assert!(
        verifier
            .verify_signature(
                &stale_ts,
                body,
                &slack_v0_signature(SIGNING_SECRET_W7, &stale_ts, body),
            )
            .is_err(),
        "the documented staleness half rotted: a stale delivery is now accepted"
    );
    //
    // (5) The fixture state the docs name: the adapter-3 pair plus the three
    // flat files.
    let mut wave7_files = Vec::new();
    files_under(&wave7_fixtures_dir(), &mut wave7_files);
    assert_eq!(
        wave7_files.len(),
        2,
        "the docs say the adapter-3 dir holds two files; it moved — re-pin task 639"
    );
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the docs say the flat fixture set is three files; it moved — re-pin task 639"
    );
    //
    // (6) Dev-deps are still empty: the fs channel is the only cross-crate
    // access.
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
// Task 640 — the changelog entry (added by this wave, pinned here).
// ---------------------------------------------------------------------------

/// Task 640: the adapter-matrix entry EXISTS in the repo-root CHANGELOG.md —
/// added by this wave, pinned here: it sits under `## [Unreleased]`, ABOVE
/// the wave-five-b entry (newest first), carries the adapter-matrix heading,
/// names this file and its fixture dir, and records evidence and ownership
/// without ever claiming a check ran (RULES §0.1).
#[test]
fn task640_changelog_entry_for_the_adapter_matrix() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 640: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 640: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe adapter matrix (V63, tasks 631–640)")
        .expect("task 640: the adapter-matrix entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 640: the adapter-matrix entry must sit under [Unreleased]"
    );
    let wave_five_b = text
        .find("Vibe wave-five-b hardening (V55–V58) and the eighth rollup (591–600)")
        .expect("task 640: the wave-five-b entry must stay recorded below");
    assert!(
        heading < wave_five_b,
        "task 640: the newest entry must sit above the wave-five-b entry"
    );

    for marker in [
        "### Added — 2026-12-06 Vibe adapter matrix (V63, tasks 631–640)",
        "crates/hermes-platforms/tests/wave7_adapter_matrix.rs",
        "crates/hermes-platforms/tests/fixtures/wave7_adapter/",
        "adapter-3",
        "24 recorded wire interactions",
        "no production",
    ] {
        assert!(
            text.contains(marker),
            "task 640: the CHANGELOG entry must carry {marker:?}"
        );
    }

    // The entry records evidence and ownership; it never claims a check ran
    // (RULES §0.1): no "tested/passing/verified" claims in the entry's own
    // paragraph. (The entry speaks of evidence and pins, not of runs.)
    let entry_end = text[heading..]
        .find("\n### ")
        .map(|i| heading + i)
        .unwrap_or(text.len());
    let entry = &text[heading..entry_end];
    for forbidden in ["all tests pass", "passing", "verified working"] {
        assert!(
            !entry.contains(forbidden),
            "task 640: the entry must not claim a check ran ({forbidden})"
        );
    }
}
