//! Status reports: a gateway tells a URL chosen by its hosting deployment how it is doing.
//!
//! PARITY: `gateway/status_report/__init__.py` @ a6d60ed (whole module, 11 lines — a
//! docstring-only package root). The upstream test row is 0 LOC, so the gate below is derived
//! from the docstring contract and `tests/gateway/status_report/test_launch_only.py`.
//!
//! Off unless the launch environment carries [`STATUS_REPORT_URL_ENV`]. Siblings: `target` (the
//! URL and its credential), `payload` (the report body: contract v1, `status` cut to an
//! allow-list), `transport` (one POST over a fresh connection, the reply classified), `reporter`
//! (the schedule, the backoff, the one-sender lock and the goodbye before a self-suspend),
//! `public` (the status projection a report shares with an unverified `/api/status` caller).
//! The contract and its test vectors are in `tests/fixtures/status_report/v1`.
//!
//! The gateway loads `reporter` only when the stamp is set.

/// The launch-environment key that switches status reports on (`upstream __init__.py:3`).
pub const STATUS_REPORT_URL_ENV: &str = "GATEWAY_STATUS_REPORT_URL";

/// Whether status reporting is on for this gateway.
///
/// PARITY: the package contract in `__init__.py`: "Off unless the launch environment carries
/// `GATEWAY_STATUS_REPORT_URL`". `stamp` must come from the LAUNCH environment. A profile `.env`,
/// a secret source, or an `.env` writer cannot set the key (mirrors
/// `test_launch_only.py`: a control secret still applies, but the stamp is skipped).
pub fn enabled_from_launch_env(stamp: Option<&str>) -> bool {
    stamp.is_some_and(|value| !value.trim().is_empty())
}
