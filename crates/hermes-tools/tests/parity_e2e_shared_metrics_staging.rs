//! Parity oracles for `scripts/e2e_shared_metrics_staging.py` @ a6d60ed (197 LOC).
//!
//! Upstream has no unit test; its observable contract is the script itself:
//! throwaway-home staging config, yesterday-period packages (3 + 140 metrics),
//! outbox stamps, `send_pending` outcome line, per-row `sent` + stable
//! install_id verdict, and the S3 verification hint. These tests pin each
//! pure piece branch by branch.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_e2e_shared_metrics_staging
//! (deferred to CI — agent execution disabled).

use chrono::{TimeZone, Utc};
use hermes_tools::e2e_shared_metrics_staging::{
    created_stamp, exported_stamp, format_generated_at, format_outcome, is_staging_resolved,
    package_payload, period_end, period_start, staging_config_yaml, verification_failures,
    yesterday_period_day, OutboxRow, E2E_PACKAGE_SPECS, E2E_RESOURCE_ARCHITECTURE,
    E2E_RESOURCE_HERMES_VERSION, E2E_RESOURCE_INSTALL_METHOD, E2E_RESOURCE_OS_FAMILY,
    S3_LIST_COMMAND, SCHEMA_VERSION, STAGING_ENDPOINT,
};

fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32, micros: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, s)
        .single()
        .expect("valid test time")
        + chrono::Duration::microseconds(micros as i64)
}

#[test]
fn staging_endpoint_and_config_select_staging_by_file_only() {
    assert_eq!(
        STAGING_ENDPOINT,
        "https://telemetry.staging-nousresearch.com/v1/telemetry"
    );
    assert_eq!(
        staging_config_yaml(),
        "telemetry:\n  shared_metrics:\n    enabled: true\n    send: true\n    endpoint: https://telemetry.staging-nousresearch.com/v1/telemetry\n"
    );
}

#[test]
fn staging_gate_needs_send_and_exact_endpoint() {
    assert!(is_staging_resolved(true, STAGING_ENDPOINT));
    assert!(!is_staging_resolved(false, STAGING_ENDPOINT));
    assert!(!is_staging_resolved(
        true,
        "https://telemetry.nousresearch.com/v1/telemetry"
    ));
    assert!(!is_staging_resolved(true, ""));
    assert!(!is_staging_resolved(false, ""));
}

#[test]
fn period_is_yesterday_and_bounds_are_full_day() {
    assert_eq!(
        yesterday_period_day(utc(2026, 12, 2, 0, 30, 0, 0)),
        "2026-12-01"
    );
    assert_eq!(
        yesterday_period_day(utc(2026, 1, 1, 12, 0, 0, 0)),
        "2025-12-31"
    );
    assert_eq!(
        yesterday_period_day(utc(2024, 3, 1, 0, 0, 0, 0)),
        "2024-02-29"
    );
    assert_eq!(period_start("2026-12-01"), "2026-12-01T00:00:00Z");
    assert_eq!(period_end("2026-12-01"), "2026-12-01T23:59:59Z");
}

#[test]
fn generated_at_is_z_suffixed_iso() {
    assert_eq!(
        format_generated_at(utc(2026, 12, 1, 12, 34, 56, 123456)),
        "2026-12-01T12:34:56.123456Z"
    );
    let stamp = format_generated_at(utc(2026, 12, 2, 3, 4, 5, 0));
    assert!(stamp.ends_with('Z'));
    assert!(stamp.contains('T'));
}

#[test]
fn package_specs_are_head_plus_gzip_tail() {
    assert_eq!(E2E_PACKAGE_SPECS, [(0, 3), (1, 140)]);
}

#[test]
fn package_payload_carries_ids_period_resource_and_counters() {
    let payload = package_payload(
        "pkg-1",
        "install-1",
        "2026-12-01T00:00:01.000000Z",
        "2026-12-01",
        3,
    );
    assert_eq!(payload["schema_version"], SCHEMA_VERSION);
    assert_eq!(payload["package_id"], "pkg-1");
    assert_eq!(payload["install_id"], "install-1");
    assert_eq!(payload["generated_at"], "2026-12-01T00:00:01.000000Z");
    assert_eq!(payload["period_start"], "2026-12-01T00:00:00Z");
    assert_eq!(payload["period_end"], "2026-12-01T23:59:59Z");
    assert_eq!(payload["resource"]["hermes_version"], E2E_RESOURCE_HERMES_VERSION);
    assert_eq!(payload["resource"]["os_family"], E2E_RESOURCE_OS_FAMILY);
    assert_eq!(
        payload["resource"]["architecture"],
        E2E_RESOURCE_ARCHITECTURE
    );
    assert_eq!(
        payload["resource"]["install_method"],
        E2E_RESOURCE_INSTALL_METHOD
    );
    let metrics = payload["metrics"].as_array().expect("metrics array");
    assert_eq!(metrics.len(), 3);
    assert_eq!(metrics[0]["name"], "hermes.e2e.metric.0");
    assert_eq!(metrics[0]["type"], "counter");
    assert_eq!(metrics[0]["dimensions"]["outcome"], "ok");
    assert_eq!(metrics[0]["dimensions"]["surface"], "e2e");
    assert_eq!(metrics[0]["value"], 1);
    assert_eq!(metrics[2]["name"], "hermes.e2e.metric.2");
    assert_eq!(metrics[2]["value"], 3);
}

#[test]
fn tail_package_is_large_enough_to_exercise_gzip() {
    let head = package_payload("p0", "i", "2026-12-01T00:00:00.000000Z", "2026-12-01", 3);
    let tail = package_payload("p1", "i", "2026-12-01T00:00:01.000000Z", "2026-12-01", 140);
    assert_eq!(tail["metrics"].as_array().unwrap().len(), 140);
    assert_eq!(tail["metrics"][139]["name"], "hermes.e2e.metric.139");
    assert_eq!(tail["metrics"][139]["value"], 140);
    let head_len = serde_json::to_string(&head).unwrap().len();
    let tail_len = serde_json::to_string(&tail).unwrap().len();
    assert!(head_len < 4096, "head stays under the sender gzip threshold");
    assert!(tail_len > 4096, "tail exercises gzip");
}

#[test]
fn outbox_stamps_match_upstream_format() {
    assert_eq!(created_stamp("2026-12-01", 0), "2026-12-01T00:00:00Z");
    assert_eq!(created_stamp("2026-12-01", 1), "2026-12-01T01:00:00Z");
    assert_eq!(exported_stamp("2026-12-01", 0), "2026-12-01T00:00:01Z");
    assert_eq!(exported_stamp("2026-12-01", 1), "2026-12-01T01:00:01Z");
}

#[test]
fn verification_passes_when_every_package_sent_with_stable_id() {
    let rows = vec![
        OutboxRow::new(
            "pkg-a",
            Some("sent"),
            Some("install-1"),
            None::<String>,
        ),
        OutboxRow::new(
            "pkg-b",
            Some("sent"),
            Some("install-1"),
            None::<String>,
        ),
    ];
    assert!(verification_failures(&rows, "install-1").is_empty());
}

#[test]
fn verification_fails_on_unsent_state_with_last_error() {
    let rows = vec![OutboxRow::new(
        "pkg-a",
        Some("pending"),
        Some("install-1"),
        Some("connection reset"),
    )];
    assert_eq!(
        verification_failures(&rows, "install-1"),
        vec!["pkg-a is pending: connection reset".to_string()]
    );
}

#[test]
fn verification_fails_when_transmitted_id_differs() {
    let rows = vec![OutboxRow::new(
        "pkg-a",
        Some("sent"),
        Some("other-id"),
        None::<String>,
    )];
    assert_eq!(
        verification_failures(&rows, "install-1"),
        vec!["pkg-a transmitted 'other-id', expected the install_id".to_string()]
    );
}

#[test]
fn verification_reports_both_failures_in_row_order_with_none_cells() {
    let rows = vec![
        OutboxRow::new("pkg-a", None::<String>, None::<String>, None::<String>),
        OutboxRow::new(
            "pkg-b",
            Some("sent"),
            Some("install-1"),
            None::<String>,
        ),
    ];
    assert_eq!(
        verification_failures(&rows, "install-1"),
        vec![
            "pkg-a is None: None".to_string(),
            "pkg-a transmitted None, expected the install_id".to_string(),
        ]
    );
}

#[test]
fn outcome_line_and_s3_hint_match_script() {
    assert_eq!(format_outcome(2, 0, 0), "outcome: sent=2 rejected=0 deferred=0");
    assert_eq!(format_outcome(1, 1, 1), "outcome: sent=1 rejected=1 deferred=1");
    assert_eq!(
        S3_LIST_COMMAND,
        "aws s3 ls --recursive s3://hermes-agent-telemetry-staging-767397871-us-west-2-an/raw/ | tail -20"
    );
}
