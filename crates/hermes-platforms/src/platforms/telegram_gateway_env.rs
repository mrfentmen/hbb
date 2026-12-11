//! Telegram env -> gateway config bridge (`PlatformEntry.env_overrides`).
//!
//! PARITY: `plugins/platforms/telegram/gateway_env.py` @ a6d60ed (whole module).
//! Upstream declares ordered steps (`ENV_OVERRIDES`), the credential names that
//! justify an explicit-disable warning, and the authorization env names read by
//! core even when the plugin entry is absent. The config structs here are the
//! Rust gateway config surface; no Python import or generated cache is read.
//! The one-time explicit-disable WARNING stays with the gateway logger; this
//! bridge pins only the enable/token decision.

use std::collections::BTreeMap;
use std::fmt;

pub const PLATFORM: &str = "telegram";
pub const BOT_TOKEN_ENV: &str = "TELEGRAM_BOT_TOKEN";
pub const REPLY_MODE_ENV: &str = "TELEGRAM_REPLY_TO_MODE";
pub const FALLBACK_IPS_ENV: &str = "TELEGRAM_FALLBACK_IPS";
pub const HOME_CHANNEL_ENV: &str = "TELEGRAM_HOME_CHANNEL";
pub const HOME_NAME_ENV: &str = "TELEGRAM_HOME_CHANNEL_NAME";
pub const HOME_THREAD_ID_ENV: &str = "TELEGRAM_HOME_CHANNEL_THREAD_ID";

/// Credential names cited when `platforms.telegram.enabled: false` beats env.
pub const ENV_ENABLE_CREDENTIALS: [&str; 1] = [BOT_TOKEN_ENV];

/// Upstream's ordered `ENV_OVERRIDES`; the home step needs an entry made earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvOverride {
    Credential,
    ReplyMode,
    FallbackIps,
    HomeChannel,
}

pub const ENV_OVERRIDES: [EnvOverride; 4] = [
    EnvOverride::Credential,
    EnvOverride::ReplyMode,
    EnvOverride::FallbackIps,
    EnvOverride::HomeChannel,
];

/// Upstream `AUTHZ`: env names the gateway gates on without the plugin entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub allow_bots_env: &'static str,
    pub group_allowed_chats_env: &'static str,
    pub allowlist_suppresses_pairing: bool,
}

pub const AUTHZ: Authz = Authz {
    allowed_users_env: "TELEGRAM_ALLOWED_USERS",
    allow_all_env: "TELEGRAM_ALLOW_ALL_USERS",
    allow_bots_env: "TELEGRAM_ALLOW_BOTS",
    group_allowed_chats_env: "TELEGRAM_GROUP_ALLOWED_CHATS",
    allowlist_suppresses_pairing: true,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct PlatformConfig {
    pub enabled: bool,
    pub token: Option<String>,
    pub reply_to_mode: String,
    pub home_channel: Option<HomeChannel>,
    pub fallback_ips: Vec<String>,
    /// Mirrors `extra["_enabled_explicit"]` from config.yaml.
    pub explicitly_disabled: bool,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: None,
            reply_to_mode: "first".to_owned(),
            home_channel: None,
            fallback_ips: Vec::new(),
            explicitly_disabled: false,
        }
    }
}

impl fmt::Debug for PlatformConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformConfig")
            .field("enabled", &self.enabled)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("reply_to_mode", &self.reply_to_mode)
            .field("home_channel", &self.home_channel)
            .field("fallback_ips", &self.fallback_ips)
            .field("explicitly_disabled", &self.explicitly_disabled)
            .finish()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GatewayConfig {
    pub platforms: BTreeMap<String, PlatformConfig>,
}

/// Apply the ordered steps against an env snapshot.
pub fn apply_env_overrides(config: &mut GatewayConfig, env: &BTreeMap<String, String>) {
    for step in ENV_OVERRIDES {
        match step {
            EnvOverride::Credential => credential(config, env),
            EnvOverride::ReplyMode => reply_mode(config, env),
            EnvOverride::FallbackIps => fallback_ips(config, env),
            EnvOverride::HomeChannel => home_channel(config, env),
        }
    }
}

/// Real-process entry point: snapshot `std::env` once, then apply the bridge.
pub fn apply_env_overrides_from_process(config: &mut GatewayConfig) {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    apply_env_overrides(config, &env);
}

fn credential(config: &mut GatewayConfig, env: &BTreeMap<String, String>) {
    let Some(token) = env.get(BOT_TOKEN_ENV).filter(|value| !value.is_empty()) else {
        return;
    };
    let entry = config.platforms.entry(PLATFORM.to_owned()).or_default();
    if !entry.enabled && !entry.explicitly_disabled {
        entry.enabled = true;
    }
    entry.token = Some(token.clone());
}

fn reply_mode(config: &mut GatewayConfig, env: &BTreeMap<String, String>) {
    let mode = env
        .get(REPLY_MODE_ENV)
        .map(|value| value.to_lowercase())
        .unwrap_or_default();
    if matches!(mode.as_str(), "off" | "first" | "all") {
        config
            .platforms
            .entry(PLATFORM.to_owned())
            .or_default()
            .reply_to_mode = mode;
    }
}

fn fallback_ips(config: &mut GatewayConfig, env: &BTreeMap<String, String>) {
    let Some(raw) = env.get(FALLBACK_IPS_ENV).filter(|value| !value.is_empty()) else {
        return;
    };
    let ips: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    config
        .platforms
        .entry(PLATFORM.to_owned())
        .or_default()
        .fallback_ips = ips;
}

fn home_channel(config: &mut GatewayConfig, env: &BTreeMap<String, String>) {
    let Some(chat_id) = env.get(HOME_CHANNEL_ENV).filter(|value| !value.is_empty()) else {
        return;
    };
    let Some(entry) = config.platforms.get_mut(PLATFORM) else {
        return;
    };
    entry.home_channel = Some(HomeChannel {
        platform: PLATFORM.to_owned(),
        chat_id: chat_id.clone(),
        name: env
            .get(HOME_NAME_ENV)
            .cloned()
            .unwrap_or_else(|| "Home".to_owned()),
        thread_id: env
            .get(HOME_THREAD_ID_ENV)
            .filter(|value| !value.is_empty())
            .cloned(),
    });
}
