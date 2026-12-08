//! Typed failure-reason codes for bot turns and relay replies.
//!
//! PARITY: `bots/failure_reasons.py` @ a6d60ed (146 LOC), reached via the
//! `tools/bot_failure_reasons.py` shim (34 LOC, status missing). The shim only
//! forwards to `bots.failure_reasons`; this port mirrors that target module.
//!
//! Closed vocabulary carried alongside free-text `error` fields (additive).
//! Classifier precedence is rule order: auth outranks quota by design.
//!
//! DIVERGENCES (same names as in module docs):
//! - `delivery_failure_reason(error)` reads `error.reason` in Python; here the
//!   reason attribute is passed explicitly as `reason: Option<&str>` with the
//!   display text as `error_text`, since Rust has no exception attributes.
//! - `result_retry_action(result)` takes an `AgentTurnResult` struct (or `None`
//!   for a non-dict result) instead of a dynamic dict.
//! - Python `re` uses full Unicode case folding; Rust `regex` uses simple case
//!   folding. Identical for ASCII payloads (every upstream test).

use std::sync::LazyLock;

use regex::RegexBuilder;

/// Platform-side: transport/relay never reached the agent.
pub const RUNTIME_OFFLINE: &str = "runtime_offline";
/// Platform-side: queued turn expired before delivery.
pub const QUEUED_EXPIRED: &str = "queued_expired";
/// Platform-side: delivery timed out.
pub const DELIVERY_TIMEOUT: &str = "delivery_timeout";
/// Platform-side: agent blocked the turn.
pub const AGENT_BLOCKED: &str = "agent_blocked";
/// Platform-side: turn cancelled.
pub const CANCELLED: &str = "cancelled";
/// Agent-side: bad credentials or access denied.
pub const PROVIDER_AUTH_OR_ACCESS: &str = "provider_auth_or_access";
/// Agent-side: out of funds / quota / balance.
pub const PROVIDER_QUOTA_LIMIT: &str = "provider_quota_limit";
/// Agent-side: HTTP 429 / rate limited.
pub const PROVIDER_RATE_LIMIT: &str = "provider_rate_limit";
/// Agent-side: HTTP 5xx / server error / overloaded.
pub const PROVIDER_SERVER_ERROR: &str = "provider_server_error";
/// Agent-side: prompt or context too large.
pub const CONTEXT_OVERFLOW: &str = "context_overflow";
/// Agent-side: no provider configured / missing token.
pub const MISSING_CONFIG: &str = "missing_config";
/// Agent-side: model name unknown.
pub const MODEL_UNAVAILABLE: &str = "model_unavailable";
/// Agent-side: spawn site could not resolve the target profile's secret scope.
pub const TARGET_SCOPE_UNRESOLVED: &str = "target_scope_unresolved";
/// Agent-side: no rule matched (or empty text).
pub const UNKNOWN: &str = "unknown";

/// Closed vocabulary of bot-turn reasons.
///
/// PARITY: `ALL_REASONS` frozenset.
pub const ALL_REASONS: &[&str] = &[
    RUNTIME_OFFLINE,
    QUEUED_EXPIRED,
    DELIVERY_TIMEOUT,
    AGENT_BLOCKED,
    CANCELLED,
    PROVIDER_AUTH_OR_ACCESS,
    PROVIDER_QUOTA_LIMIT,
    PROVIDER_RATE_LIMIT,
    PROVIDER_SERVER_ERROR,
    CONTEXT_OVERFLOW,
    MISSING_CONFIG,
    MODEL_UNAVAILABLE,
    TARGET_SCOPE_UNRESOLVED,
    UNKNOWN,
];

/// Not a bot-turn reason (kept out of `ALL_REASONS`): the runtime refusal code
/// a Bot Chat delivery id's settled not-sent receipt carries.
pub const HELD_NOT_SENT: &str = "runtime_coordination_required";

/// Reasons a supervisor may retry automatically without human intervention.
pub const AUTO_RETRYABLE: &[&str] = &[
    RUNTIME_OFFLINE,
    DELIVERY_TIMEOUT,
    PROVIDER_RATE_LIMIT,
    PROVIDER_SERVER_ERROR,
];

/// Retry policy: resume the same session as-is.
pub const RETRY_RESUME: &str = "resume";
/// Retry policy: run context compression on the same session, then resume.
pub const RETRY_COMPRESS_THEN_RESUME: &str = "compress_then_resume";
/// Retry policy: do not retry.
pub const RETRY_NONE: &str = "none";

/// Extra refusal code accepted by `delivery_failure_reason` alongside the
/// closed vocabulary (predates `ALL_REASONS`).
pub const TARGET_BUSY: &str = "target_busy";

/// True when `reason` names a member of the closed vocabulary (exact match).
pub fn is_known_reason(reason: &str) -> bool {
    ALL_REASONS.contains(&reason)
}

/// True when `reason` is in the auto-retryable set.
pub fn is_auto_retryable(reason: &str) -> bool {
    AUTO_RETRYABLE.contains(&reason)
}

/// Map a failure reason to the bot-turn retry action.
///
/// PARITY: `retry_action`. Transient classes resume; context overflow
/// compresses then resumes; everything else is never auto-retried.
pub fn retry_action(reason: &str) -> &'static str {
    if is_auto_retryable(reason) {
        RETRY_RESUME
    } else if reason == CONTEXT_OVERFLOW {
        RETRY_COMPRESS_THEN_RESUME
    } else {
        RETRY_NONE
    }
}

struct Rule {
    regex: LazyLock<regex::Regex>,
    code: &'static str,
}

fn rule(pattern: &'static str, code: &'static str) -> Rule {
    Rule {
        regex: LazyLock::new(|| {
            RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .expect("failure-reason pattern must compile")
        }),
        code,
    }
}

fn rules() -> &'static [Rule] {
    static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
        vec![
            // FIRST: the copy says "API key" and "restart", so it must be
            // claimed before the auth rules.
            rule(
                r"could not read this profile's [^(]+\(an internal profile-scoping bug|served_profile_child_env\(inherit_credentials=true\)",
                TARGET_SCOPE_UNRESOLVED,
            ),
            rule(
                r"authentication_error|invalid api key|(?:error code:?\s*|status(?:\s*code)?:?\s*|http\s*)(?:401|403)\b",
                PROVIDER_AUTH_OR_ACCESS,
            ),
            rule(
                r"(?:error code:?\s*|status(?:\s*code)?:?\s*|http\s*)402\b|out of funds|quota|balance",
                PROVIDER_QUOTA_LIMIT,
            ),
            rule(
                r"(?:error code:?\s*|status(?:\s*code)?:?\s*|http\s*)429\b|rate.?limit",
                PROVIDER_RATE_LIMIT,
            ),
            rule(
                r"(?:error code:?\s*|status(?:\s*code)?:?\s*|http\s*)5\d{2}\b|server[ _]?error|overloaded",
                PROVIDER_SERVER_ERROR,
            ),
            rule(
                r"context length|context_overflow|maximum context",
                CONTEXT_OVERFLOW,
            ),
            rule(
                r"no llm provider configured|missing config|no access token",
                MISSING_CONFIG,
            ),
            rule(
                r"model .*(not found|does not exist)|model_not_found",
                MODEL_UNAVAILABLE,
            ),
        ]
    });
    RULES.as_slice()
}

/// Map raw agent/provider error text to a closed reason code.
///
/// PARITY: `classify_agent_error`. `None` and blank text map to `unknown`;
/// first matching rule wins.
pub fn classify_agent_error(text: Option<&str>) -> &'static str {
    let raw = text.unwrap_or("");
    if raw.trim().is_empty() {
        return UNKNOWN;
    }
    for rule in rules() {
        if rule.regex.is_match(raw) {
            return rule.code;
        }
    }
    UNKNOWN
}

/// Error text of a failed delivery turn: both streams, in CLI write order.
///
/// PARITY: `turn_failure_text`. Strips each stream and joins the non-empty
/// pieces with one `\n`. Provider prose lives on stdout; session bookkeeping
/// (`session_id: …`) on stderr.
pub fn turn_failure_text(stdout: Option<&str>, stderr: Option<&str>) -> String {
    let mut parts = Vec::with_capacity(2);
    for stream in [stdout, stderr].into_iter().flatten() {
        let trimmed = stream.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed);
        }
    }
    parts.join("\n")
}

/// Finished in-process turn result (`_run_agent` dict upstream).
///
/// PARITY: the `result` dict fields read by `result_retry_action`
/// (`failed`, `error`, `failure_reason`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTurnResult {
    /// Upstream `result.get("failed")`.
    pub failed: bool,
    /// Upstream `result.get("error")`: raw provider summary.
    pub error: Option<String>,
    /// Upstream `result.get("failure_reason")`: turn loop's typed verdict.
    pub failure_reason: Option<String>,
}

/// Retry action for a finished in-process turn.
///
/// PARITY: `result_retry_action`. `None` (a non-dict result upstream) and any
/// non-failed turn map to `none`, so a successful turn whose text mentions a
/// status code is never re-run.
pub fn result_retry_action(result: Option<&AgentTurnResult>) -> &'static str {
    let Some(result) = result else {
        return RETRY_NONE;
    };
    if !result.failed {
        return RETRY_NONE;
    }
    let text = turn_failure_text(result.error.as_deref(), result.failure_reason.as_deref());
    retry_action(classify_agent_error(Some(text.as_str())))
}

/// Typed reason for a delivery refusal, kept inside the documented vocabulary.
///
/// PARITY: `delivery_failure_reason`. `reason` is the exception's own `reason`
/// attribute upstream; it is trusted only when it names `target_busy` or a
/// member of `ALL_REASONS` (stdlib `reason` attributes such as `ssl.SSLError`
/// free text must not leak into the closed set). Anything else classifies
/// `error_text` like every other failure.
pub fn delivery_failure_reason(reason: Option<&str>, error_text: &str) -> &'static str {
    let supplied = reason.unwrap_or("").trim();
    if supplied == TARGET_BUSY {
        return TARGET_BUSY;
    }
    if is_known_reason(supplied) {
        // `supplied` equals one of the closed codes; return the canonical
        // static so callers keep a `&'static str`.
        for known in ALL_REASONS {
            if *known == supplied {
                return known;
            }
        }
    }
    classify_agent_error(Some(error_text))
}
