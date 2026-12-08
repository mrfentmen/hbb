//! PARITY: `plugins/platforms/signal/gateway_env.py` @ a6d60ed (whole module).
//!
//! `ENV_OVERRIDES` is two ordered steps: an `EnvCred` gated on both credentials,
//! then a `home_step` on `SIGNAL_HOME_CHANNEL`. Core reads `AUTHZ` and the
//! credential names even when the plugin is not loaded.

const HTTP_URL: &str = "SIGNAL_HTTP_URL";
const ACCOUNT: &str = "SIGNAL_ACCOUNT";
const IGNORE_STORIES: &str = "SIGNAL_IGNORE_STORIES";
const HOME_CHANNEL: &str = "SIGNAL_HOME_CHANNEL";
const HOME_NAME: &str = "SIGNAL_HOME_CHANNEL_NAME";
const HOME_THREAD_ID: &str = "SIGNAL_HOME_CHANNEL_THREAD_ID";

pub const PLATFORM_NAME: &str = "signal";

/// Upstream `ENV_ENABLE_CREDENTIALS`: names cited by the explicit-disable warning.
pub const ENV_ENABLE_CREDENTIALS: [&str; 1] = [HTTP_URL];

/// Upstream `EnvCred.creds`: both must be present before any extra is written.
pub const CREDENTIAL_ENVS: [&str; 2] = [HTTP_URL, ACCOUNT];

/// Upstream `AUTHZ` fields, read by core for the authorization ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub allowlist_suppresses_pairing: bool,
}

/// Upstream `AUTHZ`.
pub const AUTHZ: Authz = Authz {
    allowed_users_env: "SIGNAL_ALLOWED_USERS",
    allow_all_env: "SIGNAL_ALLOW_ALL_USERS",
    allowlist_suppresses_pairing: true,
};

/// Upstream `HomeChannel` fields the `home_step` writes.
pub struct HomeChannel {
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// The Signal entry in `GatewayConfig.platforms`. No `Debug`: it holds creds.
#[derive(Default)]
pub struct SignalPlatformConfig {
    pub enabled: bool,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml disabled the adapter.
    pub explicitly_disabled: bool,
    /// Upstream `extra["http_url"]`, empty until the credential gate passes.
    pub http_url: String,
    /// Upstream `extra["account"]`, empty until the credential gate passes.
    pub account: String,
    /// Upstream `extra["ignore_stories"]`; defaults to true when the env is unset.
    pub ignore_stories: bool,
    pub home_channel: Option<HomeChannel>,
}

/// The part of `GatewayConfig.platforms` this bridge touches.
#[derive(Default)]
pub struct GatewayPlatforms {
    /// `None` when signal is absent from the platform map.
    pub signal: Option<SignalPlatformConfig>,
}

/// Env read seam. The gateway host supplies real env values; this crate never
/// reads the process env itself (task 267 no-live-credentials invariant).
pub trait Env {
    fn get(&self, name: &str) -> Option<String>;
}

fn getenv(env: &dyn Env, name: &str) -> String {
    env.get(name).unwrap_or_default()
}

fn is_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Apply the `ENV_OVERRIDES` steps in order: `EnvCred` then `home_step`.
pub fn apply_env_overrides(config: &mut GatewayPlatforms, env: &dyn Env) {
    let http_url = getenv(env, CREDENTIAL_ENVS[0]);
    let account = getenv(env, CREDENTIAL_ENVS[1]);
    if !http_url.is_empty() && !account.is_empty() {
        let platform = config
            .signal
            .get_or_insert_with(SignalPlatformConfig::default);
        // Upstream `_enable_from_env`: explicit config.yaml disable beats env creds.
        if !platform.enabled && !platform.explicitly_disabled {
            platform.enabled = true;
        }
        platform.http_url = http_url;
        platform.account = account;
        let raw = env
            .get(IGNORE_STORIES)
            .unwrap_or_else(|| "true".to_string());
        platform.ignore_stories = is_truthy(&raw);
    }

    // Upstream `home_step` runs even when the credential gate failed.
    let chat_id = getenv(env, HOME_CHANNEL);
    if !chat_id.is_empty() {
        if let Some(platform) = config.signal.as_mut() {
            platform.home_channel = Some(HomeChannel {
                chat_id,
                name: env.get(HOME_NAME).unwrap_or_else(|| "Home".to_string()),
                thread_id: env
                    .get(HOME_THREAD_ID)
                    .filter(|thread_id| !thread_id.is_empty()),
            });
        }
    }
}
