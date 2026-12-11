//! PARITY: `plugins/platforms/whatsapp/gateway_env.py` @ a6d60ed (whole module).
//!
//! WhatsApp is flag-driven, not credential-driven. `ENV_OVERRIDES` has two
//! ordered steps: `_enabled_flag`, then `home_step` on `WHATSAPP_HOME_CHANNEL`.
//! Core reads `AUTHZ` and the credential names even when the plugin is absent.
//! The one-time explicit-disable WARNING stays in core's `config_env`.

const ENABLED: &str = "WHATSAPP_ENABLED";
const HOME_CHANNEL: &str = "WHATSAPP_HOME_CHANNEL";
const HOME_CHANNEL_NAME: &str = "WHATSAPP_HOME_CHANNEL_NAME";
const HOME_CHANNEL_THREAD_ID: &str = "WHATSAPP_HOME_CHANNEL_THREAD_ID";

pub const PLATFORM_NAME: &str = "whatsapp";

/// Upstream `ENV_ENABLE_CREDENTIALS`: name cited by the explicit-disable warning.
pub const ENV_ENABLE_CREDENTIALS: [&str; 1] = [ENABLED];

/// Upstream `AUTHZ` fields, read by core for the authorization ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub own_policy_env: [&'static str; 2],
    pub allowlist_suppresses_pairing: bool,
}

/// Upstream `AUTHZ`.
pub const AUTHZ: Authz = Authz {
    allowed_users_env: "WHATSAPP_ALLOWED_USERS",
    allow_all_env: "WHATSAPP_ALLOW_ALL_USERS",
    own_policy_env: ["WHATSAPP_DM_POLICY", "WHATSAPP_GROUP_POLICY"],
    allowlist_suppresses_pairing: true,
};

/// Upstream `HomeChannel` fields the `home_step` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeChannel {
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// The WhatsApp entry in `GatewayConfig.platforms`.
#[derive(Debug, Default)]
pub struct WhatsAppPlatformConfig {
    pub enabled: bool,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml disabled the adapter.
    pub explicitly_disabled: bool,
    pub home_channel: Option<HomeChannel>,
}

/// The part of `GatewayConfig.platforms` this bridge touches.
#[derive(Debug, Default)]
pub struct GatewayPlatforms {
    /// `None` when whatsapp is absent from the platform map.
    pub whatsapp: Option<WhatsAppPlatformConfig>,
}

/// Env read seam: process env in production, a recorded map in tests.
pub trait Env {
    fn get(&self, name: &str) -> Option<String>;
}

/// Real process env, matching upstream `_getenv_str`'s empty default.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessEnv;

impl Env for ProcessEnv {
    fn get(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

fn getenv(env: &dyn Env, name: &str) -> String {
    env.get(name).unwrap_or_default()
}

/// PARITY: `utils.py` `is_truthy_value` — `strip().lower()` in
/// `{"1", "true", "yes", "on"}`.
fn is_truthy_value(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Apply the `ENV_OVERRIDES` steps in order: `_enabled_flag`, then `home_step`.
pub fn apply_env_overrides(config: &mut GatewayPlatforms, env: &dyn Env) {
    // `_enabled_flag`: the explicit-false spelling is lowercased but NOT stripped.
    let raw = getenv(env, ENABLED);
    let explicit_false = matches!(raw.to_ascii_lowercase().as_str(), "false" | "0" | "no");
    if let Some(platform) = config.whatsapp.as_mut().filter(|_| explicit_false) {
        platform.enabled = false;
    } else if is_truthy_value(&raw) {
        // `enable_from_env` -> config_env._enable_from_env: setdefault, then an
        // explicit config.yaml disable wins over the env flag (#73289).
        let platform = config
            .whatsapp
            .get_or_insert_with(WhatsAppPlatformConfig::default);
        if !platform.enabled && !platform.explicitly_disabled {
            platform.enabled = true;
        }
    }

    // `env_home_channel` runs even when the flag step did nothing, but needs
    // an existing platform entry: it never creates one.
    let chat_id = getenv(env, HOME_CHANNEL);
    if let Some(platform) = config.whatsapp.as_mut().filter(|_| !chat_id.is_empty()) {
        platform.home_channel = Some(HomeChannel {
            chat_id,
            name: env
                .get(HOME_CHANNEL_NAME)
                .unwrap_or_else(|| "Home".to_string()),
            thread_id: env
                .get(HOME_CHANNEL_THREAD_ID)
                .filter(|thread_id| !thread_id.is_empty()),
        });
    }
}
