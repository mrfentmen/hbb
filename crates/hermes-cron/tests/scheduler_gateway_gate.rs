//! Parity tests for `cron/scheduler_gateway_gate.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_tick_without_gateway.py`. The discovery verdict,
//! home and jobs store are injected; no gateway is spawned. Executable check
//! deferred to CI (RULES §0.1).

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use hermes_cron::scheduler_gateway_gate::{
    gateway_unavailable, note_fire_refused, refuse_agent_jobs_without_gateway, GatewayDiscovery,
    GATEWAY_DOWN_HINT, HEADLESS_PROBE_TIMEOUT_S,
};
use serde_json::{json, Map, Value};

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-09-18T12:01:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn home() -> PathBuf {
    PathBuf::from("/tmp/cron-home")
}

fn job(id: &str, no_agent: Option<bool>) -> Map<String, Value> {
    let mut fields = json!({
        "id": id,
        "next_run_at": "2026-09-18T12:00:00+00:00",
        "pending_slot": "2026-09-18T12:00:00+00:00",
        "run_claim": {"at": "2026-09-18T12:00:00+00:00"}
    })
    .as_object()
    .unwrap()
    .clone();
    if let Some(flag) = no_agent {
        fields.insert("no_agent".to_owned(), Value::Bool(flag));
    }
    fields
}

fn absent(_home: &Path, timeout: f64) -> GatewayDiscovery {
    assert_eq!(timeout, HEADLESS_PROBE_TIMEOUT_S);
    GatewayDiscovery::new("absent", None)
}

#[test]
fn headless_tick_holds_agent_jobs_without_spawning_or_drift() {
    let due = vec![job("agent", None), job("agent-2", Some(false))];
    let mut stored = due.clone();
    let before: Vec<Value> = stored
        .iter()
        .map(|job| job["next_run_at"].clone())
        .collect();

    let dispatched =
        refuse_agent_jobs_without_gateway(due, &mut stored, &home(), None, now(), absent);
    assert!(dispatched.is_empty(), "no agent job may be dispatched");
    let stamp_time = now().to_rfc3339();
    for (index, stored_job) in stored.iter().enumerate() {
        assert_eq!(stored_job["next_run_at"], before[index], "no drift");
        assert!(!stored_job.contains_key("pending_slot"));
        assert_eq!(stored_job["run_claim"], Value::Null);
        let error = &stored_job["last_fire_error"];
        assert_eq!(error["at"].as_str(), Some(stamp_time.as_str()));
        let detail = error["detail"].as_str().unwrap();
        assert!(detail.starts_with("Skipped: "), "{detail}");
        assert!(detail.contains("hermes gateway start"), "{detail}");
    }
}

#[test]
fn starting_or_silent_owner_is_held_with_a_status_hint() {
    let due = vec![job("agent", None)];
    let mut stored = due.clone();

    let dispatched = refuse_agent_jobs_without_gateway(
        due,
        &mut stored,
        &home(),
        None,
        now(),
        |_home, _timeout| GatewayDiscovery::new("starting", Some("deadline")),
    );
    assert!(dispatched.is_empty());
    let detail = stored[0]["last_fire_error"]["detail"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        detail.contains("the gateway is starting (deadline)"),
        "{detail}"
    );
    assert!(detail.contains("hermes gateway status"), "{detail}");
    assert_eq!(stored[0]["next_run_at"], json!("2026-09-18T12:00:00+00:00"));

    let mut silent = vec![job("agent", None)];
    let due = silent.clone();
    let dispatched = refuse_agent_jobs_without_gateway(
        due,
        &mut silent,
        &home(),
        None,
        now(),
        |_home, _timeout| GatewayDiscovery::new("inaccessible", Some("control_timeout")),
    );
    assert!(dispatched.is_empty());
    assert!(silent[0]["last_fire_error"]["detail"]
        .as_str()
        .unwrap()
        .contains("inaccessible (control_timeout)"));
}

#[test]
fn ready_or_explicit_remote_gateway_dispatches_everything() {
    let due = vec![job("agent", None), job("script", Some(true))];
    let mut stored = due.clone();
    let dispatched = refuse_agent_jobs_without_gateway(
        due.clone(),
        &mut stored,
        &home(),
        None,
        now(),
        |_home, _timeout| GatewayDiscovery::new("ready", None),
    );
    assert_eq!(dispatched, due);
    assert!(stored
        .iter()
        .all(|job| !job.contains_key("last_fire_error")));

    let mut untouched = due.clone();
    let dispatched = refuse_agent_jobs_without_gateway(
        due.clone(),
        &mut untouched,
        &home(),
        Some("  ws://remote.example:8322  "),
        now(),
        |_home, _timeout| panic!("explicit gateway URL must bypass discovery"),
    );
    assert_eq!(dispatched, due);
}

#[test]
fn no_agent_jobs_still_fire_with_no_gateway() {
    let due = vec![job("script", Some(true))];
    let mut stored = due.clone();
    let dispatched = refuse_agent_jobs_without_gateway(
        due.clone(),
        &mut stored,
        &home(),
        None,
        now(),
        |_home, _timeout| panic!("script-only ticks must not probe discovery"),
    );
    assert_eq!(dispatched, due);
    assert!(!stored[0].contains_key("last_fire_error"));
    assert!(
        stored[0].contains_key("pending_slot"),
        "the slot is dispatched"
    );
}

#[test]
fn reason_text_and_absent_hint_follow_upstream() {
    assert_eq!(
        gateway_unavailable(&home(), None, absent),
        Some(GATEWAY_DOWN_HINT.to_owned())
    );
    assert_eq!(
        gateway_unavailable(&home(), Some("ws://remote"), |_home, _timeout| {
            panic!("explicit URL skips the probe")
        }),
        None
    );
    assert_eq!(
        gateway_unavailable(&home(), None, |_home, _timeout| {
            GatewayDiscovery::new("ready", None)
        }),
        None
    );
    assert_eq!(
        gateway_unavailable(&home(), None, |_home, _timeout| {
            GatewayDiscovery::new("draining", None)
        }),
        Some("the gateway is draining, so agent jobs cannot fire; they run at the next tick once it is ready. Check it with `hermes gateway status`.".to_owned())
    );
}

#[test]
fn refusal_detail_is_bounded_to_500_characters() {
    let mut stored = vec![job("agent", None)];
    let detail = "x".repeat(600);
    note_fire_refused(&mut stored, &["agent".to_owned()], &detail, now());
    let stamped = stored[0]["last_fire_error"]["detail"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(stamped.chars().count(), 500);
    assert!(stored[0].contains_key("run_claim"));
    assert!(!stored[0].contains_key("pending_slot"));
}
