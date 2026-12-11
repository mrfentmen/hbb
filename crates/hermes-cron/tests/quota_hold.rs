//! Parity tests for `cron/quota_hold.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_quota_hold.py`. The scheduler tick itself is not
//! in this crate; these tests pin the pure hold predicates and the job-map
//! mutations the tick calls. Executable check deferred to CI (RULES §0.1).

use chrono::{DateTime, Utc};
use hermes_cron::quota_hold::{
    clear_state, hold_active, hold_notice, hold_seconds_from_failure, is_rate_limited_auth_error,
    is_recovery_fire, plan_hold, window_end, AuthError, Failure, CODEX_RATE_LIMITED_CODE,
    HOLD_SLACK_SECONDS, MODEL_RATE_LIMITED_CODE, SCHEDULE_EXPR_KEY, STATE_KEY,
};
use serde_json::{json, Map, Value};

const QUOTA_MSG: &str =
    "Codex provider quota exhausted (429); retry after 123518s. Credentials are still valid.";

fn utc(stamp: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(stamp)
        .unwrap()
        .with_timezone(&Utc)
}

fn job(fields: Value) -> Map<String, Value> {
    fields.as_object().unwrap().clone()
}

fn quota_error() -> AuthError {
    AuthError {
        message: QUOTA_MSG.to_owned(),
        provider: Some("openai-codex".to_owned()),
        code: Some(CODEX_RATE_LIMITED_CODE.to_owned()),
        ..Default::default()
    }
}

#[test]
fn hint_comes_only_from_a_rate_limited_auth_error_in_the_chain() {
    let wrapped = [
        Failure::Other(QUOTA_MSG.to_owned()),
        Failure::Auth(quota_error()),
    ];
    assert_eq!(hold_seconds_from_failure(&wrapped), Some(123518.0));

    // Arbitrary text and an unrelated exception never park a job.
    assert_eq!(
        hold_seconds_from_failure(&[Failure::Other(QUOTA_MSG.to_owned())]),
        None
    );
    assert_eq!(
        hold_seconds_from_failure(&[Failure::Other("HTTP 429: retry after 60s".to_owned())]),
        None
    );

    // Re-authenticating cannot fix a quota window; a re-login AuthError is
    // not rate-limited even with the same text and code.
    let relogin = AuthError {
        relogin_required: true,
        ..quota_error()
    };
    assert!(!is_rate_limited_auth_error(&relogin));
    assert_eq!(hold_seconds_from_failure(&[Failure::Auth(relogin)]), None);

    // The structured hint wins over text; a non-positive one does not fall
    // back to the message.
    let structured = AuthError {
        message: "quota".to_owned(),
        retry_after: Some(900.0),
        ..quota_error()
    };
    assert_eq!(
        hold_seconds_from_failure(&[Failure::Auth(structured)]),
        Some(900.0)
    );
    let non_positive = AuthError {
        retry_after: Some(-1.0),
        ..quota_error()
    };
    assert_eq!(
        hold_seconds_from_failure(&[Failure::Auth(non_positive)]),
        None
    );

    let model_limited = AuthError {
        message: "retry after 60s".to_owned(),
        code: Some(MODEL_RATE_LIMITED_CODE.to_owned()),
        ..Default::default()
    };
    assert_eq!(
        hold_seconds_from_failure(&[Failure::Auth(model_limited)]),
        Some(60.0)
    );
    assert_eq!(HOLD_SLACK_SECONDS, 60);
}

#[test]
fn weekly_cron_recovers_at_the_window_boundary_and_fingerprints_the_fire() {
    let now = utc("2026-09-18T12:01:00Z");
    let natural = "2026-09-25T12:00:00+00:00";
    let mut held = job(json!({
        "schedule": {"kind": "cron", "expr": "0 12 * * 5"},
        "next_run_at": natural,
        "state": "scheduled"
    }));

    assert!(plan_hold(&mut held, 20.0 * 3600.0, true, now));
    let parked = held["next_run_at"].as_str().unwrap().to_owned();
    assert_eq!(
        parked,
        utc("2026-09-19T08:02:00Z").to_rfc3339(),
        "20h + 60s slack lands before the next weekly occurrence"
    );
    assert_eq!(held[STATE_KEY].as_str(), Some(parked.as_str()));
    assert_eq!(
        held[SCHEDULE_EXPR_KEY].as_str(),
        Some("0 12 * * 5"),
        "only the recovery fire is off-lattice"
    );
    assert!(is_recovery_fire(&held, &parked));
    assert!(hold_active(&held, now), "held until the boundary");

    // The stale-error re-arm sees the marker and leaves the job parked. At
    // the boundary it is no longer active, so the job is due again.
    assert!(hold_active(&held, utc("2026-09-19T08:01:00Z")));
    assert!(!hold_active(&held, utc("2026-09-19T08:02:00Z")));

    let mut edited = held.clone();
    edited["schedule"] = json!({"kind": "cron", "expr": "0 9 * * *"});
    assert!(
        !is_recovery_fire(&edited, &parked),
        "a schedule edit must not inherit the exception"
    );
}

#[test]
fn dense_schedules_and_repeat_holds_keep_the_natural_instant() {
    let now = utc("2026-09-18T12:01:00Z");
    let mut dense = job(json!({
        "schedule": {"kind": "cron", "expr": "0 * * * *"},
        "next_run_at": "2026-09-18T13:00:00+00:00"
    }));
    let natural = dense["next_run_at"].clone();
    assert!(
        !plan_hold(
            &mut dense,
            57.0 * 60.0 - HOLD_SLACK_SECONDS as f64,
            true,
            now
        ),
        "two minutes before :00 is too close to the hourly occurrence"
    );
    assert_eq!(dense["next_run_at"], natural);
    assert!(!dense.contains_key(STATE_KEY));

    let mut held_again = job(json!({
        "schedule": {"kind": "cron", "expr": "0 12 * * 5"},
        "next_run_at": "2026-09-25T12:00:00+00:00",
        "quota_hold_until": "2026-09-18T12:01:00+00:00",
        "quota_hold_cron_expr": "0 12 * * 5"
    }));
    let natural = held_again["next_run_at"].clone();
    assert!(!plan_hold(&mut held_again, 20.0 * 3600.0, true, now));
    assert_eq!(held_again["next_run_at"], natural);
    assert!(!held_again.contains_key(STATE_KEY));
}

#[test]
fn blocked_fires_coalesce_to_the_first_legal_slot_after_the_window() {
    let now = utc("2026-09-18T12:01:00Z");

    let mut cron = job(json!({
        "schedule": {"kind": "cron", "expr": "0 * * * *"},
        "next_run_at": "2026-09-18T12:30:00+00:00"
    }));
    assert!(plan_hold(&mut cron, 2.0 * 3600.0, false, now));
    assert_eq!(
        cron["next_run_at"].as_str(),
        Some(utc("2026-09-18T15:00:00Z").to_rfc3339().as_str()),
        "14:02 is not an occurrence; 15:00 is the first legal one"
    );
    assert_eq!(cron[STATE_KEY], cron["next_run_at"]);
    assert!(!cron.contains_key(SCHEDULE_EXPR_KEY));

    let mut interval = job(json!({
        "schedule": {"kind": "interval", "minutes": 30},
        "next_run_at": "2026-09-18T12:15:00+00:00"
    }));
    assert!(plan_hold(&mut interval, 3600.0, true, now));
    assert_eq!(
        interval["next_run_at"].as_str(),
        Some(utc("2026-09-18T13:02:00Z").to_rfc3339().as_str()),
        "interval jobs park at the boundary even with recover=true"
    );
    assert!(!interval.contains_key(SCHEDULE_EXPR_KEY));
}

#[test]
fn queued_run_now_waits_for_the_boundary_with_its_saved_slot() {
    let now = utc("2026-09-18T12:01:00Z");
    let mut queued = job(json!({
        "schedule": {"kind": "cron", "expr": "0 * * * *"},
        "next_run_at": "2026-09-18T12:10:00+00:00",
        "manual_run_at": "2026-09-18T12:10:00+00:00",
        "manual_run_restore_at": "2026-09-18T13:00:00+00:00"
    }));

    assert!(plan_hold(&mut queued, 2.0 * 3600.0, false, now));
    let parked = queued["next_run_at"].as_str().unwrap().to_owned();
    assert_eq!(parked, utc("2026-09-18T14:02:00Z").to_rfc3339());
    assert_eq!(queued["manual_run_at"].as_str(), Some(parked.as_str()));
    assert_eq!(
        queued["manual_run_restore_at"].as_str(),
        Some("2026-09-18T13:00:00+00:00")
    );
}

#[test]
fn one_shots_and_paused_jobs_clear_a_stale_marker() {
    let now = utc("2026-09-18T12:01:00Z");
    let mut paused = job(json!({
        "schedule": {"kind": "cron", "expr": "0 * * * *"},
        "state": "paused",
        "quota_hold_until": "2026-09-19T08:01:00+00:00"
    }));
    assert!(!plan_hold(&mut paused, 3600.0, true, now));
    assert!(!paused.contains_key(STATE_KEY));

    let mut once = job(json!({
        "schedule": {"kind": "once", "run_at": "2026-09-19T08:01:00+00:00"},
        "quota_hold_until": "2026-09-19T08:01:00+00:00",
        "quota_hold_cron_expr": "0 12 * * 5"
    }));
    assert!(!plan_hold(&mut once, 3600.0, true, now));
    assert!(!once.contains_key(STATE_KEY));
    assert!(!once.contains_key(SCHEDULE_EXPR_KEY));
}

#[test]
fn hold_notice_names_the_window_and_stays_quiet_for_one_shots() {
    let now = utc("2026-09-18T12:01:00Z");
    let cron = job(json!({"schedule": {"kind": "cron", "expr": "0 12 * * 5"}}));
    let notice = hold_notice(&cron, Some(123518.0), now);
    assert!(notice.starts_with('\n'));
    assert!(notice.contains("about 34.3h"), "{notice}");
    assert!(notice.contains("2026-09-19 22:20 UTC"), "{notice}");
    assert!(notice.contains("no further alerts are sent"), "{notice}");

    assert_eq!(hold_notice(&cron, None, now), "");
    assert_eq!(hold_notice(&cron, Some(0.0), now), "");
    let once = job(json!({"schedule": {"kind": "once", "run_at": "2026-09-19T12:00:00Z"}}));
    assert_eq!(hold_notice(&once, Some(3600.0), now), "");
    assert_eq!(window_end(0.0, now), now + chrono::Duration::seconds(60));
}

#[test]
fn clearing_state_removes_both_markers() {
    let mut held = job(json!({
        "quota_hold_until": "2026-09-19T08:01:00+00:00",
        "quota_hold_cron_expr": "0 12 * * 5",
        "next_run_at": "2026-09-25T12:00:00+00:00"
    }));
    assert!(hold_active(&held, utc("2026-09-18T12:01:00Z")));
    clear_state(&mut held);
    let expected: Map<String, Value> = job(json!({
        "next_run_at": "2026-09-25T12:00:00+00:00"
    }));
    assert_eq!(held, expected);
}
