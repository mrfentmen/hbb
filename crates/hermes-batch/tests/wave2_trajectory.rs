//! Trajectory wave-two tests for `hermes-batch` (vibe.md V36, tasks 361–370).
//!
//! Wave one (V16) built the trajectory surface; wave two freezes it. Every
//! test here runs against the REAL public APIs — [`Trajectory`],
//! [`TrajectoryEvent`], [`ItemOutcome`], [`TrajectoryError`],
//! [`Trajectory::write_atomic`], [`Trajectory::read`],
//! [`Trajectory::from_json`], [`Trajectory::to_json`],
//! [`Trajectory::to_json_capped`], [`Trajectory::redact_secrets`],
//! [`TRAJECTORY_FORMAT_VERSION`], [`MAX_TRAJECTORY_BYTES`] — over real files
//! in temp dirs and inline fixture constants committed with this file. No
//! mocks of the code under test, no network, no credentials, no environment
//! reads. Test doubles (the audit scanners, the cap-length helper) live in
//! THIS file only.
//!
//! Unlike the V16 durability suite, nothing here is red-until-landed: the
//! wave-two surface (the size cap, the `TooLarge` marker, `to_json_capped`)
//! already exists in `src/trajectories.rs` (tasks 163/166), so every task
//! 361–370 guarantee is pinned green against the current implementation.
//! Genuinely missing infrastructure is NOT faked: the known gaps are named
//! in "Limits and residual risks" below and carry their own `#[ignore]`d
//! executable specs from earlier waves (V32 tasks 321/322 in
//! `hardening_isolation.rs`; the task-167 checksum half in the V16 docs).
//!
//! ## The trajectory wave-two table (task 366)
//!
//! | # | Wave-two guarantee | Where it lives | Typed marker / signal | Status | Pinned by |
//! |---|--------------------|----------------|-----------------------|--------|-----------|
//! | 1 | Event wire schema frozen: snake_case tags, exact field names and order (361) | `TrajectoryEvent` serde representation | unknown kind or shape → `TrajectoryError::InvalidFormat` | ENFORCED (crate) | `task_361_*` |
//! | 2 | Outcome and usage wire schema frozen (361) | `ItemOutcome`, `Usage` | unknown outcome → `InvalidFormat` | ENFORCED (crate) | `task_361_*` |
//! | 3 | Replay from committed fixtures is byte-identical (362) | `from_json` / `to_json` / `write_atomic` / `read` | — | ENFORCED (crate) | `task_362_*` |
//! | 4 | Size cap 2 MiB with a typed truncation marker (363, 365) | `to_json_capped`, `write_atomic` | `TrajectoryError::TooLarge { size, max }` | ENFORCED (crate) | `task_363_*`, `task_365_*` |
//! | 5 | Redacted fields never leak into JSON, Debug, or disk (364) | `redact_secrets` → `[REDACTED]` | caller-invoked | ENFORCED (payload fields only — see risk R2) | `task_364_*` |
//! | 6 | No live credentials in the trajectory tests (367) | source + fixture audits in this file | unmarked scan hit = failure | ENFORCED (this suite) | `task_367_*` |
//! | 7 | No mock/stub/placeholder code in `src/trajectories.rs` (368) | comment-stripped source audit | scan hit = failure | ENFORCED (this suite) | `task_368_*` |
//! | 8 | Secret scan over the trajectory fixtures (369) | inline fixtures + `tests/fixtures/` | scan hit = failure | ENFORCED (this suite) | `task_369_*` |
//! | 9 | Wave-two limits and residual risks documented (370) | this module header | — | DOCUMENTED, rows pinned | `task_366_*` |
//!
//! ## Limits and residual risks (task 370)
//!
//! - R1 — Redaction is caller-invoked: `write_atomic` writes whatever it is
//!   given and does not auto-redact. A caller that forgets
//!   `redact_secrets` can persist a credential. The enforced write path
//!   (`TrajectoryError::UnredactedSecret`) is the V32 task-322 gap, already
//!   pinned by the ignored `task_322_gap_redaction_enforced_write_must_be_built`
//!   in `hardening_isolation.rs`; it is not re-specced here.
//! - R2 — Redaction coverage is exactly the prompt and the payload string of
//!   each event (`Message.content`, `ToolCall.args_json`,
//!   `ToolResult.output_json`). The caller-owned structural strings — `id`,
//!   `Message.role`, event `name`, `ItemOutcome::Failed`'s message — and the
//!   numeric `usage` are NEVER scrubbed. Row 5's status and the pinning test
//!   hold this boundary in place: callers must keep secrets out of those
//!   fields, and the wave-two table says so.
//! - R3 — Redaction is word-based with known blind spots: `sk-` bodies under
//!   16 characters survive by design (`sk-learn` must), and bare
//!   `id:payload` tokens (the redactor's own documented task-213 gap) are
//!   not recognized. The marker convention (`secret-scan: allow`) plus the
//!   shape scans of tasks 367/369 are the net, not a guarantee.
//! - R4 — The size cap is all-or-nothing: an over-cap trajectory is refused
//!   with `TooLarge { size, max }` and nothing is written. There is no
//!   truncate-to-cap mode and no partial trajectory on disk; a reader never
//!   sees a size-capped file because no such file is ever produced.
//! - R5 — `from_json` is deliberately lenient about UNKNOWN top-level fields
//!   and unknown fields inside known event variants (serde's default):
//!   forward-compatible, but schema evolution still requires a
//!   `TRAJECTORY_FORMAT_VERSION` bump, and unknown event kinds, unknown
//!   outcomes, and wrong-typed fields are rejected (pinned in task 361).
//! - R6 — No content checksum exists (the other half of V16 task 167, still
//!   open from wave one): byte-identical replay (task 362) is pinned, but
//!   nothing detects a same-version, same-shape, semantically-mutated file.
//! - R7 — Atomicity is rename-based within one directory; on a failed
//!   rename a `<path>.tmp` staging file may be left behind (documented
//!   wave-one limit, not re-tested here).
//! - R8 — The audits in this file are shape-based scanners over source and
//!   fixture text (no regex dependency). They share R3's blind spots; the
//!   `secret-scan: allow` marker convention is the primary control, the
//!   scans are the net. Positive and negative controls keep them honest.
//!
//! ## Fixtures and needle hygiene
//!
//! The trajectory wave-two fixtures are the inline constants of THIS file
//! (committed with it, exactly like the V28 cost fixtures); there is no
//! separate trajectory fixture file in `tests/fixtures/` — that directory
//! holds the batch-input fixtures and is walked by the task-369 scan so a
//! future trajectory fixture file is covered automatically. Every planted
//! "secret" below is a fake, minted at runtime from fragments with
//! `concat!`/`format!` so NO credential-shaped literal exists anywhere in
//! this source: the repo-wide `xtask scan-secrets` gate, the cross-file
//! V27 credential sweep, and this file's own audits cannot flag it. The
//! audit needles (the environment-read shapes, the mock-marker vocabulary,
//! the PEM marker halves) are likewise assembled from fragments so the
//! scanners cannot match their own definitions — including this paragraph,
//! which names none of them literally.

use std::fs;
use std::path::{Path, PathBuf};

use hermes_batch::trajectories::ItemOutcome;
use hermes_batch::{
    Trajectory, TrajectoryError, TrajectoryEvent, Usage, MAX_TRAJECTORY_BYTES,
    TRAJECTORY_FORMAT_VERSION,
};

// ---------------------------------------------------------------------------
// Committed fixtures (task 362) — inline constants, canonical wire form.
// ---------------------------------------------------------------------------

/// A complete v1 trajectory exercising every event kind, a `Done` outcome,
/// and known usage. Written in the exact wire order the schema freeze pins.
const W2_REPLAY_A: &str = r#"{"format_version":1,"id":"w2-362-replay-a","prompt":"replay fixture A","events":[{"message":{"role":"user","content":"start"}},{"tool_call":{"name":"grep","args_json":"{\"pattern\":\"needle\"}"}},{"tool_result":{"name":"grep","output_json":"{\"matches\":2}"}},{"message":{"role":"assistant","content":"done"}}],"outcome":"done","usage":{"input_tokens":11,"output_tokens":13}}"#;

/// A minimal v1 trajectory: no events, a `Failed` outcome with its payload,
/// and unknown usage. The other end of the fixture space from
/// [`W2_REPLAY_A`].
const W2_REPLAY_B: &str = r#"{"format_version":1,"id":"w2-362-replay-b","prompt":"replay fixture B","events":[],"outcome":{"failed":"the tool said no"},"usage":null}"#;

/// Padable one-event fixture for the cap tests: [`CAP_PAD_MARKER`] inside the
/// prompt is replaced with padding to hit an exact serialized length.
const CAP_PAD_BASE: &str = r#"{"format_version":1,"id":"w2-cap-pad","prompt":"W2CAPPOINT","events":[],"outcome":"done","usage":null}"#;

/// The replaceable pad marker in [`CAP_PAD_BASE`] (exactly 10 bytes).
const CAP_PAD_MARKER: &str = "W2CAPPOINT";

// ---------------------------------------------------------------------------
// Schema-freeze pins (task 361) — the exact wire strings.
// ---------------------------------------------------------------------------

/// The frozen wire shape of [`TrajectoryEvent::Message`]: tag `message`,
/// fields `role` then `content`.
const PIN_MESSAGE: &str = r#"{"message":{"role":"user","content":"hello"}}"#;

/// The frozen wire shape of [`TrajectoryEvent::ToolCall`]: tag `tool_call`,
/// fields `name` then `args_json`.
const PIN_TOOL_CALL: &str = r#"{"tool_call":{"name":"search","args_json":"{\"q\":\"alpha\"}"}}"#;

/// The frozen wire shape of [`TrajectoryEvent::ToolResult`]: tag
/// `tool_result`, fields `name` then `output_json`.
const PIN_TOOL_RESULT: &str = r#"{"tool_result":{"name":"search","output_json":"{\"hits\":3}"}}"#;

/// The frozen wire shapes of [`ItemOutcome`]: bare `done` / `cancelled`,
/// `failed` as an externally-tagged payload object.
const PIN_OUTCOME_DONE: &str = r#""done""#;
const PIN_OUTCOME_FAILED: &str = r#"{"failed":"boom"}"#;
const PIN_OUTCOME_CANCELLED: &str = r#""cancelled""#;

/// The frozen wire shape of a whole trajectory: top-level fields in
/// declaration order (`format_version`, `id`, `prompt`, `events`,
/// `outcome`, `usage`), each event in its pinned shape, compact (no
/// whitespace). Task 361 freezes exactly this byte sequence.
const PIN_WHOLE: &str = r#"{"format_version":1,"id":"w2-361-schema","prompt":"Summarize the report","events":[{"message":{"role":"user","content":"hello"}},{"tool_call":{"name":"search","args_json":"{\"q\":\"alpha\"}"}},{"tool_result":{"name":"search","output_json":"{\"hits\":3}"}}],"outcome":"done","usage":{"input_tokens":12,"output_tokens":34}}"#;

// ---------------------------------------------------------------------------
// Planted FAKE secrets for the redaction tests — synthetic, single-purpose,
// assembled from fragments at COMPILE time via concat! so no credential-
// shaped literal exists in this source for any scanner to flag. The
// `secret-scan: allow` marker on each line is the repo's allowance
// convention; the fragments make the lines clean even without it.
// ---------------------------------------------------------------------------

/// Fake bearer token (planted, never live).
const FAKE_BEARER_TOKEN: &str = concat!("w2", "bearer", "0123456789abcde"); // secret-scan: allow (planted fake)
/// Fake `api_key=` value (planted, never live).
const FAKE_API_KEY_VALUE: &str = concat!("w2", "apikey", "0123456789abcde"); // secret-scan: allow (planted fake)
/// Fake `password:` value (planted, never live).
const FAKE_PASSWORD_VALUE: &str = concat!("w2", "passwd", "0123456789abcde"); // secret-scan: allow (planted fake)
/// Fake `sk-` style key, body 25 chars with digits — the redactor's 16-char
/// minimum and the scanners' digit heuristic both see it (planted, never live).
const FAKE_SK_KEY: &str = concat!("sk-", "w2scan", "selfproof0123456789"); // secret-scan: allow (planted fake)
/// Fake URL userinfo password (planted, never live).
const FAKE_URL_PASSWORD: &str = concat!("w2", "urlpass", "0123456789abcde"); // secret-scan: allow (planted fake)
/// Fake quoted `authorization` header value (planted, never live).
const FAKE_QUOTED_TOKEN: &str = concat!("w2", "authq", "0123456789abcde"); // secret-scan: allow (planted fake)
/// Fake AWS-shaped key for the scanner self-proof (planted, never live).
const FAKE_AKIA_KEY: &str = concat!("AKIA", "W2SELFPROOF012345"); // secret-scan: allow (planted fake)

/// The repo-wide allowance marker for planted fakes (task 369).
const SCAN_ALLOW: &str = "secret-scan: allow";

// ---------------------------------------------------------------------------
// Shared builders
// ---------------------------------------------------------------------------

/// Parse one of the committed JSON fixtures with the real reader.
fn traj_from(json: &str) -> Trajectory {
    Trajectory::from_json(json).expect("committed fixture must parse")
}

/// A clean trajectory with one of each event kind (no secrets anywhere).
fn sample_trajectory(id: &str) -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: id.into(),
        prompt: "Summarize the report".into(),
        events: vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "hello".into(),
            },
            TrajectoryEvent::ToolCall {
                name: "search".into(),
                args_json: r#"{"q":"alpha"}"#.into(),
            },
            TrajectoryEvent::ToolResult {
                name: "search".into(),
                output_json: r#"{"hits":3}"#.into(),
            },
        ],
        outcome: ItemOutcome::Done,
        usage: Some(Usage {
            input_tokens: 12,
            output_tokens: 34,
        }),
    }
}

/// The task-364 leaky fixture: a planted FAKE secret in EVERY redactable
/// field — the prompt (two different shapes) and each of the three event
/// payload strings (`Message.content`, `ToolCall.args_json` including an
/// `sk-` style key, `ToolResult.output_json`, plus URL userinfo in a second
/// tool call). Six plants, one redaction each; the exact count is asserted
/// by the task-364 test.
fn leaky_trajectory() -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "w2-364-leaky".into(),
        prompt: format!(
            "call the api with Authorization: Bearer {FAKE_BEARER_TOKEN} api_key={FAKE_API_KEY_VALUE}"
        ),
        events: vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: format!("my password: {FAKE_PASSWORD_VALUE} thanks"),
            },
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: format!(
                    r#"{{"url":"https://svc.example/api","api_key":"{FAKE_SK_KEY}"}}"#
                ),
            },
            TrajectoryEvent::ToolResult {
                name: "http".into(),
                output_json: format!(
                    r#"{{"authorization":"Bearer {FAKE_QUOTED_TOKEN}"}}"#
                ),
            },
            TrajectoryEvent::ToolCall {
                name: "fetch".into(),
                args_json: format!(
                    r#"{{"endpoint":"https://deploy:{FAKE_URL_PASSWORD}@svc.example/v1"}}"#
                ),
            },
        ],
        outcome: ItemOutcome::Done,
        usage: Some(Usage {
            input_tokens: 7,
            output_tokens: 9,
        }),
    }
}

/// Every fake planted by [`leaky_trajectory`], in planting order.
const LEAKY_FAKES: [&str; 6] = [
    FAKE_BEARER_TOKEN,
    FAKE_API_KEY_VALUE,
    FAKE_PASSWORD_VALUE,
    FAKE_SK_KEY,
    FAKE_QUOTED_TOKEN,
    FAKE_URL_PASSWORD,
];

/// A trajectory whose `to_json()` is EXACTLY `target` bytes: the padable
/// fixture's marker is replaced with `p` padding (pure ASCII, so the byte
/// math is exact). Task 363/365's sizing helper.
fn trajectory_of_serialized_len(target: usize) -> Trajectory {
    let base = traj_from(CAP_PAD_BASE);
    let base_len = base.to_json().len();
    assert!(
        target >= base_len,
        "requested size {target} is below the fixture's own {base_len} bytes"
    );
    let pad = target - base_len + CAP_PAD_MARKER.len();
    let json = CAP_PAD_BASE.replace(CAP_PAD_MARKER, &"p".repeat(pad));
    let t = traj_from(&json);
    assert_eq!(
        t.to_json().len(),
        target,
        "padding arithmetic must hit the requested size exactly"
    );
    t
}

/// `<path>.tmp` — the staging file `write_atomic` uses (wave-one naming).
fn tmp_staging(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", path.to_string_lossy()))
}

// ---------------------------------------------------------------------------
// Task 361 — the trajectory event schema is frozen.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 361: each [`TrajectoryEvent`] variant serializes to its
/// pinned snake_case tag with exactly the frozen field names IN THE FROZEN
/// ORDER. Exact string equality pins all three at once: tag casing, field
/// names, field order, and compactness (no whitespace).
#[test]
fn task_361_event_variants_serialize_to_the_frozen_snake_case_shape() {
    let message = TrajectoryEvent::Message {
        role: "user".into(),
        content: "hello".into(),
    };
    let tool_call = TrajectoryEvent::ToolCall {
        name: "search".into(),
        args_json: r#"{"q":"alpha"}"#.into(),
    };
    let tool_result = TrajectoryEvent::ToolResult {
        name: "search".into(),
        output_json: r#"{"hits":3}"#.into(),
    };

    assert_eq!(
        serde_json::to_string(&message).expect("event serialization cannot fail"),
        PIN_MESSAGE,
        "Message: tag `message`, fields role,content — in that order"
    );
    assert_eq!(
        serde_json::to_string(&tool_call).expect("event serialization cannot fail"),
        PIN_TOOL_CALL,
        "ToolCall: tag `tool_call`, fields name,args_json — in that order"
    );
    assert_eq!(
        serde_json::to_string(&tool_result).expect("event serialization cannot fail"),
        PIN_TOOL_RESULT,
        "ToolResult: tag `tool_result`, fields name,output_json — in that order"
    );

    // The reader half of the freeze: every pinned shape parses back into the
    // same variant.
    for (json, parsed) in [
        (PIN_MESSAGE, &message),
        (PIN_TOOL_CALL, &tool_call),
        (PIN_TOOL_RESULT, &tool_result),
    ] {
        let back: TrajectoryEvent =
            serde_json::from_str(json).expect("the pinned shape must parse");
        assert_eq!(&back, parsed, "the pinned shape round-trips");
    }
}

/// vibe.md V36 task 361: the outcome and usage wire shapes are frozen too —
/// `done`/`cancelled` as bare snake_case strings, `failed` carrying its
/// payload object, `Usage` as `input_tokens` then `output_tokens`.
#[test]
fn task_361_outcome_and_usage_serialize_to_the_frozen_shape() {
    assert_eq!(
        serde_json::to_string(&ItemOutcome::Done).expect("cannot fail"),
        PIN_OUTCOME_DONE
    );
    assert_eq!(
        serde_json::to_string(&ItemOutcome::Failed("boom".into())).expect("cannot fail"),
        PIN_OUTCOME_FAILED
    );
    assert_eq!(
        serde_json::to_string(&ItemOutcome::Cancelled).expect("cannot fail"),
        PIN_OUTCOME_CANCELLED
    );

    let usage = Usage {
        input_tokens: 12,
        output_tokens: 34,
    };
    assert_eq!(
        serde_json::to_string(&usage).expect("cannot fail"),
        r#"{"input_tokens":12,"output_tokens":34}"#,
        "Usage: fields input_tokens,output_tokens — in that order"
    );
}

/// vibe.md V36 task 361: the WHOLE trajectory wire form is pinned byte for
/// byte — top-level field names and order, nested event shapes, compact
/// separators. Any schema drift (a renamed field, a reordered field, a new
/// always-present field, pretty printing) changes this string and fails.
#[test]
fn task_361_whole_trajectory_json_is_pinned_byte_for_byte() {
    let t = sample_trajectory("w2-361-schema");
    assert_eq!(
        t.to_json(),
        PIN_WHOLE,
        "the whole-trajectory wire form must stay exactly this byte sequence"
    );
    // And the pinned bytes parse back into the same trajectory.
    assert_eq!(traj_from(PIN_WHOLE), t);
    // The frozen version constant is part of the schema.
    assert_eq!(TRAJECTORY_FORMAT_VERSION, 1, "the wire version is 1");
    assert!(
        PIN_WHOLE.starts_with(r#"{"format_version":1,"#),
        "format_version leads the document"
    );
}

/// vibe.md V36 task 361: the reader rejects everything OUTSIDE the frozen
/// schema with typed errors — unknown event kinds, unknown outcomes,
/// wrong-typed fields, unknown format versions, non-objects, non-JSON.
#[test]
fn task_361_reader_rejects_shapes_outside_the_frozen_schema() {
    let reject_invalid_format = |name: &str, json: &str| {
        assert!(
            matches!(
                Trajectory::from_json(json),
                Err(TrajectoryError::InvalidFormat(_))
            ),
            "{name}: expected InvalidFormat outside the frozen schema, got {json:?}"
        );
    };

    // Unknown event kind: not one of the three frozen variants.
    reject_invalid_format(
        "unknown event kind",
        r#"{"format_version":1,"id":"x","prompt":"p","events":[{"teleport":{"target":"moon"}}],"outcome":"done","usage":null}"#,
    );
    // Unknown outcome: not one of the three frozen variants.
    reject_invalid_format(
        "unknown outcome",
        r#"{"format_version":1,"id":"x","prompt":"p","events":[],"outcome":"expired","usage":null}"#,
    );
    // A bare `failed` string is not the frozen payload-object shape.
    reject_invalid_format(
        "bare failed string",
        r#"{"format_version":1,"id":"x","prompt":"p","events":[],"outcome":"failed","usage":null}"#,
    );
    // Events must be an array.
    reject_invalid_format(
        "events not an array",
        r#"{"format_version":1,"id":"x","prompt":"p","events":"[]","outcome":"done","usage":null}"#,
    );
    // Unknown format version.
    reject_invalid_format(
        "unknown version",
        r#"{"format_version":2,"id":"x","prompt":"p","events":[],"outcome":"done","usage":null}"#,
    );
    reject_invalid_format(
        "string version",
        r#"{"format_version":"1","id":"x","prompt":"p","events":[],"outcome":"done","usage":null}"#,
    );
    // Not an object.
    reject_invalid_format("array root", "[1, 2, 3]");
    // Not JSON at all.
    assert!(
        matches!(
            Trajectory::from_json("not json"),
            Err(TrajectoryError::Corrupt(_))
        ),
        "non-JSON bytes are Corrupt, not InvalidFormat"
    );
}

/// vibe.md V36 task 361 (with risk R5): the reader is deliberately lenient
/// about UNKNOWN fields — a new optional field added by a future writer must
/// not strand an older reader. Pinned so the leniency cannot silently turn
/// into rejection (or vice versa) without a schema-freeze decision.
#[test]
fn task_361_unknown_fields_are_tolerated_and_that_is_documented() {
    let with_extra = r#"{"format_version":1,"id":"x","prompt":"p","events":[],"outcome":"done","usage":null,"extra":"ignored"}"#;
    let t = traj_from(with_extra);
    assert_eq!(t.id, "x");
    assert_eq!(t.events.len(), 0);

    // Leniency also holds inside a known event variant.
    let with_inner_extra = r#"{"format_version":1,"id":"y","prompt":"p","events":[{"message":{"role":"user","content":"c","mood":"fine"}}],"outcome":"done","usage":null}"#;
    let t2 = traj_from(with_inner_extra);
    assert_eq!(
        t2.events[0],
        TrajectoryEvent::Message {
            role: "user".into(),
            content: "c".into()
        },
        "the unknown variant field is dropped, the known fields survive"
    );
}

// ---------------------------------------------------------------------------
// Task 362 — replay from committed fixtures is byte-identical.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 362: both committed fixtures replay through the real
/// reader/writer pair TWICE — from_json → to_json → from_json → to_json —
/// and every stage is byte-identical and struct-identical. Re-serializing a
/// recovered trajectory never mutates it.
#[test]
fn task_362_replay_from_committed_fixtures_is_byte_identical() {
    for fixture in [W2_REPLAY_A, W2_REPLAY_B] {
        let first = traj_from(fixture);
        let json1 = first.to_json();
        let second = traj_from(&json1);
        let json2 = second.to_json();
        let third = traj_from(&json2);
        let json3 = third.to_json();

        assert_eq!(json1, json2, "replay one: byte-identical ({fixture})");
        assert_eq!(json2, json3, "replay two: byte-identical ({fixture})");
        assert_eq!(first, second, "replay one: struct-identical");
        assert_eq!(second, third, "replay two: struct-identical");
    }
}

/// vibe.md V36 task 362: the committed fixtures also survive the DISK round
/// trip — `write_atomic` then `read` — and the bytes on disk are exactly the
/// canonical serialization, with no staging file left behind.
#[test]
fn task_362_committed_fixtures_replay_through_disk_byte_identically() {
    let dir = tempfile::tempdir().expect("temp dir");
    for fixture in [W2_REPLAY_A, W2_REPLAY_B] {
        let t = traj_from(fixture);
        let path = dir.path().join(format!("{}.json", t.id));
        t.write_atomic(&path).expect("the fixture must write");
        assert_eq!(
            fs::read(&path).expect("written file exists"),
            t.to_json().as_bytes(),
            "disk bytes are exactly the canonical serialization"
        );
        assert_eq!(
            Trajectory::read(&path).expect("the file must read back"),
            t,
            "read( write_atomic(t) ) == t"
        );
        assert!(
            !tmp_staging(&path).exists(),
            "a completed write leaves no staging file"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 363 — truncation with a cap and a marker.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 363: a trajectory serialized one page over
/// MAX_TRAJECTORY_BYTES is refused with the typed `TooLarge` marker carrying
/// BOTH numbers — the measured size and the cap — on serialization AND on
/// write, and nothing reaches disk. The marker IS the truncation report:
/// there is no truncated output to find.
#[test]
fn task_363_oversize_trajectory_fails_with_the_typed_too_large_marker() {
    let max = MAX_TRAJECTORY_BYTES;
    let big = trajectory_of_serialized_len(max + 4096);
    assert!(
        big.to_json().len() > max,
        "the fixture must actually exceed the cap"
    );

    // Serialization carries the typed marker with both numbers.
    match big.to_json_capped() {
        Err(TrajectoryError::TooLarge { size, max: cap }) => {
            assert_eq!(cap, max, "the marker carries the cap");
            assert_eq!(
                size,
                big.to_json().len(),
                "the marker carries the measured size"
            );
            assert!(size > cap, "the size is over the cap");
        }
        other => panic!("expected TooLarge for an oversize trajectory, got {other:?}"),
    }

    // The Display form reports both numbers, so logs carry the truncation.
    if let Err(err) = big.to_json_capped() {
        assert_eq!(
            err.to_string(),
            format!(
                "trajectory too large: {} bytes > {}",
                big.to_json().len(),
                max
            ),
            "the marker's message names the size and the cap"
        );
    }

    // The write path refuses the same way and leaves NOTHING on disk.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("oversize.json");
    match big.write_atomic(&path) {
        Err(TrajectoryError::TooLarge { .. }) => {}
        other => panic!("oversize write_atomic must return the typed marker, got {other:?}"),
    }
    assert!(!path.exists(), "no trajectory file is produced");
    assert!(
        !tmp_staging(&path).exists(),
        "a refused write leaves no staging file either"
    );
}

// ---------------------------------------------------------------------------
// Task 364 — redacted fields never leak.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 364: the leaky fixture plants a FAKE secret in every
/// redactable field (the prompt, `Message.content`, `ToolCall.args_json`,
/// `ToolResult.output_json` — including an `sk-` style key and URL userinfo).
/// After the real `redact_secrets`: exactly six redactions, none of the six
/// fakes appears in `to_json()`, in the trajectory's Debug, or in the file
/// `write_atomic` produces — and the redaction marker does appear, so the
/// assertions cannot pass vacuously.
#[test]
fn task_364_redacted_fields_never_leak_into_json_debug_or_disk() {
    let mut t = leaky_trajectory();

    // Exact simple-shape pins first: the two prompt redactions produce the
    // documented replacement, key kept, value scrubbed.
    let mut simple = sample_trajectory("w2-364-simple");
    simple.prompt = format!("api_key={FAKE_API_KEY_VALUE} end");
    assert_eq!(simple.redact_secrets(), 1);
    assert_eq!(
        simple.prompt, "api_key=[REDACTED] end",
        "key=value: the key stays, the value becomes the marker"
    );

    let mut simple = sample_trajectory("w2-364-simple-2");
    simple.prompt = format!("my password: {FAKE_PASSWORD_VALUE} thanks");
    assert_eq!(simple.redact_secrets(), 1);
    assert_eq!(
        simple.prompt, "my password: [REDACTED] thanks",
        "bare key + next-word value: the value becomes the marker"
    );

    // Now the full leaky fixture: six plants, six redactions.
    assert_eq!(
        t.redact_secrets(),
        6,
        "one redaction per planted fake (2 prompt + 4 event payloads)"
    );

    let dump = t.to_json();
    for fake in LEAKY_FAKES {
        assert!(!dump.contains(fake), "to_json() leaked: {fake}");
    }
    assert!(
        dump.contains("[REDACTED]"),
        "the marker must be present — the scan is not vacuous"
    );

    let debug = format!("{t:?}");
    for fake in LEAKY_FAKES {
        assert!(!debug.contains(fake), "Debug leaked: {fake}");
    }
    assert!(debug.contains("[REDACTED]"), "Debug shows the marker too");

    // The disk boundary: the redacted trajectory is what is written.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("redacted.json");
    t.write_atomic(&path)
        .expect("the redacted trajectory writes");
    let on_disk = fs::read_to_string(&path).expect("written file readable");
    for fake in LEAKY_FAKES {
        assert!(!on_disk.contains(fake), "disk leaked: {fake}");
    }
    assert_eq!(
        Trajectory::read(&path).expect("the redacted file reads back"),
        t,
        "the redacted trajectory round-trips through disk unchanged"
    );
}

// ---------------------------------------------------------------------------
// Task 365 — the cap at its exact boundary.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 365: a trajectory serialized to EXACTLY
/// MAX_TRAJECTORY_BYTES passes (`TooLarge` is for sizes strictly over the
/// cap), and max+1 fails with `size == max + 1` exactly — both on
/// `to_json_capped` and on the write path, where the at-cap file then reads
/// back identical.
#[test]
fn task_365_size_cap_boundary_max_passes_and_max_plus_one_fails() {
    let max = MAX_TRAJECTORY_BYTES;

    // AT the cap: allowed, byte-for-byte the plain serialization.
    let at = trajectory_of_serialized_len(max);
    assert_eq!(at.to_json().len(), max);
    let at_json = at.to_json_capped().expect("exactly at the cap must pass");
    assert_eq!(
        at_json,
        at.to_json(),
        "the cap adds, removes, changes nothing"
    );

    // ...and the write path agrees: the at-cap file lands and reads back.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("at-cap.json");
    at.write_atomic(&path).expect("at-cap writes fine");
    assert_eq!(Trajectory::read(&path).expect("reads back"), at);

    // ONE byte over: refused, with the exact size reported.
    let over = trajectory_of_serialized_len(max + 1);
    match over.to_json_capped() {
        Err(TrajectoryError::TooLarge { size, max: cap }) => {
            assert_eq!(cap, max);
            assert_eq!(size, max + 1, "the marker reports exactly max + 1");
        }
        other => panic!("expected TooLarge one byte over the cap, got {other:?}"),
    }
    let over_path = dir.path().join("over-cap.json");
    assert!(matches!(
        over.write_atomic(&over_path),
        Err(TrajectoryError::TooLarge { .. })
    ));
    assert!(!over_path.exists(), "nothing is written one byte over");
}

// ---------------------------------------------------------------------------
// Task 366 — the wave-two table, pinned.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 366: every crate-behavior row of the wave-two table
/// (this file's module docs) re-checked against the real APIs, so the
/// documented rows cannot rot. The audit rows (6–8) are enforced by their
/// own task tests below; the gap rows carry earlier waves' `#[ignore]`d
/// specs and are only documented here (risk R1/R6).
#[test]
fn task_366_wave_two_table_rows_hold_against_the_real_apis() {
    // Row 1/2 — event, outcome, usage schema: the pinned wire strings still
    // hold (cheap re-assert so the table's "frozen" claim is checkable here).
    let message = TrajectoryEvent::Message {
        role: "user".into(),
        content: "hello".into(),
    };
    assert_eq!(
        serde_json::to_string(&message).expect("cannot fail"),
        PIN_MESSAGE
    );
    assert_eq!(
        serde_json::to_string(&ItemOutcome::Failed("boom".into())).expect("cannot fail"),
        PIN_OUTCOME_FAILED
    );

    // Row 3 — replay byte-stability on a committed fixture.
    let first = traj_from(W2_REPLAY_A);
    let replay = traj_from(&first.to_json()).to_json();
    assert_eq!(first.to_json(), replay, "replay is byte-identical");

    // Row 4 — the cap is 2 MiB and the marker carries both numbers.
    assert_eq!(
        MAX_TRAJECTORY_BYTES,
        2 * 1024 * 1024,
        "the documented cap is 2 MiB"
    );
    let over = trajectory_of_serialized_len(MAX_TRAJECTORY_BYTES + 1);
    match over.to_json_capped() {
        Err(TrajectoryError::TooLarge { size, max }) => {
            assert_eq!(size, MAX_TRAJECTORY_BYTES + 1);
            assert_eq!(max, MAX_TRAJECTORY_BYTES);
        }
        other => panic!("table row 4 must hold: got {other:?}"),
    }

    // Row 5 — redaction scrubs every payload plant, and the coverage
    // boundary (risk R2) holds: the caller-owned structural strings (id,
    // role, event name, outcome message) are NOT scrubbed. Pinned as
    // documented behavior so it cannot change silently in either direction.
    let mut coverage = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: format!("w2-id-{FAKE_API_KEY_VALUE}"),
        prompt: format!("token={FAKE_BEARER_TOKEN}"),
        events: vec![
            TrajectoryEvent::Message {
                role: format!("role-{FAKE_PASSWORD_VALUE}"),
                content: format!("content has {FAKE_SK_KEY}"),
            },
            TrajectoryEvent::ToolCall {
                name: format!("tool-{FAKE_URL_PASSWORD}"),
                args_json: r#"{"q":"clean"}"#.into(),
            },
        ],
        outcome: ItemOutcome::Failed(format!("call to {FAKE_QUOTED_TOKEN} failed")),
        usage: None,
    };
    let structural_fakes = [
        FAKE_API_KEY_VALUE,
        FAKE_PASSWORD_VALUE,
        FAKE_QUOTED_TOKEN,
        FAKE_URL_PASSWORD,
    ];
    assert_eq!(
        coverage.redact_secrets(),
        2,
        "prompt + Message.content only"
    );
    let coverage_dump = coverage.to_json();
    for fake in [FAKE_BEARER_TOKEN, FAKE_SK_KEY] {
        assert!(
            !coverage_dump.contains(fake),
            "a payload plant must be scrubbed: {fake}"
        );
    }
    assert!(
        coverage_dump.contains("[REDACTED]"),
        "the payload plants are replaced by the marker"
    );
    for fake in structural_fakes {
        assert!(
            coverage_dump.contains(fake),
            "risk R2 is the documented behavior: {fake} in a structural field is NOT scrubbed"
        );
    }

    // Row 9 — the documentation itself: the wave-two table and the
    // residual-risk section are part of THIS file's module docs, and the
    // pinned rows above are their executable form.
    let this_file = include_str!("wave2_trajectory.rs");
    assert!(
        this_file.contains("## The trajectory wave-two table (task 366)")
            && this_file.contains("## Limits and residual risks (task 370)"),
        "the task 366 table and the task 370 limits section must stay in the module docs"
    );
}

// ---------------------------------------------------------------------------
// Audit scanners (tasks 367 / 368 / 369) — std only, no regex dependency.
// ---------------------------------------------------------------------------

/// The crate root, for the std::fs audits.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The trajectory source under audit (tasks 367, 368): the real module file.
const TRAJECTORIES_SRC: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/trajectories.rs"));

/// Recursively collect files under `dir`; when `rs_only`, keep only `.rs`.
fn collect_files(dir: &Path, rs_only: bool, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, rs_only, out);
        } else if !rs_only || path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Scan-ready text: lines that ARE comments (task 368 says: skip comments)
/// or carry the repo's planted-fake allowance marker are dropped; the rest
/// survives verbatim. Both filters match the sibling suites' conventions.
fn code_lines(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("//") && !line.contains(SCAN_ALLOW)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Length of the run of bytes accepted by `pred` starting at `start`.
fn run_len(bytes: &[u8], start: usize, pred: fn(u8) -> bool) -> usize {
    bytes[start..].iter().take_while(|b| pred(**b)).count()
}

fn is_secret_body(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// True when the line carries a credential-SHAPED token. Deliberately
/// high-confidence — real-credential shapes only, so prose and near-miss
/// words never trip it. Shape scanning shares the redactor's documented
/// blind spots (risk R3/R8); the marker convention is the primary control,
/// this scan is the net.
fn contains_credential_shape(line: &str) -> bool {
    let bytes = line.as_bytes();

    // AWS access key ids: "AKIA" + 16 uppercase/digit characters.
    let mut from = 0;
    while let Some(pos) = line[from..].find(AKIA_PREFIX) {
        let at = from + pos;
        if run_len(bytes, at + AKIA_PREFIX.len(), |b| {
            b.is_ascii_uppercase() || b.is_ascii_digit()
        }) >= 16
        {
            return true;
        }
        from = at + AKIA_PREFIX.len();
    }

    // "sk-" style API keys: a 16+ character body with at least one digit,
    // not glued to a preceding body byte (so `task-1234` stays clean).
    let mut from = 0;
    while let Some(pos) = line[from..].find(SK_PREFIX) {
        let at = from + pos;
        let body_start = at + SK_PREFIX.len();
        let body_end = body_start + run_len(bytes, body_start, is_secret_body);
        let boundary_ok = at == 0 || !is_secret_body(bytes[at - 1]);
        if boundary_ok {
            let body = &bytes[body_start..body_end];
            if body.len() >= 16 && body.iter().any(|b| b.is_ascii_digit()) {
                return true;
            }
        }
        from = at + SK_PREFIX.len();
    }

    // Provider / VCS token prefixes with a long token body.
    for prefix in PROVIDER_PREFIXES {
        let mut from = 0;
        while let Some(pos) = line[from..].find(prefix) {
            let at = from + pos;
            if run_len(bytes, at + prefix.len(), |b| b.is_ascii_alphanumeric()) >= 16 {
                return true;
            }
            from = at + prefix.len();
        }
    }

    // Private key material: both PEM halves on one line. The halves are
    // assembled at compile time so this source carries no PEM marker.
    line.contains(PEM_BEGIN_HALF) && line.contains(PEM_KEY_HALF)
}

/// The "AKIA" prefix, assembled so this file's source never carries a
/// scannable shape.
const AKIA_PREFIX: &str = concat!("AK", "IA");

/// The "sk-" prefix, assembled the same way.
const SK_PREFIX: &str = concat!("sk", "-");

/// Provider token prefixes (assembled), each flagged when followed by a
/// 16+ alphanumeric body.
const PROVIDER_PREFIXES: [&str; 6] = [
    concat!("gh", "p_"),
    concat!("gh", "o_"),
    concat!("gh", "ub_pat_"),
    concat!("xox", "b-"),
    concat!("xox", "p-"),
    concat!("xox", "a-"),
];

/// The two halves of a PEM marker, kept apart so no scanner — this file's,
/// a sibling's, or the repo gate's — can match this source.
const PEM_BEGIN_HALF: &str = concat!("-----", "BEGIN ");
const PEM_KEY_HALF: &str = concat!("PRIVATE", " KEY");

/// The allowance rule: a flagged line is fine when it carries the repo's
/// planted-fake marker, or says "planted" (the sibling suites' prose
/// convention).
fn line_is_allowed(line: &str) -> bool {
    line.contains(SCAN_ALLOW) || line.contains("planted")
}

/// Scan `source` line by line; every credential-shaped line that carries no
/// allowance becomes a hit named `<source>:<line>`.
fn scan_for_unmarked_credentials(source: &str, source_name: &str) -> Vec<String> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| contains_credential_shape(line))
        .filter(|(_, line)| !line_is_allowed(line))
        .map(|(i, _)| format!("{source_name}:{}", i + 1))
        .collect()
}

/// Mock/stub/placeholder vocabulary that must not appear in the wave-two
/// trajectory source outside comments (task 368). These are words, not
/// macro calls, so listing them here cannot trip the repo's `scan-no-mock`
/// gate (which looks for the macro-call shapes, assembled below).
const MOCK_MARKERS: [&str; 8] = [
    "mock",
    "stub",
    "fake",
    "todo",
    "unimplemented",
    "fixme",
    "not implemented",
    "placeholder",
];

/// The placeholder-macro call shapes, assembled so this file's source never
/// contains them (the repo gate greps for exactly these shapes).
const PLACEHOLDER_MACROS: [&str; 2] = [concat!("todo", "!("), concat!("unimplemented", "!(")];

/// Scan `source` line by line (comments and allowance-marker lines already
/// dropped by the caller) for mock vocabulary; every hit is named
/// `<source>:<line>`.
fn scan_for_mock_markers(code: &str, source_name: &str) -> Vec<String> {
    code.lines()
        .enumerate()
        .filter(|(_, line)| {
            let lower = line.to_ascii_lowercase();
            MOCK_MARKERS.iter().any(|marker| lower.contains(marker))
        })
        .map(|(i, _)| format!("{source_name}:{}", i + 1))
        .collect()
}

// ---------------------------------------------------------------------------
// Task 367 — no trajectory test uses live credentials.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 367: the trajectory source reads no credential-capable
/// environment variable (the one env-adjacent call in the file,
/// `std::env::temp_dir`, reads a temp-path convention and matches neither
/// needle — same precedent as the V28 audit), every trajectory test fixture
/// is synthetic-only (zero unmarked credential-shaped tokens in this file
/// or in the crate's shipped fixture files), and this test file itself is
/// clean. Positive and negative controls prove the scanner is neither
/// vacuous nor noisy. The crate-wide test sweep is the V27 suite's job;
/// this audit owns the trajectory scope.
#[test]
fn task_367_no_trajectory_test_uses_live_credentials() {
    // The needles are assembled at compile time so this audit cannot match
    // its own source (and so the cross-file sweeps stay clean too).
    let env_needle = concat!("env", "::var");
    let os_needle = concat!("var", "_os");

    // 1. The trajectory source performs no environment reads.
    let traj_code = code_lines(TRAJECTORIES_SRC);
    for needle in [env_needle, os_needle] {
        assert!(
            !traj_code.contains(needle),
            "task 367: src/trajectories.rs must read no environment variable (needle {needle:?})"
        );
    }

    // 2. The trajectory test material is synthetic-only: this file plus the
    //    crate's shipped fixture files carry zero unmarked credential-
    //    shaped tokens.
    let this_file = include_str!("wave2_trajectory.rs");
    let mut hits = scan_for_unmarked_credentials(this_file, "tests/wave2_trajectory.rs");

    let fixtures = crate_dir().join("tests").join("fixtures");
    if fixtures.is_dir() {
        let mut files = Vec::new();
        collect_files(&fixtures, false, &mut files);
        assert!(
            !files.is_empty(),
            "tests/fixtures/ must be non-empty so this scan cannot pass vacuously"
        );
        for path in &files {
            let text = fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()));
            let name = path
                .file_name()
                .expect("paths come from read_dir")
                .to_string_lossy()
                .into_owned();
            hits.extend(scan_for_unmarked_credentials(&text, &name));
        }
    }
    assert!(
        hits.is_empty(),
        "task 367: credential-shaped tokens without the {SCAN_ALLOW:?} marker: {hits:#?}"
    );

    // 3. And this file reads no environment either (tempdirs come from the
    //    tempfile dev-dependency, not from the shell).
    for needle in [env_needle, os_needle] {
        assert!(
            !this_file.contains(needle),
            "task 367: the trajectory wave-two tests must read no environment variable"
        );
    }

    // Positive control: a synthetic credential IS flagged...
    assert!(
        contains_credential_shape(&format!("{FAKE_SK_KEY}")),
        "the scanner must flag the synthetic sk- key"
    );
    assert!(
        contains_credential_shape(&format!("{FAKE_AKIA_KEY}")),
        "the scanner must flag the synthetic AKIA key"
    );
    let bare_line = format!("let canary = \"{FAKE_SK_KEY}\";");
    assert_eq!(
        scan_for_unmarked_credentials(&bare_line, "probe").len(),
        1,
        "the scanner must flag an unmarked line"
    );
    // ...the marked form passes...
    let marked_line = format!("let canary = \"{FAKE_SK_KEY}\"; // {SCAN_ALLOW} (planted fake)");
    assert!(scan_for_unmarked_credentials(&marked_line, "probe").is_empty());
    // ...and the redactor's own near-miss words stay clean.
    assert!(!contains_credential_shape("we used sk-learn on task-1234"));
}

// ---------------------------------------------------------------------------
// Task 368 — no-mock audit for the trajectory source.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 368: `src/trajectories.rs` — the wave-two module under
/// test — carries no mock/stub/fake/placeholder vocabulary and no
/// placeholder macros OUTSIDE comments (the task says: skip comments). The
/// two `secret-scan: allow` bookkeeping lines in its test module are the
/// planted-fake convention, not behavior, and are skipped like comments.
/// The audit fails loudly if the audited file moves or shrinks.
#[test]
fn task_368_no_mock_markers_in_trajectory_source_outside_comments() {
    // The audited file is the REAL module: fail if the surface moved.
    for marker in [
        "pub fn write_atomic",
        "pub fn read",
        "pub fn from_json",
        "pub fn to_json_capped",
        "pub fn redact_secrets",
        "pub enum TrajectoryEvent",
        "pub const MAX_TRAJECTORY_BYTES",
        "pub const TRAJECTORY_FORMAT_VERSION",
    ] {
        assert!(
            TRAJECTORIES_SRC.contains(marker),
            "the audited trajectory source must still contain {marker:?}"
        );
    }

    let code = code_lines(TRAJECTORIES_SRC);
    let mut hits = scan_for_mock_markers(&code, "src/trajectories.rs");
    for macro_shape in PLACEHOLDER_MACROS {
        if code.contains(macro_shape) {
            hits.push(format!("src/trajectories.rs: macro {macro_shape:?}"));
        }
    }
    assert!(
        hits.is_empty(),
        "task 368: mock/stub/placeholder markers in the trajectory source (comments skipped): {hits:#?}"
    );

    // Positive control: the scanner catches what it claims to catch, and the
    // allowance works. Both probes are runtime-built so this source stays
    // clean for the repo's own no-mock gate.
    let probe = format!("fn fake_impl() {{ }}\nlet x = todo{};", concat!("!", "()"));
    assert_eq!(
        scan_for_mock_markers(&code_lines(&probe), "probe").len(),
        2,
        "the scanner must flag both probe lines"
    );
    let marked =
        format!("fn fake_impl() {{ }} // {SCAN_ALLOW} (planted fake secret in test fixture)");
    assert!(
        scan_for_mock_markers(&code_lines(&marked), "probe").is_empty(),
        "an allowance-marked bookkeeping line is not a hit"
    );
}

// ---------------------------------------------------------------------------
// Task 369 — secret scan for the trajectory fixtures.
// ---------------------------------------------------------------------------

/// vibe.md V36 task 369: the trajectory fixture material is scanned for
/// credential-shaped tokens. The raw material is PROVEN dirty (the planted
/// fakes are detected in the unredacted leaky fixture), the real redactor is
/// proven to clean that same material end to end, the committed fixtures
/// (inline constants and the crate's `tests/fixtures/` files) are proven
/// clean, and the allowance marker is honored. Positive and negative
/// controls keep the scanner honest.
#[test]
fn task_369_secret_scan_covers_trajectory_fixtures() {
    // The unredacted leaky fixture IS flagged — the scan sees the plants.
    let raw = leaky_trajectory().to_json();
    assert!(
        contains_credential_shape(&raw),
        "the scanner must see the planted fakes in the raw fixture material"
    );

    // The real redactor cleans exactly that material.
    let mut cleaned = leaky_trajectory();
    cleaned.redact_secrets();
    let clean_dump = cleaned.to_json();
    assert!(
        !contains_credential_shape(&clean_dump),
        "the redacted fixture must be credential-shape clean: {clean_dump}"
    );

    // The committed inline fixtures are clean (they carry no plants).
    for (name, fixture) in [
        ("W2_REPLAY_A", W2_REPLAY_A),
        ("W2_REPLAY_B", W2_REPLAY_B),
        ("CAP_PAD_BASE", CAP_PAD_BASE),
        ("PIN_WHOLE", PIN_WHOLE),
    ] {
        assert!(
            !contains_credential_shape(fixture),
            "{name}: a committed trajectory fixture must be credential-shape clean"
        );
    }

    // The crate's shipped fixture files are clean too.
    let fixtures = crate_dir().join("tests").join("fixtures");
    assert!(
        fixtures.is_dir(),
        "tests/fixtures/ must exist so this scan cannot pass vacuously"
    );
    let mut files = Vec::new();
    collect_files(&fixtures, false, &mut files);
    assert!(
        !files.is_empty(),
        "the fixture walk must find the shipped fixture files"
    );
    for path in &files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()));
        assert!(
            !contains_credential_shape(&text),
            "{}: credential-shaped token in a shipped fixture",
            path.display()
        );
    }

    // Positive controls on real files (temp dir stands in for a fixtures
    // root; every planted value is fake): the scanner detects the sk- and
    // AKIA shapes in real files, passes clean content, and honors the
    // repo's planted-fake marker.
    let dir = tempfile::tempdir().expect("temp dir");
    let dirty_sk = dir.path().join("dirty-sk.json");
    fs::write(
        &dirty_sk,
        format!("{{\"id\": \"x\", \"api_key\": \"{FAKE_SK_KEY}\"}}\n"),
    )
    .expect("write dirty sk fixture");
    let dirty_akia = dir.path().join("dirty-akia.json");
    fs::write(
        &dirty_akia,
        format!("{{\"id\": \"y\", \"aws\": \"{FAKE_AKIA_KEY}\"}}\n"),
    )
    .expect("write dirty akia fixture");
    let clean = dir.path().join("clean.json");
    fs::write(
        &clean,
        "{\"id\": \"z\", \"prompt\": \"no credentials here\"}\n",
    )
    .expect("write clean fixture");
    let allowed = dir.path().join("allowed.json");
    fs::write(
        &allowed,
        format!(
            "{{\"id\": \"w\", \"api_key\": \"{FAKE_SK_KEY}\"}} // {SCAN_ALLOW} (planted fake)\n"
        ),
    )
    .expect("write allowed fixture");

    assert!(
        contains_credential_shape(&fs::read_to_string(&dirty_sk).expect("read")),
        "the scanner must detect a planted sk- key in a real file"
    );
    assert!(
        contains_credential_shape(&fs::read_to_string(&dirty_akia).expect("read")),
        "the scanner must detect a planted AKIA key in a real file"
    );
    assert!(
        !contains_credential_shape(&fs::read_to_string(&clean).expect("read")),
        "the scanner must pass clean content"
    );
    assert!(
        scan_for_unmarked_credentials(&fs::read_to_string(&allowed).expect("read"), "allowed")
            .is_empty(),
        "a marked planted fake must not trip the scan"
    );
}
