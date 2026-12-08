//! Parity tests for three platform package rows @ a6d60ed.
//!
//! Oracles: `plugins/platforms/matrix/dashboard_card.py` (data literals) and
//! the `register()` bodies in the BlueBubbles / WhatsApp Cloud adapters. The
//! recording ctx pins the observable entry contract.

use hermes_platforms::platforms;
use hermes_platforms::{PlatformRegistration, RecordingCtx};

fn registered(
    entry: fn(&dyn hermes_platforms::PluginCtx),
    platform_name: &str,
) -> PlatformRegistration {
    let ctx = RecordingCtx::default();
    entry(&ctx);
    let regs = ctx.registrations.lock().unwrap();
    assert_eq!(regs.len(), 1, "{platform_name}");
    assert_eq!(regs[0].name, platform_name);
    regs[0].clone()
}

/// Oracle: `matrix/dashboard_card.py` — the four env vars and three required.
#[test]
fn matrix_dashboard_card_matches_upstream_literals() {
    let card = platforms::matrix::DASHBOARD_CARD;
    assert_eq!(
        card.description,
        "Use Hermes in Matrix rooms and direct messages."
    );
    assert_eq!(card.docs_url, "https://matrix.org/ecosystem/servers/");
    assert_eq!(
        card.env_vars,
        [
            "MATRIX_HOMESERVER",
            "MATRIX_ACCESS_TOKEN",
            "MATRIX_USER_ID",
            "MATRIX_ALLOWED_USERS",
        ]
        .as_slice()
    );
    assert_eq!(
        card.required_env,
        [
            "MATRIX_HOMESERVER",
            "MATRIX_ACCESS_TOKEN",
            "MATRIX_USER_ID",
        ]
        .as_slice()
    );
}

/// Oracle: `bluebubbles/adapter.py` `register()` — label, required env, hint.
#[test]
fn bluebubbles_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::bluebubbles::register,
        platforms::bluebubbles::PLATFORM_NAME,
    );
    assert_eq!(reg.label, "BlueBubbles (iMessage)");
    assert_eq!(
        reg.required_env,
        ["BLUEBUBBLES_SERVER_URL", "BLUEBUBBLES_PASSWORD"]
    );
    assert_eq!(
        reg.install_hint,
        "BlueBubbles: aiohttp/httpx missing or BLUEBUBBLES_SERVER_URL/BLUEBUBBLES_PASSWORD not configured"
    );
}

/// Oracle: `whatsapp_cloud/adapter.py` `register()` — label, required env, hint.
#[test]
fn whatsapp_cloud_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::whatsapp_cloud::register,
        platforms::whatsapp_cloud::PLATFORM_NAME,
    );
    assert_eq!(reg.label, "WhatsApp Business (Cloud)");
    assert_eq!(
        reg.required_env,
        [
            "WHATSAPP_CLOUD_PHONE_NUMBER_ID",
            "WHATSAPP_CLOUD_ACCESS_TOKEN"
        ]
    );
    assert_eq!(
        reg.install_hint,
        "aiohttp/httpx missing — reinstall hermes-agent"
    );
}
