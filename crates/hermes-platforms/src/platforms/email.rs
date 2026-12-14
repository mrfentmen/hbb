//! Email platform package entry (P4).
//!
//! PARITY: `plugins/platforms/email/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `plugins/platforms/email/gateway_env.py` env -> config bridge.
pub mod gateway_env;

/// Upstream `register_platform(name="email", …)`.
pub const PLATFORM_NAME: &str = "email";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Email with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Email".to_string(),
        required_env: vec![
            "EMAIL_ADDRESS".to_string(),
            "EMAIL_PASSWORD".to_string(),
            "EMAIL_SMTP_HOST".to_string(),
        ],
        install_hint: "Email uses the Python stdlib (smtplib/imaplib) — no extra deps".to_string(),
    });
}

// PARITY: `plugins/platforms/email/gateway_env.py` @ a6d60ed (21 LOC).
// Email env → gateway config bridge (`PlatformEntry.env_overrides`). The
// EnvCred/home steps are the gateway.platform_env seam; this inline module
// ports the declaration surface (exact names, field mappings, authz) without
// reading the process environment, per the bluebubbles precedent.
pub mod gateway_env {
    /// Upstream `Platform.EMAIL` / plugin name.
    pub const PLATFORM_NAME: &str = "email";

    /// Upstream `ENV_ENABLE_CREDENTIALS`.
    pub const ENV_ENABLE_CREDENTIALS: [&str; 4] = [
        "EMAIL_ADDRESS",
        "EMAIL_PASSWORD",
        "EMAIL_IMAP_HOST",
        "EMAIL_SMTP_HOST",
    ];

    /// Upstream EnvCred env tuple (same four names; order kept).
    pub const CREDENTIAL_ENV: [&str; 4] = [
        "EMAIL_ADDRESS",
        "EMAIL_PASSWORD",
        "EMAIL_IMAP_HOST",
        "EMAIL_SMTP_HOST",
    ];

    /// Upstream EnvCred `fixed` mappings (config field ← env var).
    pub const FIXED_FIELDS: [(&str, &str); 3] = [
        ("address", "EMAIL_ADDRESS"),
        ("imap_host", "EMAIL_IMAP_HOST"),
        ("smtp_host", "EMAIL_SMTP_HOST"),
    ];

    /// Upstream `home_step(Platform.EMAIL, "EMAIL_HOME_ADDRESS")`.
    pub const HOME_CHANNEL_ENV: &str = "EMAIL_HOME_ADDRESS";

    /// Upstream `AUTHZ` field names on `PlatformEntry` plus the allowlist rule.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Authz {
        pub allowed_users_env: &'static str,
        pub allow_all_env: &'static str,
        pub allowlist_suppresses_pairing: bool,
    }

    /// Upstream `AUTHZ`, read by the gateway when the plugin is absent.
    pub const AUTHZ: Authz = Authz {
        allowed_users_env: "EMAIL_ALLOWED_USERS",
        allow_all_env: "EMAIL_ALLOW_ALL_USERS",
        allowlist_suppresses_pairing: true,
    };
}
