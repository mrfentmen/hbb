//! Port of `cron/constants.py` at a6d60ed. Upstream has no dedicated test
//! module; these cover the shared bounds and the job-dict predicate its
//! scheduler and retry callers rely on. Checks deferred to CI.

use hermes_cron::constants::{
    is_recurring, CLAIM_TTL_INACTIVITY_HEADROOM, FIRE_CLAIM_SKEW_SECONDS, FIRE_CLAIM_TTL_SECONDS,
    NOT_RUNNABLE_ERROR,
};
use serde_json::json;

#[test]
fn shared_bounds_match_upstream() {
    assert_eq!(FIRE_CLAIM_TTL_SECONDS, 300);
    assert_eq!(FIRE_CLAIM_SKEW_SECONDS, 60);
    assert_eq!(CLAIM_TTL_INACTIVITY_HEADROOM, 3);
    assert_eq!(NOT_RUNNABLE_ERROR, "Job is paused/disabled; resume it before running.");
}

#[test]
fn is_recurring_depends_only_on_schedule_kind() {
    for kind in ["cron", "interval"] {
        assert!(is_recurring(&json!({"schedule": {"kind": kind}})), "{kind}");
    }
    for kind in ["once", "duration", "", "Cron"] {
        assert!(!is_recurring(&json!({"schedule": {"kind": kind}})), "{kind}");
    }
    assert!(!is_recurring(&json!({"schedule": null})));
    assert!(!is_recurring(&json!({})));
    assert!(!is_recurring(&json!({"schedule": {"expr": "0 9 * * *"}})));
    // Other job fields do not change the answer.
    assert!(!is_recurring(&json!({
        "state": "scheduled",
        "enabled": true,
        "schedule": {"kind": "once"},
    })));
}
