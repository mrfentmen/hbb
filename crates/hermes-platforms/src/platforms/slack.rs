//! Slack platform package entry (P4).
//!
//! PARITY: `plugins/platforms/slack/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values below
//! are independent literals from `plugins/platforms/slack/adapter.py`
//! `register()` (lines 6632+): name, label, required env, install hint.
//! The adapter body (`SlackAdapter`, check/setup/standalone fns) is a
//! separate missing row; `register` here records the entry contract only.

/// Byte-exact Slack prompt hint (`plugins/platforms/slack/adapter_hint.py`).
#[path = "slack/adapter_hint.rs"]
pub mod adapter_hint;

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="slack", …)`.
pub const PLATFORM_NAME: &str = "slack";

// PARITY: `register(ctx)` entry point (upstream `adapter.py:6632`).
/// Package entry point — registers Slack with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Slack".to_string(),
        required_env: vec!["SLACK_BOT_TOKEN".to_string(), "SLACK_APP_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Slack support.".to_string(),
    });
}

// PARITY: `plugins/platforms/slack/adapter_hint.py` @ a6d60ed (12 LOC).
// System-prompt platform hint bytes, kept out of the adapter facade
// upstream. These bytes land in every cached system prompt for this
// platform: edit deliberately (upstream warning kept).
pub mod adapter_hint {
    /// PARITY: `PLATFORM_HINT` — appended to the Slack system prompt verbatim.
    pub const PLATFORM_HINT: &str = "You are in a Slack workspace communicating with your user. Standard markdown is auto-converted to Slack formatting (bold, headers, links, code); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are uploaded as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be uploaded as attachments.";
}

// PARITY: `plugins/platforms/slack/dashboard_card.py` @ a6d60ed (27 LOC).
// Channels-page card fields register() spreads in, kept out of the adapter
// facade upstream (over its size cap). Write checks are kept in sync with
// ChannelsPage.tsx: reject tokens pasted into the wrong field; `*` is the
// allow-all wildcard and allowlists split like the adapter's parser.
pub mod dashboard_card {
    /// PARITY: `_MEMBER_ID_RE = re.compile(r"[UW][A-Z0-9]{2,}")` fullmatch.
    ///
    /// Slack member IDs start with `U` or `W` and carry at least two more
    /// uppercase-ASCII-alphanumeric characters.
    pub fn is_member_id(value: &str) -> bool {
        let mut chars = value.chars();
        match chars.next() {
            Some('U') | Some('W') => {}
            _ => return false,
        }
        let rest: Vec<char> = chars.collect();
        rest.len() >= 2
            && rest
                .iter()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    }

    /// PARITY: the `SLACK_BOT_TOKEN` lambda — `v.startswith("xoxb-")`.
    pub fn bot_token_write_ok(value: &str) -> bool {
        value.starts_with("xoxb-")
    }

    /// PARITY: the `SLACK_APP_TOKEN` lambda — `v.startswith("xapp-")`.
    pub fn app_token_write_ok(value: &str) -> bool {
        value.starts_with("xapp-")
    }

    /// PARITY: the `SLACK_ALLOWED_USERS` lambda — every comma-separated,
    /// stripped, non-blank entry is `*` or a full member ID; an all-blank
    /// value passes (`all` of an empty sequence, matching upstream).
    pub fn allowed_users_write_ok(value: &str) -> bool {
        value.split(',').all(|part| {
            let u = part.trim();
            u.is_empty() || u == "*" || is_member_id(u)
        })
    }

    /// One `ENV_VALUE_RULES` row: (env var, write check, error message).
    pub type EnvValueRule = (&'static str, fn(&str) -> bool, &'static str);

    /// PARITY: `_ENV_VALUE_RULES` — in upstream order.
    pub const ENV_VALUE_RULES: [EnvValueRule; 3] = [
        (
            "SLACK_BOT_TOKEN",
            bot_token_write_ok,
            "Slack Bot Token must start with xoxb-. Paste the bot token from OAuth & Permissions.",
        ),
        (
            "SLACK_APP_TOKEN",
            app_token_write_ok,
            "Slack App Token must start with xapp-. Paste the app-level token from Basic Information > App-Level Tokens.",
        ),
        (
            "SLACK_ALLOWED_USERS",
            allowed_users_write_ok,
            "Slack allowed user IDs must be comma-separated member IDs like U01ABC2DEF3.",
        ),
    ];

    /// PARITY: `DASHBOARD_CARD["dashboard_description"]`.
    pub const DASHBOARD_DESCRIPTION: &str =
        "Use Hermes from Slack via Socket Mode. Add allowed Slack member IDs so connected bots can respond.";

    /// PARITY: `DASHBOARD_CARD["docs_url"]`.
    pub const DOCS_URL: &str = "https://api.slack.com/apps";

    /// PARITY: `DASHBOARD_CARD["dashboard_env_vars"]` — tuple order kept.
    pub const DASHBOARD_ENV_VARS: [&str; 3] =
        ["SLACK_BOT_TOKEN", "SLACK_APP_TOKEN", "SLACK_ALLOWED_USERS"];
}
