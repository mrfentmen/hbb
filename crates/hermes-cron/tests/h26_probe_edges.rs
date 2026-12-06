//! H26 second cron probe wave (tasks 261-262).
//!
//! Fixture-driven probes against the committed cron contract:
//! - 261: retry-ladder constants and the 7 recorded cases, including the
//!   three-rung exhaustion boundary. The ladder application itself is not
//!   implemented at this pin; this probes the fixture contract, not runtime.
//! - 262: run-history caps and rotation, plus a newest-first page boundary
//!   over the retained window. No offset/limit history API exists, so true
//!   pagination remains blocked.

use hermes_cron::{rotate, MAX_TERMINAL_EXECUTIONS, RUN_OUTPUT_KEEP};
use serde_json::Value;

const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../verification/fixtures/cron"
);
const PIN: &str = "a6d60eda2aa6d0bf59189a79647ca8e35600a141";

fn fixture(name: &str) -> Value {
    let path = format!("{FIXTURE_DIR}/{name}.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture missing: {path}: {e}"));
    serde_json::from_str(&text).expect("fixture json")
}

fn case<'a>(fixture: &'a Value, name: &str) -> &'a Value {
    fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == name)
        .unwrap_or_else(|| panic!("case {name} missing"))
}

#[test]
fn retry_ladder_exhaustion_is_fixture_bounded() {
    // Task 261.
    let f = fixture("retry-ladder");
    assert_eq!(f["provenance"]["oracle"], PIN);
    let ladder: Vec<i64> = f["constants"]["model_unreachable_ladder_seconds"]
        .as_array()
        .expect("ladder")
        .iter()
        .map(|v| v.as_i64().expect("seconds"))
        .collect();
    assert_eq!(ladder, vec![300, 900, 1800]);
    assert_eq!(ladder.len(), 3, "three rungs, then exhaustion");
    assert!(ladder.iter().sum::<i64>() < 3600, "rungs fit inside 1h");
    assert!(ladder.get(3).is_none(), "no fourth rung");

    let busy: Vec<i64> = f["constants"]["storage_busy_ladder_seconds"]
        .as_array()
        .expect("busy ladder")
        .iter()
        .map(|v| v.as_i64().expect("seconds"))
        .collect();
    assert_eq!(busy, vec![60, 300]);
    assert_eq!(f["constants"]["default_enabled"], true);

    let cases = f["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 7, "seven recorded ladder cases");
    for required in [
        "ladder-advances-then-exhausts",
        "weekly-ladder-instant-is-off-lattice-but-due",
        "schedule-edit-during-a-parked-retry-reanchors-without-firing",
        "will-retry-mirrors-plan-retry",
        "reaching-the-model-resets-and-one-shots-never-retry",
        "ladder-re-runs-do-not-spend-repeat-budget",
        "storage-busy-ladder-is-shorter",
    ] {
        let _ = case(&f, required);
    }

    let exhaustion = case(&f, "ladder-advances-then-exhausts")["expected"]
        .as_array()
        .expect("expected steps");
    assert_eq!(exhaustion.len(), 4, "three rungs plus the exhausted step");
    for (i, attempt) in ["attempt == 1", "attempt == 2", "attempt == 3"]
        .iter()
        .enumerate()
    {
        let step = exhaustion[i].as_str().expect("step text");
        assert!(step.contains(attempt), "run {}: {step}", i + 1);
        assert!(
            step.contains(&format!("+{}s", ladder[i])),
            "run {} must use rung {}: {step}",
            i + 1,
            ladder[i]
        );
    }
    let exhausted = exhaustion[3].as_str().expect("exhausted text");
    assert!(exhausted.contains("ladder exhausted"), "{exhausted}");
    assert!(exhausted.contains("natural schedule"), "{exhausted}");
    assert!(exhausted.contains("retry state cleared"), "{exhausted}");

    // The one-shot reset case is recorded; application is the retry package.
    let reset = case(&f, "reaching-the-model-resets-and-one-shots-never-retry");
    assert!(reset["expected"]
        .as_str()
        .expect("reset expectation")
        .contains("one-shot"));
    let spend = case(&f, "ladder-re-runs-do-not-spend-repeat-budget");
    assert!(spend["expected"]
        .as_str()
        .expect("spend expectation")
        .contains("never bumped twice"));
}

#[test]
fn run_history_caps_and_page_boundary_are_fixture_bounded() {
    // Task 262.
    let f = fixture("run-history");
    assert_eq!(f["provenance"]["oracle"], PIN);
    assert_eq!(RUN_OUTPUT_KEEP, 50);
    assert_eq!(MAX_TERMINAL_EXECUTIONS, 1000);
    assert!(
        f["store"]["run_output"]
            .as_str()
            .expect("run output")
            .contains("keep 50"),
        "fixture pins the 50-file cap"
    );
    assert!(
        f["execution_ledger"]["pruning"]
            .as_str()
            .expect("pruning")
            .contains("MAX_TERMINAL_EXECUTIONS = 1000"),
        "fixture pins the 1000-row ledger cap"
    );

    // Oldest-first run output: 57 files rotate down to the newest 50.
    let history: Vec<u32> = (0..57).collect();
    let kept = rotate(history, RUN_OUTPUT_KEEP);
    assert_eq!(kept.len(), 50);
    assert_eq!(kept.first(), Some(&7), "oldest seven rotated off");
    assert_eq!(kept.last(), Some(&56), "newest retained");

    // A newest-first page over the retained window has a stable boundary.
    let first_page: Vec<u32> = kept.iter().rev().take(20).copied().collect();
    assert_eq!(first_page.len(), 20);
    assert_eq!(first_page.first(), Some(&56));
    assert_eq!(first_page.last(), Some(&37));

    // Exact cap is unchanged; keep == 0 disables pruning (contract §65).
    let exact: Vec<u32> = (0..50).collect();
    assert_eq!(rotate(exact.clone(), RUN_OUTPUT_KEEP), exact);
    let all: Vec<u32> = (0..57).collect();
    assert_eq!(rotate(all, 0).len(), 57);
}
