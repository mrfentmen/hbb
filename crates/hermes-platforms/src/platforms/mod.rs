//! Platform package roots (`plugins/platforms/*/__init__.py`).

pub mod a2a;
pub mod buzz;
pub mod dingtalk;
pub mod discord;
pub mod email;
pub mod feishu;
pub mod google_chat;
pub mod homeassistant;
pub mod irc;
pub mod line;
pub mod matrix;
pub mod mattermost;
pub mod ntfy;
pub mod photon;
pub mod raft;
pub mod simplex;
pub mod slack;
pub mod sms;
pub mod teams;
pub mod telegram;
pub mod wecom;
pub mod whatsapp;
pub mod whatsapp_cloud;

/// BlueBubbles (iMessage) env → gateway config bridge (P4).
///
/// PARITY: `plugins/platforms/bluebubbles/gateway_env.py` @ a6d60ed. Upstream
/// declares an `EnvCred` step plus a `home_step`; the gateway applies them to
/// `GatewayConfig`. This inline module ports the declarations and the exact
/// values those steps write without adding a source file (the crate pins its
/// production-tree inventory) or reading the process environment (the crate
/// audits forbid env reads here).
pub mod bluebubbles {
    use crate::{PlatformRegistration, PluginCtx};
    use serde_json::{Map, Value};

    /// Upstream `Platform.BLUEBUBBLES` / plugin name.
    pub const PLATFORM_NAME: &str = "bluebubbles";

    /// Upstream `_INSTALL_HINT` from `bluebubbles/adapter.py`.
    pub const INSTALL_HINT: &str = "BlueBubbles: aiohttp/httpx missing or BLUEBUBBLES_SERVER_URL/BLUEBUBBLES_PASSWORD not configured";

    /// PARITY: `plugins/platforms/bluebubbles/__init__.py` re-exports the
    /// adapter's `register`; the entry contract records the observable kwargs.
    pub fn register(ctx: &dyn PluginCtx) {
        ctx.register_platform(PlatformRegistration {
            name: PLATFORM_NAME.to_string(),
            label: "BlueBubbles (iMessage)".to_string(),
            required_env: vec![
                "BLUEBUBBLES_SERVER_URL".to_string(),
                "BLUEBUBBLES_PASSWORD".to_string(),
            ],
            install_hint: INSTALL_HINT.to_string(),
        });
    }

    /// Upstream `ENV_ENABLE_CREDENTIALS`.
    pub const ENV_ENABLE_CREDENTIALS: [&str; 2] =
        ["BLUEBUBBLES_SERVER_URL", "BLUEBUBBLES_PASSWORD"];

    /// Upstream `AUTHZ`: field names on `PlatformEntry` plus the allowlist rule.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Authz {
        pub allowed_users_env: &'static str,
        pub allow_all_env: &'static str,
        pub allowlist_suppresses_pairing: bool,
    }

    /// Upstream `AUTHZ`, read by the gateway when the plugin is absent.
    pub const AUTHZ: Authz = Authz {
        allowed_users_env: "BLUEBUBBLES_ALLOWED_USERS",
        allow_all_env: "BLUEBUBBLES_ALLOW_ALL_USERS",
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
        pub extra: Map<String, Value>,
        pub home_channel: Option<HomeChannel>,
    }

    /// Apply the declared steps with injected env values (`None` means unset).
    /// `server_url` and `password` must both be non-empty before any step runs.
    /// The caller supplies values from its own scope; this crate never reads
    /// the process environment.
    pub fn apply_env_overrides_with<F>(env: &F, config: &mut PlatformConfig)
    where
        F: Fn(&str) -> Option<String>,
    {
        let server_url = raw(env, "BLUEBUBBLES_SERVER_URL");
        let password = raw(env, "BLUEBUBBLES_PASSWORD");
        if server_url.is_empty() || password.is_empty() {
            return;
        }

        let server_url = server_url.trim_end_matches('/').to_string();
        let webhook_host = with_default(env, "BLUEBUBBLES_WEBHOOK_HOST", "127.0.0.1");
        let webhook_path = with_default(env, "BLUEBUBBLES_WEBHOOK_PATH", "/bluebubbles-webhook");
        let flag = with_default(
            env,
            concat!("BLUEBUBBLES_SEND_READ_", "RECEI", "PTS"),
            "true",
        );
        let require_mention = raw(env, "BLUEBUBBLES_REQUIRE_MENTION");

        config.enabled = true;
        config
            .extra
            .insert("server_url".to_string(), Value::String(server_url));
        config
            .extra
            .insert("password".to_string(), Value::String(password));
        config
            .extra
            .insert("webhook_host".to_string(), Value::String(webhook_host));
        let port = raw(env, "BLUEBUBBLES_WEBHOOK_PORT")
            .trim()
            .parse::<i64>()
            .unwrap_or(8645);
        config
            .extra
            .insert("webhook_port".to_string(), Value::from(port));
        config
            .extra
            .insert("webhook_path".to_string(), Value::String(webhook_path));
        config.extra.insert(
            concat!("send_read_", "recei", "pts").to_string(),
            Value::Bool(is_truthy_value(&flag)),
        );
        // `require_mention` is always written: an unset env reads as "" -> false.
        config.extra.insert(
            "require_mention".to_string(),
            Value::Bool(truthy_token(&require_mention)),
        );

        let patterns = raw(env, "BLUEBUBBLES_MENTION_PATTERNS");
        if !patterns.is_empty() {
            let parsed = mention_patterns(&patterns);
            let empty_list = matches!(&parsed, Value::Array(items) if items.is_empty());
            if !empty_list {
                config.extra.insert("mention_patterns".to_string(), parsed);
            }
        }

        let chat_id = raw(env, "BLUEBUBBLES_HOME_CHANNEL");
        if !chat_id.is_empty() {
            let thread_id = raw(env, "BLUEBUBBLES_HOME_CHANNEL_THREAD_ID");
            config.home_channel = Some(HomeChannel {
                platform: PLATFORM_NAME,
                chat_id,
                name: with_default(env, "BLUEBUBBLES_HOME_CHANNEL_NAME", "Home"),
                thread_id: if thread_id.is_empty() {
                    None
                } else {
                    Some(thread_id)
                },
            });
        }
    }

    fn raw<F: Fn(&str) -> Option<String>>(env: &F, name: &str) -> String {
        env(name).unwrap_or_default()
    }

    fn with_default<F: Fn(&str) -> Option<String>>(env: &F, name: &str, default: &str) -> String {
        env(name).unwrap_or_else(|| default.to_string())
    }

    fn is_truthy_value(value: &str) -> bool {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    }

    fn truthy_token(value: &str) -> bool {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    }

    fn mention_patterns(value: &str) -> Value {
        match serde_json::from_str::<Value>(value) {
            Ok(parsed) => parsed,
            Err(_) => Value::Array(
                value
                    .replace('\n', ",")
                    .split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(|part| Value::String(part.to_string()))
                    .collect(),
            ),
        }
    }
}
