//! Parity test for `plugins/platforms/discord/dashboard_card.py` @ a6d60ed.
//!
//! Upstream has no dedicated test for this data module. The metadata contract
//! is exercised through `_plugin_card_fields` in
//! `hermes_cli/web_server_messaging.py` (description, docs_url, env_vars), as
//! in `tests/hermes_cli/test_messaging_catalog_plugin_metadata.py`.

use hermes_platforms::discord_dashboard_card::DASHBOARD_CARD;

#[test]
fn dashboard_card_exposes_upstream_metadata() {
    assert_eq!(
        DASHBOARD_CARD.dashboard_description,
        "Connect Hermes to Discord DMs, channels, and threads."
    );
    assert_eq!(
        DASHBOARD_CARD.docs_url,
        "https://discord.com/developers/applications"
    );
    assert_eq!(
        DASHBOARD_CARD.dashboard_env_vars,
        &["DISCORD_BOT_TOKEN", "DISCORD_ALLOWED_USERS"]
    );
}
