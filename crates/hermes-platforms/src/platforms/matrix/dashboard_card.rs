//! PARITY: `plugins/platforms/matrix/dashboard_card.py` @ a6d60ed (whole
//! module). `DASHBOARD_CARD` is the set of `dashboard_*` / `docs_url` kwargs
//! the Matrix adapter spreads into `register()`. It is separate from the
//! adapter's `required_env`: the dashboard also asks for `MATRIX_USER_ID`.

/// The Channels-page card fields declared by the Matrix platform plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DashboardCard {
    pub dashboard_description: &'static str,
    pub docs_url: &'static str,
    pub dashboard_env_vars: &'static [&'static str],
    pub dashboard_required_env: &'static [&'static str],
}

/// Upstream `DASHBOARD_CARD`.
pub const DASHBOARD_CARD: DashboardCard = DashboardCard {
    dashboard_description: "Use Hermes in Matrix rooms and direct messages.",
    docs_url: "https://matrix.org/ecosystem/servers/",
    dashboard_env_vars: &[
        "MATRIX_HOMESERVER",
        "MATRIX_ACCESS_TOKEN",
        "MATRIX_USER_ID",
        "MATRIX_ALLOWED_USERS",
    ],
    dashboard_required_env: &[
        "MATRIX_HOMESERVER",
        "MATRIX_ACCESS_TOKEN",
        "MATRIX_USER_ID",
    ],
};
