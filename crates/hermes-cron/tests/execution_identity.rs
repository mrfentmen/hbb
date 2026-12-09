//! Parity tests for `cron.execution_identity` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_cron_execution_identity.py` (identity fields,
//! delegated-child suppression, delivery snapshot) and the plugin hook case
//! in `tests/cron/test_cron_plugin_api.py`. Delegation/profile are supplied
//! by the caller here, matching the documented divergence.
//! Executable check deferred to CI (RULES §0.1).

use hermes_cron::execution_identity::{
    current_cron_execution, current_cron_execution_job, enter_cron_execution, exit_cron_execution,
    snapshot_delivery_job,
};
use serde_json::{json, Map, Value};

const FIELDS: [&str; 7] = [
    "job_id",
    "job_name",
    "execution_id",
    "source",
    "scheduled_instant",
    "started_at",
    "profile",
];

fn job() -> Map<String, Value> {
    json!({
        "id": "j",
        "name": "J",
        "deliver": ["origin"],
        "failure_deliver": "local",
        "origin": {"platform": "telegram", "chat_id": "42", "thread_id": "7"},
    })
    .as_object()
    .unwrap()
    .clone()
}

fn record() -> Map<String, Value> {
    json!({
        "source": "builtin",
        "scheduled_instant": null,
        "started_at": "2026-10-04T00:00:00",
    })
    .as_object()
    .unwrap()
    .clone()
}

#[test]
fn outside_a_fire_identity_is_none() {
    assert!(current_cron_execution(false).is_none());
    assert!(current_cron_execution(true).is_none());
    assert!(current_cron_execution_job(false).is_none());
    assert!(current_cron_execution_job(true).is_none());
}

#[test]
fn enter_populates_all_plugin_facing_fields() {
    let token = enter_cron_execution(&job(), "exec-1", &record(), "default");
    let identity = current_cron_execution(false).expect("identity inside a fire");

    assert_eq!(identity.job_id, "j");
    assert_eq!(identity.job_name, "J");
    assert_eq!(identity.execution_id, "exec-1");
    assert_eq!(identity.source, "builtin");
    assert_eq!(identity.scheduled_instant, None);
    assert_eq!(identity.started_at.as_deref(), Some("2026-10-04T00:00:00"));
    assert_eq!(identity.profile, "default");

    let value = serde_json::to_value(&identity).unwrap();
    let object = value.as_object().unwrap();
    assert_eq!(object.len(), FIELDS.len());
    for field in FIELDS {
        assert!(object.contains_key(field), "missing {field}");
    }

    exit_cron_execution(Some(token));
    assert!(current_cron_execution(false).is_none());
    assert!(current_cron_execution_job(false).is_none());
}

#[test]
fn delegated_children_see_none_and_parent_is_restored() {
    let token = enter_cron_execution(&job(), "exec-1", &record(), "default");
    let identity = current_cron_execution(false).expect("identity inside a fire");
    let delivery_job = current_cron_execution_job(false).expect("delivery snapshot");

    assert!(current_cron_execution(true).is_none());
    assert!(current_cron_execution_job(true).is_none());
    assert_eq!(current_cron_execution(false), Some(identity));
    assert_eq!(current_cron_execution_job(false), Some(delivery_job));

    exit_cron_execution(Some(token));
    assert!(current_cron_execution(false).is_none());
}

#[test]
fn snapshot_keeps_delivery_fields_without_failure_deliver() {
    let snapshot = snapshot_delivery_job(&job());
    assert_eq!(snapshot["id"], json!("j"));
    assert_eq!(snapshot["name"], json!("J"));
    assert_eq!(snapshot["deliver"], json!(["origin"]));
    assert_eq!(snapshot["origin"]["chat_id"], json!("42"));
    assert!(!snapshot.contains_key("failure_deliver"));
}

#[test]
fn bound_snapshot_survives_mid_run_job_mutation() {
    let mut source = job();
    let token = enter_cron_execution(&source, "exec-1", &record(), "default");
    source["deliver"].as_array_mut().unwrap().clear();
    source["origin"]["chat_id"] = json!("99");

    let bound = current_cron_execution_job(false).expect("bound delivery snapshot");
    assert_eq!(bound["deliver"], json!(["origin"]));
    assert_eq!(bound["origin"]["chat_id"], json!("42"));
    assert!(!bound.contains_key("failure_deliver"));

    exit_cron_execution(Some(token));
}

#[test]
fn empty_name_and_profile_fall_back() {
    let mut source = job();
    source.insert("name".to_owned(), json!(""));
    let empty_record = json!({});
    let token = enter_cron_execution(&source, "exec-1", empty_record.as_object().unwrap(), "");
    let identity = current_cron_execution(false).unwrap();

    assert_eq!(identity.job_name, "j");
    assert_eq!(identity.source, "");
    assert_eq!(identity.profile, "default");

    exit_cron_execution(Some(token));
}

#[test]
fn nested_fires_restore_the_outer_identity() {
    let outer = enter_cron_execution(&job(), "outer", &record(), "default");
    assert_eq!(current_cron_execution(false).unwrap().execution_id, "outer");

    let inner = enter_cron_execution(&job(), "inner", &record(), "other");
    assert_eq!(current_cron_execution(false).unwrap().execution_id, "inner");
    exit_cron_execution(Some(inner));
    let restored = current_cron_execution(false).unwrap();
    assert_eq!(restored.execution_id, "outer");
    assert_eq!(restored.profile, "default");

    exit_cron_execution(Some(outer));
    assert!(current_cron_execution(false).is_none());
}

#[test]
fn identity_does_not_cross_threads() {
    let token = enter_cron_execution(&job(), "exec-1", &record(), "default");
    std::thread::spawn(|| {
        assert!(current_cron_execution(false).is_none());
        assert!(current_cron_execution_job(false).is_none());
    })
    .join()
    .unwrap();

    assert_eq!(
        current_cron_execution(false).unwrap().execution_id,
        "exec-1"
    );
    exit_cron_execution(Some(token));
}
