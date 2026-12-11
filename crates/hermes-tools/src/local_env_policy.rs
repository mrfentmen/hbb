//! Secret-scrub policy for Hermes child processes: pure data + predicates for
//! which environment names are Hermes-managed credentials.
//!
//! PARITY: `terminal_backends.local_env_policy` @ a6d60ed (693 lines).
//! The env *builders* applying this policy live in the terminal backend, not here.
//!
//! The upstream module derives part of its sets by importing provider, config,
//! secret-source, platform and plugin registries at import time. Those crates are
//! not ported yet, so this module carries the pinned built-in declarations as
//! data and takes per-profile / per-plugin dynamic names as explicit inputs.
//! Nothing is stubbed: a caller that owns a registry passes its names in, and a
//! caller that does not own one cannot accidentally fail open. Functions that
//! read config, manifests or `os.environ` in Python take the already-parsed
//! value (or an explicit context) here; the parsing/scanning belongs to the
//! owner of that surface.
//!
//! DIVERGENCES from upstream (also documented in the module's public items):
//! - config trees are `serde_json::Value` instead of a YAML-loaded `dict`;
//! - secret-source bootstrap names are the pinned defaults, configurable names
//!   arrive through the `extra_registered` / `always_strip_extra` inputs;
//! - provider/plugin registry updates are caller-supplied, never discovered
//!   from a partially ported registry;
//! - `HERMES_SESSION_PLATFORM` is passed explicitly instead of read from a
//!   Python `ContextVar`, and `BUZZ_MANAGED_AGENT` is read from the process env
//!   by [`buzz_terminal_context_active`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::env;

use once_cell::sync::Lazy;
use serde_json::Value;

/// Caller prefix that forces a blocklisted var through (Tier-2 only).
pub const HERMES_PROVIDER_ENV_FORCE_PREFIX: &str = "_HERMES_FORCE_";
/// Ownership markers written by the YAML bridge.
pub const BRIDGED_ENV_MARKER_PREFIX: &str = "HERMES_BRIDGED_";
/// Marker carried by a supervised child that still holds a profile pin.
pub const GATEWAY_PROFILE_PIN_ENV: &str = "HERMES_GATEWAY_PROFILE_PIN";

/// AWS Bedrock bearer token: the only Hermes-managed AWS credential. The
/// general AWS chain stays inheritable (SECURITY.md §3.2; GHSA-rhgp-j443-p4rf).
pub const AWS_SDK_CREDENTIAL_ENV_VARS: &[&str] = &["AWS_BEARER_TOKEN_BEDROCK"];
/// URLs a hosting deployment stamps with credentials.
pub const DEPLOYMENT_STAMP_ENV: &[&str] = &["GATEWAY_STATUS_REPORT_URL", "GATEWAY_RELAY_SLEEP_URL"];
/// First-party platform credentials carved out of the *terminal* scrub only.
pub const TERMINAL_FIRST_PARTY_ENV_PREFIXES: &[&str] = &["BUZZ_"];
/// Active-venv markers that must not leak into children.
pub const ACTIVE_VENV_MARKER_VARS: &[&str] = &["VIRTUAL_ENV", "CONDA_PREFIX", "PYTHONHOME"];
/// Identity given to one supervised process, never to its children.
pub const SUPERVISED_PROCESS_IDENTITY_VARS: &[&str] = &[
    "HERMES_LAUNCHD_LABEL",
    "HERMES_GATEWAY_EXTERNAL_SUPERVISOR",
    "NOTIFY_SOCKET",
    "WATCHDOG_USEC",
    "WATCHDOG_PID",
];
/// Shape of a platform authorization gate (suffix part).
pub const PROFILE_GATE_ENV_MARKERS: &[&str] = &[
    "_ALLOWED_",
    "_ALLOW_ALL_",
    "_ALLOW_FROM",
    "_ALLOW_BOTS",
    "_ALLOW_PUBLIC_",
    "_IGNORED_CHANNELS",
    "_NO_THREAD_CHANNELS",
    "_FREE_RESPONSE_CHANNELS",
    "_BACKFILL_CHANNELS",
    "_GROUP_ALLOWED",
];

// Static provider blocklist (upstream `_STATIC_PROVIDER_ENV_BLOCKLIST`).
const STATIC_BLOCKED: &[&str] = &[
    "GATEWAY_STATUS_REPORT_URL", "GATEWAY_RELAY_SLEEP_URL", "OPENAI_BASE_URL", "OPENAI_API_KEY",
    "OPENAI_API_BASE", "OPENAI_ORG_ID", "OPENAI_ORGANIZATION", "OPENROUTER_API_KEY",
    "ANTHROPIC_BASE_URL", "ANTHROPIC_API_KEY", "ANTHROPIC_TOKEN", "LLM_MODEL", "GOOGLE_API_KEY",
    "GEMINI_API_KEY", "GEMINI_BASE_URL", "VERTEX_CREDENTIALS_PATH",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "DEEPSEEK_API_KEY", "MISTRAL_API_KEY", "GROQ_API_KEY", "TOGETHER_API_KEY", "PERPLEXITY_API_KEY",
    "COHERE_API_KEY", "FIREWORKS_API_KEY", "XAI_API_KEY", "HELICONE_API_KEY", "PARALLEL_API_KEY",
    "FIRECRAWL_API_KEY", "FIRECRAWL_API_URL", "TELEGRAM_HOME_CHANNEL", "TELEGRAM_HOME_CHANNEL_NAME",
    "DISCORD_HOME_CHANNEL", "DISCORD_HOME_CHANNEL_NAME", "DISCORD_REQUIRE_MENTION",
    "DISCORD_FREE_RESPONSE_CHANNELS", "DISCORD_AUTO_THREAD", "SLACK_HOME_CHANNEL",
    "SLACK_HOME_CHANNEL_NAME", "SLACK_ALLOWED_USERS", "WHATSAPP_ENABLED", "WHATSAPP_MODE",
    "WHATSAPP_ALLOWED_USERS", "SIGNAL_HTTP_URL", "SIGNAL_ACCOUNT", "SIGNAL_ALLOWED_USERS",
    "SIGNAL_GROUP_ALLOWED_USERS", "SIGNAL_HOME_CHANNEL", "SIGNAL_HOME_CHANNEL_NAME",
    "SIGNAL_IGNORE_STORIES", "EMAIL_ADDRESS", "EMAIL_PASSWORD", "EMAIL_IMAP_HOST",
    "EMAIL_SMTP_HOST",
    "EMAIL_HOME_ADDRESS", "EMAIL_HOME_ADDRESS_NAME", "HERMES_DASHBOARD_SESSION_TOKEN",
    "HERMES_TUI_SIDECAR_URL", "HERMES_TUI_GATEWAY_URL", "OSC7577_TOKEN", "GATEWAY_ALLOWED_USERS",
    "GH_TOKEN", "GITHUB_APP_ID", "GITHUB_APP_PRIVATE_KEY_PATH", "GITHUB_APP_INSTALLATION_ID",
    "MODAL_TOKEN_ID", "MODAL_TOKEN_SECRET", "DAYTONA_API_KEY", "GATEWAY_RELAY_ID",
    "GATEWAY_RELAY_SECRET", "GATEWAY_RELAY_DELIVERY_KEY", "VERCEL_OIDC_TOKEN", "VERCEL_TOKEN",
    "VERCEL_PROJECT_ID", "VERCEL_TEAM_ID", "NOUS_API_KEY", "QWEN_API_KEY",
    "HERMES_ANON_API_SECRET", "HERMES_DASHBOARD_BASIC_AUTH_PASSWORD",
    "HERMES_DASHBOARD_BASIC_AUTH_SECRET", "HERMES_DASHBOARD_DRAIN_SECRET",
    "HERMES_DASHBOARD_OIDC_CLIENT_SECRET", "HERMES_MEET_REALTIME_KEY", "BRV_API_KEY",
    "RETAINDB_API_KEY", "RETAINDB_BASE_URL",
];

// Built-in provider registry env names at the pin (`hermes_cli.auth` rows).
// CLAUDE_CODE_OAUTH_TOKEN is deliberately excluded: it belongs to the user's
// Claude Code install and stripping it used to wipe their Keychain (#55878).
const PROVIDER_REGISTRY_ENV: &[&str] = &[
    "OPENAI_API_KEY", "OPENAI_BASE_URL", "LM_API_KEY", "LM_BASE_URL", "GLM_API_KEY", "ZAI_API_KEY",
    "Z_AI_API_KEY", "GLM_BASE_URL", "KIMI_API_KEY", "KIMI_CODING_API_KEY", "KIMI_BASE_URL",
    "KIMI_CN_API_KEY", "STEPFUN_API_KEY", "STEPFUN_BASE_URL", "ARCEEAI_API_KEY", "ARCEE_BASE_URL",
    "GMI_API_KEY", "GMI_BASE_URL", "ACTUAL_API_KEY", "ACTUAL_BASE_URL", "MINIMAX_API_KEY",
    "MINIMAX_BASE_URL", "ANTHROPIC_API_KEY", "ANTHROPIC_TOKEN", "ANTHROPIC_BASE_URL",
    "DASHSCOPE_API_KEY", "DASHSCOPE_BASE_URL", "ALIBABA_CODING_PLAN_API_KEY",
    "ALIBABA_CODING_PLAN_BASE_URL", "MINIMAX_CN_API_KEY", "MINIMAX_CN_BASE_URL", "DEEPSEEK_API_KEY",
    "DEEPSEEK_BASE_URL", "XAI_API_KEY", "XAI_BASE_URL", "NVIDIA_API_KEY", "NVIDIA_BASE_URL",
    "AI_GATEWAY_API_KEY", "AI_GATEWAY_BASE_URL", "OPENCODE_ZEN_API_KEY", "OPENCODE_ZEN_BASE_URL",
    "OPENCODE_GO_API_KEY", "OPENCODE_GO_BASE_URL", "KILOCODE_API_KEY", "KILOCODE_BASE_URL",
    "HF_TOKEN", "HF_BASE_URL", "XIAOMI_API_KEY", "XIAOMI_BASE_URL", "TOKENHUB_API_KEY",
    "TOKENHUB_BASE_URL", "TOKENPLAN_API_KEY", "TOKENPLAN_BASE_URL", "OLLAMA_API_KEY",
    "OLLAMA_BASE_URL", "BEDROCK_BASE_URL", "AWS_BEARER_TOKEN_BEDROCK", "AZURE_FOUNDRY_API_KEY",
    "AZURE_FOUNDRY_BASE_URL",
];

// `OPTIONAL_ENV_VARS` rows of category "tool"/"messaging" plus setting rows
// with `password: true` (upstream `_build_provider_env_blocklist`).
const OPTIONAL_ENV_BLOCKED: &[&str] = &[
    "EXA_API_KEY", "PARALLEL_API_KEY", "FIRECRAWL_API_KEY", "FIRECRAWL_API_URL",
    "FIRECRAWL_GATEWAY_URL", "TOOL_GATEWAY_URL", "CONNECTOR_GATEWAY_URL", "TOOL_GATEWAY_DOMAIN",
    "TOOL_GATEWAY_SCHEME", "TOOL_GATEWAY_USER_TOKEN", "TAVILY_API_KEY", "PERPLEXITY_API_KEY",
    "KEENABLE_API_KEY", "SEARXNG_URL", "BRAVE_SEARCH_API_KEY", "BROWSERBASE_API_KEY",
    "BROWSERBASE_PROJECT_ID", "BROWSER_USE_API_KEY", "FIRECRAWL_BROWSER_TTL", "FAL_KEY",
    "KREA_API_KEY", "VOICE_TOOLS_OPENAI_KEY", "ELEVENLABS_API_KEY", "MISTRAL_API_KEY",
    "PORCUPINE_ACCESS_KEY", "GITHUB_TOKEN", "HONCHO_API_KEY", "HONCHO_BASE_URL",
    "HINDSIGHT_API_KEY", "HINDSIGHT_API_URL", "SUPERMEMORY_API_KEY", "MEM0_API_KEY",
    "OPENVIKING_API_KEY", "OPENVIKING_ENDPOINT", "TELEGRAM_BOT_TOKEN", "TELEGRAM_ALLOWED_USERS",
    "TELEGRAM_PROXY", "DISCORD_BOT_TOKEN", "DISCORD_ALLOWED_USERS", "DISCORD_REPLY_TO_MODE",
    "SLACK_BOT_TOKEN", "SLACK_APP_TOKEN", "SLACK_ALLOWED_USERS", "MATTERMOST_URL",
    "MATTERMOST_TOKEN", "MATTERMOST_ALLOWED_USERS", "MATTERMOST_REQUIRE_MENTION",
    "MATTERMOST_FREE_RESPONSE_CHANNELS", "MATRIX_HOMESERVER", "MATRIX_ACCESS_TOKEN",
    "MATRIX_USER_ID", "MATRIX_ALLOWED_USERS", "MATRIX_REQUIRE_MENTION",
    "MATRIX_FREE_RESPONSE_ROOMS",
    "MATRIX_AUTO_THREAD", "MATRIX_DM_AUTO_THREAD", "MATRIX_DEVICE_ID", "MATRIX_RECOVERY_KEY",
    "BLUEBUBBLES_SERVER_URL", "BLUEBUBBLES_PASSWORD", "BLUEBUBBLES_ALLOWED_USERS",
    "BLUEBUBBLES_ALLOW_ALL_USERS", "IRC_SERVER", "IRC_CHANNEL", "IRC_NICKNAME",
    "IRC_SERVER_PASSWORD",
    "IRC_NICKSERV_PASSWORD", "GATEWAY_ALLOW_ALL_USERS", "API_SERVER_ENABLED", "API_SERVER_KEY",
    "API_SERVER_PORT", "API_SERVER_HOST", "API_SERVER_MODEL_NAME", "GATEWAY_PROXY_URL",
    "GATEWAY_PROXY_KEY", "WEBHOOK_ENABLED", "WEBHOOK_PORT", "WEBHOOK_SECRET", "SUDO_PASSWORD",
];

// `LEFT_CORE` rows, secret_env + private_env (upstream `_left_core_env(secrets_only=False)`).
const LEFT_CORE_ENV: &[&str] = &[
    "HASS_TOKEN", "HASS_URL", "HERMES_LANGFUSE_SECRET_KEY", "HERMES_LANGFUSE_PUBLIC_KEY",
    "HERMES_LANGFUSE_BASE_URL", "CAMOFOX_API_KEY", "CAMOFOX_URL", "COPILOT_GITHUB_TOKEN",
    "COPILOT_API_BASE_URL", "COPILOT_ACP_BASE_URL", "YUANBAO_APP_SECRET", "YUANBAO_APP_ID",
    "YUANBAO_BOT_ID", "YUANBAO_WS_URL", "YUANBAO_API_DOMAIN", "YUANBAO_ROUTE_ENV",
    "YUANBAO_DM_POLICY", "YUANBAO_DM_ALLOW_FROM", "YUANBAO_GROUP_POLICY",
    "YUANBAO_GROUP_ALLOW_FROM", "YUANBAO_ALLOWED_USERS", "YUANBAO_ALLOW_ALL_USERS",
    "YUANBAO_HOME_CHANNEL", "YUANBAO_HOME_CHANNEL_NAME", "DINGTALK_CLIENT_SECRET",
    "DINGTALK_CLIENT_ID", "DINGTALK_ALLOWED_USERS", "DINGTALK_HOME_CHANNEL",
    "DINGTALK_HOME_CHANNEL_NAME", "DINGTALK_WEBHOOK_URL", "WECOM_SECRET", "WECOM_BOT_ID",
    "WECOM_WEBSOCKET_URL", "WECOM_ALLOWED_USERS", "WECOM_HOME_CHANNEL",
    "WECOM_CALLBACK_CORP_SECRET", "WECOM_CALLBACK_TOKEN", "WECOM_CALLBACK_ENCODING_AES_KEY",
    "WECOM_CALLBACK_CORP_ID", "WECOM_CALLBACK_AGENT_ID", "WEIXIN_TOKEN", "WEIXIN_ACCOUNT_ID",
    "WEIXIN_ALLOWED_USERS", "WEIXIN_ALLOW_ALL_USERS", "WEIXIN_BASE_URL", "WEIXIN_CDN_BASE_URL",
    "WEIXIN_DM_POLICY", "WEIXIN_GROUP_ALLOWED_USERS", "WEIXIN_GROUP_POLICY",
    "WEIXIN_HOME_CHANNEL", "WEIXIN_HOME_CHANNEL_NAME", "WEIXIN_SPLIT_MULTILINE_MESSAGES",
    "QQ_CLIENT_SECRET", "QQ_APP_ID", "QQ_ALLOWED_USERS", "QQ_GROUP_ALLOWED_USERS",
    "QQ_ALLOW_ALL_USERS", "QQBOT_HOME_CHANNEL", "QQBOT_HOME_CHANNEL_NAME",
    "QQBOT_HOME_CHANNEL_THREAD_ID", "QQ_MARKDOWN_SUPPORT", "QQ_SANDBOX", "QQ_PORTAL_HOST",
    "QQ_STT_BASE_URL", "QQ_STT_MODEL", "FEISHU_APP_SECRET", "FEISHU_ENCRYPT_KEY",
    "FEISHU_VERIFICATION_TOKEN", "FEISHU_APP_ID", "FEISHU_DOMAIN", "FEISHU_ALLOWED_USERS",
    "FEISHU_ALLOW_ALL_USERS", "FEISHU_HOME_CHANNEL", "FEISHU_HOME_CHANNEL_NAME",
];

const LEFT_CORE_SECRETS: &[&str] = &[
    "HASS_TOKEN", "HERMES_LANGFUSE_SECRET_KEY", "CAMOFOX_API_KEY", "YUANBAO_APP_SECRET",
    "DINGTALK_CLIENT_SECRET", "WECOM_SECRET", "WECOM_CALLBACK_CORP_SECRET", "WECOM_CALLBACK_TOKEN",
    "WECOM_CALLBACK_ENCODING_AES_KEY", "WEIXIN_TOKEN", "QQ_CLIENT_SECRET", "FEISHU_APP_SECRET",
    "FEISHU_ENCRYPT_KEY", "FEISHU_VERIFICATION_TOKEN",
];

// Adapter secrets: the policy's short list, password messaging rows, platform
// rows that left core, and the gateway env-override table's secret keys.
const ADAPTER_SECRET_ENV: &[&str] = &[
    "MSGRAPH_CLIENT_SECRET", "MSGRAPH_WEBHOOK_CLIENT_STATE", "QQ_STT_API_KEY", "QQ_CLIENT_SECRET",
    "FEISHU_ENCRYPT_KEY", "FEISHU_VERIFICATION_TOKEN", "YUANBAO_APP_KEY", "TELEGRAM_BOT_TOKEN",
    "DISCORD_BOT_TOKEN", "SLACK_BOT_TOKEN", "SLACK_APP_TOKEN", "MATTERMOST_TOKEN",
    "MATRIX_ACCESS_TOKEN", "MATRIX_RECOVERY_KEY", "BLUEBUBBLES_PASSWORD", "IRC_SERVER_PASSWORD",
    "IRC_NICKSERV_PASSWORD", "API_SERVER_KEY", "GATEWAY_PROXY_KEY", "WEBHOOK_SECRET",
    "YUANBAO_APP_SECRET", "DINGTALK_CLIENT_SECRET", "WECOM_SECRET", "WECOM_CALLBACK_CORP_SECRET",
    "WECOM_CALLBACK_TOKEN", "WECOM_CALLBACK_ENCODING_AES_KEY", "WEIXIN_TOKEN", "FEISHU_APP_SECRET",
    "TEAMS_INCOMING_WEBHOOK_URL", "WHATSAPP_CLOUD_ACCESS_TOKEN", "WHATSAPP_CLOUD_APP_SECRET",
    "WHATSAPP_CLOUD_VERIFY_TOKEN", "TELEGRAM_WEBHOOK_SECRET", "PHOTON_SIDECAR_TOKEN",
    "A2A_PUSH_SECRET", "TEAMS_GRAPH_ACCESS_TOKEN",
];

// `BWS_ACCESS_TOKEN` / `OP_SERVICE_ACCOUNT_TOKEN` are the pinned defaults; a
// configured `access_token_env` / `service_account_token_env` name is supplied
// by the caller through `always_strip_extra`.
const SECRET_SOURCE_BOOTSTRAP_ENV: &[&str] = &["BWS_ACCESS_TOKEN", "OP_SERVICE_ACCOUNT_TOKEN"];

// Tier-1 keys stripped from every spawned subprocess, even with
// `inherit_credentials` (`_ALWAYS_STRIP_KEYS`).
const ALWAYS_STRIP_STATIC: &[&str] = &[
    "GH_TOKEN", "GITHUB_TOKEN", "GITHUB_APP_ID", "GITHUB_APP_PRIVATE_KEY_PATH",
    "GITHUB_APP_INSTALLATION_ID", "TELEGRAM_BOT_TOKEN", "DISCORD_BOT_TOKEN", "SLACK_BOT_TOKEN",
    "SLACK_APP_TOKEN", "SLACK_SIGNING_SECRET", "GATEWAY_ALLOWED_USERS", "GATEWAY_ALLOW_ALL_USERS",
    "GATEWAY_RELAY_ID", "GATEWAY_RELAY_SECRET", "GATEWAY_RELAY_DELIVERY_KEY", "EMAIL_PASSWORD",
    "HERMES_DASHBOARD_SESSION_TOKEN", "HERMES_TUI_SIDECAR_URL", "HERMES_TUI_GATEWAY_URL",
    "OSC7577_TOKEN", "HERMES_DASHBOARD_BASIC_AUTH_PASSWORD", "HERMES_DASHBOARD_BASIC_AUTH_SECRET",
    "HERMES_DASHBOARD_OIDC_CLIENT_SECRET", "HERMES_DASHBOARD_DRAIN_SECRET", "MODAL_TOKEN_ID",
    "MODAL_TOKEN_SECRET", "DAYTONA_API_KEY",
];

fn name_set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

/// Static provider blocklist before registry-derived names.
pub static STATIC_PROVIDER_ENV_BLOCKLIST: Lazy<BTreeSet<String>> =
    Lazy::new(|| name_set(STATIC_BLOCKED));

/// Adapter secrets declared process-wide (`_ADAPTER_SECRET_ENV`).
pub static ADAPTER_SECRET_NAMES: Lazy<BTreeSet<String>> =
    Lazy::new(|| name_set(ADAPTER_SECRET_ENV));

/// Built-in provider blocklist (`_build_provider_env_blocklist`).
pub static PROVIDER_ENV_BLOCKLIST: Lazy<BTreeSet<String>> = Lazy::new(|| {
    let mut names = STATIC_PROVIDER_ENV_BLOCKLIST.clone();
    names.extend(name_set(LEFT_CORE_ENV));
    names.extend(name_set(OPTIONAL_ENV_BLOCKED));
    names.extend(name_set(PROVIDER_REGISTRY_ENV));
    names.extend(name_set(SECRET_SOURCE_BOOTSTRAP_ENV));
    names.remove("CLAUDE_CODE_OAUTH_TOKEN");
    names
});

/// Provider blocklist plus adapter secrets (`_HERMES_PROVIDER_ENV_BLOCKLIST`).
pub static HERMES_PROVIDER_ENV_BLOCKLIST: Lazy<BTreeSet<String>> = Lazy::new(|| {
    let mut names = PROVIDER_ENV_BLOCKLIST.clone();
    names.extend(ADAPTER_SECRET_NAMES.iter().cloned());
    names
});

/// Tier-1 keys, upper-folded (`_ALWAYS_STRIP_FOLDED`).
pub static ALWAYS_STRIP_FOLDED: Lazy<BTreeSet<String>> = Lazy::new(|| {
    let mut names = name_set(ALWAYS_STRIP_STATIC);
    names.extend(ADAPTER_SECRET_NAMES.iter().cloned());
    names.extend(name_set(LEFT_CORE_SECRETS));
    names.extend(name_set(SECRET_SOURCE_BOOTSTRAP_ENV));
    names.extend(name_set(DEPLOYMENT_STAMP_ENV));
    names
});

// Platform prefixes that own gates: built-in Platform values, bundled plugin
// directory names, left-core platform rows, and the cross-platform extras.
const GATE_ENV_PREFIXES: &[&str] = &[
    "LOCAL", "TELEGRAM", "DISCORD", "WHATSAPP", "WHATSAPP_CLOUD", "SLACK", "SIGNAL",
    "MATTERMOST", "MATRIX", "EMAIL", "SMS", "API_SERVER", "WEBHOOK", "MSGRAPH_WEBHOOK",
    "BLUEBUBBLES", "RELAY", "A2A", "BUZZ", "GOOGLE_CHAT", "IRC", "LINE", "NTFY", "PHOTON",
    "RAFT", "SIMPLEX", "TEAMS", "HOMEASSISTANT", "YUANBAO", "DINGTALK", "WECOM",
    "WECOM_CALLBACK", "WEIXIN", "QQBOT", "FEISHU", "GATEWAY", "QQ",
];
static GATE_ENV_PREFIX_SET: Lazy<BTreeSet<String>> = Lazy::new(|| name_set(GATE_ENV_PREFIXES));

/// True for a blocklisted provider/tool credential or adapter secret.
/// Names are matched exactly and case-folded, as the platform env resolves them.
/// `registered` carries per-profile adapter secrets and config-declared key
/// holders; callers with no registry pass an empty set (never a default that
/// could hide a dynamically declared credential).
pub fn is_provider_env_blocklisted(name: &str, registered: &HashSet<String>) -> bool {
    let upper = name.to_uppercase();
    HERMES_PROVIDER_ENV_BLOCKLIST.contains(name)
        || HERMES_PROVIDER_ENV_BLOCKLIST.contains(&upper)
        || registered.contains(&upper)
}

/// True for Hermes-internal secrets injected under dynamic names that a static
/// blocklist cannot enumerate (`AUXILIARY_<TASK>_API_KEY`, minted config keys,
/// relay auth, YAML bridge ownership markers).
pub fn is_hermes_internal_secret(key: &str) -> bool {
    let upper = key.to_uppercase();
    if upper.starts_with(BRIDGED_ENV_MARKER_PREFIX) {
        return true;
    }
    if upper.starts_with("AUXILIARY_")
        && (upper.ends_with("_API_KEY") || upper.ends_with("_BASE_URL"))
    {
        return true;
    }
    if upper == "HERMES_MODEL_API_KEY"
        || upper == "HERMES_DELEGATION_API_KEY"
        || ((upper.starts_with("HERMES_CUSTOM_") || upper.starts_with("HERMES_PROVIDER_"))
            && upper.ends_with("_API_KEY"))
    {
        return true;
    }
    upper.starts_with("GATEWAY_RELAY_")
        && (upper.ends_with("_SECRET") || upper.ends_with("_KEY") || upper.ends_with("_TOKEN"))
}

/// Mark *env* with the gateway profile pin while it still holds a supervisor
/// marker. Mirrors `carry_gateway_profile_pin` (mutates in place).
pub fn carry_gateway_profile_pin(env: &mut BTreeMap<String, String>) {
    let supervised = env
        .get("HERMES_SUPERVISED_CHILD")
        .is_some_and(|value| !value.is_empty());
    let external = env
        .get("HERMES_GATEWAY_EXTERNAL_SUPERVISOR")
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        });
    if supervised || external {
        env.insert(GATEWAY_PROFILE_PIN_ENV.to_string(), "1".to_string());
    }
}

/// Drop supervisor identity from a child env after carrying its profile pin.
pub fn strip_supervised_process_identity(env: &mut BTreeMap<String, String>) {
    carry_gateway_profile_pin(env);
    for name in SUPERVISED_PROCESS_IDENTITY_VARS {
        env.remove(*name);
    }
}

/// Pure name check (case-folded `BUZZ_*`), used for snapshot exclusion even
/// when the terminal carve-out is inactive.
pub fn matches_terminal_first_party_prefix(name: &str) -> bool {
    let upper = name.to_uppercase();
    TERMINAL_FIRST_PARTY_ENV_PREFIXES
        .iter()
        .any(|prefix| upper.starts_with(prefix))
}

/// True when this process operates as a Buzz agent: `BUZZ_MANAGED_AGENT` is set
/// in the process env (any non-empty value), or the live session platform is
/// `buzz`. `session_platform` is the gateway's `HERMES_SESSION_PLATFORM`.
pub fn buzz_terminal_context_active(session_platform: Option<&str>) -> bool {
    if env::var("BUZZ_MANAGED_AGENT")
        .map(|value| !value.is_empty())
        .unwrap_or(false)
    {
        return true;
    }
    session_platform.is_some_and(|platform| platform.trim().eq_ignore_ascii_case("buzz"))
}

/// True for a first-party platform credential the terminal scrub may pass in
/// the current context.
pub fn is_terminal_first_party_env(
    name: &str,
    buzz_managed: bool,
    session_platform: Option<&str>,
) -> bool {
    matches_terminal_first_party_prefix(name)
        && (buzz_managed
            || session_platform
                .is_some_and(|platform| platform.trim().eq_ignore_ascii_case("buzz")))
}

/// True for a platform authorization gate owned by a profile. `prefixes` is
/// the live registry's owner set; `None` uses the built-in/bundled set.
pub fn is_profile_gate_env(name: &str, prefixes: Option<&BTreeSet<String>>) -> bool {
    let upper = name.to_uppercase();
    if upper.starts_with("HERMES_") || upper.starts_with('_') {
        return false;
    }
    if !PROFILE_GATE_ENV_MARKERS
        .iter()
        .any(|marker| upper.contains(marker))
    {
        return false;
    }
    match prefixes {
        Some(owners) => owners.iter().any(|prefix| upper.starts_with(&format!("{prefix}_"))),
        None => GATE_ENV_PREFIX_SET
            .iter()
            .any(|prefix| upper.starts_with(&format!("{prefix}_"))),
    }
}

/// Drop every profile gate from *env* in place.
pub fn strip_profile_gate_env(env: &mut BTreeMap<String, String>) {
    let names: Vec<String> = env
        .keys()
        .filter(|name| is_profile_gate_env(name.as_str(), None))
        .cloned()
        .collect();
    for name in names {
        env.remove(&name);
    }
}

/// Remove trailing `_2`, `_3`, … rotation-pool siblings.
pub fn strip_numbered_sibling(name: &str) -> &str {
    let bytes = name.as_bytes();
    let mut cut = name.len();
    while cut > 0 && bytes[cut - 1].is_ascii_digit() {
        cut -= 1;
    }
    if cut < name.len() && cut > 0 && bytes[cut - 1] == b'_' {
        &name[..cut - 1]
    } else {
        name
    }
}

fn is_non_env_secret_ref(reference: &str) -> bool {
    let Some(colon) = reference.find(':') else {
        return false;
    };
    let mut chars = reference[..colon].chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
}

/// Env name behind a `${VAR}` / `${env:VAR}` body, or None for a non-env
/// SecretRef (`bitwarden:`, `vault:`, …) or an empty `env:` reference.
pub fn env_ref_var_name(reference: &str) -> Option<&str> {
    let value = reference.trim();
    if let Some(rest) = value.strip_prefix("env:") {
        let name = rest.trim();
        return if name.is_empty() { None } else { Some(name) };
    }
    if is_non_env_secret_ref(value) || value.is_empty() {
        return None;
    }
    Some(value)
}

fn for_each_env_ref(value: &str, mut visit: impl FnMut(&str)) {
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            break;
        };
        let inner = &after[..end];
        if let Some(name) = env_ref_var_name(inner) {
            visit(name);
        }
        rest = &after[end + 1..];
    }
}

/// Expand `${VAR}` / `${env:VAR}` in a string. Unresolved refs stay verbatim,
/// exactly like the config loader. Reads the process env; a multiplexed caller
/// binds its own profile scope before supplying the string.
pub fn expand_env_vars_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let raw = &rest[start..start + 2 + end + 1];
        let inner = &after[..end];
        match env_ref_var_name(inner).and_then(|name| env::var(name).ok()) {
            Some(replacement) => out.push_str(&replacement),
            None => out.push_str(raw),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// camelCase folded to snake_case, as the config provider readers accept
/// `keyEnv` / `apiKeyEnv` aliases for `key_env` / `api_key_env`.
pub fn snake_field(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut previous: Option<char> = None;
    for ch in key.chars() {
        if ch.is_ascii_uppercase()
            && previous.is_some_and(|prev| prev.is_ascii_lowercase() || prev.is_ascii_digit())
        {
            out.push('_');
        }
        out.push(ch);
        previous = Some(ch);
    }
    out
}

fn matches_field(field: &str, suffixes: &[&str]) -> bool {
    let folded = field.to_ascii_lowercase();
    suffixes.iter().any(|suffix| {
        folded.len() >= suffix.len()
            && folded.ends_with(suffix)
            && (folded.len() == suffix.len()
                || folded.as_bytes()[folded.len() - suffix.len() - 1] == b'_')
    })
}

fn is_key_env_field(field: &str) -> bool {
    matches_field(field, &["key_env", "token_env", "secret_env", "password_env"])
}

fn is_credential_field(field: &str) -> bool {
    matches_field(field, &["key", "token", "secret", "password"])
}

/// Every env name a credential-pointer field (`key_env`, `apiKeyEnv`,
/// `secret_env`, `access_token_env`, …) points at anywhere in *node*.
pub fn config_declared_key_envs(node: &Value, out: &mut BTreeSet<String>) {
    match node {
        Value::Array(items) => {
            for item in items {
                config_declared_key_envs(item, out);
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                if let Value::String(text) = value {
                    if is_key_env_field(&snake_field(key)) {
                        let name = text.trim();
                        if !name.is_empty() {
                            out.insert(name.to_string());
                        }
                    }
                }
            }
            for value in map.values() {
                config_declared_key_envs(value, out);
            }
        }
        _ => {}
    }
}

/// Every env name a credential field (`api_key`, `token`, `secret`,
/// `password`, …) references as `${VAR}` in the RAW config node. The caller
/// must supply unexpanded config; top-level `mcp_servers` is skipped because a
/// server's own `env:` refs are what it is meant to get.
pub fn config_credential_env_refs(node: &Value, out: &mut BTreeSet<String>) {
    let Value::Object(map) = node else {
        return;
    };
    for (key, value) in map {
        if key == "mcp_servers" {
            continue;
        }
        if let Value::String(text) = value {
            if is_credential_field(&snake_field(key)) {
                for_each_env_ref(text, |name| {
                    out.insert(name.to_string());
                });
            } else {
                config_credential_env_refs(value, out);
            }
        } else {
            config_credential_env_refs(value, out);
        }
    }
    // model.api is read as the main model's key; elsewhere `api` is a base URL.
    if let Some(Value::Object(model)) = map.get("model") {
        if let Some(Value::String(api)) = model.get("api") {
            for_each_env_ref(api, |name| {
                out.insert(name.to_string());
            });
        }
    }
}

/// Names a `key_env: "${KEY_SLOT}"` pointer resolves to. Recomputed on every
/// call: the referenced value can change without the config file changing.
pub fn expanded_key_env_pointers(templates: &BTreeSet<String>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for template in templates {
        if !template.contains("${") {
            continue;
        }
        let expanded = expand_env_vars_str(template);
        let name = expanded.trim();
        if !name.is_empty() && !name.contains("${") {
            names.insert(name.to_uppercase());
        }
    }
    names
}

/// Inputs owned by other surfaces in `hermes_consumed_credentials`: adapter
/// env keys, registered adapter secrets, credential-pool `env:` rows, config
/// declared names, and the active profile for alias hydration.
pub struct ConsumptionContext {
    pub adapter_keys: HashSet<String>,
    pub registered_adapter_secrets: HashSet<String>,
    pub pool_rows: HashSet<String>,
    pub declared: HashSet<String>,
    pub active_profile: String,
}

fn profile_alias_target(name: &str, profile: &str) -> Option<String> {
    if profile.is_empty() {
        return None;
    }
    let suffix = format!("_{}", profile.replace('-', "_").to_uppercase());
    let alias = name.strip_suffix(&suffix)?;
    if alias.is_empty() || !is_valid_env_name(alias) {
        return None;
    }
    ["_API_KEY", "_TOKEN", "_SECRET", "_KEY", "_PASSWORD"]
        .iter()
        .any(|end| alias.ends_with(end))
        .then(|| alias.to_string())
}

fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Subset of *names* the active profile consumes as a credential: names that
/// no skill, operator or server declared explicitly. Dynamic sources arrive
/// through `ctx`; no registry is discovered here.
pub fn hermes_consumed_credentials(names: &[String], ctx: &ConsumptionContext) -> BTreeSet<String> {
    let consumed = |name: &str| -> bool {
        let upper = name.to_uppercase();
        let sibling = strip_numbered_sibling(&upper);
        ctx.declared.contains(name)
            || ctx.pool_rows.contains(name)
            || is_hermes_internal_secret(name)
            || [upper.as_str(), sibling].iter().any(|candidate| {
                is_provider_env_blocklisted(candidate, &ctx.registered_adapter_secrets)
                    || ctx.adapter_keys.contains(*candidate)
            })
    };
    names
        .iter()
        .filter(|name| {
            consumed(name)
                || profile_alias_target(name, &ctx.active_profile)
                    .is_some_and(|alias| consumed(&alias))
        })
        .cloned()
        .collect()
}
