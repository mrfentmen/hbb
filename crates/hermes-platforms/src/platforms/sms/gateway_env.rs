//! SMS (Twilio) env -> gateway config bridge.
//!
//! PARITY: `plugins/platforms/sms/gateway_env.py` @ a6d60ed (whole module):
//! `ENV_ENABLE_CREDENTIALS`, the `EnvCred` / `home_step` rows in
//! `ENV_OVERRIDES`, and `AUTHZ`. Step application mirrors
//! `gateway/platform_env.py::EnvCred.__call__` and `env_home_channel` @
//! a6d60ed. The upstream secret-scope read is pinned here to an injected
//! `env` lookup; `apply_process_env_overrides` supplies `std::env`.

use std::collections::HashMap;

use super::PLATFORM_NAME;

/// Env names cited by the core's one-time explicit-disable warning.
pub const ENV_ENABLE_CREDENTIALS: &[&str] = &["TWILIO_ACCOUNT_SID"];

/// Authorization env names core falls back to when the live entry lacks them.
#[derive(Debug, Clone, PartialEq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub allowlist_suppresses_pairing: bool,
}

// PARITY: `AUTHZ` @ a6d60ed.
pub const AUTHZ: Authz = Authz {
    allowed_users_env: "SMS_ALLOWED_USERS",
    allow_all_env: "SMS_ALLOW_ALL_USERS",
    allowlist_suppresses_pairing: true,
};

/// Upstream `gateway.config.HomeChannel` fields this row writes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// Upstream `gateway.config.PlatformConfig` fields this module touches.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlatformConfig {
    pub enabled: bool,
    pub api_key: Option<String>,
    pub home_channel: Option<HomeChannel>,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml disabled this platform.
    pub explicitly_disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GatewayConfig {
    pub platforms: HashMap<String, PlatformConfig>,
}

/// Env lookup: `Some` for a set variable (including an empty value), `None` when unset.
pub type EnvFn<'a> = &'a dyn Fn(&str) -> Option<String>;

fn getenv(env: EnvFn<'_>, name: &str) -> String {
    env(name).unwrap_or_default()
}

/// Apply the module's env rows in upstream order: credential gate, then home channel.
pub fn apply_env_overrides(config: &mut GatewayConfig, env: EnvFn<'_>) {
    // EnvCred(Platform.SMS, ("TWILIO_ACCOUNT_SID",), then=_api_key).
    if !getenv(env, "TWILIO_ACCOUNT_SID").is_empty() {
        let sms = config
            .platforms
            .entry(PLATFORM_NAME.to_string())
            .or_default();
        if !sms.enabled && !sms.explicitly_disabled {
            sms.enabled = true;
        }
        // `_api_key` writes even an empty token: None -> Some("") is upstream's observable state.
        sms.api_key = Some(getenv(env, "TWILIO_AUTH_TOKEN"));
    }
    // home_step(Platform.SMS, "SMS_HOME_CHANNEL"): no entry means no home.
    let chat_id = getenv(env, "SMS_HOME_CHANNEL");
    if !chat_id.is_empty() {
        let name = env("SMS_HOME_CHANNEL_NAME");
        let thread = env("SMS_HOME_CHANNEL_THREAD_ID");
        if let Some(sms) = config.platforms.get_mut(PLATFORM_NAME) {
            sms.home_channel = Some(HomeChannel {
                platform: PLATFORM_NAME.to_string(),
                chat_id,
                name: name.unwrap_or_else(|| "Home".to_string()),
                thread_id: thread.filter(|value| !value.is_empty()),
            });
        }
    }
}

/// Real runtime path: apply the rows from the process environment.
pub fn apply_process_env_overrides(config: &mut GatewayConfig) {
    apply_env_overrides(config, &|name| std::env::var(name).ok());
}
