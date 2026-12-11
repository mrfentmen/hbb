//! Discord env -> gateway config bridge @ `a6d60ed`.
//!
//! PARITY: `plugins/platforms/discord/gateway_env.py` (whole module) plus the
//! behavior of the three `gateway.platform_env` steps it declares. Host gateway
//! config types do not exist in this crate yet, so [`GatewayConfig`] and
//! [`PlatformConfig`] mirror only the fields these steps touch; the step order,
//! env names and fail-open/fail-closed rules are the upstream ones.
//!
//! Order is load-bearing: the home channel step runs BEFORE reply mode, which
//! may create the platform entry the home step needs.

use std::collections::BTreeMap;

/// Upstream `Platform.DISCORD` value.
pub const PLATFORM_NAME: &str = "discord";

/// Upstream `ENV_ENABLE_CREDENTIALS`: names cited by the explicit-disable warning.
pub const ENV_ENABLE_CREDENTIALS: [&str; 1] = ["DISCORD_BOT_TOKEN"];

/// Upstream `ENV_OVERRIDES`, in application order.
pub const ENV_OVERRIDES: [OverrideStep; 3] = [
    OverrideStep::EnvCred,
    OverrideStep::HomeChannel,
    OverrideStep::ReplyMode,
];

/// One declared `EnvCred`/`home_step`/`reply_mode_step` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideStep {
    EnvCred,
    HomeChannel,
    ReplyMode,
}

/// Upstream `AUTHZ` declaration for `PlatformEntry` authz env fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub allow_bots_env: &'static str,
    pub allowlist_suppresses_pairing: bool,
}

pub const AUTHZ: Authz = Authz {
    allowed_users_env: "DISCORD_ALLOWED_USERS",
    allow_all_env: "DISCORD_ALLOW_ALL_USERS",
    allow_bots_env: "DISCORD_ALLOW_BOTS",
    allowlist_suppresses_pairing: true,
};

/// Default-aware env reader; upstream `gateway.config._getenv_str`.
pub trait Env {
    fn get(&self, name: &str, default: &str) -> String;
}

/// Real process environment. Values never appear in logs or Debug output.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemEnv;

impl Env for SystemEnv {
    fn get(&self, name: &str, default: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| default.to_string())
    }
}

/// Upstream `gateway.config.HomeChannel` fields the home step writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// Upstream `gateway.config.PlatformConfig` fields the three steps touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformConfig {
    pub enabled: bool,
    pub token: String,
    pub home_channel: Option<HomeChannel>,
    pub reply_to_mode: String,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml explicitly disabled the adapter.
    pub explicitly_disabled: bool,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: String::new(),
            home_channel: None,
            reply_to_mode: "first".to_string(),
            explicitly_disabled: false,
        }
    }
}

/// Upstream `gateway.config.GatewayConfig.platforms`, keyed by platform value.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GatewayConfig {
    pub platforms: BTreeMap<String, PlatformConfig>,
}

/// Run every declared override in order.
pub fn apply_env_overrides(config: &mut GatewayConfig, env: &dyn Env) {
    for step in ENV_OVERRIDES {
        match step {
            OverrideStep::EnvCred => apply_env_cred(config, env),
            OverrideStep::HomeChannel => apply_home_channel(config, env),
            OverrideStep::ReplyMode => apply_reply_mode(config, env),
        }
    }
}

/// `EnvCred(Platform.DISCORD, ("DISCORD_BOT_TOKEN",), token="DISCORD_BOT_TOKEN")`.
fn apply_env_cred(config: &mut GatewayConfig, env: &dyn Env) {
    let token = env.get("DISCORD_BOT_TOKEN", "");
    if token.is_empty() {
        return;
    }
    let platform = config
        .platforms
        .entry(PLATFORM_NAME.to_string())
        .or_default();
    if !platform.enabled && !platform.explicitly_disabled {
        platform.enabled = true;
    }
    // Stored even when config.yaml explicitly disabled the adapter (sending skills use it).
    platform.token = token;
}

/// `home_step(Platform.DISCORD, "DISCORD_HOME_CHANNEL")`.
fn apply_home_channel(config: &mut GatewayConfig, env: &dyn Env) {
    let chat_id = env.get("DISCORD_HOME_CHANNEL", "");
    if chat_id.is_empty() {
        return;
    }
    let Some(platform) = config.platforms.get_mut(PLATFORM_NAME) else {
        return;
    };
    let chat_id = match discord_channel_id_from_link(chat_id.trim()) {
        Some(id) => id.to_string(),
        None => chat_id,
    };
    let thread_id = env.get("DISCORD_HOME_CHANNEL_THREAD_ID", "");
    platform.home_channel = Some(HomeChannel {
        platform: PLATFORM_NAME.to_string(),
        chat_id,
        name: env.get("DISCORD_HOME_CHANNEL_NAME", "Home"),
        thread_id: (!thread_id.is_empty()).then_some(thread_id),
    });
}

/// `reply_mode_step(Platform.DISCORD, "DISCORD_REPLY_TO_MODE")`.
fn apply_reply_mode(config: &mut GatewayConfig, env: &dyn Env) {
    let mode = env.get("DISCORD_REPLY_TO_MODE", "").to_lowercase();
    if matches!(mode.as_str(), "off" | "first" | "all") {
        config
            .platforms
            .entry(PLATFORM_NAME.to_string())
            .or_default()
            .reply_to_mode = mode;
    }
}

/// Upstream `gateway.config.discord_channel_id_from_link`: full match of a
/// channel link (not a message link), after the caller trims the pasted value.
fn discord_channel_id_from_link(value: &str) -> Option<&str> {
    let rest = value.strip_prefix("https://")?;
    let rest = rest
        .strip_prefix("ptb.")
        .or_else(|| rest.strip_prefix("canary."))
        .unwrap_or(rest);
    let rest = rest
        .strip_prefix("discord.com/channels/")
        .or_else(|| rest.strip_prefix("discordapp.com/channels/"))?;
    let (guild, channel) = rest.split_once('/')?;
    let guild_ok =
        guild == "@me" || (!guild.is_empty() && guild.bytes().all(|b| b.is_ascii_digit()));
    if !guild_ok {
        return None;
    }
    let channel = channel.strip_suffix('/').unwrap_or(channel);
    if channel.is_empty() || !channel.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(channel)
}
