//! Signal platform package entry (P4).
//!
//! PARITY: `plugins/platforms/signal/__init__.py` @ a6d60ed (whole module):
//! absolute import `from plugins.platforms.signal.register import register`
//! plus `__all__ = ["register"]`. Values below are independent literals from
//! `plugins/platforms/signal/register.py` `register()`.
//! The adapter body (`SignalAdapter`, check/setup/standalone fns) is a
//! separate missing row; `register` here records the entry contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="signal", …)`.
pub const PLATFORM_NAME: &str = "signal";

// PARITY: `register(ctx)` entry point (upstream `register.py:52`).
/// Package entry point — registers Signal with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Signal".to_string(),
        required_env: vec![
            "SIGNAL_HTTP_URL".to_string(),
            "SIGNAL_ACCOUNT".to_string(),
        ],
        install_hint: "Signal: runtime requirements not met".to_string(),
    });
}
