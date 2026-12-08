//! Rust parity tests for `plugins.platforms.matrix.adapter_sync` @ a6d60ed.
//!
//! // PARITY: plugins/platforms/matrix/adapter_sync.py @ a6d60ed
//! // PARITY: tests/gateway/test_matrix.py::TestMatrixSyncLoop::test_sync_loop_retries_only_non_auth_errors @ a6d60ed

use hermes_platforms::{is_permanent_matrix_auth_error, MatrixErrorSignal};

fn signal(errcode: Option<&str>, http_status: Option<u16>) -> MatrixErrorSignal {
    MatrixErrorSignal {
        errcode: errcode.map(str::to_string),
        http_status,
    }
}

// TIER: parity — auth errcodes are permanent regardless of status (401 case).
#[test]
fn permanent_unknown_token_errcode() {
    assert!(is_permanent_matrix_auth_error(&signal(
        Some("m_unknown_token"),
        Some(401),
    )));
}

// TIER: parity — the other two permanent errcodes need no matching status.
#[test]
fn permanent_missing_token_and_forbidden_errcodes() {
    assert!(is_permanent_matrix_auth_error(&signal(
        Some("m_missing_token"),
        None,
    )));
    assert!(is_permanent_matrix_auth_error(&signal(
        Some("m_forbidden"),
        None,
    )));
}

// TIER: parity — errcode is normalized with trim + lowercase, like upstream.
#[test]
fn permanent_errcode_is_trimmed_and_case_insensitive() {
    assert!(is_permanent_matrix_auth_error(&signal(
        Some("  M_UNKNOWN_TOKEN  "),
        Some(502),
    )));
}

// TIER: parity — a non-auth errcode with 401 still stops the loop; status alone counts.
#[test]
fn permanent_status_401_with_non_auth_errcode() {
    assert!(is_permanent_matrix_auth_error(&signal(
        Some("M_UNKNOWN"),
        Some(401),
    )));
}

// TIER: parity — reverse proxy dropped the errcode; bare 401 is permanent.
#[test]
fn permanent_bare_401_status() {
    assert!(is_permanent_matrix_auth_error(&signal(None, Some(401))));
    assert!(is_permanent_matrix_auth_error(&signal(None, Some(403))));
}

// TIER: parity — Umbrel 502 HTML embeds "403" in an SVG coordinate; transient.
#[test]
fn transient_502_with_403_digits_in_body() {
    assert!(!is_permanent_matrix_auth_error(&signal(None, Some(502))));
}

// TIER: parity — timeout echoes a since token embedding "401"; no signal, transient.
#[test]
fn transient_timeout_with_401_digits_in_message() {
    assert!(!is_permanent_matrix_auth_error(&signal(None, None)));
}

// TIER: parity — rate limiting is a non-auth errcode on a non-auth status.
#[test]
fn transient_rate_limit() {
    assert!(!is_permanent_matrix_auth_error(&signal(
        Some("M_LIMIT_EXCEEDED"),
        Some(429),
    )));
}

// TIER: unit — near-miss errcodes and unrelated statuses are not permanent.
#[test]
fn near_misses_are_transient() {
    assert!(!is_permanent_matrix_auth_error(&signal(
        Some("m_unknown_token_extra"),
        None,
    )));
    assert!(!is_permanent_matrix_auth_error(&signal(None, Some(200))));
    assert!(!is_permanent_matrix_auth_error(&signal(None, Some(500))));
    assert!(!is_permanent_matrix_auth_error(&MatrixErrorSignal::default()));
}
