//! Manual-run extra-fire parity (`cron/extra_fire.py` and
//! `tests/cron/test_manual_run_extra_fire.py` at a6d60ed).
//! Checks deferred to CI: agent sessions do not run project code.

use chrono::{DateTime, Utc};
use hermes_cron::extra_fire::{
    held_markers, is_extra, pending_slot, queued, reschedule, restore_target, settle, stamp_claim,
    RESTORE_KEY,
};
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::record::JobRecord;
use serde_json::{json, Value};

const SLOT: &str = "2026-10-28T09:30:00-07:00";
const START: &str = "2026-10-28T09:00:00-07:00";
const START2: &str = "2026-10-28T09:00:20-07:00";
const PASSED: &str = "2026-10-28T10:00:05-07:00";

fn instant(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&Utc)
}

fn once_schedule() -> Value {
    json!({"kind": "once", "run_at": SLOT})
}

fn interval_schedule() -> Value {
    json!({"kind": "interval", "minutes": 60})
}

fn job(schedule: Value, times: Option<i64>) -> JobRecord {
    serde_json::from_value(json!({
        "id": "job1",
        "name": "reminder",
        "prompt": "remind me",
        "schedule": schedule,
        "repeat": {"times": times, "completed": 0},
        "next_run_at": SLOT,
    }))
    .unwrap()
}

fn trigger(job: &mut JobRecord, at: &str) {
    if !queued(job) {
        let slot = job.next_run_at.clone().unwrap();
        job.extra
            .insert(RESTORE_KEY.to_owned(), Value::String(slot));
    }
    job.extra
        .insert("manual_run_at".to_owned(), Value::String(at.to_owned()));
    job.next_run_at = Some(at.to_owned());
}

#[test]
fn manual_fire_keeps_the_pending_oneshot_and_its_repeat_budget() {
    let mut job = job(once_schedule(), Some(1));

    assert_eq!(
        pending_slot(&job, instant(START), true, ZoneContext::default()).as_deref(),
        Some(SLOT)
    );
    stamp_claim(&mut job, SLOT);
    assert!(is_extra(&job));
    assert_eq!(job.next_run_at.as_deref(), Some(SLOT));

    settle(&mut job, START, ZoneContext::default()).unwrap();
    assert_eq!(job.repeat.as_ref().unwrap().completed, 0);
    assert_eq!(job.next_run_at.as_deref(), Some(SLOT));
    assert!(pending_slot(
        &job,
        instant("2026-10-28T09:30:05-07:00"),
        false,
        ZoneContext::default()
    )
    .is_none());
}

#[test]
fn a_repeated_trigger_before_the_claim_keeps_the_original_slot() {
    let mut job = job(once_schedule(), Some(1));
    trigger(&mut job, START);
    assert!(queued(&job));
    assert_eq!(restore_target(&job).as_deref(), Some(SLOT));

    trigger(&mut job, START2);
    assert_eq!(restore_target(&job).as_deref(), Some(SLOT));
    assert_eq!(
        pending_slot(&job, instant(START2), false, ZoneContext::default()).as_deref(),
        Some(SLOT)
    );

    stamp_claim(&mut job, SLOT);
    assert!(!queued(&job));
    assert!(!job.extra.contains_key(RESTORE_KEY));
    assert_eq!(job.extra["fire_claim"]["extra_slot"], json!(SLOT));

    settle(&mut job, START2, ZoneContext::default()).unwrap();
    assert_eq!(job.repeat.as_ref().unwrap().completed, 0);
    assert_eq!(job.next_run_at.as_deref(), Some(SLOT));
}

#[test]
fn a_recurring_manual_fire_neither_spends_a_run_nor_shifts_the_schedule() {
    let mut job = job(interval_schedule(), Some(2));
    assert_eq!(
        pending_slot(&job, instant(START), true, ZoneContext::default()).as_deref(),
        Some(SLOT)
    );

    stamp_claim(&mut job, SLOT);
    settle(&mut job, START, ZoneContext::default()).unwrap();
    assert_eq!(job.repeat.as_ref().unwrap().completed, 0);
    assert_eq!(job.next_run_at.as_deref(), Some(SLOT));

    // A slot passed during the run: a recurring job drops it and takes its
    // next natural occurrence instead of re-firing the stale slot.
    assert!(pending_slot(&job, instant(PASSED), false, ZoneContext::default()).is_none());
    settle(&mut job, PASSED, ZoneContext::default()).unwrap();
    assert_eq!(
        job.next_run_at.as_deref(),
        Some("2026-10-28T11:00:05-07:00")
    );
}

#[test]
fn a_passed_oneshot_slot_fires_at_the_settle_instant() {
    let mut job = job(once_schedule(), Some(1));
    settle(&mut job, PASSED, ZoneContext::default()).unwrap();
    assert_eq!(job.next_run_at.as_deref(), Some(PASSED));
    assert!(settle(&mut job, "not-a-time", ZoneContext::default()).is_err());
}

#[test]
fn a_trigger_during_an_extra_fire_survives_its_completion() {
    let mut job = job(once_schedule(), Some(1));
    stamp_claim(&mut job, SLOT); // first extra fire is in flight
    job.extra
        .insert("manual_run_prompt".to_owned(), json!("do it"));
    trigger(&mut job, START2);

    assert!(queued(&job));
    let held = held_markers(&job);
    assert_eq!(held.len(), 3);
    assert_eq!(held[RESTORE_KEY], json!(SLOT));

    settle(
        &mut job,
        "2026-10-28T09:00:30-07:00",
        ZoneContext::default(),
    )
    .unwrap();
    assert!(queued(&job));
    assert_eq!(job.next_run_at.as_deref(), Some(START2));
    assert_eq!(
        pending_slot(
            &job,
            instant("2026-10-28T09:00:30-07:00"),
            false,
            ZoneContext::default()
        )
        .as_deref(),
        Some(SLOT)
    );
}

#[test]
fn a_quota_hold_delays_a_queued_run_now_without_spending_the_slot() {
    let mut job = job(interval_schedule(), Some(3));
    trigger(&mut job, START);
    assert!(queued(&job));

    let held_at = "2026-10-28T09:10:00-07:00";
    reschedule(&mut job, held_at);
    assert!(queued(&job));
    assert_eq!(restore_target(&job).as_deref(), Some(SLOT));
    assert_eq!(
        pending_slot(
            &job,
            instant("2026-10-28T09:10:05-07:00"),
            false,
            ZoneContext::default()
        )
        .as_deref(),
        Some(SLOT)
    );

    stamp_claim(&mut job, SLOT);
    settle(&mut job, held_at, ZoneContext::default()).unwrap();
    assert_eq!(job.next_run_at.as_deref(), Some(SLOT));
    assert_eq!(job.repeat.as_ref().unwrap().completed, 0);
}

#[test]
fn malformed_or_empty_claim_markers_never_reserve_a_slot() {
    let mut job = job(once_schedule(), Some(1));
    job.next_run_at = Some("not-a-time".to_owned());
    assert_eq!(
        pending_slot(&job, instant(START), true, ZoneContext::default()),
        None
    );
    assert!(!is_extra(&job));

    job.extra
        .insert("fire_claim".to_owned(), json!({"extra_slot": ""}));
    assert!(!is_extra(&job));
    job.extra
        .insert("fire_claim".to_owned(), json!({"extra_slot": SLOT}));
    assert!(is_extra(&job));
    assert!(held_markers(&job).is_empty());
}
