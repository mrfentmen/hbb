//! Fire-claim timing bounds shared by the job store and its siblings.
//!
//! Import-free on purpose: a sibling loaded fresh from a newer on-disk tree
//! must resolve these without going through a cached `cron.jobs` object.

use serde_json::Value;

/// A fire claim younger than this is a live run (heartbeat cadence is 60 s).
/// One value for claiming, one-shot re-arm, and stale-error recovery.
pub const FIRE_CLAIM_TTL_SECONDS: i64 = 300;
/// A hosted/webhook fire may arrive a few seconds before `next_run_at`;
/// only claims further ahead are off-tick manual/dashboard fires.
pub const FIRE_CLAIM_SKEW_SECONDS: i64 = 60;
/// Inactivity timeout is an inactivity limit, not a wall-clock cap:
/// healthy runs may exceed it, so claim TTLs need this headroom.
pub const CLAIM_TTL_INACTIVITY_HEADROOM: i64 = 3;
/// Refusal text shared by every manual-run surface; resuming is explicit.
pub const NOT_RUNNABLE_ERROR: &str = "Job is paused/disabled; resume it before running.";

/// A cron/interval job vs a one-shot. A null or absent `schedule` counts as
/// not recurring (`cron/constants.py:23-25`).
pub fn is_recurring(job: &Value) -> bool {
    matches!(
        job.get("schedule")
            .and_then(|schedule| schedule.get("kind"))
            .and_then(Value::as_str),
        Some("cron" | "interval")
    )
}
