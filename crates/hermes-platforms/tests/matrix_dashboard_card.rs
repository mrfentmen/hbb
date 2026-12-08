//! Oracle: `plugins/platforms/matrix/dashboard_card.py` @ a6d60ed —
//! `DASHBOARD_CARD`. The card's required env is a dashboard contract, distinct
//! from the two env vars the adapter's `register()` marks required.

use hermes_platforms::platforms::matrix::dashboard_card::DASHBOARD_CARD;

#[test]
fn matrix_dashboard_card_matches_upstream() {
    assert_eq!(
        DASHBOARD_CARD.dashboard_description,
        "Use Hermes in Matrix rooms and direct messages."
    );
    assert_eq!(DASHBOARD_CARD.docs_url, "https://matrix.org/ecosystem/servers/");
    assert_eq!(
        DASHBOARD_CARD.dashboard_env_vars,
        [
            "MATRIX_HOMESERVER",
            "MATRIX_ACCESS_TOKEN",
            "MATRIX_USER_ID",
            "MATRIX_ALLOWED_USERS",
        ]
        .as_slice()
    );
    assert_eq!(
        DASHBOARD_CARD.dashboard_required_env,
        [
            "MATRIX_HOMESERVER",
            "MATRIX_ACCESS_TOKEN",
            "MATRIX_USER_ID",
        ]
        .as_slice()
    );
}

#[test]
fn matrix_dashboard_required_env_is_declared_in_card() {
    for key in DASHBOARD_CARD.dashboard_required_env {
        assert!(DASHBOARD_CARD.dashboard_env_vars.contains(key), "{key}");
    }
}
