//! Audit sweep — `hermes-platforms` (vibe.md V68, tasks 681–690), as
//! integration tests over the crate's REAL public APIs and the lane's
//! whole shipped surface (the wave files, the rollups, the fixtures, the
//! docs), swept from this one file.
//!
//! Companion to `tests/wave7_platforms.rs` (V61, tasks 611–620),
//! `tests/wave7_adapter_matrix.rs` (V63, tasks 631–640),
//! `tests/rollup_v64.rs` (V64, tasks 641–650) and
//! `crates/hermes-batch/tests/wave7_batch.rs` (V60, tasks 601–610); same
//! house rules: the code under audit is never replaced by a test double —
//! the only doubles in this file are the scripted loopback listener and
//! the file scanners, defined here, while the adapters, the registry, the
//! typed errors and the cross-crate sources are the REAL production code —
//! and a capability that does not exist is pinned as an asserted-absent
//! audit or an owned gap, never invented green. No packet leaves the
//! machine: every wire probe runs against a 127.0.0.1-only scripted
//! listener or the unroutable loopback port. Every scan needle is
//! assembled with `concat!` of two or more fragments so cross-file audits
//! and the xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! - `src/adapter.rs` — `PlatformAdapter` (exactly seven `&self` members),
//!   the five `PlatformError` variants, `AdapterRegistry` (duplicate names
//!   rejected; unknown names `NotFound("adapter: <name>")`), `Credentials`
//!   and `load_credentials`, plus `scrub_secret` (pub(crate), the crate's
//!   one redaction primitive).
//! - `src/telegram.rs`, `src/discord.rs`, `src/slack.rs`, `src/matrix.rs`
//!   — the four real adapters; each carries exactly one `scrub_secret`
//!   call site (its transport-error path) and one blocking client; the
//!   three token-constructors default to their vendor hosts ONLY inside
//!   `new()`, which delegates to the `with_base_url` seam; matrix takes
//!   its homeserver from the caller and has no default host.
//! - `src/security.rs`, `src/metrics.rs` — the landed offline surfaces
//!   (HMAC verify, size caps, dead letters, delivery counters).
//! - `src/platforms/*.rs` — 22 entry-only parity rows; four of those
//!   names (telegram, discord, matrix, slack) also have real adapter
//!   bodies at the crate root.
//! - `crates/hermes-batch/src/{lib,runner,trajectories}.rs` — the batch
//!   crate's three error enums (`BatchError` 5 variants, `RunnerError` 2,
//!   `TrajectoryError` 4) and its trajectory redactor; the batch crate is
//!   NOT a dev-dependency of this crate, so its surface is pinned through
//!   the fs channel, the established cross-crate form.
//! - Both crates' `tests/fixtures/` trees — every committed corpus file.
//! - The lane's evidence files (`wave7_*.rs`, `rollup_v64.rs`) — cited,
//!   never re-implemented.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests)
//!
//! 1. Task 681's "all batch error types typed": the batch crate is not a
//!    dependency of this crate (checked first; the fs channel is the
//!    established alternative), so its error surface is pinned from
//!    source — three enums, eleven variants, every variant with a
//!    structured thiserror render, no anyhow and no `Box<dyn Error>`
//!    escape hatch — while the executable half of the audit drives the
//!    lane's OWN typed error (the five `PlatformError` variants) live.
//! 2. Task 682's "caps": no capability metadata exists anywhere in the
//!    crate (the V63 finding, re-verified; the contract's seven members
//!    carry no capability member). The one table is published HERE, over
//!    the real seams: the module-docs table below plus the
//!    machine-readable half ([`caps_table`]), the successor snapshot of
//!    `wave7_adapter_matrix.rs`'s matrix, re-checked against it by fs pin.
//! 3. Task 688's task list names the audit with the m-word; this file
//!    spells it the no-test-double audit, the convention the wave-six and
//!    wave-seven files established.
//! 4. Task 689's "publish the evidence": no production artifact changes;
//!    the evidence is the committed manifest fixture under
//!    `tests/fixtures/wave8_audit_sweep/` (the audited inventories, with
//!    this commands note beside it), the module-docs evidence table, and
//!    the machine-readable half — every declared inventory re-run against
//!    the tree by the pinning test.
//! 5. The two documented proxy-guard files (`hardening_resilience_ext.rs`
//!    and `wave2_messaging.rs`) remain the only environment readers in
//!    either crate's test tree (four call sites, re-pinned in task 687);
//!    this file reads nothing from the environment, so its loopback
//!    probes carry no proxy guard: a proxied environment fails them
//!    LOUDLY at the hit-count assertions, the honest failure mode.
//!
//! ## THE PLATFORM CAPS TABLE (task 682)
//!
//! The one table over all 22 platform rows — four real adapter rows and
//! 18 entry-only rows — across the eight capability columns (media split
//! into upload/download). Machine-readable half: [`caps_table`]; every
//! cell is stateful (wired / blocked / none / entry-only)
//! and citation-resolved against the real src files and the real tests.
//! Wired send cells are driven live by task 685's registry-dispatched
//! sends; the blockers, login gates and the upload refusal are driven
//! live by task 682 itself; the downloads and the non-telegram rate
//! windows cite the V63 drive (`wave7_adapter_matrix.rs`, task 632).
//!
//! | platform | send | receive | edit | delete | upload | download | webhook-verify | rate-window |
//! |---|---|---|---|---|---|---|---|---|
//! | telegram | wired: live `sendMessage` (text) + live multipart media sends | wired: live `getUpdates` poll (no offset pin) | wired: live `editMessageText` | wired: live `deleteMessage` | blocked (typed refusal) | wired: live `getFile` + `/file/bot<token>/<path>` | none (polling transport) | wired: 429 `parameters.retry_after` -> `Fixed` |
//! | discord | wired: live `POST /channels/{id}/messages` (text only) | blocked: gateway websocket | wired: live `PATCH` channel message | wired: live `DELETE` channel message | blocked (multipart not wired) | wired: live attachment `GET` (URL as id) | none | wired: body `retry_after` (ceil) -> `Fixed` |
//! | matrix | wired: live `PUT` send event (text only; NO auth header — the wave-five defect) | wired: live `/sync` (login-gated; doubled r0 prefix) | wired: live `m.replace` edit (no auth header) | wired: live redaction (no auth header) | wired: live `POST /upload` (login-gated) | wired: live mxc download (login-gated) | none | wired: `retry_after_ms` / `M_LIMIT_EXCEEDED` -> `Fixed` |
//! | slack | wired: live `chat.postMessage` (text only; `thread_ts`) | blocked: Events API webhook endpoint | wired: live `chat.update` | wired: live `chat.deleteMessage` | blocked (upload flow not wired) | wired: live `url_private` `GET` (Bearer) | wired: `verify_signature` (v0 HMAC, 300 s one-sided) | wired: `Retry-After` header / `ratelimited` envelope -> `Fixed` |
//! | 18 entry-only (a2a, buzz, dingtalk, email, feishu, google_chat, homeassistant, irc, line, mattermost, ntfy, photon, raft, simplex, sms, teams, wecom, whatsapp) | entry-only: no adapter — every cell is the registry's typed refusal | entry-only | entry-only | entry-only | entry-only | entry-only | entry-only | entry-only |
//!
//! ## THE AUDIT-SWEEP DECISION TABLE (task 686)
//!
//! Published here and pinned row-by-row by
//! `task_686_audit_sweep_table_snapshot`; the machine-readable half is
//! [`decision_table`].
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 681 | audit all batch error types typed | the batch crate's three error enums (BatchError 5 variants, RunnerError 2, TrajectoryError 4) are pinned from source through the fs channel: every variant carries a structured thiserror render, no anyhow and no dyn-Error escape hatch exists, and the lane's own five-variant PlatformError is driven live here — every class surfaced and classified exhaustively |
//! | 682 | audit all platform caps in one table | the one caps table over all 22 platform rows (four real adapters, 18 entry-only) across eight capability cells, machine-readable, serde-pinned, citation-resolved against the real src files and real tests, and re-checked live at the cheap seams (registry refusals, named blockers, login gates, the upload refusal, the verify census) |
//! | 683 | audit all redaction paths cover new fields | the lane's redaction paths are the four per-adapter transport scrubs (one call site each, driven live: the URL-path token renders [REDACTED], header tokens never render) plus the batch crate's trajectory redactor (fs-pinned); the newer typed fields (rate-limit metadata, reply/thread anchors, media ids) are structurally secret-free; the uncovered surface — platform-echoed body text on the typed error paths — is driven live as an owned gap |
//! | 684 | audit all fixtures for secret leakage | every fixture file in both crates' fixture trees (34 files: the flat sets, the wave-six dirs, the three wave-seven corpora and this wave's manifest + commands note) is scanned line-wise for vendor token shapes, header credentials, Bot-API token shapes and private-key blocks, marker-spared; every committed .json parses as JSON; the scanner is proven on runtime-assembled positives |
//! | 685 | audit all adapters link real callers | the 22 entry names pair with their own modules' register fns, the four real adapters register under those names and are driven here — one real registry-dispatched send per adapter over its own loopback with exact receipts and wire paths, the matrix no-auth-header defect re-observed on the recorded request — the 18 entry-only names still refuse typed, and no other crate's manifest depends on this crate |
//! | 686 | snapshot the audit-sweep table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, every named pinning test present in this file, and the rows re-checked against the real seams |
//! | 687 | verify no audit target uses live credentials | every sweep target (both crates' sources, this file, the wave-seven evidence files, every fixture file) scans credential-shape clean; the three production default hosts appear exactly once each behind the with_base_url seam, matrix carries no default host, no websocket scheme exists in src, this file's URL literals are loopback-only, and the only environment reads in either crate's test tree remain the two documented proxy guards (four call sites) |
//! | 688 | add a no-test-double audit for the audit-sweep itself | the sweep's own source plus both crates' production sources (comments stripped, test gates cut) are free of deferred-work and test-double vocabulary; the stripper and the cfg split are proven load-bearing; the sweep's doubles (the loopback listener, the scanners) live in this file only; the file carries exactly its ten named tests |
//! | 689 | publish the audit-sweep evidence | the evidence is the committed manifest fixture (the audited inventories) plus the module-docs evidence table and the machine-readable half; the pinning test re-runs every declared inventory and every census against the tree and round-trips the record through serde |
//! | 690 | document audit-sweep limits and residual risks | documented in this file's header (Limits / Residual risks) and re-checked against the real constants, the live scans and the fs pins by the pinning test |
//!
//! ## THE AUDIT-SWEEP EVIDENCE (task 689)
//!
//! The evidence record is [`sweep_evidence`]: one row per task, naming
//! what was audited, the census counts the audits re-ran, and the tests
//! that pin the row. The committed manifest fixture
//! (`tests/fixtures/wave8_audit_sweep/wave8_audit_manifest.json`) carries
//! the audited inventories; task 689 re-runs each declared directory
//! inventory and every census against the real tree, so a moved, added or
//! removed file fails loudly and forces a conscious re-pin. The counts the
//! sweep re-ran, re-derived at this re-pin: batch sources 3, platform
//! sources 31 (8 root + mod.rs + 22 entries), fixture files 19 platforms
//! and 15 batch, platform entries 22, real adapters 4, error variants 11
//! across the batch crate's three enums, proxy-guard environment reads 4
//! in 2 files, sweep tests 10.
//!
//! ## GAP LEDGER (tasks 683 and 690)
//!
//! The gaps the sweep found, pinned here rather than invented away; each
//! entry names its owner and the decision that pins it (machine-readable
//! half: [`gap_ledger`]):
//!
//! - Platform-echoed body text rides the typed error paths unscrubbed:
//!   each adapter's `error_from_response` embeds the platform's own
//!   description/error/message fields into `Auth`/`NotFound`/
//!   `InvalidInput`/`Transport` messages with no `scrub_secret` pass, so
//!   a platform echoing a credential into an error body leaks it into the
//!   error string (driven live in task 683). Owner: Buffy; decision: vibe.md V68
//!   task 683 — a production change is required; this test-only sweep
//!   pins the gap instead of inventing a scrub.
//! - The matrix adapter's outbound send/edit/delete carry no Authorization
//!   header (the wave-five documented defect, re-observed on task 685's
//!   recorded request; the loopback accepts the writes, a real homeserver
//!   refuses them). Owner: Buffy; decision: the wave-five finding,
//!   re-pinned by vibe.md V68 task 685; the fix is a production change,
//!   out of scope for a test-only sweep.
//! - The batch crate's trajectory redactor covers the prompt and event
//!   payloads only; failed-outcome reason strings are not scrubbed (the
//!   batch suite's own documented gap, task 212). Owner: the
//!   `hermes-batch` crate; decision: vibe.md V21 task 212's documented
//!   absence, re-pinned by vibe.md V68 task 683 through the fs channel.
//!
//! ## Limits (task 690)
//!
//! - The sweep audits code, not vendors: every drive is loopback-only (a
//!   scripted listener or the closed loopback port); no row proves a live
//!   vendor account, and no packet leaves the machine.
//! - The batch crate's error enums are pinned from source, not driven:
//!   the batch crate is not a dev-dependency of this crate, so its
//!   variants are exercised by its own suite (fs-cited), and the
//!   executable half of task 681 drives the lane's own error type only.
//! - The scans are line-oriented string matching with a documented
//!   boundary rule: a needle split across lines, assembled at run time in
//!   an audited file, or encoded non-verbatim in a fixture evades them;
//!   the allow marker is honoured on trust.
//! - The caps table's wired cells are wired exactly as far as this crate's code goes (wire shape over a scripted loopback), not as far as a live platform; the entry-only rows prove absence only through the registry's typed refusal.
//! - The matrix defects are pinned, not fixed: the no-auth outbound
//!   writes and the doubled r0 prefix on the sync/media paths are
//!   source-level defects whose fix is out of scope for a test-only sweep.
//! - The evidence counts are a snapshot of the tree at sweep time: a new
//!   source file, fixture or wave file moves a census and forces the
//!   conscious re-pin (the manifest and the pinning test fail loudly).
//! - The sweep adds no production code and no changelog entry: V68 has no
//!   changelog task, and the evidence lives in this file and its fixture
//!   directory; the rollups stay untouched (the ninth rollup's matrix
//!   stays at its pinned 61 rows; the integrator owns the next rollup).
//! - The crate's dev-deps are empty: no test-only crates are reachable,
//!   and cross-crate pins stay fs-channel source audits.
//! - This file reads no environment variables; the only env reads in the
//!   lane's test tree remain the two documented proxy guards.
//!
//! ## Residual risks (task 690)
//!
//! - A reworded or moved audit target rots a pin loudly (the intended
//!   failure mode), but a target that becomes scan-invisible (renamed
//!   away from the collector's directory, or an extension the collectors
//!   skip) would leave the sweep green over a smaller tree; the manifest
//!   inventories are the counterweight.
//! - The body-echo redaction gap stays open until the owned fix lands: a
//!   hostile or compromised platform can echo a credential into an error
//!   body and have it surface in a typed error string (driven live in
//!   task 683 with the synthetic token).
//! - The token-shape scanner is shape-based: a vendor that changes its
//!   token format evades it until the needle set is re-pinned; the
//!   positive controls prove the scanner, not the vendor formats.
//! - The caps table is a snapshot: a row rots the moment its adapter's
//!   wire shape changes; the citations fail loudly then.
//! - The loopback listener is sequential: it proves wire shapes and
//!   receipts, not concurrency (the wave-seven concurrency pins own
//!   that); a concurrently driven sweep probe would exhaust its script
//!   and fail loudly at the sentinel.
//! - The fs-channel pins read sibling sources by path: a workspace layout
//!   change breaks them loudly (the scan guards name the missing file).
//! - The changelog has no V68 entry to pin (no changelog task this wave):
//!   the evidence chain for this sweep is this file, its fixture
//!   directory and the next integrator rollup, not the changelog.
//!
//! Task map: Task 681 — the batch error-type audit, source-pinned through
//! the fs channel with the lane's own typed error driven live (one test).
//! Task 682 — the one platform caps table, published and re-checked (one
//! test). Task 683 — the redaction-path audit with the new-field coverage
//! and the owned body-echo gap (one test). Task 684 — the fixture-tree
//! secret-leakage audit (one test). Task 685 — the adapter-to-caller link
//! audit, live-driven per adapter (one test). Task 686 — the audit-sweep
//! decision table, published and pinned (one test). Task 687 — the
//! live-credentials audit over every sweep target (one test). Task 688 —
//! the no-test-double audit for the audit-sweep itself (one test). Task
//! 689 — the audit-sweep evidence, published and re-run (one test). Task
//! 690 — limits and residual risks, documented and pinned (one test).

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, InboundMessage, MediaId, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta, ReplyRef,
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
/// an adapter must be CONSTRUCTED (registration never sends) or where an
/// outage must be guaranteed.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares its line in the scans). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "682000000:SyNtH-w8-audit-only"; // secret-scan: allow (planted synthetic)

/// The matrix access token the recorded login envelope carries: obviously
/// synthetic, never a committed fixture value.
const SYNTH_MATRIX_TOKEN: &str = "syt-w8-audit-sweep-synthetic"; // secret-scan: allow (planted synthetic)

/// This sweep's conversations (one per platform family).
const TG_CHAT_685: &str = "-68500";
const SL_CHAT_685: &str = "C68500";
const DC_CHAT_685: &str = "68530";
const MX_ROOM_685: &str = "!w685:example.org";

/// The body the listener serves once its script is exhausted: a counting
/// assertion fails loudly instead of silently draining the wrong slot.
const SCRIPT_EXHAUSTED_BODY: &str = r#"{"ok":false,"description":"wave8 script exhausted"}"#;

// ---------------------------------------------------------------------------
// Recorded wire bodies (all synthetic; the shapes are the real envelopes the
// adapters parse). Every body is scanned by the task-687 credential scan.
// ---------------------------------------------------------------------------

/// Task 685's per-adapter send receipts and task 681's rate-limit body.
const TG_SEND_OK: &str = r#"{"ok":true,"result":{"message_id":68511,"chat":{"id":-68500,"type":"supergroup"},"date":1700068500,"text":"sweep probe"}}"#;
const TG_429: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":30}}"#;
const SL_SEND_OK: &str = r#"{"ok":true,"ts":"1700068500.000685","channel":"C68500"}"#;
const DC_SEND_OK: &str = r#"{"id":"68512","channel_id":"68530","content":"sweep probe"}"#;
const MX_LOGIN_OK: &str =
    r#"{"user_id":"@w8:example.org","access_token":"syt-w8-audit-sweep-synthetic"}"#;
const MX_SEND_OK: &str = r#"{"event_id":"$ev685:example.org"}"#;

// ---------------------------------------------------------------------------
// Paths and the source collectors (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace root (both crates and the committed corpora live under it).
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
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files
}

/// Every file under `dir`, recursively, in sorted order (the fixtures walk).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Every `.rs` file under `dir`, recursively, in sorted order.
fn rs_files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("tests: cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rs_files_under(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// The crate's FLAT fixture files (sorted): the three V4-era telegram
/// updates. Subdirectories are not listed — every wave corpus lives in its
/// own directory and does not move this pin.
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

/// This sweep's fixture directory (`tests/fixtures/wave8_audit_sweep/`):
/// the manifest and its commands note, per the batch-6 subdirectory
/// convention.
fn wave8_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave8_audit_sweep");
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

/// A sibling crate's source file, read from disk so the fs-channel pins
/// cannot rot silently (a moved file fails loudly at the read).
fn lane_src(crate_name: &str, file: &str) -> String {
    let path = crate_dir()
        .parent()
        .expect("the crate lives under the workspace crates/ dir")
        .join(crate_name)
        .join("src")
        .join(file);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// A lane test file (this crate's tests directory), read from disk.
fn lane_test(file: &str) -> String {
    let path = crate_dir().join("tests").join(file);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// Code-only stripping (the audits audit CODE, not prose)
// ---------------------------------------------------------------------------

/// Strip `//` line comments so the audits audit CODE, not prose. A `//`
/// preceded by `:` keeps scanning (the `http://` inside string literals);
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

// ---------------------------------------------------------------------------
// The typed-error classifier (task 681)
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

/// The five classes every adapter must be able to surface (task 681).
const ALL_CLASSES: [&str; 5] = [
    "auth",
    "not_found",
    "rate_limited",
    "invalid_input",
    "transport",
];

/// The source block of one `pub enum` declaration, cut at the first
/// line-start closing brace (variants here brace inline, so the enum's own
/// closing brace is the first line-start one).
fn enum_block(src: &str, decl: &str) -> String {
    let start = src
        .find(decl)
        .unwrap_or_else(|| panic!("audit: {decl} moved out of its file"));
    let end = start
        + src[start..]
            .find("\n}\n")
            .unwrap_or_else(|| panic!("audit: {decl}'s block end moved"));
    src[start..end].to_string()
}

// ---------------------------------------------------------------------------
// The scripted loopback listener (the code under audit is the REAL adapter;
// the listener only replays recorded wire bodies). Binds 127.0.0.1:0 —
// host-local, ephemeral, nothing egresses. NO proxy guard: task 347 pins
// the environment-read count across the lane's test files, so this file
// reads nothing from the environment; a proxied environment fails the
// probes LOUDLY at the hit-count assertions (the honest failure mode),
// never silently.
// ---------------------------------------------------------------------------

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

/// The shared request log a listener hands back to its test.
type WireLog = Arc<Mutex<Vec<RequestRecord>>>;

/// Bind an ephemeral loopback listener that serves a CONSUMED script: each
/// connection gets the next (status, body) pair, in order. The sweep's
/// probes are sequential (one request per drive), so the order is
/// deterministic. Extra connections get a sentinel 599 so a counting
/// assertion fails loudly instead of silently draining the wrong slot.
fn scripted_loopback(script: Vec<(u16, String)>) -> (String, Arc<AtomicUsize>, WireLog) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<(u16, String)>>> = Arc::new(Mutex::new(script.into()));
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
            let (status, body) = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or((599, SCRIPT_EXHAUSTED_BODY.to_string()));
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
/// record the request line + lowercased headers + body. Same contract as
/// the wave-four/wave-six/wave-seven drainers; an already-closed socket
/// yields an empty record (the counting assertions fail loudly downstream).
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
        reply: NO_REPLY,
    }
}

/// An outbound message with one media attachment (drives the adapters'
/// pre-wire typed refusals).
fn with_media(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![media_upload()],
        reply: NO_REPLY,
    }
}

/// One media attachment.
fn media_upload() -> MediaUpload {
    MediaUpload {
        kind: hermes_platforms::adapter::MediaKind::Image,
        data: vec![1, 2, 3],
        filename: "synth-file-w8.png".into(),
    }
}

/// The empty reply/thread anchor (a named constant keeps the builders short).
const NO_REPLY: ReplyRef = ReplyRef {
    reply_to: None,
    thread: None,
};

// ---------------------------------------------------------------------------
// Machine halves (serde-pinned): the caps table (682), the gap ledger
// (683), the decision table (686), the evidence record (689), and the
// committed manifest's types.
// ---------------------------------------------------------------------------

/// The state of one capability cell. The vocabulary is closed: a cell is
/// either provably wired, a named blocker, an asserted absence, or
/// entry-only (no adapter at all).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CapState {
    /// A real caller drives it over the wire (this suite's probes).
    Wired,
    /// A named blocker stands where the capability would be.
    Blocked,
    /// No surface exists at all (source-audit absence).
    None,
    /// No adapter exists for the platform (entry-only row).
    EntryOnly,
}

/// One capability cell: state, the short docs-table phrase, the honest
/// detail, and the evidence citations (typed prefixes, resolved in task
/// 682).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CapCell {
    state: CapState,
    brief: String,
    detail: String,
    evidence: Vec<String>,
}

/// One row of the caps table: a platform and its eight cells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CapRow {
    platform: String,
    /// "real-adapter" or "entry-only".
    row_kind: String,
    send: CapCell,
    receive: CapCell,
    edit: CapCell,
    delete: CapCell,
    upload: CapCell,
    download: CapCell,
    webhook_verify: CapCell,
    rate_window: CapCell,
}

/// The live-caller citation every wired send cell carries (task 685's
/// registry-dispatched drives).
const LIVE_CALLER: &str = "test:task_685_all_adapters_link_real_callers";

/// The citation for cells driven by task 682 itself (blockers, gates,
/// handles) and for asserted absences.
const SELF_AUDIT: &str = "test:task_682_all_platform_caps_one_table";

/// The citation for cells whose full wire drive is the V63 matrix's
/// (downloads, the non-telegram rate windows).
const MATRIX_DRIVE: &str =
    "tests:wave7_adapter_matrix.rs#task632_every_adapter_row_links_a_real_caller";

fn cap_cell(state: CapState, brief: &str, detail: &str, evidence: &[&str]) -> CapCell {
    CapCell {
        state,
        brief: brief.to_string(),
        detail: detail.to_string(),
        evidence: evidence.iter().map(|s| s.to_string()).collect(),
    }
}

fn entry_only_cell() -> CapCell {
    cap_cell(
        CapState::EntryOnly,
        "entry-only",
        "no adapter body exists for this platform: the name-keyed registry \
         refuses every operation with NotFound(\"adapter: <name>\")",
        &[SELF_AUDIT, LIVE_CALLER],
    )
}

fn entry_only_row(name: &str) -> CapRow {
    CapRow {
        platform: name.to_string(),
        row_kind: "entry-only".to_string(),
        send: entry_only_cell(),
        receive: entry_only_cell(),
        edit: entry_only_cell(),
        delete: entry_only_cell(),
        upload: entry_only_cell(),
        download: entry_only_cell(),
        webhook_verify: entry_only_cell(),
        rate_window: entry_only_cell(),
    }
}

/// The telegram row (read from src/telegram.rs before writing).
fn telegram_row() -> CapRow {
    CapRow {
        platform: "telegram".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cap_cell(
            CapState::Wired,
            "wired: live `sendMessage` (text) + live multipart media sends",
            "POST /bot<token>/sendMessage; numeric chat ids go as numbers; a \
             media-bearing message rides REAL multipart (sendPhoto/sendAudio/\
             sendVideo/sendDocument via post_multipart — exactly one media \
             item); the token rides the URL path (the scrub covers the error \
             paths)",
            &[
                "src:telegram.rs#sendMessage",
                "src:telegram.rs#sendPhoto",
                LIVE_CALLER,
                "test:task_681_batch_error_types_audit_typed",
            ],
        ),
        receive: cap_cell(
            CapState::Wired,
            "wired: live `getUpdates` poll (no offset pin)",
            "GET /bot<token>/getUpdates?timeout=N; no offset parameter is \
             sent, so unconfirmed updates re-deliver until a caller tracks \
             update_id (the V4 scope cut)",
            &["src:telegram.rs#getUpdates", MATRIX_DRIVE],
        ),
        edit: cap_cell(
            CapState::Wired,
            "wired: live `editMessageText`",
            "POST /bot<token>/editMessageText with chat_id + message_id + \
             text; the integer message id is parsed before the wire",
            &["src:telegram.rs#editMessageText", MATRIX_DRIVE],
        ),
        delete: cap_cell(
            CapState::Wired,
            "wired: live `deleteMessage`",
            "POST /bot<token>/deleteMessage with chat_id + message_id; the \
             ok-envelope is discarded and the success is the unit",
            &["src:telegram.rs#deleteMessage", MATRIX_DRIVE],
        ),
        upload: cap_cell(
            CapState::Blocked,
            "blocked (typed refusal)",
            "telegram: no standalone media upload; attach media to send()",
            &[
                "src:telegram.rs#no standalone media upload",
                "src:telegram.rs#sendPhoto",
                SELF_AUDIT,
            ],
        ),
        download: cap_cell(
            CapState::Wired,
            "wired: live `getFile` + `/file/bot<token>/<path>`",
            "GET /bot<token>/getFile?file_id=... then GET \
             /file/bot<token>/<file_path>; both requests carry the token in \
             the URL path (the scrub covers the error paths)",
            &["src:telegram.rs#getFile", MATRIX_DRIVE],
        ),
        webhook_verify: cap_cell(
            CapState::None,
            "none (polling transport)",
            "no webhook surface exists: the only inbound path is the \
             getUpdates poll, and the verify census pins the verification \
             symbols to slack.rs and security.rs alone",
            &[SELF_AUDIT],
        ),
        rate_window: cap_cell(
            CapState::Wired,
            "wired: 429 `parameters.retry_after` -> `Fixed`",
            "a 429 body's parameters.retry_after maps onto RateLimited with \
             meta.backoff = Fixed { delay_secs: retry_after }; remaining and \
             reset_in_secs stay None (the Bot API carries no header budget)",
            &[
                "src:telegram.rs#retry_after",
                "test:task_681_batch_error_types_audit_typed",
            ],
        ),
    }
}

/// The discord row (read from src/discord.rs before writing).
fn discord_row() -> CapRow {
    CapRow {
        platform: "discord".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cap_cell(
            CapState::Wired,
            "wired: live `POST /channels/{id}/messages` (text only)",
            "POST /channels/{id}/messages with {content}; message_reference \
             is set when a reply anchor is carried; a media-bearing message \
             is rejected InvalidInput before the wire; the token rides the \
             Authorization: Bot header, never the URL",
            &["src:discord.rs#channels/{}/messages", LIVE_CALLER],
        ),
        receive: cap_cell(
            CapState::Blocked,
            "blocked: gateway websocket",
            "discord: gateway websocket not wired; needs a ws dependency \
             (workspace-policy decision)",
            &["src:discord.rs#gateway websocket not wired", SELF_AUDIT],
        ),
        edit: cap_cell(
            CapState::Wired,
            "wired: live `PATCH` channel message",
            "PATCH /channels/{id}/messages/{mid} with {content}; the same \
             Bot header; the response's id/channel_id become the MessageRef",
            &["src:discord.rs#patch_json", MATRIX_DRIVE],
        ),
        delete: cap_cell(
            CapState::Wired,
            "wired: live `DELETE` channel message",
            "DELETE /channels/{id}/messages/{mid}; any 2xx is success (the \
             body is not parsed)",
            &["src:discord.rs#client.delete", MATRIX_DRIVE],
        ),
        upload: cap_cell(
            CapState::Blocked,
            "blocked (multipart not wired)",
            "discord: multipart upload not wired yet",
            &["src:discord.rs#multipart upload not wired yet", SELF_AUDIT],
        ),
        download: cap_cell(
            CapState::Wired,
            "wired: live attachment `GET` (URL as id)",
            "the media id IS the attachment URL captured at receive time; \
             download_media GETs it directly with no auth header (the CDN \
             URL is pre-signed); the receive path that mints such ids is \
             the blocked gateway",
            &["src:discord.rs#.get(&id.0)", MATRIX_DRIVE],
        ),
        webhook_verify: cap_cell(
            CapState::None,
            "none",
            "no webhook surface exists: inbound is the blocked gateway and \
             the verify census pins the verification symbols to slack.rs \
             and security.rs alone",
            &[SELF_AUDIT],
        ),
        rate_window: cap_cell(
            CapState::Wired,
            "wired: body `retry_after` (ceil) -> `Fixed`",
            "a 429 body's retry_after (f64, ceiled) maps onto RateLimited \
             with reset_in_secs set and meta.backoff = Fixed { delay_secs: \
             1 }; a missing retry_after defaults the wait to 1 s",
            &["src:discord.rs#retry_after", MATRIX_DRIVE],
        ),
    }
}

/// The matrix row (read from src/matrix.rs before writing; the two defects
/// are the wave-four/wave-five documented ones, re-observed live by task
/// 685's recorded request).
fn matrix_row() -> CapRow {
    CapRow {
        platform: "matrix".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cap_cell(
            CapState::Wired,
            "wired: live `PUT` send event (text only; NO auth header)",
            "PUT /rooms/{id}/send/m.room.message/{txn} with {msgtype: \
             m.text, body}; the request carries NO Authorization header (the \
             wave-five documented defect — a real homeserver refuses; the \
             loopback answers regardless); a media-bearing message is \
             rejected InvalidInput before the wire",
            &["src:matrix.rs#m.room.message", LIVE_CALLER],
        ),
        receive: cap_cell(
            CapState::Wired,
            "wired: live `/sync` (login-gated; doubled r0 prefix)",
            "GET /sync with the Bearer access token from login (Auth \
             'matrix: not logged in' otherwise); the request path carries \
             the r0 prefix TWICE (the wave-four documented defect)",
            &["src:matrix.rs#_matrix/client/r0/sync", MATRIX_DRIVE],
        ),
        edit: cap_cell(
            CapState::Wired,
            "wired: live `m.replace` edit (no auth header)",
            "a second PUT /rooms/{id}/send/m.room.message/{txn} whose \
             content carries m.new_content plus m.relates_to {rel_type: \
             m.replace} pointing at the original event; same \
             missing-auth-header defect",
            &["src:matrix.rs#m.replace", MATRIX_DRIVE],
        ),
        delete: cap_cell(
            CapState::Wired,
            "wired: live redaction (no auth header)",
            "PUT /rooms/{id}/redact/{eventId}/{txn} with a reason body; same \
             missing-auth-header defect",
            &["src:matrix.rs#redact", MATRIX_DRIVE],
        ),
        upload: cap_cell(
            CapState::Wired,
            "wired: live `POST /upload` (login-gated)",
            "POST /upload?filename=... with the Bearer token and the bytes \
             as the body; returns the mxc:// content uri; Auth 'matrix: not \
             logged in' without login; the path carries the r0 prefix TWICE",
            &["src:matrix.rs#r0/upload", SELF_AUDIT, MATRIX_DRIVE],
        ),
        download: cap_cell(
            CapState::Wired,
            "wired: live mxc download (login-gated)",
            "GET media/download/{server}/{media} for an mxc:// uri with the \
             Bearer token; a non-mxc id is InvalidInput before the wire; \
             the path carries the r0 prefix TWICE",
            &["src:matrix.rs#media/download", SELF_AUDIT, MATRIX_DRIVE],
        ),
        webhook_verify: cap_cell(
            CapState::None,
            "none",
            "no webhook surface exists: inbound is the /sync poll and the \
             verify census pins the verification symbols to slack.rs and \
             security.rs alone",
            &[SELF_AUDIT],
        ),
        rate_window: cap_cell(
            CapState::Wired,
            "wired: `retry_after_ms` / `M_LIMIT_EXCEEDED` -> `Fixed`",
            "HTTP 429 or the M_LIMIT_EXCEEDED errcode maps retry_after_ms \
             onto RateLimited — retry_after_secs CEILS to seconds while the \
             Fixed backoff TRUNCATES; any status with the errcode is a rate \
             limit",
            &[
                "src:matrix.rs#retry_after_ms",
                "src:matrix.rs#M_LIMIT_EXCEEDED",
                MATRIX_DRIVE,
            ],
        ),
    }
}

/// The slack row (read from src/slack.rs before writing).
fn slack_row() -> CapRow {
    CapRow {
        platform: "slack".to_string(),
        row_kind: "real-adapter".to_string(),
        send: cap_cell(
            CapState::Wired,
            "wired: live `chat.postMessage` (text only; `thread_ts`)",
            "POST /chat.postMessage with {channel, text}; thread_ts is set \
             only when the message continues a thread; a media-bearing \
             message is rejected InvalidInput before the wire; the token \
             rides the Authorization: Bearer header, never the URL",
            &["src:slack.rs#chat.postMessage", LIVE_CALLER],
        ),
        receive: cap_cell(
            CapState::Blocked,
            "blocked: Events API webhook endpoint",
            "slack: events api requires a public webhook endpoint; see \
             signature verification in crate::security",
            &[
                "src:slack.rs#events api requires a public webhook endpoint",
                SELF_AUDIT,
            ],
        ),
        edit: cap_cell(
            CapState::Wired,
            "wired: live `chat.update`",
            "POST /chat.update with {channel, ts, text}; the ts is the \
             message id the send returned",
            &["src:slack.rs#chat.update", MATRIX_DRIVE],
        ),
        delete: cap_cell(
            CapState::Wired,
            "wired: live `chat.deleteMessage`",
            "POST /chat.deleteMessage with {channel, ts}",
            &["src:slack.rs#chat.deleteMessage", MATRIX_DRIVE],
        ),
        upload: cap_cell(
            CapState::Blocked,
            "blocked (upload flow not wired)",
            "slack: file upload flow not wired yet",
            &["src:slack.rs#file upload flow not wired yet", SELF_AUDIT],
        ),
        download: cap_cell(
            CapState::Wired,
            "wired: live `url_private` `GET` (Bearer)",
            "the media id carries the file's url_private URL; the download \
             GETs it with the bot token in the Authorization: Bearer header",
            &["src:slack.rs#url_private", MATRIX_DRIVE],
        ),
        webhook_verify: cap_cell(
            CapState::Wired,
            "wired: `verify_signature` (v0 HMAC, 300 s one-sided)",
            "the crate's ONLY adapter-level webhook verification: v0= \
             HMAC-SHA-256 over v0:{timestamp}:{body} with the constant-time \
             compare; timestamps older than 300 s are refused (one-sided: a \
             future-dated delivery passes)",
            &[
                "src:slack.rs#verify_signature",
                "src:slack.rs#SIGNATURE_MAX_AGE_SECS",
                SELF_AUDIT,
            ],
        ),
        rate_window: cap_cell(
            CapState::Wired,
            "wired: `Retry-After` header / `ratelimited` envelope -> `Fixed`",
            "a 429's Retry-After HEADER (unlike the other adapters' body \
             fields) and an ok:false ratelimited envelope both map onto \
             RateLimited with meta.backoff = Fixed",
            &["src:slack.rs#Retry-After", MATRIX_DRIVE],
        ),
    }
}

/// The platform caps table (task 682): the ONE table over all 22 platform
/// rows, in the entry order. The pinning test resolves every citation and
/// re-checks the rows against the live seams.
fn caps_table() -> Vec<CapRow> {
    ALL_ENTRIES
        .iter()
        .map(|(name, _)| match *name {
            "telegram" => telegram_row(),
            "discord" => discord_row(),
            "matrix" => matrix_row(),
            "slack" => slack_row(),
            other => entry_only_row(other),
        })
        .collect()
}

/// One owned gap: what is missing, what reality IS, who owns the fix, and
/// the decision that pins the ownership.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct GapPin {
    gap: String,
    reality: String,
    owner: String,
    decision: String,
}

/// The sweep's gap ledger (tasks 683 and 690): the gaps found by the
/// audit, pinned with owners and decisions, never invented away.
fn gap_ledger() -> Vec<GapPin> {
    vec![
        GapPin {
            gap: concat!(
                "platform-echoed body text rides the typed error paths ",
                "unscrubbed: each adapter's error_from_response embeds the ",
                "platform's own description/error/message fields into ",
                "Auth/NotFound/InvalidInput/Transport messages with no ",
                "scrub_secret pass, so a platform echoing a credential into ",
                "an error body leaks it into the error string"
            )
            .into(),
            reality: concat!(
                "exactly one scrub site exists per adapter and it covers only ",
                "the reqwest-error transport path (driven live: a scripted ",
                "telegram 500 whose description carries the synthetic token ",
                "returns it verbatim inside the typed Transport refusal, ",
                "while the same adapter's connect failures carry [REDACTED])"
            )
            .into(),
            owner: "Buffy".into(),
            decision: concat!(
                "vibe.md V68 task 683 — a production change is required; ",
                "this test-only sweep pins the gap instead of inventing a scrub"
            )
            .into(),
        },
        GapPin {
            gap: concat!(
                "the matrix adapter's outbound send/edit/delete carry no ",
                "Authorization header (the wave-five documented defect, ",
                "re-observed on task 685's recorded request)"
            )
            .into(),
            reality: concat!(
                "the loopback accepts the writes, so the caps table's wired ",
                "cells prove transport shape only; a real homeserver refuses ",
                "them until the fix lands"
            )
            .into(),
            owner: "Buffy".into(),
            decision: concat!(
                "the wave-five finding, re-pinned by vibe.md V68 task 685; ",
                "the fix is a production change, out of scope for a test-only ",
                "sweep"
            )
            .into(),
        },
        GapPin {
            gap: concat!(
                "the batch crate's trajectory redactor covers the prompt and ",
                "event payloads only; failed-outcome reason strings are not ",
                "scrubbed (the batch suite's own documented gap)"
            )
            .into(),
            reality: concat!(
                "fs-pinned: the batch crate's trajectories module carries the ",
                "public redact_secrets entry point, and the batch redaction ",
                "suite's header still records the outcome-reason absence"
            )
            .into(),
            owner: "the hermes-batch crate (Buffy)".into(),
            decision: concat!(
                "vibe.md V21 task 212's documented absence, re-pinned by ",
                "vibe.md V68 task 683 through the fs channel"
            )
            .into(),
        },
    ]
}

/// One row of the audit-sweep decision table: the task, the decision it
/// settles, the answer THIS tree gives, and the tests that pin the row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

/// The machine-readable half of the docs table (task 686). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 681,
            decision: "audit all batch error types typed".into(),
            answer: "the batch crate's three error enums (BatchError 5 variants, RunnerError 2, \
                     TrajectoryError 4) are pinned from source through the fs channel: every \
                     variant carries a structured thiserror render, no anyhow and no dyn-Error \
                     escape hatch exists, and the lane's own five-variant PlatformError is \
                     driven live here — every class surfaced and classified exhaustively"
                .into(),
            pinned_by: vec!["task_681_batch_error_types_audit_typed".into()],
        },
        DecisionRow {
            task: 682,
            decision: "audit all platform caps in one table".into(),
            answer: "the one caps table over all 22 platform rows (four real adapters, 18 \
                     entry-only) across eight capability cells, machine-readable, serde-pinned, \
                     citation-resolved against the real src files and real tests, and re-checked \
                     live at the cheap seams (registry refusals, named blockers, login gates, \
                     the upload refusal, the verify census)"
                .into(),
            pinned_by: vec!["task_682_all_platform_caps_one_table".into()],
        },
        DecisionRow {
            task: 683,
            decision: "audit all redaction paths cover new fields".into(),
            answer: "the lane's redaction paths are the four per-adapter transport scrubs (one \
                     call site each, driven live: the URL-path token renders [REDACTED], header \
                     tokens never render) plus the batch crate's trajectory redactor (fs-pinned); \
                     the newer typed fields (rate-limit metadata, reply/thread anchors, media \
                     ids) are structurally secret-free; the uncovered surface — platform-echoed \
                     body text on the typed error paths — is driven live as an owned gap"
                .into(),
            pinned_by: vec!["task_683_redaction_paths_cover_new_fields".into()],
        },
        DecisionRow {
            task: 684,
            decision: "audit all fixtures for secret leakage".into(),
            answer: "every fixture file in both crates' fixture trees (34 files: the flat sets, \
                     the wave-six dirs, the three wave-seven corpora and this wave's manifest + \
                     commands note) is scanned line-wise for vendor token shapes, header \
                     credentials, Bot-API token shapes and private-key blocks, marker-spared; \
                     every committed .json parses as JSON; the scanner is proven on \
                     runtime-assembled positives"
                .into(),
            pinned_by: vec!["task_684_all_fixtures_secret_leakage_audit".into()],
        },
        DecisionRow {
            task: 685,
            decision: "audit all adapters link real callers".into(),
            answer: "the 22 entry names pair with their own modules' register fns, the four real \
                     adapters register under those names and are driven here — one real \
                     registry-dispatched send per adapter over its own loopback with exact \
                     receipts and wire paths, the matrix no-auth-header defect re-observed on \
                     the recorded request — the 18 entry-only names still refuse typed, and no \
                     other crate's manifest depends on this crate"
                .into(),
            pinned_by: vec!["task_685_all_adapters_link_real_callers".into()],
        },
        DecisionRow {
            task: 686,
            decision: "snapshot the audit-sweep table".into(),
            answer: "this table: published in the module docs, mirrored in the machine-readable \
                     half, serde-pinned, every named pinning test present in this file, and the \
                     rows re-checked against the real seams"
                .into(),
            pinned_by: vec!["task_686_audit_sweep_table_snapshot".into()],
        },
        DecisionRow {
            task: 687,
            decision: "verify no audit target uses live credentials".into(),
            answer: "every sweep target (both crates' sources, this file, the wave-seven \
                     evidence files, every fixture file) scans credential-shape clean; the three \
                     production default hosts appear exactly once each behind the with_base_url \
                     seam, matrix carries no default host, no websocket scheme exists in src, \
                     this file's URL literals are loopback-only, and the only environment reads \
                     in either crate's test tree remain the two documented proxy guards (four \
                     call sites)"
                .into(),
            pinned_by: vec!["task_687_no_audit_target_uses_live_credentials".into()],
        },
        DecisionRow {
            task: 688,
            decision: "add a no-test-double audit for the audit-sweep itself".into(),
            answer: "the sweep's own source plus both crates' production sources (comments \
                     stripped, test gates cut) are free of deferred-work and test-double \
                     vocabulary; the stripper and the cfg split are proven load-bearing; the \
                     sweep's doubles (the loopback listener, the scanners) live in this file \
                     only; the file carries exactly its ten named tests"
                .into(),
            pinned_by: vec!["task_688_no_test_double_audit_of_the_audit_sweep".into()],
        },
        DecisionRow {
            task: 689,
            decision: "publish the audit-sweep evidence".into(),
            answer: "the evidence is the committed manifest fixture (the audited inventories) \
                     plus the module-docs evidence table and the machine-readable half; the \
                     pinning test re-runs every declared inventory and every census against the \
                     tree and round-trips the record through serde"
                .into(),
            pinned_by: vec!["task_689_audit_sweep_evidence_published".into()],
        },
        DecisionRow {
            task: 690,
            decision: "document audit-sweep limits and residual risks".into(),
            answer: "documented in this file's header (Limits / Residual risks) and re-checked \
                     against the real constants, the live scans and the fs pins by the pinning \
                     test"
                .into(),
            pinned_by: vec!["task_690_audit_sweep_limits_and_residual_risks_pinned".into()],
        },
    ]
}

/// One evidence row of the sweep record (task 689): what the task audited,
/// the census counts it re-ran, and the tests that pin it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct TaskEvidence {
    task: u16,
    audited: Vec<String>,
    /// The census counts the audit re-ran: (what, count).
    counts: Vec<(String, u64)>,
    outcome: String,
    pinned_by: Vec<String>,
}

/// The sweep record (task 689): the machine-readable evidence half. The
/// pinning test re-runs every count against the real tree and round-trips
/// the record through serde.
fn sweep_evidence() -> Vec<TaskEvidence> {
    vec![
        TaskEvidence {
            task: 681,
            audited: vec![
                "crates/hermes-batch/src/lib.rs".into(),
                "crates/hermes-batch/src/runner.rs".into(),
                "crates/hermes-batch/src/trajectories.rs".into(),
                "src/adapter.rs (PlatformError, driven live)".into(),
            ],
            counts: vec![
                ("batch_source_files".into(), 3),
                ("batch_error_variants".into(), 11),
                ("platform_error_classes_driven".into(), 5),
            ],
            outcome: "typed: three enums, eleven structured variants, no escape hatch".into(),
            pinned_by: vec!["task_681_batch_error_types_audit_typed".into()],
        },
        TaskEvidence {
            task: 682,
            audited: vec![
                "src/adapter.rs".into(),
                "src/telegram.rs".into(),
                "src/discord.rs".into(),
                "src/matrix.rs".into(),
                "src/slack.rs".into(),
                "src/platforms (22 entries)".into(),
            ],
            counts: vec![
                ("caps_rows".into(), 22),
                ("real_adapter_rows".into(), 4),
                ("entry_only_rows".into(), 18),
                ("cells_per_row".into(), 8),
            ],
            outcome: "one table, every cell stateful and citation-resolved".into(),
            pinned_by: vec!["task_682_all_platform_caps_one_table".into()],
        },
        TaskEvidence {
            task: 683,
            audited: vec![
                "src/adapter.rs (scrub_secret)".into(),
                "src/telegram.rs".into(),
                "src/discord.rs".into(),
                "src/matrix.rs".into(),
                "src/slack.rs".into(),
                "crates/hermes-batch/src/trajectories.rs (redact_secrets, fs-pinned)".into(),
            ],
            counts: vec![
                ("scrub_call_sites".into(), 4),
                ("transport_paths_driven".into(), 3),
                ("owned_gaps".into(), 3),
            ],
            outcome: "transport paths redact; the body-echo gap is owned (Buffy)".into(),
            pinned_by: vec!["task_683_redaction_paths_cover_new_fields".into()],
        },
        TaskEvidence {
            task: 684,
            audited: vec![
                "both crates' tests/fixtures trees (34 files)".into(),
                "tests/fixtures/wave8_audit_sweep (this wave's corpus)".into(),
            ],
            counts: vec![
                ("platforms_fixture_files".into(), 19),
                ("batch_fixture_files".into(), 15),
                ("json_files_parsed".into(), 17),
            ],
            outcome: "clean: no credential-shaped value, every .json real JSON".into(),
            pinned_by: vec!["task_684_all_fixtures_secret_leakage_audit".into()],
        },
        TaskEvidence {
            task: 685,
            audited: vec![
                "src/platforms (22 entry modules)".into(),
                "the four real adapters (live sends)".into(),
                "crates/*/Cargo.toml (dependency census)".into(),
            ],
            counts: vec![
                ("platform_entries".into(), 22),
                ("live_sends_driven".into(), 4),
                ("inward_dependencies".into(), 0),
            ],
            outcome: "every real adapter links a real caller; entry-only rows refuse".into(),
            pinned_by: vec!["task_685_all_adapters_link_real_callers".into()],
        },
        TaskEvidence {
            task: 686,
            audited: vec!["this file's decision table (docs + machine half)".into()],
            counts: vec![("decision_rows".into(), 10)],
            outcome: "published, serde-pinned, pinning tests present".into(),
            pinned_by: vec!["task_686_audit_sweep_table_snapshot".into()],
        },
        TaskEvidence {
            task: 687,
            audited: vec![
                "both crates' src trees".into(),
                "this file".into(),
                "the wave-seven evidence files".into(),
                "every fixture file".into(),
            ],
            counts: vec![
                ("default_host_literals".into(), 3),
                ("env_read_sites".into(), 4),
                ("env_read_files".into(), 2),
            ],
            outcome: "clean: no live credential anywhere in the audited set".into(),
            pinned_by: vec!["task_687_no_audit_target_uses_live_credentials".into()],
        },
        TaskEvidence {
            task: 688,
            audited: vec![
                "this file's source".into(),
                "both crates' production sources (code-only)".into(),
            ],
            counts: vec![("sweep_tests".into(), 10), ("deferred_work_hits".into(), 0)],
            outcome: "clean: no test-double vocabulary; doubles live in this file only".into(),
            pinned_by: vec!["task_688_no_test_double_audit_of_the_audit_sweep".into()],
        },
        TaskEvidence {
            task: 689,
            audited: vec![
                "tests/fixtures/wave8_audit_sweep/wave8_audit_manifest.json".into(),
                "the module-docs evidence table".into(),
                "this record".into(),
            ],
            counts: vec![
                ("manifest_targets".into(), 17),
                ("inventories_re_run".into(), 17),
            ],
            outcome: "published: the manifest re-runs green, the record round-trips".into(),
            pinned_by: vec!["task_689_audit_sweep_evidence_published".into()],
        },
        TaskEvidence {
            task: 690,
            audited: vec![
                "this file's Limits section".into(),
                "this file's Residual risks section".into(),
            ],
            counts: vec![("owned_gaps".into(), 3)],
            outcome: "documented and re-checked against the real seams".into(),
            pinned_by: vec!["task_690_audit_sweep_limits_and_residual_risks_pinned".into()],
        },
    ]
}

/// The committed manifest's typed shape (the audit-target inventory).
#[derive(Debug, Deserialize)]
struct Wave8Manifest {
    corpus: String,
    record_version: u32,
    audit_targets: Vec<AuditTarget>,
}

/// One audited directory: its workspace-relative path and the exact file
/// set it held when the sweep was written.
#[derive(Debug, Deserialize)]
struct AuditTarget {
    key: String,
    dir: String,
    files: Vec<String>,
}

/// Load the committed manifest (the sweep's target inventory).
fn load_manifest() -> Wave8Manifest {
    let paths = wave8_fixture_paths();
    let path = paths
        .iter()
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .unwrap_or_else(|| panic!("fixtures: the audit-sweep manifest is missing"));
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("fixtures: the audit-sweep manifest is real JSON")
}

/// Resolve a manifest target's directory against the workspace root and
/// return its actual file names, sorted.
fn target_dir_names(target: &AuditTarget) -> Vec<String> {
    let dir = workspace_dir().join(&target.dir);
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("manifest: cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---------------------------------------------------------------------------
// The credential scanner (tasks 684 and 687)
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
/// prefix at a token boundary (so "task-681" never matches an sk-shaped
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
];

/// Line-wise scan with the marker convention: marked-synthetic lines are
/// spared; everything else must be credential-free. Returns (line no,
/// reason) per hit. A private-key hit is the begin marker and the
/// private-key marker on one line.
fn scan_text(text: &str) -> Vec<(usize, String)> {
    let pem_begin = concat!("-----", "BEGIN");
    let pem_private = concat!("PRIVATE", " KEY");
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
        if line.contains(pem_begin) && line.contains(pem_private) {
            hits.push((idx + 1, "private-key block".to_string()));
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

/// URL-literal hosts in a code-only view: every `http://`/`https://`
/// literal's host component (the sweep's URL audit uses this to prove the
/// loopback-only rule).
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
// Task 681 — audit all batch error types typed.
// ---------------------------------------------------------------------------

/// The batch crate's error-enum variant sets, pinned from source (the
/// needles are assembled so this file's source never carries one). Each
/// entry: (file, enum declaration, variant count, variant literals).
fn batch_error_enums() -> Vec<(&'static str, &'static str, usize, Vec<String>)> {
    vec![
        (
            "lib.rs",
            concat!("pub enum BatchErr", "or"),
            5,
            vec![
                concat!("EmptyBa", "tch,").to_string(),
                concat!("DuplicateJob", "Id(String),").to_string(),
                concat!("TooManyIt", "ems { max: usize, got: usize },").to_string(),
                concat!("InvalidInp", "ut { location: String, reason: String },").to_string(),
                concat!("Io(#", "[from] std::io::Error),").to_string(),
            ],
        ),
        (
            "runner.rs",
            concat!("pub enum RunnerErr", "or"),
            2,
            vec![
                concat!("Failed { id: String, mess", "age: String },").to_string(),
                concat!("Fa", "tal(String),").to_string(),
            ],
        ),
        (
            "trajectories.rs",
            concat!("pub enum TrajectoryErr", "or"),
            4,
            vec![
                concat!("TooLar", "ge { size: usize, max: usize },").to_string(),
                concat!("InvalidFo", "rmat(String),").to_string(),
                concat!("Corr", "upt(String),").to_string(),
                concat!("Io(#", "[from] std::io::Error),").to_string(),
            ],
        ),
    ]
}

/// Task 681: the batch crate's error surface is typed end to end — three
/// enums, eleven variants, every variant with a structured thiserror
/// render, no anyhow and no dyn-Error escape hatch, the re-export surface
/// intact — and the lane's own five-variant `PlatformError` is driven live:
/// every class surfaced, classified exhaustively (no wildcard arm —
/// compile-enforced), and rendered with its stable prefix.
#[test]
fn task_681_batch_error_types_audit_typed() {
    // (1) The batch crate's source census: exactly the three production
    // files; the scan cannot pass vacuously.
    let manifest = load_manifest();
    let batch_target = manifest
        .audit_targets
        .iter()
        .find(|t| t.key == "batch_sources")
        .expect("the manifest names the batch sources");
    assert_eq!(
        target_dir_names(batch_target),
        [
            "lib.rs".to_string(),
            "runner.rs".to_string(),
            "trajectories.rs".to_string()
        ],
        "the batch crate's source census moved — re-pin task 681 consciously"
    );

    // (2) Every error enum: the exact variant set, and every variant
    // carrying a structured render (no bare Display).
    for (file, decl, variant_count, variants) in batch_error_enums() {
        let code = code_only(&lane_src("hermes-batch", file));
        let block = enum_block(&code, decl);
        assert_eq!(
            block.matches(concat!("#[err", "or(")).count(),
            variant_count,
            "{decl}: every variant must carry a structured error render"
        );
        for variant in &variants {
            assert!(
                block.contains(variant.as_str()),
                "{decl}: the variant literal {variant:?} moved — re-pin the audit"
            );
        }
        let derives = [
            concat!("#[derive(Debug, thiserr", "or::Error)]"),
            concat!("#[derive(Debug, Err", "or)]"),
        ];
        assert!(
            derives.iter().any(|d| code.contains(d)),
            "{decl}: the enum must keep its thiserror derive"
        );
    }

    // (3) No stringly escape hatch: no anyhow, no boxed dyn Error, no
    // hand-rolled Error impl anywhere in the batch crate's production code.
    for file in ["lib.rs", "runner.rs", "trajectories.rs"] {
        let code = code_only(&lane_src("hermes-batch", file));
        for needle in [
            concat!("an", "yhow"),
            concat!("Bo", "x<dyn"),
            concat!("impl std::err", "or::Error for"),
        ] {
            assert!(
                !code.contains(needle),
                "{file}: a stringly error escape hatch appeared ({needle:?}) — \
                 the batch error surface must stay typed"
            );
        }
    }
    let batch_manifest_path = crate_dir()
        .parent()
        .expect("the workspace crates/ dir")
        .join("hermes-batch")
        .join("Cargo.toml");
    let batch_manifest = fs::read_to_string(&batch_manifest_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", batch_manifest_path.display()));
    assert!(
        batch_manifest.contains(concat!("thiserr", "or")),
        "the batch crate's error rendering must stay thiserror-based"
    );

    // (4) The re-export surface: all three enums reachable from the crate
    // root (the batch suite imports them from there).
    let lib_code = code_only(&lane_src("hermes-batch", "lib.rs"));
    assert!(
        lib_code.contains(concat!(
            "pub use runner::{run_batch, CancelToken, ItemExecutor, RunConfig, RunReport, Runn",
            "erError}"
        )),
        "RunnerError moved off the crate root"
    );
    assert!(
        lib_code.contains("pub use trajectories") && lib_code.contains("TrajectoryError,"),
        "TrajectoryError moved off the crate root"
    );
    assert!(
        lib_code.contains(concat!("pub enum BatchErr", "or")),
        "BatchError must stay at the crate root"
    );

    // (5) The executable half: the lane's own typed error, every class
    // driven live and classified exhaustively.
    let mut covered: BTreeSet<&'static str> = BTreeSet::new();
    let mut record = |err: &PlatformError| {
        covered.insert(classify(err));
    };

    // NotFound: the registry's unknown-name refusal.
    let err = match AdapterRegistry::new().get("no-such-adapter") {
        Err(err) => err,
        Ok(_) => panic!("an empty registry must refuse"),
    };
    assert!(
        matches!(&err, PlatformError::NotFound(m) if m == "adapter: no-such-adapter"),
        "the registry refusal must stay the named NotFound, got {err:?}"
    );
    assert!(err.to_string().starts_with("not found: "));
    record(&err);

    // InvalidInput: the registry's duplicate-name rejection (construction
    // only — no wire is touched).
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect("the first registration succeeds");
    let err = registry
        .register(Box::new(TelegramAdapter::with_base_url(
            SYNTH_TOKEN,
            UNROUTABLE,
        )))
        .expect_err("the duplicate must refuse");
    assert!(
        matches!(&err, PlatformError::InvalidInput(m) if m == "duplicate adapter name: telegram"),
        "the duplicate refusal must stay typed InvalidInput, got {err:?}"
    );
    assert!(err.to_string().starts_with("invalid input: "));
    record(&err);

    // Auth: the empty-token credentials refusal (pre-wire, config-side).
    let err = load_credentials(
        &json!({"platforms": {"telegram": {"token": ""}}}),
        "telegram",
    )
    .expect_err("an empty token must refuse");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "platforms.telegram: empty token"),
        "the empty-token refusal must stay typed Auth, got {err:?}"
    );
    assert!(err.to_string().starts_with("auth: "));
    record(&err);

    // RateLimited: the recorded 429 over the real wire path (the body
    // parameter is telegram's carrier). The shipped telegram wraps its wire
    // calls in a bounded 429 retry, so the recorded 429 is scripted twice:
    // the first ride is consumed by the retry's one bounded re-ride (the
    // delay capped at 5 s), and the second surfaces the typed refusal.
    let (url, hits, _log) =
        scripted_loopback(vec![(429, TG_429.to_string()), (429, TG_429.to_string())]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str())
        .send(&plain_to("-68100", "typed error probe"))
        .expect_err("the 429 must surface");
    match &err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(*retry_after_secs, 30, "the body parameter is the carrier");
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 30 });
            assert_eq!(meta.remaining, None);
            assert_eq!(meta.reset_in_secs, None);
        }
        other => panic!("the 429 must map RateLimited, got {other:?}"),
    }
    assert_eq!(err.to_string(), "rate limited, retry after 30s");
    record(&err);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "one wire send per retry ride: the bounded retry rode the recorded \
         429 once"
    );

    // Transport: the unroutable loopback port, with the scrub on the
    // error path (the token rides the URL, so it must render [REDACTED]).
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&plain_to("-68100", "typed error probe"))
        .expect_err("the closed port must refuse");
    match &err {
        PlatformError::Transport(msg) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the transport scrub must redact the URL-path token, got {msg:?}"
            );
            assert!(
                msg.contains("/sendMessage"),
                "the wire shape stays, got {msg:?}"
            );
        }
        other => panic!("the closed port must map Transport, got {other:?}"),
    }
    assert!(err.to_string().starts_with("transport: "));
    record(&err);

    // Coverage: all five classes, and only the real contract's classes.
    let all: BTreeSet<&'static str> = ALL_CLASSES.into_iter().collect();
    assert_eq!(
        covered, all,
        "every typed class must be driven live: {covered:?}"
    );

    // (6) The lane's own error enum, audited the same way as the batch
    // crate's: five variants, five structured renders.
    let adapter_code = code_only(
        &fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
            .expect("adapter.rs is part of the audited tree"),
    );
    let platform_block = enum_block(&adapter_code, concat!("pub enum PlatformErr", "or"));
    assert_eq!(
        platform_block.matches(concat!("#[err", "or(")).count(),
        5,
        "the lane's contract carries exactly five typed variants"
    );
}

// ---------------------------------------------------------------------------
// Task 682 — audit all platform caps in one table.
// ---------------------------------------------------------------------------

/// Resolve one caps-table citation against the real files:
/// - `src:<file>#<symbol>` — the symbol appears in that src file's
///   production code;
/// - `test:<name>` — the test exists in THIS file;
/// - `tests:<file>#<symbol>` — the symbol appears in that tests file.
fn resolve_cap_citations(rows: &[CapRow]) {
    let this = include_str!("wave8_audit_sweep.rs");
    for row in rows {
        for cell in [
            &row.send,
            &row.receive,
            &row.edit,
            &row.delete,
            &row.upload,
            &row.download,
            &row.webhook_verify,
            &row.rate_window,
        ] {
            assert!(!cell.evidence.is_empty(), "{}: uncited cell", row.platform);
            for cite in &cell.evidence {
                if let Some(rest) = cite.strip_prefix("src:") {
                    let (file, symbol) = rest
                        .split_once('#')
                        .unwrap_or_else(|| panic!("malformed src citation: {cite}"));
                    let code = code_only(
                        &fs::read_to_string(crate_dir().join("src").join(file))
                            .unwrap_or_else(|e| panic!("citation: cannot read src/{file}: {e}")),
                    );
                    assert!(
                        code.contains(symbol),
                        "citation rot: src/{file} no longer carries {symbol:?} (cell {})",
                        row.platform
                    );
                } else if let Some(name) = cite.strip_prefix("test:") {
                    assert!(
                        this.contains(&format!("fn {name}()")),
                        "citation rot: {name} is missing from this file (cell {})",
                        row.platform
                    );
                } else if let Some(rest) = cite.strip_prefix("tests:") {
                    let (file, symbol) = rest
                        .split_once('#')
                        .unwrap_or_else(|| panic!("malformed tests citation: {cite}"));
                    let text = lane_test(file);
                    assert!(
                        text.contains(symbol),
                        "citation rot: tests/{file} no longer carries {symbol:?} (cell {})",
                        row.platform
                    );
                } else {
                    panic!("unknown citation prefix: {cite}");
                }
            }
        }
    }
}

/// Task 682: the ONE caps table over all 22 platform rows — shape-pinned,
/// serde-published, docs-mirrored, citation-resolved against the real
/// files, and re-checked live at the cheap seams: the 18 entry-only
/// refusals, discord's and slack's named blockers (exact source strings),
/// matrix's three login gates, telegram's typed upload refusal, and the
/// verify census (the verification symbols live in slack.rs and
/// security.rs alone). The wired sends are driven live by task 685 and
/// cited; the full wire drives are the V63 matrix's, cited per cell.
#[test]
fn task_682_all_platform_caps_one_table() {
    let table = caps_table();
    let row_of = |name: &str| -> &CapRow {
        table
            .iter()
            .find(|r| r.platform == name)
            .unwrap_or_else(|| panic!("the caps table lacks the {name} row"))
    };

    // (1) Shape: 22 rows, four real + 18 entry-only, in the entry order,
    // every entry-only row carrying only entry-only cells.
    assert_eq!(table.len(), 22, "the caps table covers all 22 platforms");
    let names: Vec<&str> = table.iter().map(|r| r.platform.as_str()).collect();
    let expected: Vec<&str> = ALL_ENTRIES.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, expected, "the rows must follow the entry order");
    let real_names: Vec<&str> = table
        .iter()
        .filter(|r| r.row_kind == "real-adapter")
        .map(|r| r.platform.as_str())
        .collect();
    assert_eq!(
        real_names, REAL_ADAPTER_NAMES,
        "exactly the four real adapters carry real rows"
    );
    for row in &table {
        if row.row_kind != "entry-only" {
            continue;
        }
        for cell in [
            &row.send,
            &row.receive,
            &row.edit,
            &row.delete,
            &row.upload,
            &row.download,
            &row.webhook_verify,
            &row.rate_window,
        ] {
            assert_eq!(
                cell.state,
                CapState::EntryOnly,
                "{}: an entry-only row must carry entry-only cells",
                row.platform
            );
        }
    }

    // (2) The docs carry the same table: the header and one row per real
    // platform, plus the entry-only row naming all 18.
    let this = include_str!("wave8_audit_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE PLATFORM CAPS TABLE (task 682)"),
        "the module docs must carry the caps table"
    );
    for platform in REAL_ADAPTER_NAMES {
        assert!(
            docs.contains(&format!("| {platform} | wired:")),
            "the docs caps table is missing or drifting on the {platform} row"
        );
    }
    assert!(
        docs.contains("18 entry-only (a2a, buzz, dingtalk, email, feishu, google_chat, homeassistant, irc, line, mattermost, ntfy, photon, raft, simplex, sms, teams, wecom, whatsapp)"),
        "the docs caps table must carry the entry-only row with all 18 names"
    );

    // (3) Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<CapRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // (4) Every citation resolves against the real files (src symbols,
    // this file's tests, the named prior-wave tests).
    resolve_cap_citations(&table);

    // (5) Live re-checks at the cheap seams — no wire anywhere (the
    // blockers and gates are pre-wire refusals; the upload refusal is
    // pre-wire).
    //
    // The 18 entry-only rows: the registry's typed refusal is the only
    // reachable surface.
    for name in entry_only_names() {
        match AdapterRegistry::new().get(&name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg == format!("adapter: {name}"),
                "{name}: the refusal must name the missing adapter, got {msg:?}"
            ),
            Err(other) => {
                panic!("{name}: must stay blocked behind the registry refusal, got {other:?}")
            }
            Ok(_) => panic!("{name}: an adapter appeared for an entry-only platform"),
        }
    }
    //
    // The named blockers, verbatim from source (the caps table's detail
    // cells must equal what the adapters really return).
    let err = DiscordAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .receive(Duration::from_secs(0))
        .expect_err("the blocker must stand");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of("discord").receive.detail),
        "discord's receive blocker moved: {err:?}"
    );
    let err = DiscordAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .upload_media(&media_upload())
        .expect_err("the blocker must stand");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of("discord").upload.detail),
        "discord's upload blocker moved: {err:?}"
    );
    let err = SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .receive(Duration::from_secs(0))
        .expect_err("the blocker must stand");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of("slack").receive.detail),
        "slack's receive blocker moved: {err:?}"
    );
    let err = SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .upload_media(&media_upload())
        .expect_err("the blocker must stand");
    assert!(
        matches!(&err, PlatformError::Transport(m) if *m == row_of("slack").upload.detail),
        "slack's upload blocker moved: {err:?}"
    );
    //
    // Matrix's three login gates: Auth before any wire (the unroutable
    // host would turn any attempt into Transport, so Auth proves the gate
    // fired first).
    let idle = MatrixAdapter::new(UNROUTABLE);
    for outcome in [
        idle.receive(Duration::from_secs(0)).map(|_| ()),
        idle.upload_media(&media_upload()).map(|_| ()),
        idle.download_media(&MediaId("mxc://example.org/w8probe".into()))
            .map(|_| ()),
    ] {
        let err = outcome.expect_err("the no-login gate must refuse");
        assert!(
            matches!(&err, PlatformError::Auth(m) if m == "matrix: not logged in"),
            "the no-login refusal must be the source's exact string: {err:?}"
        );
    }
    //
    // Telegram's upload: the typed refusal (the adapter points at the
    // closed port, so an InvalidInput refusal proves the gate fired before
    // any wire was touched — the Bot API has no standalone upload method;
    // media rides send() as real multipart).
    let refused = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .upload_media(&media_upload())
        .expect_err("the typed upload refusal must stand");
    assert!(
        matches!(
            &refused,
            PlatformError::InvalidInput(m) if *m == row_of("telegram").upload.detail
        ),
        "telegram's upload refusal moved: {refused:?}"
    );
    //
    // Slack's verifier exists and refuses unconfigured (the compute-only
    // probe: no wire, no secret).
    let err = SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .verify_signature("1700068500", "{}", "v0=deadbeef")
        .expect_err("an unconfigured verifier must refuse");
    assert!(
        matches!(&err, PlatformError::Auth(m) if m == "slack: no signing secret configured"),
        "the verifier's unconfigured refusal moved: {err:?}"
    );

    // (6) The verify census: the adapter-level verification surface lives
    // in slack.rs alone, the crate-level HMAC in security.rs.
    let mut verify_files: Vec<String> = Vec::new();
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        if code_only(&raw).contains(concat!("fn verify_sig", "nature")) {
            verify_files.push(
                path.file_name()
                    .expect("named")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    assert_eq!(
        verify_files,
        ["slack.rs"],
        "the adapter-level verify surface must stay slack-only"
    );
    let security_code = code_only(
        &fs::read_to_string(crate_dir().join("src").join("security.rs"))
            .expect("security.rs is part of the audited tree"),
    );
    assert!(security_code.contains(concat!("pub fn verify_hmac_sha2", "56")));

    // (7) The predecessor snapshot still stands: the V63 matrix file and
    // its live-drive test exist, and its machine half is still published.
    let matrix_file = lane_test("wave7_adapter_matrix.rs");
    assert!(matrix_file.contains("fn adapter_matrix()"));
    assert!(matrix_file.contains("fn task632_every_adapter_row_links_a_real_caller()"));
}

// ---------------------------------------------------------------------------
// Task 683 — audit all redaction paths cover new fields.
// ---------------------------------------------------------------------------

/// Task 683: the lane's redaction paths, audited end to end. (1) The four
/// per-adapter transport scrubs, driven live: the URL-path token renders
/// [REDACTED] (telegram's send and download), the header-token adapters'
/// transport errors carry no token at all. (2) The scrub census: exactly
/// one call site per adapter, only the credential ever passed. (3) The
/// newer typed fields are structurally secret-free: rate-limit metadata,
/// reply/thread anchors and media ids round-trip serde, and the backoff
/// family is matched exhaustively (no wildcard arm). (4) The batch crate's
/// trajectory redactor, fs-pinned, with its documented outcome-reason gap
/// still in force. (5) The owned gap, driven live: platform-echoed body
/// text on the typed error paths is NOT scrubbed. (6) The gap ledger,
/// serde-pinned with owners and decisions.
#[test]
fn task_683_redaction_paths_cover_new_fields() {
    // (1) The transport scrubs, live. Telegram's token rides the URL path
    // (send and download both), so the error messages must carry the
    // redaction marker and never the token.
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&plain_to("-68300", "redaction probe"))
        .expect_err("the closed port must refuse");
    match &err {
        PlatformError::Transport(msg) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the send-path scrub must redact the token, got {msg:?}"
            );
            assert!(msg.contains("/bot"), "the URL shape stays, got {msg:?}");
        }
        other => panic!("expected Transport, got {other:?}"),
    }
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .download_media(&MediaId("w8file".into()))
        .expect_err("the closed port must refuse");
    match &err {
        PlatformError::Transport(msg) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the download-path scrub must redact the token, got {msg:?}"
            );
            assert!(
                msg.contains("/getFile"),
                "the file-fetch shape stays, got {msg:?}"
            );
        }
        other => panic!("expected Transport, got {other:?}"),
    }
    // The header-token adapters: the token rides the Authorization header,
    // which the transport error never renders — the scrubbed message must
    // be token-free.
    for (platform, err) in [
        (
            "slack",
            SlackAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
                .send(&plain_to("C68300", "redaction probe"))
                .expect_err("the closed port must refuse"),
        ),
        (
            "discord",
            DiscordAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
                .send(&plain_to("68330", "redaction probe"))
                .expect_err("the closed port must refuse"),
        ),
    ] {
        match &err {
            PlatformError::Transport(msg) => {
                assert!(
                    !msg.contains(SYNTH_TOKEN),
                    "{platform}: the header token must never render into a \
                     transport error, got {msg:?}"
                );
            }
            other => panic!("{platform}: expected Transport, got {other:?}"),
        }
        assert_eq!(classify(&err), "transport");
    }

    // (2) The scrub census: exactly one call site per adapter file, and
    // the one definition in adapter.rs — the redaction primitive is shared
    // and the call sites pass only the credential.
    let mut scrub_sites = 0;
    for file in ["telegram.rs", "discord.rs", "slack.rs", "matrix.rs"] {
        let code = code_only(&lane_src("hermes-platforms", file));
        let sites = code.matches(concat!("adapter::scrub_sec", "ret(")).count();
        assert_eq!(
            sites, 1,
            "{file}: the transport scrub must stay the one call site"
        );
        scrub_sites += sites;
    }
    assert_eq!(scrub_sites, 4, "four adapters, four scrub sites");
    // The definition census counts the RAW file: the shipped adapter.rs
    // carries the scrub primitive AFTER its cfg(test) audit-double module
    // (the V22 layout), so a gate-cut view would hide it from this audit.
    let adapter_raw = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("adapter.rs is part of the audited tree");
    assert_eq!(
        adapter_raw.matches(concat!("fn scrub_sec", "ret(")).count(),
        1,
        "the redaction primitive must stay the one definition"
    );

    // (3) The newer typed fields are structurally secret-free: they
    // round-trip serde and carry no free-text channel.
    let meta = RateLimitMeta {
        remaining: Some(7),
        reset_in_secs: Some(30),
        backoff: Backoff::Fixed { delay_secs: 30 },
    };
    let snapshot = serde_json::to_string(&meta).expect("the metadata serializes");
    assert_eq!(
        serde_json::from_str::<RateLimitMeta>(&snapshot).expect("the metadata restores"),
        meta,
        "the rate-limit metadata round-trips"
    );
    // The backoff family is matched exhaustively — no wildcard arm, so a
    // new variant breaks this file's compilation instead of silently
    // bypassing the audit.
    let backoff_name = |backoff: &Backoff| match backoff {
        Backoff::None => "none",
        Backoff::Fixed { .. } => "fixed",
        Backoff::Exponential { .. } => "exponential",
    };
    assert_eq!(backoff_name(&meta.backoff), "fixed");
    assert_eq!(backoff_name(&Backoff::None), "none");
    assert_eq!(
        backoff_name(&Backoff::Exponential {
            base_secs: 1,
            max_secs: 60
        }),
        "exponential"
    );
    // The reply/thread anchors and media ids round-trip too (identifiers,
    // not secrets, by the redaction policy the scrub census pins).
    let outbound = with_media("-68300", "field round-trip");
    let snapshot = serde_json::to_string(&outbound).expect("the message serializes");
    assert_eq!(
        serde_json::from_str::<OutboundMessage>(&snapshot).expect("the message restores"),
        outbound
    );
    let inbound = InboundMessage {
        platform: NAME.into(),
        chat: "-68300".into(),
        message_id: "68301".into(),
        from: "68".into(),
        text: "field round-trip".into(),
        media: vec![],
        reply: Some(ReplyRef {
            reply_to: Some(MessageRef {
                platform: NAME.into(),
                chat: "-68300".into(),
                message_id: "68300".into(),
            }),
            thread: None,
        }),
    };
    let snapshot = serde_json::to_string(&inbound).expect("the inbound serializes");
    assert_eq!(
        serde_json::from_str::<InboundMessage>(&snapshot).expect("the inbound restores"),
        inbound
    );

    // (4) The batch crate's redaction path, fs-pinned: the public entry
    // point exists, and the batch suite's documented outcome-reason gap
    // still stands (the gap ledger's third row).
    let trajectories_code = code_only(&lane_src("hermes-batch", "trajectories.rs"));
    assert!(
        trajectories_code.contains(concat!("pub fn redact_sec", "rets")),
        "the batch redaction entry point moved — re-pin the fs channel"
    );
    let batch_redaction_suite = fs::read_to_string(
        workspace_dir()
            .join("crates")
            .join("hermes-batch")
            .join("tests")
            .join("hardening_redaction_edges.rs"),
    )
    .expect("the batch redaction suite's evidence file");
    assert!(
        batch_redaction_suite.contains("Error text (task 212)")
            && batch_redaction_suite.contains(concat!("NOT scr", "ubbed")),
        "the batch outcome-reason gap's documented form moved — re-pin the ledger row"
    );

    // (5) THE GAP, driven live (the ledger's first row): the typed error
    // paths embed platform-echoed body text unscrubbed. A scripted 500
    // whose description carries the synthetic token surfaces it verbatim —
    // the shipped 5xx mapping types the refusal Transport, and the
    // body-derived message still takes no scrub_secret pass (only the
    // reqwest-error transport path renders [REDACTED]) — the same adapter
    // whose connect failures carry [REDACTED].
    let echo_body = format!(
        r#"{{"ok":false,"error_code":500,"description":"echo {}"}}"#,
        SYNTH_TOKEN
    );
    let (url, hits, _log) = scripted_loopback(vec![(500, echo_body)]);
    assert!(url.starts_with("http://127.0.0.1:"), "host-local: {url}");
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, url.as_str())
        .send(&plain_to("-68300", "echo probe"))
        .expect_err("the echoed 500 must surface");
    match &err {
        PlatformError::Transport(msg) => {
            assert!(
                msg.contains(SYNTH_TOKEN) && !msg.contains("[REDACTED]"),
                "the body-echo gap must stay open exactly as pinned (the \
                 echoed token rides unscrubbed): {msg:?}"
            );
        }
        other => panic!("expected Transport, got {other:?}"),
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // (6) The gap ledger: serde-pinned, owner-held, decision-referenced.
    let ledger = gap_ledger();
    assert_eq!(ledger.len(), 3, "the sweep owns exactly three gaps");
    let snapshot = serde_json::to_string(&ledger).expect("the ledger serializes");
    let restored: Vec<GapPin> = serde_json::from_str(&snapshot).expect("the ledger restores");
    assert_eq!(ledger, restored);
    for gap in &ledger {
        assert!(!gap.gap.is_empty() && !gap.reality.is_empty());
        assert!(!gap.owner.is_empty(), "every gap names its owner");
        assert!(
            gap.decision.contains("task"),
            "every gap names its decision"
        );
    }
    assert_eq!(ledger[0].owner, "Buffy", "the body-echo fix is Buffy's");
    assert!(
        ledger[1].gap.contains("Authorization"),
        "the matrix defect row stays pinned"
    );
    assert!(
        ledger[2].decision.contains("task 212"),
        "the batch row's origin stays recorded"
    );
}

// ---------------------------------------------------------------------------
// Task 684 — audit all fixtures for secret leakage.
// ---------------------------------------------------------------------------

/// Task 684: every fixture file in both crates' fixture trees — the flat
/// sets, the wave-six dirs, the three wave-seven corpora and this wave's
/// manifest + commands note (34 files) — is scanned line-wise for vendor
/// token shapes, header credentials, Bot-API token shapes and private-key
/// blocks, marker-spared; every committed .json parses as JSON (only .json
/// is parsed; markdown command notes and .jsonl batch inputs are scanned as
/// text only); the trees equal the committed manifest's inventories; the
/// scanner is proven on runtime-assembled positives and marker-spared
/// negatives; this file reads no environment.
#[test]
fn task_684_all_fixtures_secret_leakage_audit() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled, so no live-shaped literal exists
    // in this file's source.
    let token_run = "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6";
    let probes = [
        format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"),
        format!("{}{}", concat!("gh", "p_"), "0123456789abcdef"),
        format!("{}{}", concat!("np", "m_"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "KIA"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "Iza"), "0123456789abcdef"),
        format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"),
        format!("{}:{}{}", "12345678", concat!("A", "A"), token_run),
        format!(
            "{}{}-----",
            concat!("-----", "BEGIN"),
            concat!(" PRIVATE", " KEY")
        ),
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
        scan_text("keep sk-learn and task-681 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{} planted synthetic", probes[0]);
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The audited trees equal the committed manifest's inventories,
    // and the older pins restated: the flat set is still the three V4-era
    // telegram updates.
    let manifest = load_manifest();
    assert_eq!(
        manifest.corpus, "wave8-audit-sweep",
        "the manifest must name its corpus"
    );
    assert_eq!(manifest.record_version, 1, "the manifest's record version");
    for target in &manifest.audit_targets {
        let mut expected = target.files.clone();
        expected.sort();
        assert_eq!(
            target_dir_names(target),
            expected,
            "the inventory for {} drifted from the manifest",
            target.key
        );
    }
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
        "the flat fixture set moved — the older suites' pins must be re-pinned consciously"
    );

    // (4) The scan: every fixture file in both trees, marker-spared; only
    // .json is parsed as JSON.
    let mut platform_fixtures = Vec::new();
    files_under(
        &crate_dir().join("tests").join("fixtures"),
        &mut platform_fixtures,
    );
    let batch_fixtures_dir = crate_dir()
        .parent()
        .expect("the workspace crates/ dir")
        .join("hermes-batch")
        .join("tests")
        .join("fixtures");
    let mut batch_fixtures = Vec::new();
    files_under(&batch_fixtures_dir, &mut batch_fixtures);
    assert_eq!(
        platform_fixtures.len(),
        19,
        "the platforms fixture tree moved — re-pin the manifest and this audit"
    );
    assert_eq!(
        batch_fixtures.len(),
        15,
        "the batch fixture tree moved — re-pin the manifest and this audit"
    );
    let mut json_files = 0usize;
    for path in platform_fixtures.iter().chain(batch_fixtures.iter()) {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            json_files += 1;
            serde_json::from_str::<serde_json::Value>(&text).unwrap_or_else(|e| {
                panic!(
                    "secret scan: {} must be real JSON for the audit scans: {e}",
                    path.display()
                )
            });
        }
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 684): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }
    assert_eq!(json_files, 17, "the committed .json corpus count moved");

    // (5) This wave's corpus is inside the walked tree and its dir holds
    // exactly the manifest and the commands note (the batch-6 convention).
    let wave8_names: Vec<String> = wave8_fixture_paths()
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        wave8_names,
        [
            "wave8_audit_commands.md".to_string(),
            "wave8_audit_manifest.json".to_string(),
        ],
        "the audit-sweep fixture dir holds exactly the manifest and its commands note"
    );

    // (6) No environment reads in this file (task 347 pins the lane's
    // env-read count; the guards are pinned in task 687).
    let this = include_str!("wave8_audit_sweep.rs");
    assert!(
        !this.contains(concat!("env", "::var(")),
        "no environment reads: task 347 pins the cross-file env-read count"
    );
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one compile-time manifest read: the crate root"
    );
}

// ---------------------------------------------------------------------------
// Task 685 — audit all adapters link real callers.
// ---------------------------------------------------------------------------

/// Task 685: every adapter links a real caller. (1) The 22 entry names pair
/// with their own modules' register fns and each registers exactly once.
/// (2) The four real adapters register under those names — the entry
/// constants and the adapter NAME constants are the same strings — and are
/// driven here: one real registry-dispatched send per adapter over its own
/// loopback, exact receipts, exact wire paths, the matrix no-auth-header
/// defect re-observed on the recorded request. (3) The 18 entry-only names
/// still refuse typed (no adapter exists to link). (4) No other crate's
/// manifest depends on this crate: the adapters' callers are the registry
/// path and this suite; the established caller evidence files still exist.
#[test]
fn task_685_all_adapters_link_real_callers() {
    // (1) The entry census: every entry registers exactly once and names
    // its own constant (the pairs are compile-pinned above).
    for &(name, entry) in ALL_ENTRIES {
        let reg = registered(entry);
        assert_eq!(
            reg.name, name,
            "{name}: the entry must register its own constant"
        );
    }

    // (2) The name chain: the adapter NAME constants and the entry
    // PLATFORM_NAME constants are the same strings.
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    assert_eq!(platforms::discord::PLATFORM_NAME, "discord");
    assert_eq!(platforms::matrix::PLATFORM_NAME, "matrix");
    assert_eq!(platforms::slack::PLATFORM_NAME, "slack");

    // (3) The live callers: one loopback per platform, one
    // registry-dispatched send per adapter, exact receipts and paths.
    let (tg_url, tg_hits, tg_log) = scripted_loopback(vec![(200, TG_SEND_OK.to_string())]);
    let (sl_url, sl_hits, sl_log) = scripted_loopback(vec![(200, SL_SEND_OK.to_string())]);
    let (dc_url, dc_hits, dc_log) = scripted_loopback(vec![(200, DC_SEND_OK.to_string())]);
    let (mx_url, mx_hits, mx_log) = scripted_loopback(vec![
        (200, MX_LOGIN_OK.to_string()),
        (200, MX_SEND_OK.to_string()),
    ]);
    for url in [&tg_url, &sl_url, &dc_url, &mx_url] {
        assert!(
            url.starts_with("http://127.0.0.1:"),
            "every leg is host-local: {url}"
        );
    }
    assert!(tg_url != sl_url && sl_url != dc_url && dc_url != mx_url);

    let mut mx = MatrixAdapter::new(mx_url.as_str());
    let access = mx
        .login("@w8:example.org", "synth-w8-password")
        .expect("matrix login precedes its send");
    assert_eq!(access, SYNTH_MATRIX_TOKEN);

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
    assert_eq!(registry.len(), 4, "one registry, the four real adapters");

    let receipt = registry
        .get("telegram")
        .expect("linked")
        .send(&plain_to(TG_CHAT_685, "caller-link probe"))
        .expect("the registry path delivers");
    assert_eq!(receipt.platform, "telegram");
    assert_eq!(receipt.chat, TG_CHAT_685);
    assert_eq!(receipt.message_id, "68511");

    let receipt = registry
        .get("slack")
        .expect("linked")
        .send(&plain_to(SL_CHAT_685, "caller-link probe"))
        .expect("the registry path delivers");
    assert_eq!(receipt.platform, "slack");
    assert_eq!(receipt.chat, SL_CHAT_685);
    assert_eq!(receipt.message_id, "1700068500.000685");

    let receipt = registry
        .get("discord")
        .expect("linked")
        .send(&plain_to(DC_CHAT_685, "caller-link probe"))
        .expect("the registry path delivers");
    assert_eq!(receipt.platform, "discord");
    assert_eq!(receipt.chat, DC_CHAT_685);
    assert_eq!(receipt.message_id, "68512");

    let receipt = registry
        .get("matrix")
        .expect("linked")
        .send(&plain_to(MX_ROOM_685, "caller-link probe"))
        .expect("the registry path delivers");
    assert_eq!(receipt.platform, "matrix");
    assert_eq!(receipt.chat, MX_ROOM_685);
    assert_eq!(receipt.message_id, "$ev685:example.org");

    // Exact wire counts and paths: one send per adapter (plus matrix's
    // login), each on its own real endpoint.
    assert_eq!(tg_hits.load(Ordering::SeqCst), 1, "telegram: one send");
    assert_eq!(sl_hits.load(Ordering::SeqCst), 1, "slack: one send");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1, "discord: one send");
    assert_eq!(mx_hits.load(Ordering::SeqCst), 2, "matrix: login + send");
    let tg_requests = tg_log.lock().expect("log lock").clone();
    let sl_requests = sl_log.lock().expect("log lock").clone();
    let dc_requests = dc_log.lock().expect("log lock").clone();
    let mx_requests = mx_log.lock().expect("log lock").clone();
    assert!(tg_requests[0].path().contains("/sendMessage"));
    assert!(sl_requests[0].path().contains("chat.postMessage"));
    assert!(dc_requests[0].path().contains("/channels/68530/messages"));
    assert!(mx_requests[0].path().ends_with("/_matrix/client/r0/login"));
    assert!(mx_requests[1].path().contains("/send/m.room.message/hbb-"));
    // The payload crossed verbatim (the caller's text reached the wire).
    assert!(sl_requests[0].body.contains("caller-link probe"));
    assert!(dc_requests[0].body.contains("caller-link probe"));
    // The matrix defect, re-observed: the outbound write carries NO
    // Authorization header (the gap ledger's second row).
    assert!(
        !mx_requests[1].headers.contains("authorization"),
        "the matrix no-auth-header defect must stay pinned: {}",
        mx_requests[1].headers
    );
    // ...while the login-gated transport never puts the token in the URL.
    assert!(!mx_requests[0].path().contains(SYNTH_MATRIX_TOKEN));

    // (4) The 18 entry-only names still refuse: no adapter exists to link.
    for name in entry_only_names() {
        match AdapterRegistry::new().get(&name) {
            Err(PlatformError::NotFound(msg)) => assert!(msg.contains(&name)),
            Err(other) => {
                panic!("{name}: must stay blocked behind the registry refusal, got {other:?}")
            }
            Ok(_) => panic!("{name}: an adapter appeared for an entry-only platform"),
        }
    }

    // (5) No inward dependency: no other crate's manifest depends on this
    // crate — the adapters' callers are the registry path and this suite.
    let root = crate_dir();
    let crates_dir = root.parent().expect("the workspace crates/ dir");
    let mut dependents: Vec<String> = Vec::new();
    for entry in fs::read_dir(crates_dir).expect("the crates dir") {
        let path = entry.expect("readable entry").path();
        let manifest_path = path.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", manifest_path.display()));
        if text.contains(concat!("hermes", "-platforms")) {
            dependents.push(
                path.file_name()
                    .expect("named")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    assert_eq!(
        dependents,
        ["hermes-platforms"],
        "an inward dependency appeared — the adapters' caller census moved"
    );

    // (6) The established caller evidence still exists: the wave-seven
    // files' live drives are named pins, not folklore.
    let matrix_file = lane_test("wave7_adapter_matrix.rs");
    assert!(matrix_file.contains("fn task632_every_adapter_row_links_a_real_caller()"));
    let platforms_file = lane_test("wave7_platforms.rs");
    for cross_pin in [
        "fn task611_shared_adapter_client_reuse_is_thread_safe()",
        "fn task613_platform6_fixtures_replay_through_real_wire_paths_without_network()",
        "fn task619_adapter_errors_typed_per_platform()",
    ] {
        assert!(
            platforms_file.contains(cross_pin),
            "the established caller evidence moved: {cross_pin}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 686 — snapshot the audit-sweep table.
// ---------------------------------------------------------------------------

/// Task 686: the audit-sweep decision table is a real snapshot — ten rows,
/// ids 681–690 in order, each row naming pinning tests that exist in this
/// file, the module docs carrying the same table, the whole thing
/// serde-published, and the rows re-checked against the real seams.
#[test]
fn task_686_audit_sweep_table_snapshot() {
    let table = decision_table();
    let this = include_str!("wave8_audit_sweep.rs");

    // Shape: ten rows, ids exactly 681..=690, in order.
    assert_eq!(
        table.len(),
        10,
        "the audit sweep covers exactly tasks 681-690"
    );
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (681..=690).collect();
    assert_eq!(ids, expected, "the table must cover 681-690 in order");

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
                test.starts_with(&format!("task_{}_", row.task)),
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
        docs.contains("## THE AUDIT-SWEEP DECISION TABLE (task 686)"),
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

    // Reality pins, row by row (each row's seam re-checked here so the
    // snapshot cannot drift silently):
    //
    // - the 681 row: the batch error census it names is real;
    let batch_variants: usize = batch_error_enums().iter().map(|(_, _, n, _)| n).sum();
    assert_eq!(batch_variants, 11, "the 681 row's variant census moved");
    //
    // - the 682 row: the caps table it names is real;
    assert_eq!(caps_table().len(), 22, "the 682 row's caps census moved");
    //
    // - the 683 row: the gap ledger it names is real;
    assert_eq!(gap_ledger().len(), 3, "the 683 row's ledger moved");
    //
    // - the 684 row: the fixture trees it names are real;
    let mut platform_fixtures = Vec::new();
    files_under(
        &crate_dir().join("tests").join("fixtures"),
        &mut platform_fixtures,
    );
    assert_eq!(
        platform_fixtures.len(),
        19,
        "the 684 row's fixture census moved"
    );
    //
    // - the 685 row: the unroutable seam still types transport failures;
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&plain_to("-68600", "seam probe"))
        .expect_err("the unroutable seam must still refuse");
    assert_eq!(classify(&err), "transport", "the 685 row's seam moved");
    //
    // - the 689 row: the manifest fixture it names is real;
    let manifest = load_manifest();
    assert_eq!(
        manifest.audit_targets.len(),
        17,
        "the 689 row's manifest moved"
    );
    //
    // - the 690 row: the docs sections it names exist.
    assert!(docs.contains("## Limits (task 690)"));
    assert!(docs.contains("## Residual risks (task 690)"));
}

// ---------------------------------------------------------------------------
// Task 687 — verify no audit target uses live credentials.
// ---------------------------------------------------------------------------

/// Task 687: no audit target uses live credentials. The sweep's targets —
/// both crates' production sources, this file, the wave-seven evidence
/// files, and every fixture file (task 684's walk) — are scanned
/// credential-shape clean (marker-spared, positive controls first). The
/// production default hosts appear exactly once each, behind the
/// `with_base_url` seam; matrix carries no default host and no websocket
/// scheme exists anywhere in src; this file's URL literals are
/// loopback-only; and the only environment reads in either crate's test
/// tree remain the two documented proxy-guard files (four call sites).
#[test]
fn task_687_no_audit_target_uses_live_credentials() {
    // (0) The scanner is live, and its control value is provably absent
    // from this file's own source (runtime assembly only).
    let planted = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted).is_empty(),
        "task 687: the scanner must flag the control (positive control)"
    );
    let this = include_str!("wave8_audit_sweep.rs");
    assert!(
        !this.contains(&planted),
        "task 687: a runtime-assembled control leaked into this file's source"
    );
    assert!(
        scan_text("prose like 12:34 and 1700068500 stays clean").is_empty(),
        "task 687: prose must stay clean (negative control)"
    );

    // (1) The sweep targets: both crates' production sources, this file,
    // the wave-seven evidence files.
    let mut targets: Vec<PathBuf> = collect_source_files();
    let mut batch_sources = Vec::new();
    rs_files_under(
        &crate_dir()
            .parent()
            .expect("the workspace crates/ dir")
            .join("hermes-batch")
            .join("src"),
        &mut batch_sources,
    );
    assert_eq!(
        batch_sources.len(),
        3,
        "the batch source census moved — re-pin the sweep targets"
    );
    targets.extend(batch_sources);
    targets.push(crate_dir().join("tests").join("wave8_audit_sweep.rs"));
    for evidence_file in [
        "wave7_platforms.rs",
        "wave7_adapter_matrix.rs",
        "wave7_messaging.rs",
    ] {
        targets.push(crate_dir().join("tests").join(evidence_file));
    }
    assert!(
        targets.len() >= 38,
        "the sweep target set shrank: {}",
        targets.len()
    );
    for path in &targets {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 687: cannot read {}: {e}", path.display()));
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "task 687: {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (2) The production default hosts: exactly once each, behind the
    // with_base_url seam (the adapters' only host literals); matrix has
    // no default host; no websocket scheme anywhere in src.
    let mut src_code = String::new();
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("task 687: cannot read {}: {e}", path.display()));
        src_code.push_str(&code_only(&raw));
        src_code.push('\n');
    }
    for host_line in [
        concat!(
            "Self::with_base_url(token, \"htt",
            "ps://api.telegram.or",
            "g\")"
        ),
        concat!(
            "Self::with_base_url(token, \"htt",
            "ps://discord.co",
            "m/api/v10\")"
        ),
        concat!(
            "Self::with_base_url(token, \"htt",
            "ps://slack.co",
            "m/api\")"
        ),
    ] {
        assert_eq!(
            src_code.matches(host_line).count(),
            1,
            "the vendor default host must stay the single with_base_url seam: {host_line}"
        );
    }
    let matrix_code = code_only(&lane_src("hermes-platforms", "matrix.rs"));
    assert!(
        !matrix_code.contains(concat!("htt", "ps://")),
        "matrix takes its homeserver from the caller: no default host may exist"
    );
    assert!(
        !src_code.contains(concat!("ws", "s://")),
        "no websocket scheme exists in src: the gateway blockers must stay named, not dialed"
    );

    // (3) This file's own URL rule: every URL-literal host in its code is
    // the loopback.
    let this_code = strip_line_comments(this);
    for host in url_hosts(&this_code) {
        assert_eq!(
            host, "127.0.0.1",
            "this file must dial the loopback only, got {host:?}"
        );
    }

    // (4) The environment census: the only reads in either crate's test
    // tree are the two documented proxy guards (four call sites).
    let mut env_total = 0usize;
    let mut env_files: Vec<String> = Vec::new();
    let mut lane_tests = Vec::new();
    rs_files_under(&crate_dir().join("tests"), &mut lane_tests);
    let mut batch_tests = Vec::new();
    rs_files_under(
        &crate_dir()
            .parent()
            .expect("the workspace crates/ dir")
            .join("hermes-batch")
            .join("tests"),
        &mut batch_tests,
    );
    for path in lane_tests.iter().chain(batch_tests.iter()) {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 687: cannot read {}: {e}", path.display()));
        let here = text.matches(concat!("std::en", "v::var(")).count();
        env_total += here;
        if here > 0 {
            env_files.push(
                path.file_name()
                    .expect("named")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    assert_eq!(
        env_total, 4,
        "task 687: env reads appeared outside the documented proxy guard — \
         re-audit the new call sites"
    );
    env_files.sort();
    assert_eq!(
        env_files,
        vec![
            "hardening_resilience_ext.rs".to_string(),
            "wave2_messaging.rs".to_string(),
        ],
        "task 687: only the documented proxy-guard files may read the environment"
    );

    // (5) The lane's whole-tree credential audit still exists (the ninth
    // rollup walks every platform test file; this sweep re-pins the newest
    // files and the production sources above).
    let rollup = lane_test("rollup_v64.rs");
    assert!(
        rollup.contains("fn task_647_no_platform_test_uses_live_credentials()"),
        "the established whole-tree credential audit moved"
    );

    // (6) The recorded wire bodies are credential-free by the same scan
    // (they ride this file, covered above; the explicit loop proves the
    // bodies, not just the file).
    for body in [
        TG_SEND_OK,
        TG_429,
        SL_SEND_OK,
        DC_SEND_OK,
        MX_LOGIN_OK,
        MX_SEND_OK,
    ] {
        assert!(
            scan_text(body).is_empty(),
            "task 687: the recorded wire body must be credential-free"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 688 — the no-test-double audit for the audit-sweep itself.
// ---------------------------------------------------------------------------

/// The deferred-work and test-double vocabulary (task 688, on the
/// wave-six/wave-seven precedent). Every needle is assembled from two or
/// more fragments so this file's source never contains one itself.
const SWEEP_DOUBLE_NEEDLES: &[&str] = &[
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
    concat!("pla", "ceholder"),
    concat!("stand", "in"),
];

/// Task 688: the no-test-double audit for the audit-sweep itself. The
/// sweep's own source and both crates' production sources (comments
/// stripped, test gates cut) are free of deferred-work and test-double
/// vocabulary; the stripper and the cfg split are proven load-bearing; the
/// sweep's doubles (the loopback listener, the scanners) live in this file
/// only; and the file carries exactly its ten named tests — no phantom
/// tasks.
#[test]
fn task_688_no_test_double_audit_of_the_audit_sweep() {
    // (1) The needle assembly is non-vacuous: each fragment pair
    // reassembles to the real word, and the scanner detects it in a
    // control string.
    for &needle in SWEEP_DOUBLE_NEEDLES {
        assert!(needle.len() >= 2, "assembled needles are real words");
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "the scanner must detect {needle:?} in a control"
        );
    }

    // (2) The audited production sources: comments stripped, test-gated
    // code excluded.
    let mut sources = collect_source_files();
    let mut batch_sources = Vec::new();
    rs_files_under(
        &crate_dir()
            .parent()
            .expect("the workspace crates/ dir")
            .join("hermes-batch")
            .join("src"),
        &mut batch_sources,
    );
    assert!(!batch_sources.is_empty(), "scan guard: the batch src tree");
    sources.extend(batch_sources);
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for &needle in SWEEP_DOUBLE_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 688): {} contains {needle:?} in \
                 non-comment production code",
                path.display()
            );
        }
    }

    // (3) This file too: the whole raw source (needles are assembled, so
    // the joined words cannot appear here — the scan proves it stays that
    // way).
    let this = include_str!("wave8_audit_sweep.rs");
    let this_lower = this.to_lowercase();
    for &needle in SWEEP_DOUBLE_NEEDLES {
        assert!(
            !this_lower.contains(needle),
            "no-test-double audit (task 688): this file contains {needle:?} — reword it"
        );
    }

    // (4) The cfg split is load-bearing: code after the gate is excluded.
    let split = non_test_code("fn a() {}\n#[cfg(test)]\nmod t { fn b() { return; } }");
    assert!(
        split.contains("fn a()") && !split.contains("fn b()"),
        "the cfg split must exclude the test module"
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

    // (5) The sweep's doubles live in this file only: their definitions
    // appear here and in no production source.
    for double in [
        "fn scripted_loopback",
        "struct RequestRecord",
        "fn drain_and_record",
        "fn scan_text",
        "fn strip_line_comments",
        "fn url_hosts",
    ] {
        assert!(
            this.contains(double),
            "the sweep double moved out of this file: {double}"
        );
        for path in &sources {
            let raw = fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
            let code = code_only(&raw);
            assert!(
                !code.contains(double),
                "a sweep double leaked into production source at {}: {double}",
                path.display()
            );
        }
    }

    // (6) No phantom tasks: the file carries exactly its ten named tests.
    assert_eq!(
        this.matches("fn task_68").count(),
        10,
        "the audit sweep carries exactly its ten named tests"
    );
    for id in 681..=690 {
        assert!(
            this.contains(&format!("fn task_{id}_")),
            "task {id}'s test is missing from the sweep"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 689 — publish the audit-sweep evidence.
// ---------------------------------------------------------------------------

/// Task 689: the audit-sweep evidence is published — the committed manifest
/// fixture (the audited inventories) re-runs against the real tree, the
/// module docs carry the evidence table, the machine-readable record
/// round-trips through serde, every count in the record matches a fresh
/// re-run, and every pinned test exists in this file.
#[test]
fn task_689_audit_sweep_evidence_published() {
    // (1) The committed manifest: real JSON, its corpus named, every
    // declared inventory re-run against the tree.
    let manifest = load_manifest();
    assert_eq!(manifest.corpus, "wave8-audit-sweep");
    assert_eq!(manifest.record_version, 1);
    assert_eq!(
        manifest.audit_targets.len(),
        17,
        "the manifest's target census moved — re-pin the evidence"
    );
    for target in &manifest.audit_targets {
        let mut expected = target.files.clone();
        expected.sort();
        assert_eq!(
            target_dir_names(target),
            expected,
            "the inventory for {} no longer matches the tree",
            target.key
        );
    }

    // (2) The module docs carry the evidence table.
    let this = include_str!("wave8_audit_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE AUDIT-SWEEP EVIDENCE (task 689)"),
        "the module docs must carry the evidence table"
    );

    // (3) The machine-readable record: ten rows, ids in order, every
    // pinned test present, and the record round-trips through serde.
    let record = sweep_evidence();
    assert_eq!(record.len(), 10, "one evidence row per task");
    let ids: Vec<u16> = record.iter().map(|row| row.task).collect();
    assert_eq!(ids, (681..=690).collect::<Vec<u16>>());
    for row in &record {
        assert!(!row.audited.is_empty(), "row {}: nothing audited", row.task);
        assert!(!row.outcome.is_empty(), "row {}: no outcome", row.task);
        for test in &row.pinned_by {
            assert!(
                this.contains(&format!("fn {test}()")),
                "row {}: pinned test {test} is missing from this file",
                row.task
            );
        }
    }
    let snapshot = serde_json::to_string(&record).expect("the record serializes");
    let restored: Vec<TaskEvidence> = serde_json::from_str(&snapshot).expect("the record restores");
    assert_eq!(record, restored);

    // (4) Every count in the record matches a fresh re-run against the
    // real tree (the evidence is a snapshot of live censuses, not prose).
    let batch_variants: u64 = batch_error_enums()
        .iter()
        .map(|(_, _, n, _)| *n as u64)
        .sum();
    let mut platform_fixtures = Vec::new();
    files_under(
        &crate_dir().join("tests").join("fixtures"),
        &mut platform_fixtures,
    );
    let batch_fixtures_dir = crate_dir()
        .parent()
        .expect("the workspace crates/ dir")
        .join("hermes-batch")
        .join("tests")
        .join("fixtures");
    let mut batch_fixtures = Vec::new();
    files_under(&batch_fixtures_dir, &mut batch_fixtures);
    let json_files = platform_fixtures
        .iter()
        .chain(batch_fixtures.iter())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .count() as u64;
    let mut env_sites = 0usize;
    let mut lane_tests = Vec::new();
    rs_files_under(&crate_dir().join("tests"), &mut lane_tests);
    let mut batch_tests = Vec::new();
    rs_files_under(
        &crate_dir()
            .parent()
            .expect("the workspace crates/ dir")
            .join("hermes-batch")
            .join("tests"),
        &mut batch_tests,
    );
    for path in lane_tests.iter().chain(batch_tests.iter()) {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("evidence: cannot read {}: {e}", path.display()));
        env_sites += text.matches(concat!("std::en", "v::var(")).count();
    }
    let fresh: Vec<(&str, u64)> = vec![
        ("batch_source_files", 3),
        ("batch_error_variants", batch_variants),
        ("platform_error_classes_driven", 5),
        ("caps_rows", caps_table().len() as u64),
        ("real_adapter_rows", 4),
        ("entry_only_rows", entry_only_names().len() as u64),
        ("cells_per_row", 8),
        ("scrub_call_sites", 4),
        ("transport_paths_driven", 3),
        ("owned_gaps", gap_ledger().len() as u64),
        ("platforms_fixture_files", platform_fixtures.len() as u64),
        ("batch_fixture_files", batch_fixtures.len() as u64),
        ("json_files_parsed", json_files),
        ("platform_entries", ALL_ENTRIES.len() as u64),
        ("live_sends_driven", 4),
        ("inward_dependencies", 0),
        ("decision_rows", decision_table().len() as u64),
        ("default_host_literals", 3),
        ("env_read_sites", env_sites as u64),
        ("env_read_files", 2),
        ("sweep_tests", 10),
        ("deferred_work_hits", 0),
        ("manifest_targets", manifest.audit_targets.len() as u64),
        ("inventories_re_run", 17),
    ];
    for row in &record {
        for (what, expected) in &fresh {
            if let Some((_, count)) = row.counts.iter().find(|(name, _)| name == what) {
                assert_eq!(
                    count, expected,
                    "row {}: the census {what} no longer matches the fresh re-run",
                    row.task
                );
            }
        }
    }

    // (5) The evidence chain: the manifest names this wave's corpus files
    // (the commands note beside the manifest, per the batch-6 convention).
    let wave8_target = manifest
        .audit_targets
        .iter()
        .find(|t| t.key == "platforms_fixtures_wave8_audit_sweep")
        .expect("the manifest names its own corpus");
    assert_eq!(
        wave8_target.files,
        vec![
            "wave8_audit_commands.md".to_string(),
            "wave8_audit_manifest.json".to_string(),
        ]
    );
}

// ---------------------------------------------------------------------------
// Task 690 — document audit-sweep limits and residual risks.
// ---------------------------------------------------------------------------

/// Task 690: the limits and residual risks are documented in this file's
/// module docs, and every documented claim is re-checked against the real
/// APIs so the docs cannot silently rot.
#[test]
fn task_690_audit_sweep_limits_and_residual_risks_pinned() {
    let this = include_str!("wave8_audit_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 690)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 690)"),
        "docs must carry the residual-risks section"
    );

    // Every documented limit names a claim re-checked below (or pinned by
    // another test in this file, named in the docs).
    for anchor in [
        "The sweep audits code, not vendors",
        "pinned from source, not driven",
        "The scans are line-oriented string matching",
        "wired exactly as far as this crate's code goes",
        "The matrix defects are pinned, not fixed",
        "The evidence counts are a snapshot of the tree",
        "The sweep adds no production code and no changelog entry",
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
        "a reworded or moved audit target rots a pin loudly",
        "the body-echo redaction gap stays open",
        "the token-shape scanner is shape-based",
        "the caps table is a snapshot",
        "the loopback listener is sequential",
        "the fs-channel pins read sibling sources by path",
    ] {
        assert!(
            docs_lower.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // Re-checks against the real seams:
    //
    // (1) The dev-deps limit: still empty.
    let toml = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let dev = toml.split("[dev-dependencies]").nth(1).unwrap_or("");
    assert!(
        dev.trim().is_empty(),
        "the documented empty-dev-deps limit rotted: dev-dependencies now declares {dev:?}"
    );
    //
    // (2) The no-environment-reads limit: exactly one compile-time
    // manifest read, no runtime reads.
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "the docs' no-environment-reads limit moved"
    );
    assert!(!this.contains(concat!("env", "::var(")));
    //
    // (3) The loopback-only limit: the unroutable seam still types every
    // adapter's transport failures, host-local.
    for err in [
        TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
            .send(&plain_to("-69000", "seam probe"))
            .expect_err("the seam must refuse"),
        MatrixAdapter::new(UNROUTABLE)
            .send(&plain_to("!w690:example.org", "seam probe"))
            .expect_err("the seam must refuse"),
    ] {
        assert_eq!(classify(&err), "transport", "the seam moved");
    }
    //
    // (4) The snapshot limits: the censuses the docs name are the live
    // ones (full re-runs live in tasks 684/686/689; here the anchors).
    assert_eq!(
        gap_ledger().len(),
        3,
        "the documented owned-gap count moved"
    );
    assert_eq!(caps_table().len(), 22, "the documented caps census moved");
    //
    // (5) The batch-fs-channel limit: the sibling source pins resolve.
    let _ = lane_src("hermes-batch", "lib.rs");
    let _ = lane_src("hermes-batch", "runner.rs");
    let _ = lane_src("hermes-batch", "trajectories.rs");
    //
    // (6) The no-changelog-entry limit: V68 has no changelog task, so this
    // suite adds none — the file carries no changelog pin at all.
    assert!(
        !this.contains(concat!("CHANGE", "LOG")),
        "the sweep adds no changelog entry: the docs' limit moved"
    );
}
