//! Parity test for `plugins/platforms/whatsapp_cloud/__init__.py` @ a6d60ed.
//!
//! Oracle: the 3-line package root (`from .adapter import register`,
//! `__all__ = ["register"]`); no dedicated upstream test exists for the entry.
//! Expected values are independent literals from that adapter's `register()`.
//! Seam: recording ctx.

use hermes_platforms::platforms::whatsapp_cloud;
use hermes_platforms::{PlatformRegistration, RecordingCtx};

/// Run the entry against a recording ctx; return the single registration.
fn registered() -> PlatformRegistration {
    let ctx = RecordingCtx::default();
    whatsapp_cloud::register(&ctx);
    let regs = ctx.registrations.lock().unwrap();
    assert_eq!(regs.len(), 1);
    assert_eq!(regs[0].name, whatsapp_cloud::PLATFORM_NAME);
    regs[0].clone()
}

#[test]
fn whatsapp_cloud_entry_registers_with_upstream_values() {
    let reg = registered();
    assert_eq!(reg.name, "whatsapp_cloud");
    assert_eq!(reg.label, "WhatsApp Business (Cloud)");
    assert_eq!(
        reg.required_env,
        ["WHATSAPP_CLOUD_PHONE_NUMBER_ID", "WHATSAPP_CLOUD_ACCESS_TOKEN"]
    );
    assert_eq!(reg.install_hint, "aiohttp/httpx missing — reinstall hermes-agent");
}
