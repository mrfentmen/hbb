//! Discord Channels-page card metadata (P4).
//!
//! PARITY: `plugins/platforms/discord/dashboard_card.py` @ a6d60ed (whole module).
//! Upstream's `DASHBOARD_CARD` dict is spread into `register_platform(...)` by
//! `plugins/platforms/discord/adapter.py::register` and read by
//! `hermes_cli/web_server_messaging.py::_plugin_card_fields` as description,
//! docs URL and editable env vars.

/// Upstream `DASHBOARD_CARD`: the `dashboard_*` / `docs_url` kwargs Discord's
/// plugin entry contributes to its platform registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscordDashboardCard {
    pub dashboard_description: &'static str,
    pub docs_url: &'static str,
    pub dashboard_env_vars: &'static [&'static str],
}

/// Upstream module-level `DASHBOARD_CARD`.
pub const DASHBOARD_CARD: DiscordDashboardCard = DiscordDashboardCard {
    dashboard_description: "Connect Hermes to Discord DMs, channels, and threads.",
    docs_url: "https://discord.com/developers/applications",
    dashboard_env_vars: &["DISCORD_BOT_TOKEN", "DISCORD_ALLOWED_USERS"],
};
