//! WhatsApp Business (Cloud) platform package entry (P4).
//!
//! PARITY: `plugins/platforms/whatsapp_cloud/__init__.py` @ a6d60ed
//! (`from .adapter import register` + `__all__ = ["register"]`). Values are
//! independent literals from `WhatsAppCloudAdapter`'s `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="whatsapp_cloud", …)`.
pub const PLATFORM_NAME: &str = "whatsapp_cloud";

/// Upstream `install_hint` from `whatsapp_cloud/adapter.py`.
pub const INSTALL_HINT: &str = "aiohttp/httpx missing — reinstall hermes-agent";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers WhatsApp Cloud with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "WhatsApp Business (Cloud)".to_string(),
        required_env: vec![
            "WHATSAPP_CLOUD_PHONE_NUMBER_ID".to_string(),
            "WHATSAPP_CLOUD_ACCESS_TOKEN".to_string(),
        ],
        install_hint: INSTALL_HINT.to_string(),
    });
}
