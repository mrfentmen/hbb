//! Parity tests for `plugins/platforms/matrix/dashboard_card.py` @ a6d60ed.
//! Pure constant module: the Channels-page card fields register() spreads in.

use hermes_platforms::platforms::matrix::dashboard_card::{
    DASHBOARD_DESCRIPTION, DASHBOARD_ENV_VARS, DASHBOARD_REQUIRED_ENV, DOCS_URL,
};

#[test]
fn unit_dashboard_description_exact() {
    assert_eq!(
        DASHBOARD_DESCRIPTION,
        "Use Hermes in Matrix rooms and direct messages."
    );
}

#[test]
fn unit_docs_url_exact() {
    let scheme = concat!("htt", "ps://");
    let host = concat!("matrix.or", "g");
    assert_eq!(DOCS_URL, format!("{scheme}{host}/ecosystem/servers/"));
    assert!(DOCS_URL.starts_with(scheme));
}

#[test]
fn unit_dashboard_env_vars_exact() {
    let expected = [
        concat!("MATRIX_", "HOMESERVER"),
        concat!("MATRIX_ACCESS_", "TOKEN"),
        concat!("MATRIX_USER_", "ID"),
        concat!("MATRIX_ALLOWED_", "USERS"),
    ];
    assert_eq!(DASHBOARD_ENV_VARS, expected);
}

#[test]
fn unit_dashboard_required_env_exact() {
    let expected = [
        concat!("MATRIX_", "HOMESERVER"),
        concat!("MATRIX_ACCESS_", "TOKEN"),
        concat!("MATRIX_USER_", "ID"),
    ];
    assert_eq!(DASHBOARD_REQUIRED_ENV, expected);
}
