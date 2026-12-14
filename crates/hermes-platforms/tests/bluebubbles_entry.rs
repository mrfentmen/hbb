//! Parity test for `plugins/platforms/bluebubbles/__init__.py` (3 LOC).
//!
//! Oracle: source-as-oracle (re-export root, no dedicated upstream test).
//! Expected values are independent literals from the adapter's `register()`.
//! Seam: recording ctx.

use hermes_platforms::platforms::bluebubbles;
use hermes_platforms::{PlatformRegistration, RecordingCtx};

/// Oracle: the package entry registers one platform with upstream's values.
#[test]
fn bluebubbles_entry_registers_with_upstream_values() {
    let ctx = RecordingCtx::default();
    bluebubbles::register(&ctx);

    let regs = ctx.registrations.lock().unwrap();
    assert_eq!(regs.len(), 1);
    let reg: &PlatformRegistration = &regs[0];
    assert_eq!(reg.name, "bluebubbles");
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
