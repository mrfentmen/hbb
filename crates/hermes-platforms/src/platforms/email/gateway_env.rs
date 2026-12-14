//! PARITY: `plugins/platforms/email/gateway_env.py` @ a6d60ed (whole module).
//!
//! Two ordered `ENV_OVERRIDES`: an `EnvCred` gated on all four credentials,
//! then a `home_step` on `EMAIL_HOME_ADDRESS`. Core reads `AUTHZ` and the
//! credential names even when the plugin is not loaded. Host gateway config
//! types do not exist here yet, so the structs mirror only the fields these
//! steps touch.

/// Upstream `Platform.EMAIL` value.
pub const PLATFORM_NAME: &str = "email";

const ADDRESS: &str = "EMAIL_ADDRESS";
const PASSWORD: &str = "EMAIL_PASSWORD";
const IMAP_HOST: &str = "EMAIL_IMAP_HOST";
const SMTP_HOST: &str = "EMAIL_SMTP_HOST";
const HOME_ADDRESS: &str = "EMAIL_HOME_ADDRESS";
const HOME_NAME: &str = "EMAIL_HOME_ADDRESS_NAME";
const HOME_THREAD_ID: &str = "EMAIL_HOME_ADDRESS_THREAD_ID";

/// Upstream `ENV_ENABLE_CREDENTIALS`: names cited by the explicit-disable warning.
pub const ENV_ENABLE_CREDENTIALS: [&str; 4] = [ADDRESS, PASSWORD, IMAP_HOST, SMTP_HOST];

/// Upstream `EnvCred.creds`: all four must be present before any extra is written.
pub const CREDENTIAL_ENVS: [&str; 4] = ENV_ENABLE_CREDENTIALS;

/// One declared `EnvCred`/`home_step` row. Order is load-bearing: the home step
/// only sets a channel on an entry that already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideStep {
    EnvCred,
    HomeChannel,
}

/// Upstream `ENV_OVERRIDES`, in application order.
pub const ENV_OVERRIDES: [OverrideStep; 2] = [OverrideStep::EnvCred, OverrideStep::HomeChannel];

/// Upstream `AUTHZ` fields, read by core for the authorization ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authz {
    pub allowed_users_env: &'static str,
    pub allow_all_env: &'static str,
    pub allowlist_suppresses_pairing: bool,
}

/// Upstream `AUTHZ`.
pub const AUTHZ: Authz = Authz {
    allowed_users_env: "EMAIL_ALLOWED_USERS",
    allow_all_env: "EMAIL_ALLOW_ALL_USERS",
    allowlist_suppresses_pairing: true,
};

/// Upstream `HomeChannel` fields the `home_step` writes.
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
}

/// The email entry in `GatewayConfig.platforms`. No `Debug`: it holds credentials.
#[derive(Default)]
pub struct EmailPlatformConfig {
    pub enabled: bool,
    /// Upstream `extra["_enabled_explicit"]`: config.yaml disabled the adapter.
    pub explicitly_disabled: bool,
    /// Upstream `extra["address"]` / `extra["imap_host"]` / `extra["smtp_host"]`.
    pub address: String,
    pub imap_host: String,
    pub smtp_host: String,
    pub home_channel: Option<HomeChannel>,
}

/// The part of `GatewayConfig.platforms` this bridge touches.
#[derive(Default)]
pub struct GatewayPlatforms {
    /// `None` when email is absent from the platform map.
    pub email: Option<EmailPlatformConfig>,
}

/// Env read seam: upstream `gateway.config._getenv_str`, process env in production.
pub trait Env {
    fn get(&self, name: &str, default: &str) -> String;
}

/// Real process environment. Values never appear in logs or `Debug` output.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessEnv;

impl Env for ProcessEnv {
    fn get(&self, name: &str, default: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| default.to_string())
    }
}

/// Apply the `ENV_OVERRIDES` steps in order: `EnvCred` then `home_step`.
pub fn apply_env_overrides(config: &mut GatewayPlatforms, env: &dyn Env) {
    for step in ENV_OVERRIDES {
        match step {
            OverrideStep::EnvCred => apply_env_cred(config, env),
            OverrideStep::HomeChannel => apply_home_channel(config, env),
        }
    }
}

fn apply_env_cred(config: &mut GatewayPlatforms, env: &dyn Env) {
    let address = env.get(ADDRESS, "");
    let password = env.get(PASSWORD, "");
    let imap_host = env.get(IMAP_HOST, "");
    let smtp_host = env.get(SMTP_HOST, "");
    if address.is_empty() || password.is_empty() || imap_host.is_empty() || smtp_host.is_empty() {
        return;
    }
    let platform = config.email.get_or_insert_with(EmailPlatformConfig::default);
    // Upstream `_enable_from_env`: explicit config.yaml disable beats env creds.
    if !platform.enabled && !platform.explicitly_disabled {
        platform.enabled = true;
    }
    // Upstream `fixed`: written once the gate passed, even when explicitly disabled.
    platform.address = address;
    platform.imap_host = imap_host;
    platform.smtp_host = smtp_host;
}

fn apply_home_channel(config: &mut GatewayPlatforms, env: &dyn Env) {
    let chat_id = env.get(HOME_ADDRESS, "");
    if chat_id.is_empty() {
        return;
    }
    let Some(platform) = config.email.as_mut() else {
        return;
    };
    let thread_id = env.get(HOME_THREAD_ID, "");
    platform.home_channel = Some(HomeChannel {
        platform: PLATFORM_NAME.to_string(),
        chat_id,
        name: env.get(HOME_NAME, "Home"),
        thread_id: (!thread_id.is_empty()).then_some(thread_id),
    });
}
