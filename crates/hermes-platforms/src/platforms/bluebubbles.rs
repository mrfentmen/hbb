//! BlueBubbles platform package entry (P4).
//!
//! PARITY: `plugins/platforms/bluebubbles/__init__.py` (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="bluebubbles", …)`.
pub const PLATFORM_NAME: &str = "bluebubbles";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers BlueBubbles with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "BlueBubbles (iMessage)".to_string(),
        required_env: vec![
            "BLUEBUBBLES_SERVER_URL".to_string(),
            "BLUEBUBBLES_PASSWORD".to_string(),
        ],
        install_hint: "BlueBubbles: aiohttp/httpx missing or BLUEBUBBLES_SERVER_URL/BLUEBUBBLES_PASSWORD not configured".to_string(),
    });
}
