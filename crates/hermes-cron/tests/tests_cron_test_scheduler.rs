//! Inventory key: `tests.cron.test_scheduler`
//! Upstream case source: `tests/cron/test_scheduler.py` @ a6d60ed.
//!
//! Delivery adapters, toolset merging, and failure copy need later packages.
//! The origin/target value shapes the upstream cases assert are pinned
//! through the real origin, context-delivery, and local-notice helpers.

use chrono::{DateTime, Duration, TimeZone, Utc};
use hermes_cron::job_args::{
    first_fire_within_thread_horizon, local_delivery_notice, origin_from_env,
    resolve_cron_context_deliver, DeliveryTarget, DeliveryTargets, SessionEnv,
};
use serde_json::{json, Map};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 7, 12, 12, 0, 0).unwrap()
}

fn session() -> SessionEnv {
    SessionEnv {
        platform: Some("slack".to_owned()),
        chat_id: Some("C0B3KEP3SD6".to_owned()),
        chat_name: Some("ops".to_owned()),
        thread_id: Some("1778485067.844139".to_owned()),
        message_id: Some("1778485067.844139".to_owned()),
        user_id: Some("U123".to_owned()),
        scope_id: Some("scope-1".to_owned()),
        async_delivery_supported: true,
        ..Default::default()
    }
}

#[test]
fn origin_delivery_preserves_thread_id() {
    let near = (now() + Duration::minutes(30)).to_rfc3339();
    let schedule = json!({"kind": "once", "run_at": near});
    let origin = origin_from_env(&session(), Some(&schedule), now()).expect("origin");
    assert_eq!(origin["platform"], json!("slack"));
    assert_eq!(origin["chat_id"], json!("C0B3KEP3SD6"));
    assert_eq!(origin["thread_id"], json!("1778485067.844139"));
    assert_eq!(origin["user_id"], json!("U123"));
    assert_eq!(origin["scope_id"], json!("scope-1"));
}

#[test]
fn same_thread_without_a_near_fire_drops_the_thread_id() {
    let far = (now() + Duration::hours(3)).to_rfc3339();
    let schedule = json!({"kind": "once", "run_at": far});
    let origin = origin_from_env(&session(), Some(&schedule), now()).expect("origin");
    assert_eq!(origin["thread_id"], json!(null));
}

#[test]
fn only_near_future_one_shots_keep_the_thread_horizon() {
    let near = json!({"kind": "once", "run_at": (now() + Duration::minutes(30)).to_rfc3339()});
    assert!(first_fire_within_thread_horizon(Some(&near), now()));
    let past = json!({"kind": "once", "run_at": (now() - Duration::minutes(30)).to_rfc3339()});
    assert!(!first_fire_within_thread_horizon(Some(&past), now()));
    let recurring = json!({"kind": "interval", "minutes": 5});
    assert!(!first_fire_within_thread_horizon(Some(&recurring), now()));
}

#[test]
fn origin_delivery_expands_to_the_creating_channel() {
    let mut s = SessionEnv {
        cron_session: true,
        cron_auto_platform: Some("telegram".to_owned()),
        cron_auto_chat_id: Some("-1001".to_owned()),
        cron_auto_thread_id: Some("17".to_owned()),
        ..Default::default()
    };
    s.platform = None;
    s.chat_id = None;
    assert_eq!(
        resolve_cron_context_deliver(Some("origin"), &s),
        Some("telegram:-1001:17".to_owned())
    );
}

#[test]
fn local_deliver_suppresses_the_local_only_notice() {
    assert_eq!(
        local_delivery_notice(
            &Map::new(),
            Some("local"),
            DeliveryTargets::Unavailable,
            &SessionEnv::default()
        ),
        None
    );
}

#[test]
fn resolved_target_suppresses_the_local_only_notice() {
    let targets = DeliveryTargets::Resolved(vec![DeliveryTarget {
        platform: "telegram".to_owned(),
        chat_id: "-1001".to_owned(),
        resolved_from_origin_fallback: false,
    }]);
    assert_eq!(
        local_delivery_notice(&Map::new(), None, targets, &SessionEnv::default()),
        None
    );
}
