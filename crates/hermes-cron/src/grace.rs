//! Grace window and lateness classification (catch-up.json; upstream
//! `cron/jobs.py:947-980`).

use crate::schedule::Schedule;

/// `_MIN_GRACE_SECONDS` (`cron/jobs.py:947`).
pub const MIN_GRACE_SECONDS: i64 = 120;
/// `_MAX_GRACE_SECONDS` (`cron/jobs.py:948`).
pub const MAX_GRACE_SECONDS: i64 = 7200;
/// `_LATE_DISPATCH_TOLERANCE_SECONDS` (`cron/jobs.py:970`).
pub const LATE_DISPATCH_TOLERANCE_SECONDS: i64 = 300;

/// How a due fire is classified on |late| = now - next_run_at
/// (`_classify_dispatch_lateness`, `cron/jobs.py:973-980`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchKind {
    OnTime,
    Late,
    CatchUp,
}

impl DispatchKind {
    /// The persisted `last_dispatch.kind` literal
    /// (`website/docs/developer-guide/cron-internals.md:89-104`).
    pub fn as_str(&self) -> &'static str {
        match self {
            DispatchKind::OnTime => "on_time",
            DispatchKind::Late => "late",
            DispatchKind::CatchUp => "catch_up",
        }
    }
}

/// `_compute_grace_seconds` (`cron/jobs.py:951-964`):
/// `grace = max(override_minutes * 60, 120)` or, with no override,
/// `max(120, min(period_secs // 2, 7200))`. A stored `0` floors to 120 for
/// compute but stays 0 persisted (catch-up.json "stored-zero-round-trips-floored").
pub fn compute_grace_seconds(schedule: &Schedule, grace_minutes: Option<i64>) -> i64 {
    if let Some(mins) = grace_minutes {
        let secs = mins * 60;
        return secs.max(MIN_GRACE_SECONDS);
    }
    let period_secs = schedule_period_seconds(schedule);
    (MIN_GRACE_SECONDS).max((period_secs / 2).min(MAX_GRACE_SECONDS))
}

/// The schedule's cadence in seconds (interval minutes; cron: measured gap
/// between the next two occurrences via `_schedule_cadence_seconds`
/// `cron/jobs.py:1034-1065`). A `once` schedule has no period — 0.
pub fn schedule_period_seconds(schedule: &Schedule) -> i64 {
    match schedule {
        Schedule::Interval { minutes } => minutes * 60,
        Schedule::Once { .. } => 0,
        Schedule::Cron { expr } => crate::next_fire::schedule_cadence_seconds(expr),
    }
}

/// Validate `grace_minutes` is only legal on cron-kind schedules
/// (`cron/jobs_invariants.py:45-66`; catch-up.json
/// "grace-refused-on-non-cron-schedule": error text
/// "grace_minutes only applies to cron").
pub fn validate_grace_minutes(
    schedule: &Schedule,
    grace_minutes: Option<i64>,
) -> Result<(), crate::error::CronError> {
    if let Some(mins) = grace_minutes {
        if schedule.kind() != "cron" {
            return Err(crate::error::CronError::InvalidJob(
                "grace_minutes only applies to cron schedules".into(),
            ));
        }
        if !(0..=1440).contains(&mins) {
            return Err(crate::error::CronError::InvalidJob(
                "grace_minutes must be whole minutes 0-1440".into(),
            ));
        }
    }
    Ok(())
}

/// `_classify_dispatch_lateness` (`cron/jobs.py:973-980`): |late| <= 300
/// on_time, <= grace late, > grace catch_up.
pub fn classify_dispatch_lateness(late_seconds: i64, grace_seconds: i64) -> DispatchKind {
    let late = late_seconds.abs();
    if late <= LATE_DISPATCH_TOLERANCE_SECONDS {
        DispatchKind::OnTime
    } else if late <= grace_seconds {
        DispatchKind::Late
    } else {
        DispatchKind::CatchUp
    }
}

/// Catch-up admission: with `catch_up_missed` off, a fire later than the
/// grace window is skipped, but a fire within the window still goes
/// (catch-up.json "zero-grace-plus-catch-up-disabled-skips": with grace 0
/// floored to 120s, a 1h-late fire is skipped; the on-time tick still
/// fires).
pub fn catch_up_allowed(catch_up_missed: bool, late_seconds: i64, grace_seconds: i64) -> bool {
    catch_up_missed || late_seconds <= grace_seconds
}
