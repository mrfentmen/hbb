//! Read-only gateway introspection command helpers.
//!
//! PARITY: `gateway/slash_commands_status.py` @ a6d60ed. Upstream behavior
//! tests: `tests/gateway/test_status_model_truth.py` (stale routes, fallback
//! labels), `tests/gateway/test_transcript_read_failure.py` (unreadable
//! transcript reply) and the parser cases in `tests/gateway/test_usage_command.py`.
//!
//! The upstream mixin reads agents, stores and the event loop. Those live in
//! the gateway runtime lane; their fresh values arrive here as data. i18n is
//! supplied by the caller — only the English source strings pinned by the
//! upstream module/tests are kept here.

/// `_LIST_CAP` (line 24).
pub const LIST_CAP: usize = 12;
/// `HISTORY_UNREADABLE` (lines 83-85), the English source for the localized
/// `gateway.shared.history_unreadable` reply.
pub const HISTORY_UNREADABLE: &str = "⚠️ I can't read this conversation's history right now (your earlier messages exist but cannot be loaded). Run `hermes doctor --fix` on the host, or use /new to start fresh.";
/// `gateway.shared.fallback_model_suffix` (`locales/en.yaml:635`).
pub const FALLBACK_MODEL_SUFFIX: &str = " — fallback for `{primary}`";
/// `gateway.topup.billing_unreachable` (`locales/en.yaml:1029`).
pub const BILLING_UNREACHABLE: &str =
    "Could not reach the billing service — check your connection, then retry.";
/// `gateway.credits.not_logged_in` (`locales/en.yaml:593`).
pub const CREDITS_NOT_LOGGED_IN: &str =
    "Not logged into Nous Portal. Log in to see your credit balance and top up.";
/// `gateway.insights.invalid_days` (`locales/en.yaml:226`).
pub const INSIGHTS_INVALID_DAYS: &str = "Invalid --days value: {value}";
/// `gateway.agents.more` (`locales/en.yaml:88`).
pub const AGENTS_MORE: &str = "... and {count} more";

/// `history_unreadable` (lines 88-89) with the pinned English source.
pub fn history_unreadable() -> &'static str {
    HISTORY_UNREADABLE
}

/// `_clean_str` (lines 27-29).
pub fn clean_str(value: Option<&str>) -> String {
    value.unwrap_or_default().trim().to_owned()
}

/// `_int_value` (lines 32-37): safe coercion, never a parse panic.
pub fn int_value(value: Option<&str>) -> i64 {
    value
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

/// `_fmt` (lines 44-45): Python's comma-grouped integer display.
pub fn fmt(value: i64) -> String {
    format!("{value:,}")
}

/// `_pct` (line 48): clamped upper bound; no known window yields zero.
pub fn pct(used: i64, total: i64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    (used as f64 / total as f64 * 100.0).min(100.0)
}

/// `_clip` (lines 52-53), by characters like Python's slice.
pub fn clip(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return text.to_owned();
    }
    let keep = limit.saturating_sub(3);
    let mut out: String = chars[..keep].iter().collect();
    out.push_str("...");
    out
}

fn truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::Number(value) => value.as_f64().is_none_or(|value| value != 0.0),
        serde_json::Value::String(value) => !value.is_empty(),
        serde_json::Value::Array(value) => !value.is_empty(),
        serde_json::Value::Object(value) => !value.is_empty(),
    }
}

/// `_transcript_estimate` (lines 56-60). `estimate` is the caller's token
/// counter; only user/assistant messages with truthy content reach it.
pub fn transcript_estimate(
    history: &[serde_json::Value],
    estimate: impl FnOnce(&[serde_json::Value]) -> i64,
) -> (i64, usize) {
    let messages: Vec<serde_json::Value> = history
        .iter()
        .filter(|message| {
            let role = message.get("role").and_then(serde_json::Value::as_str);
            matches!(role, Some("user" | "assistant"))
                && message
                    .get("content")
                    .is_some_and(|content| !content.is_null())
        })
        .cloned()
        .collect();
    let count = messages.len();
    (estimate(&messages), count)
}

/// `_lookup_failure_reply` (lines 63-70): one verdict for a billing lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillingFailure {
    None,
    Retryable,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillingReply {
    Retry,
    SignIn,
    Render,
}

pub fn lookup_failure_reply(failure: BillingFailure, logged_in: bool) -> BillingReply {
    if matches!(failure, BillingFailure::None | BillingFailure::Retryable) {
        return BillingReply::Retry;
    }
    if logged_in {
        BillingReply::Render
    } else {
        BillingReply::SignIn
    }
}

/// One route candidate considered by `_status_model_route` (lines 112-154).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteCandidate {
    pub model: String,
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
}

/// The resolved `/status` route and context figures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRoute {
    pub model: String,
    pub provider: String,
    pub context_used: i64,
    pub context_total: i64,
    pub base_url: String,
    pub api_key: String,
}

/// `_status_model_route` (lines 112-154): first fully-resolved live/override/
/// persisted route wins, else the SessionDB row; config fills what is still
/// missing. `config_model`/`config_provider` are the resolved next-turn route
/// supplied by the caller (they are only used when a winner is incomplete).
pub fn status_model_route(
    agent: Option<&RouteCandidate>,
    active_override: &RouteCandidate,
    persisted_route: &RouteCandidate,
    session_row: &RouteCandidate,
    context_from_agent: i64,
    context_total: i64,
    session_entry_tokens: i64,
    config_model: &str,
    config_provider: &str,
) -> StatusRoute {
    let mut candidates: Vec<&RouteCandidate> = Vec::new();
    if let Some(agent) = agent {
        candidates.push(agent);
    }
    candidates.push(active_override);
    candidates.push(persisted_route);
    candidates.push(session_row);
    let winner = candidates
        .iter()
        .find(|route| !route.model.is_empty() && !route.provider.is_empty())
        .copied()
        .unwrap_or(session_row);
    let context_used = if context_from_agent > 0 {
        context_from_agent
    } else {
        session_entry_tokens.max(0)
    };
    StatusRoute {
        model: if winner.model.is_empty() {
            config_model.to_owned()
        } else {
            winner.model.clone()
        },
        provider: if winner.provider.is_empty() {
            config_provider.to_owned()
        } else {
            winner.provider.clone()
        },
        context_used,
        context_total,
        base_url: winner.base_url.clone(),
        api_key: winner.api_key.clone(),
    }
}

/// `_routes_for_default` (lines 157-172): a recorded route that disagrees
/// with the chat's current default is history, not the next turn's model.
pub fn routes_for_default(
    default_route: (&str, &str),
    persisted_route: RouteCandidate,
    session_row: RouteCandidate,
) -> (RouteCandidate, RouteCandidate) {
    let (model, provider) = default_route;
    if model.is_empty() {
        return (persisted_route, session_row);
    }
    let agrees = |row: &RouteCandidate| {
        row.model == model && (provider.is_empty() || row.provider == provider)
    };
    let persisted = if agrees(&persisted_route) {
        persisted_route
    } else {
        RouteCandidate::default()
    };
    let row = if agrees(&session_row) {
        session_row
    } else {
        RouteCandidate {
            model: model.to_owned(),
            provider: provider.to_owned(),
            ..session_row
        }
    };
    (persisted, row)
}

/// `_fallback_suffix` (lines 175-190). A planned route change sets
/// `_fallback_activated` but not `_provider_fallback_active`; only the latter
/// counts, so a voice-note turn is not mislabelled.
pub fn fallback_suffix(
    provider_fallback_active: bool,
    agent_model: &str,
    shown_model: &str,
    primary_runtime: Option<(&str, &str)>,
) -> String {
    if !provider_fallback_active || agent_model != shown_model {
        return String::new();
    }
    let Some((primary, primary_provider)) = primary_runtime else {
        return String::new();
    };
    if primary.is_empty() {
        return String::new();
    }
    let primary = if primary == shown_model && !primary_provider.is_empty() {
        format!("{primary} ({primary_provider})")
    } else {
        primary.to_owned()
    };
    FALLBACK_MODEL_SUFFIX.replace("{primary}", &primary)
}

/// `_capped_rows` (lines 284-291): render at most `LIST_CAP` items, then one
/// overflow line. `render` is the caller's row renderer.
pub fn capped_rows<T>(
    items: &[T],
    render: impl Fn(&T) -> Vec<String>,
    more_message: impl Fn(usize) -> String,
) -> Vec<String> {
    let mut lines = Vec::new();
    for item in items.iter().take(LIST_CAP) {
        lines.extend(render(item));
    }
    if items.len() > LIST_CAP {
        lines.push(more_message(items.len() - LIST_CAP));
    }
    lines
}

/// Parsed `/insights` arguments (lines 793-812).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightsArgs {
    pub days: i64,
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsightsParse {
    Ok(InsightsArgs),
    InvalidDays(String),
}

/// Normalize the Unicode dashes Telegram/iOS substitute for `--`, accept
/// `--days N`, `--source S` and a bare positional day count.
pub fn parse_insights_args(raw: &str) -> InsightsParse {
    let mut normalized = String::with_capacity(raw.len());
    let mut chars = raw.trim().chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(ch, '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}')
            && chars.peek().is_some_and(|next| matches!(next, 'd' | 's'))
        {
            normalized.push('-');
            normalized.push('-');
        } else {
            normalized.push(ch);
        }
    }
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    let mut days = 30_i64;
    let mut source = None;
    let mut i = 0;
    while i < parts.len() {
        let flag = parts[i];
        let value = parts.get(i + 1).copied();
        if flag == "--days" && value.is_some() {
            match value.and_then(|value| value.parse::<i64>().ok()) {
                Some(parsed) => days = parsed,
                None => return InsightsParse::InvalidDays(value.unwrap_or_default().to_owned()),
            }
            i += 2;
        } else if flag == "--source" && value.is_some() {
            source = Some(value.unwrap_or_default().to_owned());
            i += 2;
        } else {
            if flag.chars().all(|ch| ch.is_ascii_digit()) && !flag.is_empty() {
                days = flag.parse().unwrap_or(days);
            }
            i += 1;
        }
    }
    InsightsParse::Ok(InsightsArgs { days, source })
}
