//! Rust parity test for `plugins/platforms/discord/dashboard_card.py` @
//! a6d60ed. No dedicated upstream test file at the pin; this pins the exact
//! card values `register()` spreads into the platform entry.

use hermes_platforms::platforms::discord::dashboard_card::{
    DASHBOARD_DESCRIPTION, DASHBOARD_ENV_VARS, DOCS_URL,
};

#[test]
fn discord_dashboard_card_matches_the_upstream_dict() {
    assert_eq!(
        DASHBOARD_DESCRIPTION,
        "Connect Hermes to Discord DMs, channels, and threads."
    );
    assert_eq!(DOCS_URL, "https://discord.com/developers/applications");
    assert_eq!(
        DASHBOARD_ENV_VARS,
        ["DISCORD_BOT_TOKEN", "DISCORD_ALLOWED_USERS"]
    );
}
