//! The persisted schedule dict (`cron/jobs.py:791-864`): four kinds stored
//! as `{"kind": ...}` objects. The full job example is
//! `website/docs/developer-guide/cron-internals.md:61-87` (machine-readable:
//! `verification/fixtures/cron/run-history.json`); extra keys such as
//! `display` are tolerated on load and dropped on re-serialize.

use serde::{Deserialize, Serialize};

/// A parsed schedule — mirrors the persisted dict shape 1:1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Recurring every-N-minutes elapsed interval (`30m`, `every 2h`).
    Interval { minutes: i64 },
    /// A standard cron expression (`0 9 * * *`).
    Cron { expr: String },
    /// One-shot fire at an ISO instant; an offset-less stamp is the job
    /// pin's wall clock at compute time (`cron/jobs.py:124,931-944`).
    Once { run_at: String },
}

impl Schedule {
    /// The `kind` literal as persisted (`interval` | `cron` | `once`).
    pub fn kind(&self) -> &'static str {
        match self {
            Schedule::Interval { .. } => "interval",
            Schedule::Cron { .. } => "cron",
            Schedule::Once { .. } => "once",
        }
    }

    /// The interval length in minutes, when this is an interval schedule.
    pub fn interval_minutes(&self) -> Option<i64> {
        match self {
            Schedule::Interval { minutes } => Some(*minutes),
            _ => None,
        }
    }

    /// The raw cron expression, when this is a cron schedule.
    pub fn cron_expr(&self) -> Option<&str> {
        match self {
            Schedule::Cron { expr } => Some(expr),
            _ => None,
        }
    }
}
