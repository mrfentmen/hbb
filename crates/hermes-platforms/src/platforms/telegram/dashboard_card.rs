//! Telegram's Channels-page card: the `dashboard_*` / `docs_url` fields the
//! adapter's `register()` spreads into `ctx.register_platform`, plus the write
//! checks that reject credentials pasted into the wrong field.
//!
//! PARITY: `plugins/platforms/telegram/dashboard_card.py` @ a6d60ed (whole
//! module). The write-check caller is
//! `hermes_cli/web_routers/messaging.py::_validate_messaging_env_value`: an
//! empty value or a key with no rule passes; a failing rule returns its detail
//! as HTTP 400. The allowlist splits like the adapter's parser (comma, strip,
//! drop empties) so a trailing comma the runtime accepts is not refused here.

/// One `(key, accepts, 400 detail)` entry from upstream `env_value_rules`.
pub struct EnvValueRule {
    pub key: &'static str,
    pub detail: &'static str,
    pub accepts: fn(&str) -> bool,
}

/// Upstream `DASHBOARD_CARD`: the card kwargs `register()` spreads into the ctx.
pub struct DashboardCard {
    pub dashboard_description: &'static str,
    pub docs_url: &'static str,
    pub dashboard_env_vars: &'static [&'static str],
    pub env_value_rules: &'static [EnvValueRule],
}

/// `_BOT_TOKEN_RE.fullmatch`: `<numeric id>:<30+ token chars>`.
pub fn is_bot_token(value: &str) -> bool {
    let Some((id, secret)) = value.split_once(':') else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_digit())
        && secret.len() >= 30
        && secret
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// `_USER_ID_RE.fullmatch` on each stripped, non-empty comma-separated entry.
pub fn are_numeric_user_ids(value: &str) -> bool {
    value.split(',').all(|part| {
        let part = part.trim();
        part.is_empty() || part.bytes().all(|c| c.is_ascii_digit())
    })
}

/// Upstream `DASHBOARD_CARD`.
pub const DASHBOARD_CARD: DashboardCard = DashboardCard {
    dashboard_description: "Run Hermes from Telegram DMs, groups, and topics.",
    docs_url: "https://core.telegram.org/bots/features#botfather",
    dashboard_env_vars: &[
        "TELEGRAM_BOT_TOKEN",
        "TELEGRAM_ALLOWED_USERS",
        "TELEGRAM_PROXY",
    ],
    env_value_rules: &[
        EnvValueRule {
            key: "TELEGRAM_BOT_TOKEN",
            detail: "Telegram bot token must be the complete token from @BotFather, such as 123456789:ABC…",
            accepts: is_bot_token,
        },
        EnvValueRule {
            key: "TELEGRAM_ALLOWED_USERS",
            detail: "Telegram allowed users must be comma-separated numeric user IDs.",
            accepts: are_numeric_user_ids,
        },
    ],
};

/// `_validate_messaging_env_value` for this card: empty values and un-ruled
/// keys pass; a failing rule yields its upstream 400 detail.
pub fn validate_env_value(key: &str, value: &str) -> Result<(), &'static str> {
    if value.is_empty() {
        return Ok(());
    }
    match DASHBOARD_CARD
        .env_value_rules
        .iter()
        .find(|rule| rule.key == key)
    {
        Some(rule) if !(rule.accepts)(value) => Err(rule.detail),
        _ => Ok(()),
    }
}
