//! WhatsApp Cloud API env -> gateway config bridge (`gateway_env.py`).
//!
//! PARITY: `plugins/platforms/whatsapp_cloud/gateway_env.py` @ a6d60ed.
//! Upstream evidence: tests/gateway/test_platform_env_overrides.py,
//! tests/gateway/test_env_override_explicit_disable.py,
//! tests/gateway/test_platform_bundled_authz_fallback.py.
//!
//! PORT SEAMS (intentional; the gateway config lane owns the rest):
//! - `Platform.WHATSAPP_CLOUD` is the string [`PLATFORM_NAME`]; the Rust
//!   platform enum is a later row.
//! - Upstream's two `ENV_OVERRIDES` steps are represented as [`ENV_OVERRIDES`]
//!   and run in order by [`apply_env_overrides`] against a caller-owned map.
//! - The YAML explicit-disable marker is carried by
//!   [`PlatformConfig::explicitly_disabled`] instead of `_enabled_explicit`
//!   in `extra`. The one-time WARNING and config loading stay in the gateway
//!   config lane; this module only preserves the disable decision.
//! - Env values come from [`EnvGetter`]. [`process_env`] is the production
//!   reader; tests inject the same shape upstream patches with monkeypatch.

use std::collections::BTreeMap;

/// Upstream `Platform.WHATSAPP_CLOUD` value.
pub const PLATFORM_NAME: &str = "whatsapp_cloud";

/// Upstream `ENV_ENABLE_CREDENTIALS` — also the `EnvCred.creds` gate.
/// Both names must be present for the env bridge to do anything.
pub const ENV_ENABLE_CREDENTIALS: &[&str] = &[
    "WHATSAPP_CLOUD_PHONE_NUMBER_ID",
    "WHATSAPP_CLOUD_ACCESS_TOKEN",
];

/// Upstream `AUTHZ`: authorization env names core falls back to when a live
/// registry entry omits them (user plugin override, safe mode, disabled plugin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authz<'a> {
    pub allowed_users_env: &'a str,
    pub allow_all_env: &'a str,
    pub allowlist_suppresses_pairing: bool,
}

/// Declaration from `gateway_env.AUTHZ`.
pub const AUTHZ: Authz<'static> = Authz {
    allowed_users_env: "WHATSAPP_CLOUD_ALLOWED_USERS",
    allow_all_env: "WHATSAPP_CLOUD_ALLOW_ALL_USERS",
    allowlist_suppresses_pairing: true,
};

/// How an optional env value is stored in `PlatformConfig.extra`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvValue {
    Text,
    /// `INT` upstream: `int(value)`, silently skipped when malformed.
    Int,
}

/// Upstream `EnvCred` step (credential gate, fixed keys, optional keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CredentialsStep {
    pub platform: &'static str,
    pub creds: &'static [&'static str],
    pub fixed: &'static [(&'static str, &'static str)],
    pub optional: &'static [(&'static str, &'static str, EnvValue)],
}

/// Upstream `home_step`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeStep {
    pub platform: &'static str,
    pub env_base: &'static str,
}

/// One declared env-override step, in upstream order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvStep {
    Credentials(CredentialsStep),
    Home(HomeStep),
}

/// Upstream `ENV_OVERRIDES` (the `EnvCred`, then the `home_step`).
/// Distinct from the Baileys bridge; both may run against different numbers.
pub const ENV_OVERRIDES: [EnvStep; 2] = [
    EnvStep::Credentials(CredentialsStep {
        platform: PLATFORM_NAME,
        creds: ENV_ENABLE_CREDENTIALS,
        fixed: &[
            ("phone_number_id", "WHATSAPP_CLOUD_PHONE_NUMBER_ID"),
            ("access_token", "WHATSAPP_CLOUD_ACCESS_TOKEN"),
        ],
        optional: &[
            ("app_id", "WHATSAPP_CLOUD_APP_ID", EnvValue::Text),
            ("app_secret", "WHATSAPP_CLOUD_APP_SECRET", EnvValue::Text),
            ("waba_id", "WHATSAPP_CLOUD_WABA_ID", EnvValue::Text),
            ("verify_token", "WHATSAPP_CLOUD_VERIFY_TOKEN", EnvValue::Text),
            ("webhook_host", "WHATSAPP_CLOUD_WEBHOOK_HOST", EnvValue::Text),
            ("webhook_port", "WHATSAPP_CLOUD_WEBHOOK_PORT", EnvValue::Int),
            ("webhook_path", "WHATSAPP_CLOUD_WEBHOOK_PATH", EnvValue::Text),
            ("api_version", "WHATSAPP_CLOUD_API_VERSION", EnvValue::Text),
        ],
    }),
    EnvStep::Home(HomeStep {
        platform: PLATFORM_NAME,
        env_base: "WHATSAPP_CLOUD_HOME_CHANNEL",
    }),
];

/// Env reader seam (`gateway.config._getenv_str` in upstream).
pub type EnvGetter = dyn Fn(&str) -> Option<String>;

/// Production env reader.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Typed values upstream stores in `PlatformConfig.extra` (`dict[str, Any]`).
#[derive(Clone, PartialEq, Eq)]
pub enum ExtraValue {
    Text(String),
    Int(i64),
}

/// Upstream `HomeChannel` fields this bridge writes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HomeChannel {
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// Observable subset of upstream `PlatformConfig` this bridge writes.
/// No `Debug`: `extra` carries an access token.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PlatformConfig {
    pub enabled: bool,
    pub explicitly_disabled: bool,
    pub token: String,
    pub extra: BTreeMap<String, ExtraValue>,
    pub home_channel: Option<HomeChannel>,
}

/// Python `int(raw)`: decimal with surrounding whitespace and underscores,
/// silently rejected when malformed.
fn parse_int(raw: &str) -> Option<i64> {
    raw.trim().replace('_', "").parse().ok()
}

/// Apply the declared steps in order. Missing credentials change nothing;
/// an explicit YAML disable keeps `enabled = false` but extra values and the
/// home channel are still wired, as upstream's `EnvCred.__call__` does.
pub fn apply_env_overrides(platforms: &mut BTreeMap<String, PlatformConfig>, env: &EnvGetter) {
    for step in ENV_OVERRIDES {
        match step {
            EnvStep::Credentials(creds) => {
                let gate = creds
                    .creds
                    .iter()
                    .all(|name| env(name).is_some_and(|value| !value.is_empty()));
                if !gate {
                    continue;
                }
                let config = platforms.entry(creds.platform.to_owned()).or_default();
                if !config.enabled && !config.explicitly_disabled {
                    config.enabled = true;
                }
                for (key, name) in creds.fixed {
                    let value = env(name).unwrap_or_default();
                    config
                        .extra
                        .insert((*key).to_owned(), ExtraValue::Text(value));
                }
                for (key, name, kind) in creds.optional {
                    let Some(value) = env(name).filter(|value| !value.is_empty()) else {
                        continue;
                    };
                    let parsed = match kind {
                        EnvValue::Text => ExtraValue::Text(value),
                        EnvValue::Int => match parse_int(&value) {
                            Some(port) => ExtraValue::Int(port),
                            None => continue,
                        },
                    };
                    config.extra.insert((*key).to_owned(), parsed);
                }
            }
            EnvStep::Home(home) => {
                if !platforms.contains_key(home.platform) {
                    continue;
                }
                let Some(chat_id) = env(home.env_base).filter(|value| !value.is_empty()) else {
                    continue;
                };
                let name =
                    env(&format!("{}_NAME", home.env_base)).unwrap_or_else(|| "Home".to_owned());
                let thread_id = env(&format!("{}_THREAD_ID", home.env_base))
                    .filter(|value| !value.is_empty());
                if let Some(config) = platforms.get_mut(home.platform) {
                    config.home_channel = Some(HomeChannel {
                        chat_id,
                        name,
                        thread_id,
                    });
                }
            }
        }
    }
}
