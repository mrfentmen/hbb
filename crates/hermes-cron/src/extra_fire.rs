//! Manual runs are EXTRA fires (`cron/extra_fire.py` @ a6d60ed).
//!
//! Upstream behavior test: `tests/cron/test_manual_run_extra_fire.py`.
//! A `cronjob run`, `hermes cron run`, dashboard Run or forwarded
//! `trigger_job` leaves the pending scheduled occurrence and the `repeat`
//! budget alone. The claim decides once under the jobs lock and stamps the
//! pending slot on `fire_claim.extra_slot`; every later step reads that stamp.
//!
//! Divergences (RULES §2): now and the profile zone are injected instead of
//! read from the process clock/config; a naive stored stamp resolves in the
//! job/profile zone (upstream: system local); the caller persists the mutated
//! record — this crate owns the bookkeeping, not the store I/O. Run-now marker
//! keys live in [`JobRecord::extra`] beside the other unknown persisted keys.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::error::CronError;
use crate::next_fire::{compute_next_run, ZoneContext};
use crate::record::JobRecord;
use crate::schedule::Schedule;

/// `RESTORE_KEY`: the pending slot overwritten by `trigger_job`'s "now".
pub const RESTORE_KEY: &str = "manual_run_restore_at";
const CLAIM_KEY: &str = "extra_slot";
const MANUAL_RUN_AT: &str = "manual_run_at";
const MANUAL_RUN_PROMPT: &str = "manual_run_prompt";
const FIRE_CLAIM: &str = "fire_claim";
const MARKERS: [&str; 3] = [MANUAL_RUN_AT, RESTORE_KEY, MANUAL_RUN_PROMPT];

/// `queued`: a forwarded run-now not claimed yet. `next_run_at` still holds
/// its "now" stamp and the overwritten slot waits in `RESTORE_KEY`. The
/// tick's pre-run advance must leave such a job alone.
pub fn queued(job: &JobRecord) -> bool {
    let Some(marker) = marker(job, MANUAL_RUN_AT) else {
        return false;
    };
    let Some(stored) = job.next_run_at.as_deref() else {
        return false;
    };
    marker == stored && job.extra.contains_key(RESTORE_KEY)
}

/// `restore_target`: the slot a new trigger must save. A repeated trigger
/// before the claim keeps the first trigger's saved slot.
pub fn restore_target(job: &JobRecord) -> Option<String> {
    if queued(job) {
        marker(job, RESTORE_KEY)
    } else {
        job.next_run_at.clone()
    }
}

/// `pending_slot`: the still-future scheduled instant an explicit run-now
/// leaves in place. `None` means this fire IS the scheduled occurrence.
pub fn pending_slot(
    job: &JobRecord,
    now: DateTime<Utc>,
    manual_fire: bool,
    zones: ZoneContext,
) -> Option<String> {
    if marker(job, MANUAL_RUN_AT).as_deref() == job.next_run_at.as_deref() {
        future_slot(marker(job, RESTORE_KEY).as_deref(), now, zones)
    } else if manual_fire {
        future_slot(job.next_run_at.as_deref(), now, zones)
    } else {
        None
    }
}

/// `stamp_claim`: mark a fresh claim as an extra fire and put `next_run_at`
/// back on the slot in the same save, so a crash before completion cannot
/// lose the scheduled occurrence.
pub fn stamp_claim(job: &mut JobRecord, slot: &str) {
    let mut claim = job
        .extra
        .remove(FIRE_CLAIM)
        .unwrap_or_else(|| Value::Object(Map::new()));
    if !claim.is_object() {
        claim = Value::Object(Map::new());
    }
    if let Some(obj) = claim.as_object_mut() {
        obj.insert(CLAIM_KEY.to_owned(), Value::String(slot.to_owned()));
    }
    job.extra.insert(FIRE_CLAIM.to_owned(), claim);
    job.next_run_at = Some(slot.to_owned());
    job.extra.remove(RESTORE_KEY);
}

/// `is_extra`: the live claim names a non-empty pending slot.
pub fn is_extra(job: &JobRecord) -> bool {
    job.extra
        .get(FIRE_CLAIM)
        .and_then(Value::as_object)
        .and_then(|claim| claim.get(CLAIM_KEY))
        .and_then(Value::as_str)
        .is_some_and(|slot| !slot.is_empty())
}

/// `held_markers`: run-now markers of a trigger that landed during this extra
/// fire. The caller puts them back after the outcome clears its own markers.
pub fn held_markers(job: &JobRecord) -> BTreeMap<String, Value> {
    if !queued(job) {
        return BTreeMap::new();
    }
    MARKERS
        .iter()
        .filter_map(|key| {
            job.extra
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect()
}

/// `reschedule`: move a failure-path planner's `next_run_at`. A queued
/// run-now's marker moves with it: the run-now is delayed, not converted into
/// a scheduled fire that would spend a repeat run and drop the saved slot.
pub fn reschedule(job: &mut JobRecord, at: &str) {
    if queued(job) {
        job.extra
            .insert(MANUAL_RUN_AT.to_owned(), Value::String(at.to_owned()));
    }
    job.next_run_at = Some(at.to_owned());
}

/// `settle`: after an extra fire, leave `repeat.completed` and a future slot
/// untouched. A slot that passed during the run is dropped: a one-shot fires
/// at once, a recurring job takes its next natural occurrence. A run-now
/// queued during the run stays queued for its own claim.
pub fn settle(job: &mut JobRecord, now: &str, zones: ZoneContext) -> Result<(), CronError> {
    let anchor = crate::parse::parse_once(
        now,
        &crate::parse::ParseContext {
            configured_zone: zones.job_zone.or(zones.profile_zone),
        },
    )?;
    let instant = anchor.with_timezone(&Utc);
    if queued(job) || future_slot(job.next_run_at.as_deref(), instant, zones).is_some() {
        return Ok(());
    }
    let schedule = job.schedule.parsed()?;
    if matches!(schedule, Schedule::Once { .. }) {
        job.next_run_at = Some(now.to_owned());
        return Ok(());
    }
    if let Some((next, offset)) = compute_next_run(&schedule, Some(anchor), instant, zones)? {
        job.next_run_at = Some(next.with_timezone(&offset).to_rfc3339());
    }
    Ok(())
}

fn marker(job: &JobRecord, key: &str) -> Option<String> {
    job.extra
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn future_slot(value: Option<&str>, now: DateTime<Utc>, zones: ZoneContext) -> Option<String> {
    let text = value?;
    let parsed = parse_aware(text, zones)?;
    (parsed > now).then(|| text.to_owned())
}

fn parse_aware(text: &str, zones: ZoneContext) -> Option<DateTime<Utc>> {
    crate::parse::parse_once(
        text,
        &crate::parse::ParseContext {
            configured_zone: zones.job_zone.or(zones.profile_zone),
        },
    )
    .ok()
    .map(|parsed| parsed.with_timezone(&Utc))
}
