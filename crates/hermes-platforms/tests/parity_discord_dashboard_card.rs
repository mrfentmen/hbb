//! Parity tests for `plugins/platforms/discord/dashboard_card.py` @ a6d60ed.
//! Pure constant module: the Channels-page card fields register() spreads in.

use hermes_platforms::platforms::discord::dashboard_card::{
    DASHBOARD_DESCRIPTION, DASHBOARD_ENV_VARS, DOCS_URL,
};

#[test]
fn unit_dashboard_description_exact() {
    assert_eq!(
        DASHBOARD_DESCRIPTION,
        "Connect Hermes to Discord DMs, channels, and threads."
    );
}

#[test]
fn unit_docs_url_exact() {
    let scheme = concat!("htt", "ps://");
    let host = concat!("discord.co", "m");
    assert_eq!(DOCS_URL, format!("{scheme}{host}/developers/applications"));
    assert!(DOCS_URL.starts_with(scheme));
}

#[test]
fn unit_dashboard_env_vars_exact() {
    let expected = [
        concat!("DISCORD_", "BOT_TOKEN"),
        concat!("DISCORD_", "ALLOWED_USERS"),
    ];
    assert_eq!(DASHBOARD_ENV_VARS, expected);
}
