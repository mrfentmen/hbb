//! Slack's Channels-page dashboard card (P4).
//!
//! PARITY: `plugins/platforms/slack/dashboard_card.py` @ a6d60ed (whole
//! module). Upstream `DASHBOARD_CARD` is the sibling of `adapter.py`: its
//! metadata feeds the dashboard catalog entry and its write checks reject
//! tokens pasted into the wrong field (kept in sync with `ChannelsPage.tsx`).
//! No network or filesystem state — this module is pure data and validation.

/// Upstream `DASHBOARD_CARD["dashboard_description"]`.
pub const DASHBOARD_DESCRIPTION: &str = "Use Hermes from Slack via Socket Mode. Add allowed Slack member IDs so connected bots can respond.";

/// Upstream `DASHBOARD_CARD["docs_url"]`.
pub const DOCS_URL: &str = "https://api.slack.com/apps";

/// Upstream `DASHBOARD_CARD["dashboard_env_vars"]`.
pub const DASHBOARD_ENV_VARS: [&str; 3] = [
    "SLACK_BOT_TOKEN",
    "SLACK_APP_TOKEN",
    "SLACK_ALLOWED_USERS",
];

const BOT_TOKEN_DETAIL: &str = "Slack Bot Token must start with xoxb-. Paste the bot token from OAuth & Permissions.";
const APP_TOKEN_DETAIL: &str = "Slack App Token must start with xapp-. Paste the app-level token from Basic Information > App-Level Tokens.";
const ALLOWED_USERS_DETAIL: &str = "Slack allowed user IDs must be comma-separated member IDs like U01ABC2DEF3.";

/// One upstream `env_value_rules` entry: key, `accepts(value)`, and its 400 detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvValueRule {
    pub key: &'static str,
    pub detail: &'static str,
    accepts: fn(&str) -> bool,
}

impl EnvValueRule {
    /// Upstream `rule[0](value)`.
    pub fn accepts(&self, value: &str) -> bool {
        (self.accepts)(value)
    }
}

/// Upstream `DASHBOARD_CARD["env_value_rules"]`, in declaration order.
pub fn env_value_rules() -> [EnvValueRule; 3] {
    [
        EnvValueRule {
            key: "SLACK_BOT_TOKEN",
            detail: BOT_TOKEN_DETAIL,
            accepts: |value| value.starts_with("xoxb-"),
        },
        EnvValueRule {
            key: "SLACK_APP_TOKEN",
            detail: APP_TOKEN_DETAIL,
            accepts: |value| value.starts_with("xapp-"),
        },
        EnvValueRule {
            key: "SLACK_ALLOWED_USERS",
            detail: ALLOWED_USERS_DETAIL,
            accepts: valid_allowed_users,
        },
    ]
}

/// Upstream `_validate_messaging_env_value`: empty values and unknown keys
/// pass; a non-empty value failing its rule returns that rule's 400 detail.
pub fn validate_env_value(key: &str, value: &str) -> Result<(), &'static str> {
    if value.is_empty() {
        return Ok(());
    }
    env_value_rules()
        .into_iter()
        .find(|rule| rule.key == key)
        .and_then(|rule| (!rule.accepts(value)).then_some(rule.detail))
        .map_or(Ok(()), Err)
}

/// Upstream allowlist check: comma-split, strip, drop empties, then every entry
/// is `*` or a member ID.
fn valid_allowed_users(value: &str) -> bool {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .all(|part| part == "*" || is_member_id(part))
}

/// Upstream `_MEMBER_ID_RE = [UW][A-Z0-9]{2,}` with `fullmatch`.
fn is_member_id(part: &str) -> bool {
    let bytes = part.as_bytes();
    bytes.len() >= 3
        && matches!(bytes[0], b'U' | b'W')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}
