//! Matrix env -> gateway config bridge (`gateway_env.py`).
//!
//! PARITY: `plugins/platforms/matrix/gateway_env.py` @ a6d60ed (whole module).
//! Upstream evidence: tests/gateway/test_matrix.py
//! (`TestMatrixConfigLoading`, `TestMatrixDeviceIdConfig`),
//! tests/gateway/test_platform_bundled_authz_fallback.py.
//!
//! PORT SEAMS (intentional; the gateway config lane owns the rest):
//! - `Platform.MATRIX` is the string [`PLATFORM_NAME`].
//! - `ENV_OVERRIDES` runs against a caller-owned platform map; env comes from
//!   [`EnvGetter`], [`process_env`] is the production reader.
//! - `_e2ee` writes `extra["encryption"]` as [`ExtraValue::Bool`] and the
//!   other `extra` writes as [`ExtraValue::Text`], mirroring upstream's
//!   mixed-type dict.
//! - Upstream logs `warn_missing` through `gateway.config`; here the warning
//!   text is returned to the caller, which owns logging.

use std::collections::BTreeMap;

/// Upstream `Platform.MATRIX` value.
pub const PLATFORM_NAME: &str = "matrix";

const ACCESS_TOKEN: &str = "MATRIX_ACCESS_TOKEN";
const PASSWORD: &str = "MATRIX_PASSWORD";
const HOMESERVER: &str = "MATRIX_HOMESERVER";
const USER_ID: &str = "MATRIX_USER_ID";
const E2EE_MODE: &str = "MATRIX_E2EE_MODE";
const ENCRYPTION: &str = "MATRIX_ENCRYPTION";
const DEVICE_ID: &str = "MATRIX_DEVICE_ID";
const HOME_ROOM: &str = "MATRIX_HOME_ROOM";
const HOME_ROOM_NAME: &str = "MATRIX_HOME_ROOM_NAME";
const HOME_ROOM_THREAD_ID: &str = "MATRIX_HOME_ROOM_THREAD_ID";

/// Upstream `ENV_ENABLE_CREDENTIALS`.
pub const ENV_ENABLE_CREDENTIALS: &[&str] = &[ACCESS_TOKEN, PASSWORD];

/// Upstream `EnvCred.warn_missing` message, returned when credentials are set
/// but `MATRIX_HOMESERVER` is blank.
pub const WARN_MISSING_HOMESERVER: &str =
    "MATRIX_ACCESS_TOKEN/MATRIX_PASSWORD set but MATRIX_HOMESERVER is missing";

/// Upstream `AUTHZ`, read by core even when the plugin is not loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authz<'a> {
    pub allowed_users_env: &'a str,
    pub allow_all_env: &'a str,
    pub allowlist_suppresses_pairing: bool,
}

/// Upstream `AUTHZ`.
pub const AUTHZ: Authz<'static> = Authz {
    allowed_users_env: "MATRIX_ALLOWED_USERS",
    allow_all_env: "MATRIX_ALLOW_ALL_USERS",
    allowlist_suppresses_pairing: true,
};

/// One declared `ENV_OVERRIDES` step. Order is load-bearing: the credential
/// step creates the platform entry that the home step then edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvStep {
    /// `EnvCred(Platform.MATRIX, (("MATRIX_ACCESS_TOKEN", "MATRIX_PASSWORD"),), …)`.
    /// `creds` is one any-of group: either credential activates the platform.
    Credentials {
        platform: &'static str,
        creds: &'static [&'static str],
        token: &'static str,
    },
    /// `home_step(Platform.MATRIX, "MATRIX_HOME_ROOM")`.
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
        token: ACCESS_TOKEN,
    },
    EnvStep::Home {
        platform: PLATFORM_NAME,
        chat_id_env: HOME_ROOM,
    },
];

/// Env reader seam; upstream `gateway.config._getenv_str` returns "" when unset.
pub type EnvGetter = dyn Fn(&str) -> Option<String>;

/// Production env reader. Values never appear in logs or `Debug` output.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Value written to upstream's mixed-type `PlatformConfig.extra`.
#[derive(Clone, PartialEq, Eq)]
pub enum ExtraValue {
    Text(String),
    Bool(bool),
}

/// Upstream `HomeChannel` fields these steps write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// Observable subset of upstream `PlatformConfig`. No `Debug`: it holds a
/// token and a password in `extra`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PlatformConfig {
    pub enabled: bool,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml disabled the adapter.
    pub explicitly_disabled: bool,
    pub token: String,
    pub home_channel: Option<HomeChannel>,
    pub extra: BTreeMap<String, ExtraValue>,
}

/// Upstream `utils.is_truthy_value` string coercion.
fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Apply the declared steps in order: the credential gate (with `_e2ee`),
/// then the home step. Return warnings upstream would log under
/// `gateway.config`.
pub fn apply_env_overrides(
    platforms: &mut BTreeMap<String, PlatformConfig>,
    env: &EnvGetter,
) -> Vec<&'static str> {
    let mut warnings = Vec::new();

    for step in ENV_OVERRIDES {
        match step {
            EnvStep::Credentials {
                platform,
                creds,
                token,
            } => {
                if !creds
                    .iter()
                    .any(|name| env(name).is_some_and(|value| !value.is_empty()))
                {
                    continue;
                }
                if !env(HOMESERVER).is_some_and(|value| !value.is_empty()) {
                    warnings.push(WARN_MISSING_HOMESERVER);
                }
                let homeserver = env(HOMESERVER).unwrap_or_default();
                let config = platforms.entry(platform.to_owned()).or_default();
                // Upstream `enable_from_env`: explicit config.yaml disable wins.
                if !config.enabled && !config.explicitly_disabled {
                    config.enabled = true;
                }
                if let Some(value) = env(token).filter(|value| !value.is_empty()) {
                    config.token = value;
                }
                config
                    .extra
                    .insert("homeserver".into(), ExtraValue::Text(homeserver));
                for (key, name) in [("user_id", USER_ID), ("password", PASSWORD)] {
                    if let Some(value) = env(name).filter(|value| !value.is_empty()) {
                        config.extra.insert(key.into(), ExtraValue::Text(value));
                    }
                }
                let mode = env(E2EE_MODE).unwrap_or_default().trim().to_ascii_lowercase();
                let encryption = matches!(
                    mode.as_str(),
                    "required" | "require" | "optional" | "prefer" | "preferred"
                ) || env(ENCRYPTION).is_some_and(|value| truthy(&value));
                config
                    .extra
                    .insert("encryption".into(), ExtraValue::Bool(encryption));
                if !mode.is_empty() {
                    config
                        .extra
                        .insert("e2ee_mode".into(), ExtraValue::Text(mode));
                }
                if let Some(value) = env(DEVICE_ID).filter(|value| !value.is_empty()) {
                    config
                        .extra
                        .insert("device_id".into(), ExtraValue::Text(value));
                }
            }
            EnvStep::Home {
                platform,
                chat_id_env,
            } => {
                let Some(chat_id) = env(chat_id_env).filter(|value| !value.is_empty()) else {
                    continue;
                };
                // Upstream `env_home_channel` requires the platform to be in
                // config.platforms; this step never creates an entry.
                if let Some(config) = platforms.get_mut(platform) {
                    config.home_channel = Some(HomeChannel {
                        platform: platform.to_owned(),
                        chat_id,
                        name: env(HOME_ROOM_NAME).unwrap_or_else(|| "Home".into()),
                        thread_id: env(HOME_ROOM_THREAD_ID).filter(|value| !value.is_empty()),
                    });
                }
            }
        }
    }

    warnings
}
