//! Slack env -> gateway config bridge (`gateway_env.py`).
//!
//! PARITY: `plugins/platforms/slack/gateway_env.py` @ a6d60ed (whole module).
//! Upstream evidence: tests/gateway/test_config.py::TestHomeChannelEnvOverrides,
//! tests/gateway/test_platform_env_overrides.py,
//! tests/gateway/test_platform_bundled_authz_fallback.py.
//!
//! PORT SEAMS (intentional; the gateway config lane owns the rest):
//! - `Platform.SLACK` is the string [`PLATFORM_NAME`]; the Rust platform enum is
//!   a later row.
//! - `ENV_OVERRIDES` runs against a caller-owned platform map; env comes from
//!   [`EnvGetter`], [`process_env`] is the production reader.
//! - `HomeChannel` mirrors only the fields these steps touch, including the
//!   user_id/scope_id provenance kept for an unchanged chat_id.

use std::collections::BTreeMap;

/// Upstream `Platform.SLACK` value.
pub const PLATFORM_NAME: &str = "slack";

const BOT_TOKEN: &str = "SLACK_BOT_TOKEN";
const HOME_CHANNEL: &str = "SLACK_HOME_CHANNEL";
const HOME_NAME: &str = "SLACK_HOME_CHANNEL_NAME";
const HOME_THREAD_ID: &str = "SLACK_HOME_CHANNEL_THREAD_ID";

/// Upstream `ENV_ENABLE_CREDENTIALS`.
pub const ENV_ENABLE_CREDENTIALS: &[&str] = &[BOT_TOKEN];

/// Upstream `AUTHZ`, read by core even when the plugin is not loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authz<'a> {
    pub allowed_users_env: &'a str,
    pub allow_all_env: &'a str,
    pub allow_bots_env: &'a str,
    pub allowlist_suppresses_pairing: bool,
}

/// Upstream `AUTHZ`.
pub const AUTHZ: Authz<'static> = Authz {
    allowed_users_env: "SLACK_ALLOWED_USERS",
    allow_all_env: "SLACK_ALLOW_ALL_USERS",
    allow_bots_env: "SLACK_ALLOW_BOTS",
    allowlist_suppresses_pairing: true,
};

/// One declared `ENV_OVERRIDES` step. Order is load-bearing: the home step
/// creates a disabled entry when no credential enabled one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvStep {
    /// `EnvCred(Platform.SLACK, ("SLACK_BOT_TOKEN",), token="SLACK_BOT_TOKEN")`.
    Credentials {
        platform: &'static str,
        creds: &'static [&'static str],
        token: &'static str,
    },
    /// `_home`.
    Home {
        platform: &'static str,
        chat_id_env: &'static str,
    },
}

/// Upstream `ENV_OVERRIDES`, in application order.
pub const ENV_OVERRIDES: [EnvStep; 2] = [
    EnvStep::Credentials {
        platform: PLATFORM_NAME,
        creds: ENV_ENABLE_CREDENTIALS,
        token: BOT_TOKEN,
    },
    EnvStep::Home {
        platform: PLATFORM_NAME,
        chat_id_env: HOME_CHANNEL,
    },
];

/// Env reader seam; upstream `gateway.config._getenv_str` returns "" when unset.
pub type EnvGetter = dyn Fn(&str) -> Option<String>;

/// Production env reader. Values never appear in logs or `Debug` output.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Upstream `HomeChannel` fields these steps write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
    pub user_id: Option<String>,
    pub scope_id: Option<String>,
}

/// Observable subset of upstream `PlatformConfig`. No `Debug`: it holds a token.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PlatformConfig {
    pub enabled: bool,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml disabled the adapter.
    pub explicitly_disabled: bool,
    pub token: String,
    pub home_channel: Option<HomeChannel>,
}

/// Apply the declared steps in order: the credential gate, then `_home`.
pub fn apply_env_overrides(platforms: &mut BTreeMap<String, PlatformConfig>, env: &EnvGetter) {
    for step in ENV_OVERRIDES {
        match step {
            EnvStep::Credentials {
                platform,
                creds,
                token,
            } => {
                let gate = creds
                    .iter()
                    .all(|name| env(name).is_some_and(|value| !value.is_empty()));
                if !gate {
                    continue;
                }
                let config = platforms.entry(platform.to_owned()).or_default();
                // Upstream `enable_from_env`: explicit config.yaml disable wins.
                if !config.enabled && !config.explicitly_disabled {
                    config.enabled = true;
                }
                if let Some(value) = env(token).filter(|value| !value.is_empty()) {
                    config.token = value;
                }
            }
            EnvStep::Home {
                platform,
                chat_id_env,
            } => {
                let Some(chat_id) = env(chat_id_env).filter(|value| !value.is_empty()) else {
                    continue;
                };
                // `setdefault(Platform.SLACK, PlatformConfig(enabled=False))`.
                let config = platforms.entry(platform.to_owned()).or_default();
                let (user_id, scope_id) = match config.home_channel.as_ref() {
                    Some(home) if home.chat_id == chat_id => {
                        (home.user_id.clone(), home.scope_id.clone())
                    }
                    _ => (None, None),
                };
                config.home_channel = Some(HomeChannel {
                    platform: platform.to_owned(),
                    chat_id,
                    // Upstream reads NAME with no default; blank THREAD_ID becomes None.
                    name: env(HOME_NAME).unwrap_or_default(),
                    thread_id: env(HOME_THREAD_ID).filter(|value| !value.is_empty()),
                    user_id,
                    scope_id,
                });
            }
        }
    }
}
