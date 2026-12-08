//! Parity tests for `plugins/platforms/signal/__init__.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle (6-line re-export root; no upstream test for the
//! root itself). Entry values are independent literals from
//! `signal/register.py register()` and `tests/gateway/test_signal_plugin.py`.
//! Seam: `register` against a recording `PluginCtx`.

use hermes_platforms::platforms::signal::{self, PLATFORM_NAME};
use hermes_platforms::{PlatformRegistration, RecordingCtx};

/// Run the entry against a recording ctx; return the single registration.
fn registered() -> PlatformRegistration {
    let ctx = RecordingCtx::default();
    signal::register(&ctx);
    let regs = ctx.registrations.lock().unwrap();
    assert_eq!(regs.len(), 1);
    regs[0].clone()
}

/// The package entry registers Signal with the upstream name.
#[test]
fn signal_entry_registers_platform_name() {
    let reg = registered();
    assert_eq!(reg.name, "signal");
    assert_eq!(PLATFORM_NAME, "signal");
}

/// Label, required env, and install hint match the upstream entry.
#[test]
fn signal_entry_carries_upstream_registration_values() {
    let reg = registered();
    assert_eq!(reg.label, "Signal");
    assert_eq!(reg.required_env, ["SIGNAL_HTTP_URL", "SIGNAL_ACCOUNT"]);
    assert_eq!(reg.install_hint, "Signal: runtime requirements not met");
}
