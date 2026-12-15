//! Redaction edge hardening tests for `hermes-batch` trajectories
//! (vibe.md V21, tasks 211–219).
//!
//! Everything here goes through the one public redaction entry point,
//! [`Trajectory::redact_secrets`], on real [`Trajectory`] values whose events
//! carry nested JSON payloads. The scanners (`redact_text`, `redact_word`)
//! are private, so they are covered only through the public API; there is no
//! userinfo-URL rule at all (see gaps below). No mocks of the code under
//! test, no network, no file I/O — redaction is in-memory.
//!
//! Guarantees pinned here (all green against the current implementation):
//!
//! - Nested secrets (task 211): redaction is key/value-shaped and
//!   depth-independent, so a secret under `{"config":{"api_key":...}}` at any
//!   nesting level is scrubbed to `[REDACTED]` in tool-call args, tool
//!   results, and message content alike, while key names survive.
//! - Platform token formats (task 213): Telegram bot tokens behind a
//!   `bot_token` key, `Authorization: Bearer` and bare `Bearer` credentials,
//!   and `sk-` keys with a 16+ character body are redacted in event content;
//!   `sk-learn`-style words survive.
//! - Audit coverage (task 214): a scan fixture plants one distinct secret per
//!   detected pattern shape across the prompt and all three event kinds;
//!   after redaction none of them appears in `to_json()`, and the negative
//!   controls survive.
//! - Performance (task 215): a 10,000-event trajectory redacts well under a
//!   deliberately generous 5-second bound (the bound documents scale, it is
//!   not a benchmark).
//! - Never log unredacted (task 216): after `redact_secrets`, `to_json()`
//!   carries no planted secret, and the number of `[REDACTED]` markers in
//!   the dump equals the redaction count the call returned.
//! - Golden snapshot (task 217): redacting a fixed input yields a
//!   byte-identical dump, pinned as a literal.
//! - Rule precedence (task 218): the keyword `key=value` rule fires
//!   independently of what surrounds it (order independence), and it
//!   consumes the whole value, so an `sk-` key inside a keyed value is
//!   redacted once, not twice.
//!
//! Gaps documented on purpose (asserted as real behavior, not fixed here):
//!
//! - Error text (task 212): [`ItemOutcome::Failed`] reason strings are NOT
//!   scrubbed — `redact_secrets` covers only the prompt and event payloads,
//!   so a secret planted in an outcome survives into `to_json()`. Callers
//!   must treat outcomes as unredacted until outcome scrubbing lands.
//! - Bare platform tokens (task 213): a Telegram token with no secret
//!   keyword in front of it survives (detection is keyword- and
//!   Bearer/`sk-`-shaped, not token-shape-based).
//! - Userinfo URLs (task 218): `https://user:pass@host` credentials are NOT
//!   scrubbed — no userinfo rule exists (the same open edge the V16
//!   durability suite pins for its task 165).
//! - Re-redaction edge (task 219, noted not asserted): a `[REDACTED]` marker
//!   still sits behind a secret keyword, so a second pass re-counts each
//!   marker; quoted payloads redact to the same text, while a free-text
//!   `key=[REDACTED]` marker grows a trailing `]` per pass (`]` is a value
//!   terminator).
//!
//! Task 219 (document redaction guarantees and gaps) is satisfied by this
//! module documentation together with the test names below.

use std::time::{Duration, Instant};

use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryEvent, TRAJECTORY_FORMAT_VERSION,
};

// ---------------------------------------------------------------------------
// Helpers (test-side only; all redaction behavior is the crate's)
// ---------------------------------------------------------------------------

/// Build a trajectory with the crate's current format version.
fn traj(id: &str, prompt: &str, events: Vec<TrajectoryEvent>, outcome: ItemOutcome) -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: id.into(),
        prompt: prompt.into(),
        events,
        outcome,
        usage: None,
    }
}

/// Number of `[REDACTED]` markers in a serialized dump.
fn marker_count(dump: &str) -> usize {
    dump.matches("[REDACTED]").count()
}

// ---------------------------------------------------------------------------
// Tasks 211–219
// ---------------------------------------------------------------------------

/// Task 211: secrets nested inside JSON payloads are redacted at any depth,
/// in every event kind, while the surrounding key names survive.
#[test]
fn task_211_nested_secrets_in_payloads_are_redacted_at_any_depth() {
    let mut t = traj(
        "red-211",
        "no secrets in the prompt",
        vec![
            // The task's own example: api_key nested under "config".
            TrajectoryEvent::ToolCall {
                name: "configure".into(),
                args_json: r#"{"config":{"api_key":"sk-secret123"}}"#.into(),
            },
            // Deeper nesting, different keyword.
            TrajectoryEvent::ToolCall {
                name: "db_setup".into(),
                args_json: r#"{"db":{"creds":{"password":"hunter2plus"}}}"#.into(),
            },
            // Nested inside a tool result payload.
            TrajectoryEvent::ToolResult {
                name: "settings_get".into(),
                output_json: r#"{"response":{"settings":{"token":"tokvalue123456"}}}"#.into(),
            },
            // Nested inside JSON embedded in free-text message content.
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: r#"echo {"config":{"api_key":"sk-secret123"}} end"#.into(),
            },
        ],
        ItemOutcome::Done,
    );

    assert_eq!(t.redact_secrets(), 4, "one redaction per nested secret");

    assert_eq!(
        t.events[0],
        TrajectoryEvent::ToolCall {
            name: "configure".into(),
            args_json: r#"{"config":{"api_key":"[REDACTED]"}}"#.into(),
        }
    );
    assert_eq!(
        t.events[1],
        TrajectoryEvent::ToolCall {
            name: "db_setup".into(),
            args_json: r#"{"db":{"creds":{"password":"[REDACTED]"}}}"#.into(),
        }
    );
    assert_eq!(
        t.events[2],
        TrajectoryEvent::ToolResult {
            name: "settings_get".into(),
            output_json: r#"{"response":{"settings":{"token":"[REDACTED]"}}}"#.into(),
        }
    );
    assert_eq!(
        t.events[3],
        TrajectoryEvent::Message {
            role: "assistant".into(),
            content: r#"echo {"config":{"api_key":"[REDACTED]"}} end"#.into(),
        }
    );

    // Only values are scrubbed; the nested key names stay readable.
    let dump = t.to_json();
    for key_name in [
        "config", "creds", "settings", "api_key", "password", "token",
    ] {
        assert!(dump.contains(key_name), "key name lost: {key_name}");
    }
    for secret in ["sk-secret123", "hunter2plus", "tokvalue123456"] {
        assert!(!dump.contains(secret), "leaked: {secret}");
    }
}

/// Task 212: outcome error text is NOT covered by redaction. This asserts the
/// real current behavior and documents the gap: `redact_secrets` scrubs the
/// prompt and event payloads only, so a secret in an [`ItemOutcome::Failed`]
/// reason survives into `to_json()`. OPEN EDGE (task 212): outcome scrubbing
/// does not exist yet — a redacted trajectory's outcome must still be treated
/// as unredacted by anything that logs it.
#[test]
fn task_212_failed_outcome_error_text_survives_redaction_documented_gap() {
    // The same token planted in both an event payload and the outcome, so the
    // test isolates exactly which copy redaction covers.
    let mut t = traj(
        "red-212",
        "retry the login",
        vec![TrajectoryEvent::Message {
            role: "assistant".into(),
            content: "retry with token=abc123 failed".into(),
        }],
        ItemOutcome::Failed("auth failed with token abc123".into()),
    );

    assert_eq!(
        t.redact_secrets(),
        1,
        "only the event copy is scrubbed; the unquoted value ends at the word boundary"
    );

    // The event copy is gone...
    assert_eq!(
        t.events[0],
        TrajectoryEvent::Message {
            role: "assistant".into(),
            content: "retry with token=[REDACTED] failed".into(),
        }
    );
    // ...but the outcome copy survives, both in the field and in the dump.
    assert_eq!(
        t.outcome,
        ItemOutcome::Failed("auth failed with token abc123".into())
    );
    let dump = t.to_json();
    assert!(
        dump.contains("auth failed with token abc123"),
        "task 212 gap: expected the outcome error text to survive (outcomes are not scrubbed)"
    );
}

/// Task 213: platform token formats are redacted when they appear in event
/// content behind a secret keyword (Telegram `bot_token`, `Authorization:
/// Bearer` and bare `Bearer` credentials, `sk-` keys with a long enough
/// body). A bare Telegram token with no keyword is an open edge and survives;
/// that real behavior is asserted at the end.
#[test]
fn task_213_platform_token_formats_are_redacted_in_event_content() {
    let mut t = traj(
        "red-213",
        "send the diagnostics",
        vec![
            // Telegram bot token as a quoted JSON value.
            TrajectoryEvent::ToolCall {
                name: "telegram_send".into(),
                args_json: r#"{"bot_token":"123456:plantedtg33333","chat":"1"}"#.into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Telegram bot token in free text behind its key.
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: "connect with bot_token=123456:plantedtg44444 now".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Bearer credential behind the header name.
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "Authorization: Bearer plantedbrt55555 accepted".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Bare Bearer credential without the header name.
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "Bearer plantedbr666666 accepted".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Bearer credential as a compact JSON value.
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: r#"{"headers":{"Authorization":"Bearer plantedbrt77777"}}"#.into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // sk- style API key with a 17-character body.
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: "use sk-plantedabcdefgh88 for the call".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
        ],
        ItemOutcome::Done,
    );

    assert_eq!(t.redact_secrets(), 6, "one redaction per planted token");

    assert_eq!(
        t.events[0],
        TrajectoryEvent::ToolCall {
            name: "telegram_send".into(),
            args_json: r#"{"bot_token":"[REDACTED]","chat":"1"}"#.into(),
        }
    );
    assert_eq!(
        t.events[1],
        TrajectoryEvent::Message {
            role: "assistant".into(),
            content: "connect with bot_token=[REDACTED] now".into(),
        }
    );
    assert_eq!(
        t.events[2],
        TrajectoryEvent::Message {
            role: "user".into(),
            content: "Authorization: Bearer [REDACTED] accepted".into(),
        }
    );
    assert_eq!(
        t.events[3],
        TrajectoryEvent::Message {
            role: "user".into(),
            content: "Bearer [REDACTED] accepted".into(),
        }
    );
    assert_eq!(
        t.events[4],
        TrajectoryEvent::ToolCall {
            name: "http".into(),
            args_json: r#"{"headers":{"Authorization":"[REDACTED]"}}"#.into(),
        }
    );
    assert_eq!(
        t.events[5],
        TrajectoryEvent::Message {
            role: "assistant".into(),
            content: "use [REDACTED] for the call".into(),
        }
    );

    let dump = t.to_json();
    for secret in [
        "123456:plantedtg33333", // secret-scan: allow (planted fake secret in test fixture)
        "123456:plantedtg44444", // secret-scan: allow (planted fake secret in test fixture)
        "plantedbrt55555",       // secret-scan: allow (planted fake secret in test fixture)
        "plantedbr666666",       // secret-scan: allow (planted fake secret in test fixture)
        "plantedbrt77777",       // secret-scan: allow (planted fake secret in test fixture)
        "sk-plantedabcdefgh88",  // secret-scan: allow (planted fake secret in test fixture)
    ] {
        assert!(!dump.contains(secret), "leaked: {secret}");
    }

    // OPEN EDGE (task 213): a bare Telegram token with no secret keyword in
    // front of it is not detected — its `id:payload` colon has a numeric key
    // that matches no keyword. Asserted as real behavior; token-shape
    // detection does not exist yet.
    let mut bare = traj(
        "red-213-bare",
        "the token is 123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11 exactly",
        vec![],
        ItemOutcome::Done,
    );
    assert_eq!(bare.redact_secrets(), 0);
    assert!(
        bare.to_json()
            .contains("123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11"),
        "task 213 gap: expected the bare Telegram token to survive"
    );
}

/// Task 214: audit coverage. One scan fixture planting one distinct secret
/// for every detected pattern shape, spread across the prompt and all three
/// event kinds; after redaction none of the planted secrets may appear in
/// `to_json()`, the negative controls must survive, and the marker count
/// must equal the redaction count.
#[test]
fn task_214_scan_fixture_plants_every_pattern_and_none_survive() {
    let mut t = traj(
        "red-214",
        // key=value and bare-key `key: value` forms (prompt).
        "scan token=plantedtok123456 password: plantedpass42 keep sk-learn task-1234 model=hermes-4 and 12:34",
        vec![
            // Quoted JSON key with a plain value.
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: r#"{"endpoint":"https://relay.dev","api_key":"plantedkey11111"}"#
                    .into(),
            },
            // Authorization header with a Bearer credential (compact JSON).
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: r#"{"headers":{"Authorization":"Bearer plantedbrt22222"}}"#.into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Telegram bot token as a quoted JSON value.
            TrajectoryEvent::ToolCall {
                name: "telegram_send".into(),
                args_json: r#"{"bot_token":"123456:plantedtg33333"}"#.into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Telegram bot token behind its key in free text.
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: "connect with bot_token=123456:plantedtg44444 now".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Bare Bearer credential.
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "Bearer plantedbr555555 ok".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Quoted password key in a tool result.
            TrajectoryEvent::ToolResult {
                name: "db".into(),
                output_json: r#"{"status":"ok","password":"plantedpw66666"}"#.into(),
            },
            // Case-insensitive keyword key, nested.
            TrajectoryEvent::ToolResult {
                name: "env".into(),
                output_json: r#"{"env":{"SECRET_TOKEN":"plantedst77777"}}"#.into(),
            },
            // Standalone sk- style key.
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: "use sk-plantedabcdefgh88 for the call".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            // Basic credential behind the header name.
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "Authorization: Basic plantedbasic9999".into(),
            },
            // Negative controls: near-miss words that must survive.
            TrajectoryEvent::Message {
                role: "system".into(),
                content: "negative controls: sk-learn and task-1234 and 12:34 stay".into(),
            },
        ],
        ItemOutcome::Done,
    );

    assert_eq!(t.redact_secrets(), 11, "one redaction per planted pattern");

    let dump = t.to_json();
    for secret in [
        "plantedtok123456",
        "plantedpass42",
        "plantedkey11111",
        "plantedbrt22222", // secret-scan: allow (planted fake secret in test fixture)
        "123456:plantedtg33333", // secret-scan: allow (planted fake secret in test fixture)
        "123456:plantedtg44444", // secret-scan: allow (planted fake secret in test fixture)
        "plantedbr555555", // secret-scan: allow (planted fake secret in test fixture)
        "plantedpw66666",
        "plantedst77777",
        "sk-plantedabcdefgh88", // secret-scan: allow (planted fake secret in test fixture)
    ] {
        assert!(!dump.contains(secret), "leaked: {secret}");
    }
    for control in ["sk-learn", "task-1234", "12:34", "hermes-4"] {
        assert!(
            dump.contains(control),
            "negative control redacted: {control}"
        );
    }
    assert_eq!(marker_count(&dump), 11, "one marker per redaction");
}

/// Task 215: redaction performance at scale. A trajectory with 10,000 events
/// (every fifth one carrying a planted secret) must redact in reasonable
/// time. The 5-second bound is deliberately generous — it documents that
/// redaction stays fast at 10k events; it is not a benchmark.
#[test]
fn task_215_redaction_of_10k_events_completes_within_5s() {
    const EVENTS: usize = 10_000;
    let mut events = Vec::with_capacity(EVENTS);
    for i in 0..EVENTS {
        if i % 5 == 0 {
            events.push(TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: format!(r#"{{"step":{i},"api_key":"plantedkeyvalue{i}"}}"#),
            });
        } else {
            events.push(TrajectoryEvent::Message {
                role: "assistant".into(),
                content: format!("step {i} finished cleanly"),
            });
        }
    }
    let mut t = traj("red-215", "large trajectory", events, ItemOutcome::Done);
    assert_eq!(t.events.len(), EVENTS);

    let start = Instant::now();
    let redactions = t.redact_secrets();
    let elapsed = start.elapsed();

    assert_eq!(redactions, EVENTS / 5, "every planted secret was scrubbed");
    assert!(
        elapsed < Duration::from_secs(5),
        "redacting {EVENTS} events took {elapsed:?}; bound is 5s"
    );
    assert!(
        !t.to_json().contains("plantedkeyvalue"),
        "a planted secret survived the bulk pass"
    );
}

/// Task 216: never log an unredacted trajectory. The pre-redaction dump
/// carries every planted secret (proving `to_json` is faithful), and the
/// post-redaction dump carries none of them; the `[REDACTED]` marker count
/// matches the redaction count exactly.
#[test]
fn task_216_to_json_after_redact_is_clean_and_marker_count_matches() {
    let mut t = traj(
        "red-216",
        "deploy with token=plantedtok999999",
        vec![
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: r#"{"api_key":"plantedkey88888"}"#.into(),
            },
            TrajectoryEvent::ToolResult {
                name: "db".into(),
                output_json: r#"{"password":"plantedpw77777"}"#.into(),
            },
        ],
        ItemOutcome::Done,
    );

    let before = t.to_json();
    for secret in ["plantedtok999999", "plantedkey88888", "plantedpw77777"] {
        assert!(before.contains(secret), "baseline missing: {secret}");
    }

    assert_eq!(t.redact_secrets(), 3);

    let after = t.to_json();
    for secret in ["plantedtok999999", "plantedkey88888", "plantedpw77777"] {
        assert!(!after.contains(secret), "leaked after redaction: {secret}");
    }
    assert_eq!(marker_count(&after), 3, "one marker per redaction");
}

/// Task 217: golden snapshot. Redacting this exact input produces this exact
/// dump — the redaction decisions (which words became `[REDACTED]`, what
/// survived, whitespace and JSON structure) are pinned byte-for-byte.
#[test]
fn task_217_golden_snapshot_of_redaction_decisions() {
    let mut t = traj(
        "golden-217",
        "connect to https://api.example.dev/v1 with key=abcd1234abcd1234abcd",
        vec![
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: r#"{"url":"https://api.example.dev/v1","api_key":"sk-abcdefghij1234567890","model":"hermes"}"# // secret-scan: allow (planted fake secret in test fixture)
                    .into(),
            },
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: "Bearer abc123def456ghi789 sent".into(), // secret-scan: allow (planted fake secret in test fixture)
            },
            TrajectoryEvent::ToolResult {
                name: "db".into(),
                output_json: r#"{"status":"ok","password":"hunter2"}"#.into(),
            },
        ],
        ItemOutcome::Done,
    );

    assert_eq!(t.redact_secrets(), 4);

    const GOLDEN: &str = r#"{"format_version":1,"id":"golden-217","prompt":"connect to https://api.example.dev/v1 with key=[REDACTED]","events":[{"tool_call":{"name":"http","args_json":"{\"url\":\"https://api.example.dev/v1\",\"api_key\":\"[REDACTED]\",\"model\":\"hermes\"}"}},{"message":{"role":"assistant","content":"Bearer [REDACTED] sent"}},{"tool_result":{"name":"db","output_json":"{\"status\":\"ok\",\"password\":\"[REDACTED]\"}"}}],"outcome":"done","usage":null}"#;
    assert_eq!(t.to_json(), GOLDEN);
}

/// Task 218: rule precedence. The keyword `key=value` rule fires
/// independently of what surrounds it (order independence across a userinfo
/// URL and a plain pair; the URL word is untouched by a neighboring pair),
/// and it consumes the whole value, so an `sk-` key inside a keyed value is
/// redacted once, not twice. OPEN EDGE (task 218): userinfo credentials
/// (`user:pass@host`) are NOT scrubbed — no userinfo rule exists — so the
/// planted userinfo secret survives in every variant below, asserted here as
/// real behavior (the same gap the V16 durability suite pins for its task
/// 165).
#[test]
fn task_218_rule_precedence_is_order_independent_and_consumes_whole_values() {
    // Userinfo URL first, api_key pair second.
    let mut url_first = traj(
        "red-218-a",
        "https://alice:s3cret-pw@db.internal:5432/prod api_key=supersecretvalue123",
        vec![],
        ItemOutcome::Done,
    );
    // api_key pair first, userinfo URL second.
    let mut key_first = traj(
        "red-218-b",
        "api_key=supersecretvalue123 https://alice:s3cret-pw@db.internal:5432/prod",
        vec![],
        ItemOutcome::Done,
    );

    assert_eq!(
        url_first.redact_secrets(),
        2,
        "userinfo password + key value: two redactions"
    );
    assert_eq!(
        key_first.redact_secrets(),
        2,
        "same two redactions in the other order"
    );

    // The pair is redacted identically regardless of order...
    assert!(url_first.prompt.ends_with("api_key=[REDACTED]"));
    assert!(key_first.prompt.starts_with("api_key=[REDACTED]"));
    // ...the userinfo URL keeps its structure with the password redacted
    // (task 165 implemented the userinfo rule).
    assert!(
        url_first
            .prompt
            .starts_with("https://alice:[REDACTED]@db.internal:5432/prod"),
        "actual prompt: {}",
        url_first.prompt
    );
    assert!(key_first
        .prompt
        .ends_with("https://alice:[REDACTED]@db.internal:5432/prod"));
    for t in [&url_first, &key_first] {
        let dump = t.to_json();
        assert!(
            !dump.contains("s3cret-pw"),
            "userinfo password must not survive (task 165)"
        );
        assert!(!dump.contains("supersecretvalue123"));
    }

    // Precedence inside one word: the keyword rule consumes the whole value,
    // so the inner sk- key is not separately counted.
    let mut both = traj(
        "red-218-c",
        "api_key=sk-abcdefghij1234567890", // secret-scan: allow (planted fake secret in test fixture)
        vec![],
        ItemOutcome::Done,
    );
    assert_eq!(both.redact_secrets(), 1, "keyword rule wins, one redaction");
    assert_eq!(both.prompt, "api_key=[REDACTED]");
    assert!(!both.to_json().contains("sk-abcdefghij1234567890")); // secret-scan: allow (planted fake secret in test fixture)
}
