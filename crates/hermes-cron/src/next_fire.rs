//! Next-fire computation (contract §62, `compute_next_run`
//! `cron/jobs.py:1195-1262`) plus `_schedule_cadence_seconds`
//! (`:1034-1065`).
//!
//! Zone resolution: job pin → profile zone → base offset. Interval math is
//! elapsed UTC time rendered back in the base zone (never wall-clock across
//! DST); cron math iterates the job-zone wall clock and re-attaches the
//! zone, probing both folds of each candidate.

use chrono::{DateTime, Duration, FixedOffset, Offset, Utc};
use chrono_tz::Tz;

use crate::cron_expr;
use crate::error::CronError;
use crate::schedule::Schedule;
use crate::tz::Zone;

/// `ONESHOT_GRACE_SECONDS` (`cron/jobs.py:124`).
pub const ONESHOT_GRACE_SECONDS: i64 = 120;

/// Zone inputs for [`compute_next_run`]: job pin → profile zone → base
/// offset (`cron/jobs.py:1207,1243`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ZoneContext {
    /// The job's pinned `timezone` (highest priority).
    pub job_zone: Option<Tz>,
    /// The profile zone (`hermes_time.get_timezone()`).
    pub profile_zone: Option<Tz>,
}

/// Compute the next fire instant (`cron/jobs.py:1195-1262`).
///
/// `now` is injected. `base` = aware `last_run_at` else `now` — a restart
/// must not re-anchor the schedule (`:1211-1212`). Returns `(instant,
/// offset-in-resolved-zone)`, or None when no next occurrence exists.
pub fn compute_next_run(
    schedule: &Schedule,
    last_run_at: Option<DateTime<FixedOffset>>,
    now: DateTime<Utc>,
    zones: ZoneContext,
) -> Result<Option<(DateTime<Utc>, FixedOffset)>, CronError> {
    match schedule {
        // `once`: return the stored run_at only while `now` is within
        // ONESHOT_GRACE_SECONDS of it and it has not run (`:124,931-944`).
        Schedule::Once { run_at } => {
            let run_at = crate::parse::parse_once(
                run_at,
                &crate::parse::ParseContext {
                    configured_zone: zones.job_zone.or(zones.profile_zone),
                },
            )?;
            let instant = run_at.with_timezone(&Utc);
            if (instant - now).abs() <= Duration::seconds(ONESHOT_GRACE_SECONDS) {
                Ok(Some((instant, *run_at.offset())))
            } else {
                Ok(None)
            }
        }
        // Interval: base (aware last_run_at else now) + minutes in UTC,
        // rendered back in the base zone — elapsed duration, never
        // wall-clock hours across DST (`:1211-1219`). `base` keeps the
        // stored instant's own frozen offset: the elapsed math is UTC,
        // the render is the base zone.
        Schedule::Interval { minutes } => {
            let base: DateTime<FixedOffset> =
                last_run_at.unwrap_or_else(|| now.with_timezone(&now.offset().fix()));
            let next_utc = base.with_timezone(&Utc) + Duration::minutes(*minutes);
            let zone = Zone::Fixed(*base.offset());
            Ok(Some((next_utc, *zone.to_fixed(next_utc).offset())))
        }
        // Cron: base = parsed last_run_at else now; render the base as the
        // JOB zone's naive wall clock, iterate, re-attach the zone
        // (`:1232-1245`).
        Schedule::Cron { expr } => {
            let job_zone = zones.job_zone.or(zones.profile_zone).ok_or_else(|| {
                CronError::InvalidJob("no resolvable timezone for cron schedule".into())
            })?;
            let base = last_run_at.unwrap_or_else(|| now.with_timezone(&now.offset().fix()));
            Ok(cron_expr::next_in_zone(
                expr,
                base.with_timezone(&Utc),
                &job_zone,
            ))
        }
    }
}

/// `_schedule_cadence_seconds` (`cron/jobs.py:1034-1065`): the gap between
/// the next two occurrences of the expression, measured from a fixed epoch
/// anchor (pure function; upstream caches per expr).
pub fn schedule_cadence_seconds(expr: &str) -> i64 {
    let start = DateTime::UNIX_EPOCH
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        + Duration::days(3650);
    crate::cron_expr::parse_cron_expr(expr)
        .ok()
        .and_then(|c| {
            let a = c.next_after(start)?;
            let b = c.next_after(a + Duration::seconds(1))?;
            Some((b - a).num_seconds())
        })
        .unwrap_or_default()
}
