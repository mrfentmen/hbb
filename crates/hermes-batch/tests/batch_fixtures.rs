//! Saved batch and trajectory fixtures (vibe.md V2 task 30).

use hermes_batch::trajectories::ItemOutcome;
use hermes_batch::{Batch, Trajectory, TRAJECTORY_FORMAT_VERSION};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn batch_fixture_loads_in_input_order() {
    let batch = Batch::load(&fixture("batch.jsonl")).expect("batch fixture");
    assert_eq!(batch.len(), 2);
    let ids: Vec<&str> = batch.items().iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, ["job-1", "job-2"]);
    assert_eq!(batch.items()[0].prompt, "Say hello.");
}

#[test]
fn trajectory_fixture_reads_as_v1() {
    let trajectory = Trajectory::read(&fixture("trajectory.json")).expect("trajectory fixture");
    assert_eq!(trajectory.format_version, TRAJECTORY_FORMAT_VERSION);
    assert_eq!(trajectory.id, "job-1");
    assert_eq!(trajectory.prompt, "Say hello.");
    assert_eq!(trajectory.events.len(), 2);
    assert_eq!(trajectory.outcome, ItemOutcome::Done);
    assert_eq!(trajectory.usage.expect("usage").input_tokens, 10);
}
