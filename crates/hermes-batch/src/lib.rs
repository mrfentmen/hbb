//! `hermes-batch` — batch contract for `hbb` (Vibe lane, vibe.md V0, tasks 1–10).
//!
//! A batch is a validated set of uniquely identified jobs loaded from
//! JSONL. This crate freezes the contract only: types, validation, and
//! discovery. Running the jobs lives with the runner (vibe.md V1).
//!
//! Contract rules:
//! - A job id is a non-empty string; ids are unique per batch.
//! - Input is JSONL: one object per line with `id` and `prompt`.
//! - File input is a `.jsonl` path; directory input discovers `*.jsonl`
//!   files in sorted file-name order.
//! - An empty batch (zero items) is rejected.
//! - A batch holds at most [`MAX_ITEMS`] items.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::path::PathBuf;
use thiserror::Error;

pub mod runner;
pub mod trajectories;
pub use runner::{run_batch, CancelToken, ItemExecutor, RunConfig, RunReport, RunnerError};
pub use trajectories::{
    Trajectory, TrajectoryError, TrajectoryEvent, MAX_TRAJECTORY_BYTES, TRAJECTORY_FORMAT_VERSION,
};

/// Maximum number of items a batch may hold (vibe.md V0 task 8).
pub const MAX_ITEMS: usize = 10_000;

/// A validated, unique job id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JobId(String);

impl JobId {
    /// Build a job id, rejecting empty or whitespace-only values.
    pub fn try_new(id: impl Into<String>) -> Result<Self, BatchError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(BatchError::InvalidInput {
                location: "job id".into(),
                reason: "job id must not be empty".into(),
            });
        }
        Ok(Self(id))
    }

    /// The id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for JobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One unit of batch work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItem {
    pub id: JobId,
    pub prompt: String,
}

/// Lifecycle state of a batch job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// Token usage reported for one item (vibe.md V0 task 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Per-item outcome recorded by a runner (vibe.md V0 task 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemResult {
    pub id: JobId,
    pub state: JobState,
    /// Failure reason when [`JobState::Failed`], `None` otherwise.
    pub error: Option<String>,
    /// Usage when the item ran to completion, `None` otherwise.
    pub usage: Option<Usage>,
}

/// Typed batch errors (vibe.md V0 task 4).
#[derive(Debug, Error)]
pub enum BatchError {
    #[error("empty batch: input has no items")]
    EmptyBatch,
    #[error("duplicate job id: {0}")]
    DuplicateJobId(String),
    #[error("batch exceeds the maximum of {max} items (got {got})")]
    TooManyItems { max: usize, got: usize },
    #[error("invalid input at {location}: {reason}")]
    InvalidInput { location: String, reason: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A validated batch: unique ids, non-empty, at most [`MAX_ITEMS`] items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    items: Vec<BatchItem>,
}

impl Batch {
    /// Validate and build from already-parsed items.
    pub fn from_items(items: Vec<BatchItem>) -> Result<Self, BatchError> {
        if items.is_empty() {
            return Err(BatchError::EmptyBatch);
        }
        if items.len() > MAX_ITEMS {
            return Err(BatchError::TooManyItems {
                max: MAX_ITEMS,
                got: items.len(),
            });
        }
        let mut seen = std::collections::HashSet::new();
        for item in &items {
            if !seen.insert(item.id.as_str().to_string()) {
                return Err(BatchError::DuplicateJobId(item.id.as_str().to_string()));
            }
        }
        Ok(Self { items })
    }

    /// Parse a JSONL string: one `{"id": "...", "prompt": "..."}` object per line.
    pub fn from_jsonl(input: &str) -> Result<Self, BatchError> {
        let mut items = Vec::new();
        for (n, line) in input.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let row: Row = serde_json::from_str(line).map_err(|e| BatchError::InvalidInput {
                location: format!("line {}", n + 1),
                reason: e.to_string(),
            })?;
            let id = JobId::try_new(row.id).map_err(|e| BatchError::InvalidInput {
                location: format!("line {}", n + 1),
                reason: e.to_string(),
            })?;
            items.push(BatchItem {
                id,
                prompt: row.prompt,
            });
        }
        Self::from_items(items)
    }

    /// Load from a `.jsonl` file path.
    pub fn load(path: &Path) -> Result<Self, BatchError> {
        let input = std::fs::read_to_string(path)?;
        Self::from_jsonl(&input)
    }

    /// Discover `*.jsonl` files under `dir` (sorted by name) and merge them.
    pub fn load_dir(dir: &Path) -> Result<Self, BatchError> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|x| x == "jsonl").unwrap_or(false))
            .collect();
        files.sort();
        let mut all = Vec::new();
        for f in files {
            let input = std::fs::read_to_string(&f)?;
            let batch = Self::from_jsonl(&input).map_err(|e| match e {
                BatchError::InvalidInput { location, reason } => BatchError::InvalidInput {
                    location: format!("{}: {}", f.display(), location),
                    reason,
                },
                other => other,
            })?;
            all.extend(batch.items);
        }
        Self::from_items(all)
    }

    /// The validated items, in input order.
    pub fn items(&self) -> &[BatchItem] {
        &self.items
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the batch holds no items (always `false` post-construction).
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[derive(Debug, Deserialize)]
struct Row {
    id: String,
    prompt: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = "{\"id\": \"a\", \"prompt\": \"one\"}\n{\"id\": \"b\", \"prompt\": \"two\"}\n";

    #[test]
    fn parses_jsonl_and_preserves_order() {
        let b = Batch::from_jsonl(OK).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b.items()[0].id.as_str(), "a");
        assert_eq!(b.items()[1].id.as_str(), "b");
    }

    #[test]
    fn rejects_empty_batch() {
        assert!(matches!(Batch::from_jsonl(""), Err(BatchError::EmptyBatch)));
    }

    #[test]
    fn rejects_duplicate_ids() {
        let dup = "{\"id\": \"a\", \"prompt\": \"x\"}\n{\"id\": \"a\", \"prompt\": \"y\"}\n";
        assert!(matches!(
            Batch::from_jsonl(dup),
            Err(BatchError::DuplicateJobId(_))
        ));
    }

    #[test]
    fn rejects_blank_job_id_with_line_number() {
        let bad = "{\"id\": \"\", \"prompt\": \"x\"}\n";
        match Batch::from_jsonl(bad) {
            Err(BatchError::InvalidInput { location, .. }) => {
                assert_eq!(location, "line 1");
            }
            other => panic!("expected InvalidInput, got {other:?}"),
        }
    }

    #[test]
    fn rejects_batches_over_max_items() {
        let mut items = Vec::new();
        for i in 0..=MAX_ITEMS {
            items.push(BatchItem {
                id: JobId::try_new(format!("j{i}")).unwrap(),
                prompt: "p".into(),
            });
        }
        assert!(matches!(
            Batch::from_items(items),
            Err(BatchError::TooManyItems { got, .. }) if got == MAX_ITEMS + 1
        ));
    }

    #[test]
    fn discovers_sorted_jsonl_in_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.jsonl"), OK).unwrap();
        std::fs::write(
            dir.path().join("a.jsonl"),
            "{\"id\": \"z\", \"prompt\": \"first\"}\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("notes.txt"), "ignored").unwrap();
        let b = Batch::load_dir(dir.path()).unwrap();
        let ids: Vec<&str> = b.items().iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["z", "a", "b"]);
    }

    #[test]
    fn states_round_trip_snake_case() {
        for s in [
            JobState::Queued,
            JobState::Running,
            JobState::Done,
            JobState::Failed,
            JobState::Cancelled,
        ] {
            let json = serde_json::to_string(&s).unwrap();
            assert_eq!(json, format!("\"{}\"", format!("{s:?}").to_lowercase()));
            assert_eq!(serde_json::from_str::<JobState>(&json).unwrap(), s);
        }
    }

    #[test]
    fn loads_shipped_fixture() {
        // Task 30: the shipped fixture parses and carries the exact ids.
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sample_batch.jsonl");
        let b = Batch::load(&p).unwrap();
        let ids: Vec<&str> = b.items().iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["job-001", "job-002", "job-003"]);
    }

    #[test]
    fn loads_file_path() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("run.jsonl");
        std::fs::write(&p, OK).unwrap();
        assert_eq!(Batch::load(&p).unwrap().len(), 2);
    }
}
