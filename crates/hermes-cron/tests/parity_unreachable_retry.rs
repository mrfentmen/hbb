//! Parity tests for `cron/unreachable_retry.py` @ a6d60ed.
//!
//! Cases mirror `tests/cron/test_unreachable_retry.py` and the recorded
//! `verification/fixtures/cron/retry-ladder.json`: the 5/15/30-minute ladder
//! and exhaustion, the shorter storage-busy ladder, `will_retry` mirroring
//! `plan_retry` when the natural fire wins, the parked-instant fingerprint,
//! reset on any run that reached the model, and the no-side-effect gates.

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use chrono_tz::Tz;
use hermes_cron::next_fire::ZoneContext;
use hermes_cron::unreachable_retry::{
    clear_state, flag_transient_retry_failure, is_retry_fire, is_retry_run,
    is_session_storage_busy_failure, is_transient_provider_resolve_error, plan_retry,
    retry_enabled, will_retry, ProviderError, RetryPolicy, MODEL_UNREACHABLE_CAUSE, RETRY_DELAYS_SECONDS,
    STATE_KEY, STORAGE_BUSY_CAUSE, STORAGE_BUSY_RETRY_DELAYS_SECONDS,
};
use serde_json::{json, Value};

fn utc(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value)
        .expect("RFC 3339")
        .with_timezone(&Utc)
}

fn stamp(dt: DateTime<Utc>) -> String {
    if dt.timestamp_subsec_micros() == 0 {
        dt.to_rfc3339_opts(SecondsFormat::Secs, false)
    } else {
        dt.to_rfc3339_opts(SecondsFormat::Micros, false)
    }
}

fn interval_job(minutes: i64, next: DateTime<Utc>) -> Value {
    json!({
        "id": "nightly",
        "name": "nightly report",
        "schedule": {"kind": "interval", "minutes": minutes},
        "state": "scheduled",
        "next_run_at": stamp(next),
        "repeat": null,
    })
}

#[test]
fn ladder_advances_then_exhausts_and_returns_to_the_schedule() {
    let now = utc("2026-09-18T12:00:00+00:00");
    let natural = now + Duration::hours(24);
    let mut job = interval_job(1440, natural);

    for (i, delay) in RETRY_DELAYS_SECONDS.iter().enumerate() {
        // _advance_after_run computed the natural slot before plan_retry runs.
        job["next_run_at"] = json!(stamp(natural));
        assert!(plan_retry(&mut job, MODEL_UNREACHABLE_CAUSE, now));
        assert_eq!(job["next_run_at"], json!(stamp(now + Duration::seconds(*delay))));
        assert_eq!(job[STATE_KEY]["attempt"], json!(i + 1));
        assert_eq!(job[STATE_KEY]["at"], job["next_run_at"]);
        assert_eq!(job[STATE_KEY]["cause"], json!(MODEL_UNREACHABLE_CAUSE));
        assert_eq!(job["state"], json!("scheduled"));
    }

    job["next_run_at"] = json!(stamp(natural));
    assert!(!plan_retry(&mut job, MODEL_UNREACHABLE_CAUSE, now));
    assert!(job.get(STATE_KEY).is_none(), "ladder exhausted: state cleared");
    assert_eq!(job["next_run_at"], json!(stamp(natural)));
    assert_eq!(job[STATE_KEY], Value::Null);
}

#[test]
fn will_retry_mirrors_plan_retry_yield_and_finite_budget() {
    let now = utc("2026-09-18T12:00:00+00:00");
    let zones = ZoneContext::default();

    let fast = interval_job(2, now + Duration::minutes(2));
    assert!(
        !will_retry(&fast, now, zones),
        "2m cadence beats the 5m rung: notice goes out"
    );

    let mut slow = interval_job(1440, now + Duration::hours(24));
    slow[STATE_KEY] = json!({"attempt": 1, "at": stamp(now + Duration::seconds(300)), "expr": null, "cause": MODEL_UNREACHABLE_CAUSE});
    assert!(will_retry(&slow, now, zones), "5m rung beats 24h cadence");

    let mut mid = interval_job(10, now + Duration::minutes(10));
    mid[STATE_KEY] = json!({"attempt": 1, "at": stamp(now + Duration::seconds(300)), "expr": null, "cause": MODEL_UNREACHABLE_CAUSE});
    assert!(
        !will_retry(&mid, now, zones),
        "15m rung loses to the 10m run"
    );

    let mut last = interval_job(1440, now + Duration::hours(24));
    last["repeat"] = json!({"times": 1, "completed": 1});
    assert!(!will_retry(&last, now, zones), "final finite run completes the job");
}

#[test]
fn weekly_retry_instant_is_off_lattice_but_fingerprinted() {
    let now = utc("2026-09-18T12:01:00+00:00");
    let zones = ZoneContext {
        profile_zone: Some("UTC".parse::<Tz>().expect("UTC zone")),
        ..ZoneContext::default()
    };
    let mut weekly = json!({
        "id": "weekly",
        "name": "weekly digest",
        "schedule": {"kind": "cron", "expr": "0 12 * * 5"},
        "state": "scheduled",
        "next_run_at": stamp(now + Duration::days(7)),
    });

    assert!(plan_retry(&mut weekly, MODEL_UNREACHABLE_CAUSE, now));
    let retry_at = stamp(now + Duration::seconds(RETRY_DELAYS_SECONDS[0]));
    assert_eq!(weekly["next_run_at"], json!(retry_at));
    assert_eq!(weekly[STATE_KEY]["expr"], json!("0 12 * * 5"));
    assert!(
        is_retry_fire(&weekly, retry_at.as_str()),
        "off-lattice instant is due"
    );

    weekly["schedule"]["expr"] = json!("0 9 * * 1");
    assert!(
        !is_retry_fire(&weekly, retry_at.as_str()),
        "a direct expression edit denies the parked exception"
    );
}

#[test]
fn reaching_the_model_resets_and_oneshots_never_retry() {
    let now = utc("2026-09-18T12:00:00+00:00");
    let natural = now + Duration::hours(12);
    let transient = ProviderError {
        type_name: "ConnectError".into(),
        ..ProviderError::default()
    };
    let mut job = interval_job(720, natural);

    assert_eq!(
        flag_transient_retry_failure(&mut job, Some(&transient), 0, None),
        Some(MODEL_UNREACHABLE_CAUSE)
    );
    assert_eq!(job["_model_unreachable"], json!(true));
    assert!(plan_retry(&mut job, MODEL_UNREACHABLE_CAUSE, now));
    assert!(job.get(STATE_KEY).is_some());

    clear_state(&mut job);
    assert!(job.get(STATE_KEY).is_none(), "any run past the gate resets");

    let at = stamp(now + Duration::minutes(1));
    let mut once = json!({
        "id": "one-shot",
        "schedule": {"kind": "once", "run_at": at},
        "state": "scheduled",
        "next_run_at": at,
    });
    assert_eq!(
        flag_transient_retry_failure(&mut once, Some(&transient), 0, None),
        Some(MODEL_UNREACHABLE_CAUSE)
    );
    assert!(!plan_retry(&mut once, MODEL_UNREACHABLE_CAUSE, now));
    assert!(once.get(STATE_KEY).is_none(), "one-shot cannot be resurrected");
}

#[test]
fn retry_run_does_not_spend_another_repeat_budget() {
    let now = utc("2026-09-18T12:00:00+00:00");
    let at = stamp(now + Duration::seconds(300));
    let mut job = interval_job(1440, now + Duration::hours(24));
    job["repeat"] = json!({"times": 2, "completed": 1});
    job[STATE_KEY] = json!({"attempt": 1, "at": at, "expr": null, "cause": MODEL_UNREACHABLE_CAUSE});

    assert!(!is_retry_run(&job));
    assert!(!will_retry(&job, now, ZoneContext::default()), "count reaches times");

    job["_scheduled_instant"] = json!(at);
    assert!(is_retry_run(&job));
    assert!(will_retry(&job, now, ZoneContext::default()), "rung is free");

    let other = stamp(now);
    job["_scheduled_instant"] = json!(other);
    assert!(!is_retry_run(&job));
    assert!(!is_retry_fire(&job, other.as_str()));
}

#[test]
fn storage_busy_ladder_is_shorter_and_needs_zero_tools() {
    let now = utc("2026-09-18T12:00:00+00:00");
    let natural = now + Duration::hours(24);
    let locked = json!({
        "failed": true,
        "failure_reason": "session_persistence_failed:locked",
    });
    assert!(is_session_storage_busy_failure(Some(&locked)));
    assert!(!is_session_storage_busy_failure(Some(&json!({
        "failed": true,
        "failure_reason": "session_persistence_failed:locked",
        "tool_calls_attempted": 1,
    }))));
    assert!(!is_session_storage_busy_failure(Some(&json!({"failed": false}))));

    let mut job = interval_job(1440, natural);
    assert_eq!(
        flag_transient_retry_failure(&mut job, None, 0, Some(&locked)),
        Some(STORAGE_BUSY_CAUSE)
    );
    for (i, delay) in STORAGE_BUSY_RETRY_DELAYS_SECONDS.iter().enumerate() {
        job["next_run_at"] = json!(stamp(natural));
        assert!(plan_retry(&mut job, STORAGE_BUSY_CAUSE, now));
        assert_eq!(job["next_run_at"], json!(stamp(now + Duration::seconds(*delay))));
        assert_eq!(job[STATE_KEY]["attempt"], json!(i + 1));
        assert_eq!(job[STATE_KEY]["cause"], json!(STORAGE_BUSY_CAUSE));
    }
    job["next_run_at"] = json!(stamp(natural));
    assert!(!plan_retry(&mut job, STORAGE_BUSY_CAUSE, now));
    assert!(job.get(STATE_KEY).is_none());
}

#[test]
fn unrepeatable_fires_and_non_transient_errors_are_not_flagged() {
    let transient = ProviderError {
        type_name: "ConnectError".into(),
        ..ProviderError::default()
    };
    for key in ["script", "monitor_script", "monitor_url", "manual_run_prompt"] {
        let mut job = interval_job(1440, utc("2026-09-18T12:00:00+00:00") + Duration::hours(24));
        job[key] = json!("already consumed");
        assert_eq!(flag_transient_retry_failure(&mut job, Some(&transient), 0, None), None);
        assert!(job.get("_model_unreachable").is_none());
    }

    let mut extra = interval_job(1440, utc("2026-09-18T12:00:00+00:00") + Duration::hours(24));
    extra["fire_claim"] = json!({"extra_slot": "2026-09-18T12:00:00+00:00"});
    assert_eq!(flag_transient_retry_failure(&mut extra, Some(&transient), 0, None), None);

    let mut reached_model = interval_job(1440, utc("2026-09-18T12:00:00+00:00") + Duration::hours(24));
    assert_eq!(flag_transient_retry_failure(&mut reached_model, Some(&transient), 1, None), None);

    let ordinary = ProviderError {
        type_name: "ValueError".into(),
        message: "agent error".into(),
        ..ProviderError::default()
    };
    assert!(!is_transient_provider_resolve_error(&ordinary));
    let mut job = interval_job(1440, utc("2026-09-18T12:00:00+00:00") + Duration::hours(24));
    assert_eq!(flag_transient_retry_failure(&mut job, Some(&ordinary), 0, None), None);

    let dns_chain = ProviderError {
        type_name: "RuntimeError".into(),
        message: "provider resolution failed".into(),
        cause: Some(Box::new(ProviderError {
            message: "Name or service not known".into(),
            errno: Some(-2),
            gaierror: true,
            ..ProviderError::default()
        })),
        ..ProviderError::default()
    };
    assert!(is_transient_provider_resolve_error(&dns_chain));
    assert_eq!(
        flag_transient_retry_failure(&mut job, Some(&dns_chain), 0, None),
        Some(MODEL_UNREACHABLE_CAUSE)
    );
}

#[test]
fn explicit_config_can_disable_the_ladder() {
    assert!(retry_enabled(None));
    assert!(retry_enabled(Some(&json!({"cron": {}}))));
    assert!(!retry_enabled(Some(&json!({"cron": {"retry_unreachable": false}}))));

    let now = utc("2026-09-18T12:00:00+00:00");
    let disabled = RetryPolicy::from_config(Some(&json!({"cron": {"retry_unreachable": false}})));
    assert!(!disabled.enabled());
    let mut job = interval_job(1440, now + Duration::hours(24));
    job[STATE_KEY] = json!({"attempt": 1, "at": stamp(now + Duration::seconds(300)), "expr": null, "cause": MODEL_UNREACHABLE_CAUSE});
    assert!(!disabled.will_retry(&job, now, ZoneContext::default()));
    assert!(!disabled.plan_retry(&mut job, MODEL_UNREACHABLE_CAUSE, now));
    assert!(job.get(STATE_KEY).is_none());
}
