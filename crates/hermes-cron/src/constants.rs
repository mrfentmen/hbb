//! Fire-claim timing bounds and shared refusal text (`cron/constants.py`
//! @ a6d60ed, whole module, 25 lines).
//!
//! PARITY: `cron/constants.py` @ a6d60ed.
//!
//! Import-free on purpose upstream: a sibling loaded fresh from a newer
//! on-disk tree must resolve these without going through the `cron.jobs`
//! object a long-lived process cached at boot. The three timing constants
//! were previously pinned in [`crate::ticker`] (contract §63); they now
//! live here and ticker re-exports them, so both surfaces stay identical.

use serde_json::{Map, Value};

use crate::schedule::Schedule;

/// PARITY: `FIRE_CLAIM_TTL_SECONDS` (upstream line 9) — a fire_claim younger
/// than this is a live run (heartbeat cadence is 60 s). One value for
/// claiming, one-shot re-arm, and stale-error recovery so they cannot
/// disagree.
pub const FIRE_CLAIM_TTL_SECONDS: i64 = 300;

/// PARITY: `FIRE_CLAIM_SKEW_SECONDS` (upstream line 13) — a hosted/webhook
/// fire for the armed slot can arrive a few seconds before the stored
/// `next_run_at` (the fire scheduler's clock runs ahead of ours). Claims
/// that early still own the slot; only claims further ahead are
/// off-tick manual/dashboard fires.
pub const FIRE_CLAIM_SKEW_SECONDS: i64 = 60;

/// PARITY: `CLAIM_TTL_INACTIVITY_HEADROOM` (upstream line 17) — multiplier
/// over `HERMES_CRON_TIMEOUT` for claim TTLs: the timeout is an inactivity
/// limit, not a wall-clock cap, so healthy runs may legitimately exceed it
/// and a TTL of exactly the timeout would expire live claims.
pub const CLAIM_TTL_INACTIVITY_HEADROOM: i64 = 3;

/// PARITY: `NOT_RUNNABLE_ERROR` (upstream line 20) — every manual-run
/// surface (cronjob tool, `hermes cron run`, gateway `/cron run`, console)
/// refuses a paused/disabled job with this text; resuming stays an
/// explicit operator action.
pub const NOT_RUNNABLE_ERROR: &str = "Job is paused/disabled; resume it before running.";

/// PARITY: `is_recurring` (upstream lines 23-25) on a parsed schedule: a
/// cron/interval job (vs a one-shot).
pub fn is_recurring_schedule(schedule: &Schedule) -> bool {
    matches!(schedule.kind(), "cron" | "interval")
}

/// PARITY: `is_recurring` (upstream lines 23-25) on a raw job document:
/// `(job.get("schedule") or {}).get("kind") in {"cron", "interval"}` — a
/// missing or null `schedule` counts as not recurring, and so does a
/// non-mapping `schedule`.
pub fn is_recurring(job: &Map<String, Value>) -> bool {
    let schedule = match job.get("schedule") {
        Some(Value::Object(schedule)) => schedule,
        _ => return false,
    };
    matches!(
        schedule.get("kind"),
        Some(Value::String(kind)) if kind == "cron" || kind == "interval"
    )
}
