//! Provenance hardening for `hermes-batch` (vibe.md V30, tasks 301–310).
//!
//! The provenance record for a batch item IS a [`Trajectory`]:
//! `format_version` + `id` + `prompt` + `events` + `outcome` + `usage`
//! (`crates/hermes-batch/src/trajectories.rs`). These tests drive the real
//! public APIs — [`run_batch`] over a scripted [`ItemExecutor`] double and
//! the real [`Trajectory`] type with its real [`Trajectory::redact_secrets`]
//! — and pin the V30 contract:
//!
//! | task | test |
//! |------|------|
//! | 301 | `v301_batch_lineage_rows_map_a_run_report` |
//! | 302 | `v302_lineage_identity_survives_retry_with_resume` |
//! | 303 | `v303_lineage_redaction_scrubs_planted_secrets` |
//! | 304 | `v304_trajectory_schema_snapshot_pins_keys_and_order` |
//! | 305 | `v305_lineage_dump_contains_no_token_shaped_strings` |
//! | 306 | `v306_provenance_tests_use_synthetic_credentials_only` |
//! | 307 | `v307_no_mock_audit_of_trajectories_and_runner` |
//! | 308 | `v308_secret_scan_for_the_fixtures` |
//! | 309 | `v309_capped_jsonl_export_truncates_the_list_not_records` |
//! | 310 | `v310_provenance_limits_are_documented` (`#[ignore]`: docs gap) |
//!
//! No live network, no live credentials: every secret-shaped literal in this
//! file is synthetic and carries the repo `secret-scan: allow` marker
//! (tasks 306, 308). Test doubles (the scripted executor, the report to
//! lineage mapping, the capped JSONL export) live in this file only, per
//! RULES.md "No mock code". Two `#[ignore]`d tests pin infrastructure that
//! does not exist yet and name exactly what must be built to un-ignore them.
//! CI executes the suite (RULES.md §0.1: agent sessions never run project
//! code).

use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryEvent, TRAJECTORY_FORMAT_VERSION,
};
use hermes_batch::{
    run_batch, Batch, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig, RunReport,
    RunnerError, Usage,
};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

// ── synthetic fixtures (tasks 306, 308) ────────────────────────────────────
// Every secret-shaped literal below is fake and marked for the repo secret
// scan; nothing here authenticates against any service.

const CANARY_BEARER: &str = "canarytok1234567890"; // secret-scan: allow (planted fake secret in test fixture)
const CANARY_API_KEY: &str = "canarykey9876543210"; // secret-scan: allow (planted fake secret in test fixture)
const CANARY_JSON_TOKEN: &str = "canarytok0987654321xyz"; // secret-scan: allow (planted fake secret in test fixture)
const CANARY_PASSWORD: &str = "hunter2canary"; // secret-scan: allow (planted fake secret in test fixture)
const CANARY_SK_KEY: &str = "sk-canary0123456789abcdef"; // secret-scan: allow (planted fake secret in test fixture)

const ALL_CANARIES: [&str; 5] = [
    CANARY_BEARER,
    CANARY_API_KEY,
    CANARY_JSON_TOKEN,
    CANARY_PASSWORD,
    CANARY_SK_KEY,
];

// ── test doubles and test-side helpers (allowed here by RULES.md) ──────────

/// Test double for [`ItemExecutor`] (RULES.md allows doubles under `tests/`):
/// returns a canned [`Usage`], emits the events a production executor would
/// capture, and fails each listed id exactly once so a retry of that id
/// succeeds (the task 302 batch-retry scenario).
struct ScriptedExecutor {
    usage: Usage,
    fail_once: Mutex<Vec<String>>,
    events: HashMap<String, Vec<TrajectoryEvent>>,
    emitted: Mutex<HashMap<String, Vec<TrajectoryEvent>>>,
    executed: Mutex<Vec<String>>,
}

impl ScriptedExecutor {
    fn new(usage: Usage) -> Self {
        Self {
            usage,
            fail_once: Mutex::new(Vec::new()),
            events: HashMap::new(),
            emitted: Mutex::new(HashMap::new()),
            executed: Mutex::new(Vec::new()),
        }
    }

    fn failing_once(mut self, ids: &[&str]) -> Self {
        self.fail_once = Mutex::new(ids.iter().map(|s| s.to_string()).collect());
        self
    }

    fn with_events(mut self, events: HashMap<String, Vec<TrajectoryEvent>>) -> Self {
        self.events = events;
        self
    }

    fn executed(&self) -> Vec<String> {
        self.executed.lock().unwrap().clone()
    }

    fn emitted(&self) -> HashMap<String, Vec<TrajectoryEvent>> {
        self.emitted.lock().unwrap().clone()
    }
}

impl ItemExecutor for ScriptedExecutor {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.executed
            .lock()
            .unwrap()
            .push(item.id.as_str().to_string());
        if let Some(evts) = self.events.get(item.id.as_str()) {
            self.emitted
                .lock()
                .unwrap()
                .insert(item.id.as_str().to_string(), evts.clone());
        }
        let mut fail = self.fail_once.lock().unwrap();
        if let Some(pos) = fail.iter().position(|id| id == item.id.as_str()) {
            fail.remove(pos);
            drop(fail);
            return Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: format!("transient failure in {}", item.id),
            });
        }
        drop(fail);
        Ok(Some(self.usage))
    }
}

/// Task 301: the lineage record of one batch item IS a [`Trajectory`]. Maps
/// a [`RunReport`] to lineage rows in input order. Queued items never ran,
/// so they carry no lineage record (their real results live in the earlier
/// run — task 20 resume semantics).
fn lineage_rows(
    batch: &Batch,
    report: &RunReport,
    events: &HashMap<String, Vec<TrajectoryEvent>>,
) -> Vec<Trajectory> {
    report
        .results
        .iter()
        .filter_map(|r| {
            let outcome = match r.state {
                JobState::Done => ItemOutcome::Done,
                JobState::Failed => {
                    ItemOutcome::Failed(r.error.clone().unwrap_or_else(|| "unknown failure".into()))
                }
                JobState::Cancelled => ItemOutcome::Cancelled,
                // Never ran: no lineage record exists.
                JobState::Queued | JobState::Running => return None,
            };
            let prompt = batch
                .items()
                .iter()
                .find(|i| i.id == r.id)
                .map(|i| i.prompt.clone())
                .unwrap_or_default();
            Some(Trajectory {
                format_version: TRAJECTORY_FORMAT_VERSION,
                id: r.id.as_str().to_string(),
                prompt,
                events: events.get(r.id.as_str()).cloned().unwrap_or_default(),
                outcome,
                usage: r.usage,
            })
        })
        .collect()
}

/// Task 309: JSONL export of lineage rows under a byte cap. Over-cap
/// truncates the EXPORT LIST (export stops before the first row that would
/// overflow the cap); every exported record stays complete.
fn export_jsonl_capped(rows: &[Trajectory], cap: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut used = 0usize;
    for row in rows {
        let mut line = row.to_json();
        line.push('\n');
        if used + line.len() > cap {
            break;
        }
        used += line.len();
        out.push(line);
    }
    out
}

/// Hand-rolled mirror of the repo secret-scan pattern in
/// `crates/xtask/src/main.rs::scan_secrets` (PEM private-key headers, AWS
/// access-key ids, GitHub and Slack tokens, 20+-char sk- keys). This crate
/// has no regex dependency, so the char-class walk is written out.
fn contains_secret_pattern(s: &str) -> bool {
    let b = s.as_bytes();
    let alnum = |c: u8| c.is_ascii_alphanumeric();
    // PEM headers: a BEGIN marker followed by a PRIVATE-KEY marker
    // anywhere after it. Checked once on char-boundary-safe finds (a
    // per-byte slice of the string panics inside multi-byte UTF-8).
    if let Some(begin) = s.find("-----BEGIN") {
        // secret-scan: allow (PEM detection code, not a secret)
        // secret-scan: allow (PEM detection code, not a secret)
        if s[begin..].contains("PRIVATE KEY-----") {
            return true;
        }
    }
    for i in 0..b.len() {
        let rest = b.get(i..).unwrap_or(&[]);
        if rest.starts_with(b"AKIA") {
            let n = b
                .get(i + 4..)
                .unwrap_or(&[])
                .iter()
                .take_while(|&&c| c.is_ascii_digit() || c.is_ascii_uppercase())
                .count();
            if n >= 16 {
                return true;
            }
        }
        if rest.starts_with(b"ghp_") || rest.starts_with(b"gho_") {
            let n = b
                .get(i + 4..)
                .unwrap_or(&[])
                .iter()
                .take_while(|&&c| alnum(c))
                .count();
            if n >= 36 {
                return true;
            }
        }
        if rest.starts_with(b"xox")
            && matches!(b.get(i + 3), Some(c) if matches!(*c, b'b' | b'p' | b'a' | b'r' | b's'))
            && b.get(i + 4) == Some(&b'-')
        {
            let n = b
                .get(i + 5..)
                .unwrap_or(&[])
                .iter()
                .take_while(|&&c| alnum(c) || c == b'-')
                .count();
            if n >= 10 {
                return true;
            }
        }
        if rest.starts_with(b"sk-") {
            let n = b
                .get(i + 3..)
                .unwrap_or(&[])
                .iter()
                .take_while(|&&c| alnum(c))
                .count();
            if n >= 20 {
                return true;
            }
        }
    }
    false
}

/// Source lines matching the repo secret pattern without the
/// `secret-scan: allow` marker (same allowance as the xtask gate).
fn unmarked_secret_lines(source: &str) -> Vec<String> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| contains_secret_pattern(line) && !line.contains("secret-scan: allow"))
        .map(|(n, line)| format!("line {}: {line}", n + 1))
        .collect()
}

/// Task 305 canary check: token-shaped strings in a lineage dump — exact
/// planted canaries, an unredacted credential after a Bearer marker, or any
/// repo secret pattern. `[REDACTED]` is the expected placeholder, never a
/// hit.
fn token_shaped_hits(dump: &str) -> Vec<String> {
    let mut hits = Vec::new();
    if contains_secret_pattern(dump) {
        hits.push("repo secret-scan pattern".to_string());
    }
    for canary in ALL_CANARIES {
        if dump.contains(canary) {
            hits.push(format!("canary {canary}"));
        }
    }
    let words: Vec<&str> = dump.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let bare = word.trim_matches(|c| c == '"' || c == '\'');
        if bare.eq_ignore_ascii_case("bearer") {
            if let Some(next) = words.get(i + 1) {
                let token = next.trim_matches(|c| c == '"' || c == '\'');
                if token != "[REDACTED]" && token.len() >= 8 {
                    hits.push(format!("unredacted credential after Bearer: {token}"));
                }
            }
        }
    }
    hits
}

/// Two-item batch: `x` carries the planted secrets, `y` is clean.
fn canary_batch() -> Batch {
    Batch::from_items(vec![
        BatchItem {
            id: JobId::try_new("x").unwrap(),
            prompt: canary_prompt(),
        },
        BatchItem {
            id: JobId::try_new("y").unwrap(),
            prompt: "summarize the changelog and list the skipped tests".into(),
        },
    ])
    .unwrap()
}

fn canary_prompt() -> String {
    format!(
        "authorize acct-7 at api.example.dev with Authorization: Bearer {CANARY_BEARER} \
         and api_key={CANARY_API_KEY} before the merge"
    )
}

/// Events the production executor would capture for item `x`, with one
/// planted secret per payload kind.
fn canary_events() -> HashMap<String, Vec<TrajectoryEvent>> {
    HashMap::from([(
        "x".to_string(),
        vec![
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: format!(r#"{{"tool":"http","api_token":"{CANARY_JSON_TOKEN}"}}"#),
            },
            TrajectoryEvent::ToolResult {
                name: "http".into(),
                output_json: format!(r#"{{"note":"{CANARY_SK_KEY}"}}"#),
            },
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: format!("password: {CANARY_PASSWORD} and clean text stays"),
            },
        ],
    )])
}

// ── task 301 ───────────────────────────────────────────────────────────────

#[test]
fn v301_batch_lineage_rows_map_a_run_report() {
    let batch = Batch::from_items(vec![
        BatchItem {
            id: JobId::try_new("a").unwrap(),
            prompt: "first item".into(),
        },
        BatchItem {
            id: JobId::try_new("b").unwrap(),
            prompt: "second item".into(),
        },
        BatchItem {
            id: JobId::try_new("c").unwrap(),
            prompt: "third item".into(),
        },
    ])
    .unwrap();
    let usage = Usage {
        input_tokens: 11,
        output_tokens: 7,
    };
    let events = HashMap::from([(
        "a".to_string(),
        vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "hello".into(),
            },
            TrajectoryEvent::ToolCall {
                name: "search".into(),
                args_json: r#"{"query":"lineage"}"#.into(),
            },
        ],
    )]);
    let executor = ScriptedExecutor::new(usage).with_events(events);
    let report = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    let rows = lineage_rows(&batch, &report, &executor.emitted());

    assert_eq!(
        rows.len(),
        batch.len(),
        "task 301: one lineage record per item"
    );
    for (row, item) in rows.iter().zip(batch.items()) {
        assert_eq!(
            row.format_version, TRAJECTORY_FORMAT_VERSION,
            "task 301: the lineage record carries the format version"
        );
        assert_eq!(
            row.id,
            item.id.as_str(),
            "task 301: the lineage id is the batch item id"
        );
        assert_eq!(row.prompt, item.prompt);
        assert_eq!(row.outcome, ItemOutcome::Done);
        assert_eq!(
            row.usage,
            Some(usage),
            "task 301: the lineage record carries the item usage"
        );
    }
    assert_eq!(
        rows[0].events,
        vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "hello".into(),
            },
            TrajectoryEvent::ToolCall {
                name: "search".into(),
                args_json: r#"{"query":"lineage"}"#.into(),
            },
        ],
        "task 301: lineage events are the recorded event stream, in order"
    );
}

// ── task 302 ───────────────────────────────────────────────────────────────

#[test]
fn v302_lineage_identity_survives_retry_with_resume() {
    let batch = Batch::from_items(vec![
        BatchItem {
            id: JobId::try_new("a").unwrap(),
            prompt: "survives".into(),
        },
        BatchItem {
            id: JobId::try_new("b").unwrap(),
            prompt: "retried".into(),
        },
        BatchItem {
            id: JobId::try_new("c").unwrap(),
            prompt: "also survives".into(),
        },
    ])
    .unwrap();
    let usage = Usage {
        input_tokens: 5,
        output_tokens: 9,
    };
    let executor = ScriptedExecutor::new(usage).failing_once(&["b"]);
    let no_events: HashMap<String, Vec<TrajectoryEvent>> = HashMap::new();

    let first = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let rows1 = lineage_rows(&batch, &first, &no_events);
    assert_eq!(
        rows1.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "b", "c"]
    );
    let b1 = rows1.iter().find(|r| r.id == "b").unwrap();
    assert_eq!(
        b1.outcome,
        ItemOutcome::Failed("transient failure in b".into())
    );

    // Re-run with resume: `a` completed, so only the failed `b` and the
    // unstarted `c` execute again.
    let resume = vec![batch.items()[0].id.clone()];
    let second = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert_eq!(
        executor.executed(),
        vec!["a", "b", "c", "b", "c"],
        "task 302: `a` is resumed, not re-executed"
    );

    let rows2 = lineage_rows(&batch, &second, &no_events);
    assert_eq!(
        rows2.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "b", "c"]
    );
    let b2 = rows2.iter().find(|r| r.id == "b").unwrap();
    assert_eq!(
        b1.id, b2.id,
        "task 302: the retried item's lineage record carries the SAME id across runs"
    );
    assert_eq!(
        b2.outcome,
        ItemOutcome::Done,
        "task 302: the retry succeeded"
    );

    let a1 = rows1.iter().find(|r| r.id == "a").unwrap();
    let a2 = rows2.iter().find(|r| r.id == "a").unwrap();
    assert_eq!(a1.id, a2.id);
    assert_eq!(
        a1.usage,
        Some(usage),
        "the first run's record holds a's real usage"
    );
    assert_eq!(
        a2.usage, None,
        "task 20: a resumed record is Done without executing; usage stays in the earlier run's record"
    );
}

// ── task 303 ───────────────────────────────────────────────────────────────

#[test]
fn v303_lineage_redaction_scrubs_planted_secrets() {
    let batch = canary_batch();
    let executor = ScriptedExecutor::new(Usage {
        input_tokens: 1,
        output_tokens: 2,
    })
    .with_events(canary_events());
    let report = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let mut rows = lineage_rows(&batch, &report, &executor.emitted());
    assert_eq!(rows.len(), 2);

    // The lineage passes through the REAL redaction before persisting.
    let total_redactions: usize = rows.iter_mut().map(|row| row.redact_secrets()).sum();
    assert_eq!(
        total_redactions, 5,
        "task 303: one redaction per planted secret (2 prompt + 3 event payloads)"
    );

    let x = rows.iter().find(|r| r.id == "x").unwrap();
    for canary in ALL_CANARIES {
        assert!(!x.prompt.contains(canary), "leaked in prompt: {canary}");
        for event in &x.events {
            let field = match event {
                TrajectoryEvent::Message { content, .. } => content,
                TrajectoryEvent::ToolCall { args_json, .. } => args_json,
                TrajectoryEvent::ToolResult { output_json, .. } => output_json,
            };
            assert!(!field.contains(canary), "leaked in event payload: {canary}");
        }
    }
    assert_eq!(
        x.events[0],
        TrajectoryEvent::ToolCall {
            name: "http".into(),
            args_json: r#"{"tool":"http","api_token":"[REDACTED]"}"#.into(),
        },
        "task 303: redaction keeps the JSON structure of event payloads"
    );
    assert!(x.prompt.contains("[REDACTED]"));

    // Redaction must not corrupt the record: it still parses as a v1 trajectory.
    let reparsed = Trajectory::from_json(&x.to_json()).unwrap();
    assert_eq!(reparsed.id, "x");
    assert!(reparsed.prompt.contains("[REDACTED]"));

    // Clean items pass through untouched.
    let y = rows.iter().find(|r| r.id == "y").unwrap();
    assert_eq!(
        y.prompt,
        "summarize the changelog and list the skipped tests"
    );
    assert!(!y.to_json().contains("[REDACTED]"));
}

// ── task 304 ───────────────────────────────────────────────────────────────

#[test]
fn v304_trajectory_schema_snapshot_pins_keys_and_order() {
    let t = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "snap-1".into(),
        prompt: "snapshot the schema".into(),
        events: vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "hi".into(),
            },
            TrajectoryEvent::ToolCall {
                name: "search".into(),
                args_json: "{}".into(),
            },
            TrajectoryEvent::ToolResult {
                name: "search".into(),
                output_json: "{}".into(),
            },
        ],
        outcome: ItemOutcome::Done,
        usage: Some(Usage {
            input_tokens: 3,
            output_tokens: 4,
        }),
    };
    let v: serde_json::Value = serde_json::from_str(&t.to_json()).unwrap();
    let obj = v.as_object().unwrap();

    let keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
    assert_eq!(
        keys.iter()
            .copied()
            .collect::<std::collections::HashSet<&str>>(),
        [
            "format_version",
            "id",
            "prompt",
            "events",
            "outcome",
            "usage"
        ]
        .into_iter()
        .collect::<std::collections::HashSet<&str>>(),
        "task 304: the serde key set is pinned"
    );
    assert_eq!(
        keys,
        vec![
            "format_version",
            "id",
            "prompt",
            "events",
            "outcome",
            "usage"
        ],
        "task 304: key ORDER is part of the schema (workspace serde_json pins preserve_order)"
    );
    assert_eq!(
        v["format_version"].as_u64(),
        Some(u64::from(TRAJECTORY_FORMAT_VERSION)),
        "format_version serializes as a number"
    );

    let events = v["events"].as_array().unwrap();
    let tags: Vec<&str> = events
        .iter()
        .map(|e| e.as_object().unwrap().keys().next().unwrap().as_str())
        .collect();
    assert_eq!(
        tags,
        vec!["message", "tool_call", "tool_result"],
        "task 304: snake_case event tags, in variant order"
    );
    assert_eq!(
        events[0]["message"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
        vec!["role", "content"]
    );
    assert_eq!(
        events[1]["tool_call"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
        vec!["name", "args_json"]
    );
    assert_eq!(
        events[2]["tool_result"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
        vec!["name", "output_json"]
    );

    assert_eq!(
        serde_json::to_string(&ItemOutcome::Done).unwrap(),
        r#""done""#
    );
    assert_eq!(
        serde_json::to_string(&ItemOutcome::Cancelled).unwrap(),
        r#""cancelled""#
    );
    assert_eq!(
        serde_json::to_string(&ItemOutcome::Failed("boom".into())).unwrap(),
        r#"{"failed":"boom"}"#,
        "task 304: a failed outcome keeps its reason"
    );

    // The pinned schema is the schema the reader accepts.
    assert_eq!(Trajectory::from_json(&t.to_json()).unwrap(), t);
}

// ── task 305 ───────────────────────────────────────────────────────────────

#[test]
fn v305_lineage_dump_contains_no_token_shaped_strings() {
    let batch = canary_batch();
    let executor = ScriptedExecutor::new(Usage {
        input_tokens: 1,
        output_tokens: 2,
    })
    .with_events(canary_events());
    let report = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let mut rows = lineage_rows(&batch, &report, &executor.emitted());
    for row in rows.iter_mut() {
        row.redact_secrets();
    }

    let json_dump = rows
        .iter()
        .map(|r| r.to_json())
        .collect::<Vec<_>>()
        .join("\n");
    let debug_dump = format!("{rows:?}");
    for (name, dump) in [
        ("serde", json_dump.as_str()),
        ("Debug", debug_dump.as_str()),
    ] {
        let hits = token_shaped_hits(dump);
        assert!(
            hits.is_empty(),
            "task 305: token-shaped strings in the {name} dump: {hits:?}"
        );
        for canary in ALL_CANARIES {
            assert!(
                !dump.contains(canary),
                "task 305: canary {canary} survived into the {name} dump"
            );
        }
        assert!(
            dump.contains("[REDACTED]"),
            "task 305: the {name} dump shows the redaction placeholder"
        );
    }
}

// ── task 306 ───────────────────────────────────────────────────────────────

#[test]
fn v306_provenance_tests_use_synthetic_credentials_only() {
    const SOURCE: &str = include_str!("hardening_provenance.rs");

    // Credential reads come from the environment; this file (the provenance
    // test) must perform none. The needle is split so this scan does not
    // flag its own code; comment lines are prose, not reads.
    let needle = concat!("env:", ":var");
    let offenders: Vec<&str> = SOURCE
        .lines()
        .filter(|line| {
            let code = line.trim_start();
            !code.starts_with("//") && code.contains(needle)
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "task 306: no environment-variable credential reads allowed: {offenders:?}"
    );
}

// ── task 307 ───────────────────────────────────────────────────────────────

#[test]
fn v307_no_mock_audit_of_trajectories_and_runner() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    for (file, marker) in [
        ("src/trajectories.rs", "pub struct Trajectory"),
        ("src/runner.rs", "pub fn run_batch"),
    ] {
        let path = Path::new(manifest).join(file);
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("task 307: cannot read {}: {e}", path.display()));
        assert!(
            source.contains(marker),
            "task 307: {file} does not look like the real module (missing `{marker}`)"
        );

        let offenders: Vec<String> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| {
                let code = line.trim_start();
                !code.starts_with("//")
                    && (code.contains(&format!("todo{}", "!("))
                        || code.contains(&format!("unimplemented{}", "!(")))
            })
            .map(|(n, line)| format!("{file}: line {}: {line}", n + 1))
            .collect();
        assert!(
            offenders.is_empty(),
            "task 307: placeholder panics in provenance code: {offenders:?}"
        );
    }
}

// ── task 308 ───────────────────────────────────────────────────────────────

#[test]
fn v308_secret_scan_for_the_fixtures() {
    const SOURCE: &str = include_str!("hardening_provenance.rs");

    // Every line carrying a planted canary carries the repo marker.
    for canary in ALL_CANARIES {
        let carriers: Vec<&str> = SOURCE
            .lines()
            .filter(|line| line.contains(canary))
            .collect();
        assert!(
            !carriers.is_empty(),
            "task 308: fixture canary missing from this file: {canary}"
        );
        for line in carriers {
            assert!(
                line.contains("secret-scan: allow"),
                "task 308: unmarked secret fixture line: {line}"
            );
        }
    }

    // Nothing in this file matches the repo secret pattern without a marker…
    let unmarked = unmarked_secret_lines(SOURCE);
    assert!(
        unmarked.is_empty(),
        "task 308: repo secret pattern without marker: {unmarked:?}"
    );

    // …nor in the provenance module's own fixture test data.
    let trajectories =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/trajectories.rs"))
            .expect("read trajectories.rs");
    let unmarked_src = unmarked_secret_lines(&trajectories);
    assert!(
        unmarked_src.is_empty(),
        "task 308: repo secret pattern without marker in trajectories.rs: {unmarked_src:?}"
    );
}

// ── task 309 ───────────────────────────────────────────────────────────────

#[test]
fn v309_capped_jsonl_export_truncates_the_list_not_records() {
    let rows: Vec<Trajectory> = (0..5)
        .map(|i| Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: format!("e{i}"),
            prompt: format!("export row {i} with some payload text"),
            events: vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: format!("row {i}"),
            }],
            outcome: ItemOutcome::Done,
            usage: Some(Usage {
                input_tokens: 2,
                output_tokens: 3,
            }),
        })
        .collect();

    // Cap sized so exactly the first three records fit (measured, not guessed).
    let line_len = |r: &Trajectory| r.to_json().len() + 1;
    let cap = rows[..3].iter().map(line_len).sum::<usize>() + line_len(&rows[3]) - 1;

    let exported = export_jsonl_capped(&rows, cap);
    assert_eq!(
        exported.len(),
        3,
        "task 309: the over-cap row truncates the export list"
    );
    assert_eq!(
        exported
            .iter()
            .map(|l| Trajectory::from_json(l.trim_end_matches('\n')).unwrap().id)
            .collect::<Vec<_>>(),
        vec!["e0", "e1", "e2"],
        "task 309: every exported record is complete and re-parses"
    );
    let bytes: usize = exported.iter().map(|l| l.len()).sum();
    assert!(
        bytes <= cap,
        "task 309: export respects the byte cap ({bytes} > {cap})"
    );

    // A cap that fits everything exports everything.
    let all = export_jsonl_capped(&rows, rows.iter().map(line_len).sum::<usize>());
    assert_eq!(all.len(), 5);

    // A cap smaller than one record exports nothing partial.
    assert!(export_jsonl_capped(&rows, 8).is_empty());
}

// ── task 310 (pinned: the docs work must land before this passes) ──────────

#[test]
#[ignore = "task 310 gap: trajectories.rs module docs carry no limits/residual-risk section; add `# Provenance limits` to the module header (best-effort word-based redaction, short sk- bodies survive, ids/outcomes/usage are never redacted, JSONL export under a cap truncates the export list), then remove this ignore"]
fn v310_provenance_limits_are_documented() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/trajectories.rs");
    let source = fs::read_to_string(&path).expect("read trajectories.rs");
    let docs: Vec<String> = source
        .lines()
        .take_while(|line| line.trim_start().starts_with("//!"))
        .map(|line| {
            line.trim_start_matches(['/', '!', ' '])
                .to_ascii_lowercase()
        })
        .collect();
    assert!(
        docs.iter().any(|l| l.contains("limit")) && docs.iter().any(|l| l.contains("residual")),
        "task 310: module docs of trajectories.rs must document provenance limits and residual risks"
    );
}

// ── tasks 301 + 309 (pinned: the production store must land) ───────────────

#[test]
#[ignore = "tasks 301/309 gap: hermes-batch ships no production provenance store; build src/provenance.rs with `pub fn lineage_rows(batch, report) -> Vec<Trajectory>` and `pub fn export_jsonl_capped(rows, cap) -> String` wired into lib.rs, then remove this ignore"]
fn v301_v309_production_provenance_store_exists() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
    let lib = fs::read_to_string(&path).expect("read lib.rs");
    assert!(
        lib.contains("pub mod provenance"),
        "tasks 301/309: declare the provenance module (lineage rows from a RunReport, capped JSONL export) in hermes-batch"
    );
}
