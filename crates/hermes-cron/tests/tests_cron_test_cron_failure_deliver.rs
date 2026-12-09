//! Inventory key: `tests.cron.test_cron_failure_deliver`
//! Upstream case source: `tests/cron/test_cron_failure_deliver.py` @ a6d60ed.
//!
//! Target resolution and delivery queues are later-package concerns. The
//! grammar cases share the deliver normalizer; those normalization and
//! thread-segment cases are pinned here.

use hermes_cron::job_args::normalize_deliver_param;
use serde_json::json;

#[test]
fn failure_target_resolves_the_explicit_value() {
    assert_eq!(
        normalize_deliver_param(Some(&json!("slack:D0ALERTS"))),
        Some("slack:D0ALERTS".to_owned())
    );
}

#[test]
fn comma_list_is_preserved_for_the_target_resolver() {
    // Comma splitting lives in the later target resolver; the normalizer
    // hands the raw combined value through unchanged.
    assert_eq!(
        normalize_deliver_param(Some(&json!("slack:D0ALERTS,telegram:-1001:17"))),
        Some("slack:D0ALERTS,telegram:-1001:17".to_owned())
    );
}

#[test]
fn legacy_list_value_is_flattened_like_deliver() {
    assert_eq!(
        normalize_deliver_param(Some(&json!(["slack:D0ALERTS"]))),
        Some("slack:D0ALERTS".to_owned())
    );
    assert_eq!(
        normalize_deliver_param(Some(&json!(["slack:D0ALERTS", "telegram:-1001"]))),
        Some("slack:D0ALERTS,telegram:-1001".to_owned())
    );
}

#[test]
fn empty_and_null_values_resolve_to_nothing() {
    assert_eq!(normalize_deliver_param(Some(&json!(""))), None);
    assert_eq!(normalize_deliver_param(Some(&json!([]))), None);
    assert_eq!(normalize_deliver_param(None), None);
}
