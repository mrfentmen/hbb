//! Live staging E2E for the shared-metrics exporter, ported from
//! `scripts/e2e_shared_metrics_staging.py` @ a6d60ed (197 LOC).
//!
//! Upstream sends REAL packages through the REAL sender to the REAL staging
//! ingest, using a throwaway `HERMES_HOME` so operator telemetry state is
//! untouched. It resolves staging through the real config path, opens the
//! consent window before the period and confirms it after (what the runtime
//! reconciler does across two days of hook fires), queues two packages for
//! today's period (head + tail: 3 metrics and 140 metrics, the latter large
//! enough to exercise gzip), sends via `SharedMetricsSender.send_pending`,
//! then fails unless every row reads `sent` with the transmitted install_id
//! exactly equal to the local one (product decision 2026-08-27).
//!
//! DOCUMENTED DIVERGENCES:
//! - There is no CLI `main` here and no network send; the binary/CI wrapper
//!   owns the throwaway home, the store, and `send_pending`. This module
//!   computes the real staging inputs (config text, period stamps, payloads,
//!   outbox stamps) and the real verification verdicts, so the wrapper cannot
//!   drift from the script.
//! - UUIDs and wall-clock time are caller-supplied (`package_id`,
//!   `install_id`, `generated_at`, `now`). Upstream mints them inline with
//!   `uuid4` / `datetime.now(UTC)`; threading them through keeps this module
//!   pure and unit-testable without new dependencies.
//! - Python `f"{row[4]!r}"` renders with single quotes; [`py_repr`] below
//!   reproduces that quoting instead of Rust `Debug` (double quotes), so the
//!   transmitted-id mismatch string matches upstream byte for byte on the
//!   values this script can produce (UUID hex, no quotes/backslashes).
//! - `None` (SQL NULL) formats as `None` in failure strings, matching
//!   Python's `f"{row[N]}"` rendering of a `None` cell.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

/// Where upstream POSTs: the real staging ingest, config-only selected.
/// An env-var override is deliberately NOT honored (consent hazard).
pub const STAGING_ENDPOINT: &str = "https://telemetry.staging-nousresearch.com/v1/telemetry";

/// Upstream `payload["schema_version"]`.
pub const SCHEMA_VERSION: &str = "hermes.shared_metrics.v2";

/// Upstream S3 verification hint printed after PASS.
pub const S3_LIST_COMMAND: &str = "aws s3 ls --recursive s3://hermes-agent-telemetry-staging-767397871-us-west-2-an/raw/ | tail -20";

/// Upstream metric name stem `hermes.e2e.metric.{i}`.
pub const E2E_METRIC_PREFIX: &str = "hermes.e2e.metric.";

pub const E2E_RESOURCE_HERMES_VERSION: &str = "e2e-test";
pub const E2E_RESOURCE_OS_FAMILY: &str = "macos";
pub const E2E_RESOURCE_ARCHITECTURE: &str = "arm64";
pub const E2E_RESOURCE_INSTALL_METHOD: &str = "git";

/// Upstream `for index, metric_count in ((0, 3), (1, 140))`: the head and a
/// later tail, the real shape the outbox produces. The 140-metric tail is
/// large enough to exercise gzip.
pub const E2E_PACKAGE_SPECS: [(usize, usize); 2] = [(0, 3), (1, 140)];

/// The exact `config.yaml` text upstream writes into the throwaway profile.
/// Staging is selected by this file, never by an env override.
pub fn staging_config_yaml() -> String {
    format!(
        "telemetry:\n  shared_metrics:\n    enabled: true\n    send: true\n    endpoint: {STAGING_ENDPOINT}\n"
    )
}

/// Upstream gate `if not resolved.send or resolved.endpoint != STAGING`.
pub fn is_staging_resolved(send: bool, endpoint: &str) -> bool {
    send && endpoint == STAGING_ENDPOINT
}

/// Upstream `period_day = (datetime.now(UTC).date() - timedelta(days=1))`.
/// The generator only exports COMPLETED periods, so the E2E package is
/// yesterday's; today's period cannot be confirmed consented before it ends.
pub fn yesterday_period_day(now: DateTime<Utc>) -> String {
    (now - chrono::Duration::days(1)).format("%Y-%m-%d").to_string()
}

/// Upstream `f"{period_day}T00:00:00Z"`.
pub fn period_start(period_day: &str) -> String {
    format!("{period_day}T00:00:00Z")
}

/// Upstream `f"{period_day}T23:59:59Z"`.
pub fn period_end(period_day: &str) -> String {
    format!("{period_day}T23:59:59Z")
}

/// Upstream `datetime.now(UTC).isoformat().replace("+00:00", "Z")`.
/// `use_z = true` emits the same trailing `Z` for UTC timestamps.
pub fn format_generated_at(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

/// One upstream `payload` dict: `metric_count` counters
/// `hermes.e2e.metric.{i}` with value `i + 1` and dimensions
/// `{outcome: ok, surface: e2e}`, plus the fixed e2e resource block.
pub fn package_payload(
    package_id: &str,
    install_id: &str,
    generated_at: &str,
    period_day: &str,
    metric_count: usize,
) -> Value {
    let metrics: Vec<Value> = (0..metric_count)
        .map(|i| {
            json!({
                "name": format!("{E2E_METRIC_PREFIX}{i}"),
                "type": "counter",
                "dimensions": {"outcome": "ok", "surface": "e2e"},
                "value": (i as u64) + 1,
            })
        })
        .collect();
    json!({
        "schema_version": SCHEMA_VERSION,
        "package_id": package_id,
        "install_id": install_id,
        "generated_at": generated_at,
        "period_start": period_start(period_day),
        "period_end": period_end(period_day),
        "resource": {
            "hermes_version": E2E_RESOURCE_HERMES_VERSION,
            "os_family": E2E_RESOURCE_OS_FAMILY,
            "architecture": E2E_RESOURCE_ARCHITECTURE,
            "install_method": E2E_RESOURCE_INSTALL_METHOD,
        },
        "metrics": metrics,
    })
}

/// Upstream `f"{period_day}T0{index}:00:00Z"` for the `created_at` column.
/// Upstream only ever passes 0 and 1 (single digit), preserved verbatim.
pub fn created_stamp(period_day: &str, index: usize) -> String {
    format!("{period_day}T0{index}:00:00Z")
}

/// Upstream `f"{period_day}T0{index}:00:01Z"` for the `exported_at` column.
pub fn exported_stamp(period_day: &str, index: usize) -> String {
    format!("{period_day}T0{index}:00:01Z")
}

/// Python `repr` for the string-or-NULL cells this script formats with
/// `{...!r}` / `{...}`: `Some(s)` renders single-quoted, `None` renders
/// `None`. Install/package ids are UUID hex so no escape path is needed.
fn py_repr(cell: Option<&str>) -> String {
    match cell {
        None => "None".to_string(),
        Some(s) => format!("'{s}'"),
    }
}

fn py_cell(cell: Option<&str>) -> String {
    cell.unwrap_or("None").to_string()
}

/// One `SELECT package_id, send_state, sent_at, send_attempts,
/// sent_install_id, last_error FROM package_outbox ORDER BY created_at` row.
/// Only `package_id`, `send_state`, `sent_install_id`, and `last_error` feed
/// the verdict; the rest is diagnostic printout owned by the wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub package_id: String,
    pub send_state: Option<String>,
    pub sent_install_id: Option<String>,
    pub last_error: Option<String>,
}

impl OutboxRow {
    pub fn new(
        package_id: impl Into<String>,
        send_state: Option<impl Into<String>>,
        sent_install_id: Option<impl Into<String>>,
        last_error: Option<impl Into<String>>,
    ) -> Self {
        Self {
            package_id: package_id.into(),
            send_state: send_state.map(Into::into),
            sent_install_id: sent_install_id.map(Into::into),
            last_error: last_error.map(Into::into),
        }
    }
}

/// Upstream per-row verdict: `send_state` must read `sent`, and the
/// transmitted install_id must equal the local one byte for byte.
/// Returns one entry per failure, in row order; empty means PASS.
pub fn verification_failures(rows: &[OutboxRow], expected_install_id: &str) -> Vec<String> {
    let mut failures = Vec::new();
    for row in rows {
        let state = row.send_state.as_deref();
        if state != Some("sent") {
            failures.push(format!(
                "{} is {}: {}",
                row.package_id,
                py_cell(state),
                py_cell(row.last_error.as_deref()),
            ));
        }
        if row.sent_install_id.as_deref() != Some(expected_install_id) {
            failures.push(format!(
                "{} transmitted {}, expected the install_id",
                row.package_id,
                py_repr(row.sent_install_id.as_deref()),
            ));
        }
    }
    failures
}

/// Upstream `f"outcome: sent={...} rejected={...} deferred={...}"`.
pub fn format_outcome(sent: usize, rejected: usize, deferred: usize) -> String {
    format!("outcome: sent={sent} rejected={rejected} deferred={deferred}")
}
