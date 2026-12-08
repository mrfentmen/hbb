//! Mattermost platform package entry (P4).
//!
//! PARITY: `plugins/platforms/mattermost/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.
//!
//! PARITY: `plugins/platforms/mattermost/gateway_env.py` @ a6d60ed. Upstream
//! declares a credential-gated `EnvCred` step and a `home_step`; the gateway
//! applies them to `GatewayConfig`. This module ports the declarations and
//! the exact values those steps write.
//!
//! PORT SEAMS (see PLAN.md §7): the explicit-disable marker and managed-scope
//! secret lookup belong to the gateway config crate, so `enabled` is set on a
//! passing credential gate here; `Platform` is a name string because this
//! crate has no dependency on `hermes-constants`; `extra` is a `serde_json`
//! map because upstream's dict is heterogeneous. The two upstream steps are
//! applied as one ordered function; the credential gate must pass before any
//! value is written. A warning is captured on the config instead of logged.

use crate::{PlatformRegistration, PluginCtx};
use serde_json::{Map, Value};

/// Upstream `register_platform(name="mattermost", …)`.
pub const PLATFORM_NAME: &str = "mattermost";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Mattermost with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Mattermost".to_string(),
        required_env: vec!["MATTERMOST_URL".to_string(), "MATTERMOST_TOKEN".to_string()],
        install_hint: "pip install aiohttp".to_string(),
    });
}

/// Upstream `ENV_ENABLE_CREDENTIALS`.
pub const ENV_ENABLE_CREDENTIALS: [&str; 1] = ["MATTERMOST_TOKEN"];

/// Upstream `AUTHZ`: field names on `PlatformEntry` plus the allowlist rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub allow_bots_env: &'static str,
    pub allowlist_suppresses_pairing: bool,
}

/// Upstream `AUTHZ` declaration, read by the gateway when the plugin is absent.
pub const AUTHZ: Authz = Authz {
    allowed_users_env: "MATTERMOST_ALLOWED_USERS",
    allow_all_env: "MATTERMOST_ALLOW_ALL_USERS",
    allow_bots_env: "MATTERMOST_ALLOW_BOTS",
    allowlist_suppresses_pairing: true,
};

/// Upstream `HomeChannel` (platform, chat_id, name, thread_id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeChannel {
    pub platform: &'static str,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// Observable half of `PlatformConfig` that `ENV_OVERRIDES` writes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlatformConfig {
    pub enabled: bool,
    pub token: String,
    pub extra: Map<String, Value>,
    pub home_channel: Option<HomeChannel>,
    pub warning: Option<String>,
}

/// Apply the declared steps using the process environment, as the gateway does.
pub fn apply_env_overrides(config: &mut PlatformConfig) {
    apply_env_overrides_with(&|name| std::env::var(name).ok(), config);
}

/// Apply the declared steps with injected env values (`None` means unset).
/// `MATTERMOST_TOKEN` must be non-empty before any step runs.
pub fn apply_env_overrides_with<F>(env: &F, config: &mut PlatformConfig)
where
    F: Fn(&str) -> Option<String>,
{
    let token = raw(env, "MATTERMOST_TOKEN");
    if token.is_empty() {
        return;
    }

    let url = raw(env, "MATTERMOST_URL");
    if url.is_empty() {
        config.warning = Some("MATTERMOST_TOKEN set but MATTERMOST_URL is missing".to_string());
    }

    config.enabled = true;
    config.token = token;
    config.extra.insert("url".to_string(), Value::String(url));

    let chat_id = raw(env, "MATTERMOST_HOME_CHANNEL");
    if chat_id.is_empty() {
        return;
    }
    let thread_id = raw(env, "MATTERMOST_HOME_CHANNEL_THREAD_ID");
    config.home_channel = Some(HomeChannel {
        platform: PLATFORM_NAME,
        chat_id,
        name: with_default(env, "MATTERMOST_HOME_CHANNEL_NAME", "Home"),
        thread_id: if thread_id.is_empty() {
            None
        } else {
            Some(thread_id)
        },
    });
}

fn raw<F: Fn(&str) -> Option<String>>(env: &F, name: &str) -> String {
    env(name).unwrap_or_default()
}

fn with_default<F: Fn(&str) -> Option<String>>(env: &F, name: &str, default: &str) -> String {
    env(name).unwrap_or_else(|| default.to_string())
}
