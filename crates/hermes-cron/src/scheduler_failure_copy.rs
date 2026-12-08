//! Plain-language copy for the one-line cron failure notice delivered to a job's chat.
//!
//! PARITY: `cron/scheduler_failure_copy.py` at a6d60ed. Contract tests:
//! `tests/cron/test_cron_failure_notice_copy.py` and
//! `tests/cron/test_run_one_job.py:179-183`.
//!
//! Upstream gets the verdict from `agent.error_classifier.classify_api_error`
//! and the "what happened" clause from `agent.turn_failure_copy`. Those are
//! separate ledger rows; this module rebuilds the verdict from the text the
//! scheduler has (`status_code` and exception type are recovered with the same
//! two regexes upstream uses) and owns the reason → copy tables. The full
//! classifier's provider/plugin stages are out of scope here. The re-login
//! hint likewise uses a local OAuth-slug table and profile selector until the
//! `hermes_cli` provider-catalog/config ports land; both seams read the real
//! environment/config, never a fixture.
//!
//! Every notice says what happened and what to do, and names the exact
//! `hermes cron` command plus the real output directory.

use std::sync::OnceLock;

use hermes_constants::{display_hermes_home, get_config_path};
use regex::{Regex, RegexBuilder};
use serde_yaml::Value;

/// User-facing path of a job's saved run output (profile-aware).
pub fn cron_output_dir_display(job_id: &str) -> String {
    format!("{}/cron/output/{}/", display_hermes_home(), job_id)
}

static HTTP_STATUS_IN_TEXT: OnceLock<Regex> = OnceLock::new();
static LEADING_EXC_TYPE: OnceLock<Regex> = OnceLock::new();

fn http_status_in_text() -> &'static Regex {
    HTTP_STATUS_IN_TEXT.get_or_init(|| {
        RegexBuilder::new(r"(?:\bHTTP\b|\bError code\b|\bstatus(?: code)?\b)\W{0,3}(\b[45]\d\d\b)")
            .case_insensitive(true)
            .build()
            .expect("valid HTTP status regex")
    })
}

fn leading_exc_type() -> &'static Regex {
    LEADING_EXC_TYPE.get_or_init(|| {
        Regex::new(r"^(?:[\w.]+\.)?([A-Z]\w*(?:Error|Timeout|Exception))\s*:")
            .expect("valid exception type regex")
    })
}

/// `FailoverReason` value for a cron failure string (`"unknown"` when unclassifiable).
///
/// The scheduler only has `str(exc)`, so the status code and exception type the
/// classifier keys on are rebuilt from the text: a whole-token HTTP code after
/// `HTTP` / `Error code` / `status` (a bare `429` inside a job id never counts)
/// and a leading `ReadTimeout:`-style type prefix.
pub fn classify_cron_failure_reason(text: &str) -> &'static str {
    let lower = text.to_ascii_lowercase();
    let status = http_status_in_text()
        .captures(text)
        .and_then(|captures| captures.get(1))
        .and_then(|m| m.as_str().parse::<u16>().ok());
    let exc_type = leading_exc_type()
        .captures(text)
        .and_then(|captures| captures.get(1).map(|m| m.as_str().to_owned()));

    if exc_type.is_some_and(|name| name.ends_with("Timeout")) {
        return "timeout";
    }
    if let Some(reason) = reason_from_message(&lower) {
        return reason;
    }
    match status {
        Some(401 | 403) => "auth",
        Some(402) => "billing",
        Some(404) => "model_not_found",
        Some(408) => "timeout",
        Some(413) => "payload_too_large",
        Some(429) => "rate_limit",
        Some(500 | 502) => "server_error",
        Some(503 | 529) => "overloaded",
        Some(400 | 422) => "format_error",
        Some(4..=499) => "format_error",
        Some(5..=599) => "server_error",
        _ => "unknown",
    }
}

fn reason_from_message(lower: &str) -> Option<&'static str> {
    // Specific walls first: their wording also contains generic quota/limit words.
    for (needle, reason) in [
        ("insufficient credits", "billing"),
        ("insufficient_quota", "billing"),
        ("payment required", "billing"),
        ("billing hard limit", "billing"),
        ("budget limit exceeded", "billing"),
        ("quota exceeded", "billing"),
        ("weekly usage limit", "billing"),
        ("daily limit", "billing"),
        ("daily quota", "billing"),
        ("resource exhausted", "rate_limit"),
        ("resource_exhausted", "rate_limit"),
        ("rate limit", "rate_limit"),
        ("rate_limit", "rate_limit"),
        ("too many requests", "rate_limit"),
        ("throttl", "rate_limit"),
        ("overloaded", "overloaded"),
        ("at capacity", "overloaded"),
        ("model not found", "model_not_found"),
        ("context length exceeded", "context_overflow"),
        ("context window", "context_overflow"),
        ("guardrail", "guardrail_blocked"),
        ("content policy", "content_policy_blocked"),
        ("safety filter", "content_policy_blocked"),
        ("data policy", "data_policy_denied"),
        ("no-training", "data_policy_denied"),
        ("reasoning effort", "reasoning_configuration"),
        ("reasoning level", "reasoning_configuration"),
        ("region", "region_blocked"),
        ("firewall", "upstream_blocked"),
        ("waf blocked", "upstream_blocked"),
        ("internal error", "server_error"),
        ("server error", "server_error"),
        ("timed out", "timeout"),
        ("unauthorized", "auth"),
        ("invalid api key", "auth"),
    ] {
        if lower.contains(needle) {
            return Some(reason);
        }
    }
    if lower.contains("usage limit")
        || lower.contains("quota")
        || lower.contains("limit exceeded")
    {
        let transient = [
            "try again",
            "retry",
            "resets at",
            "reset in",
            "resets in",
            "reset after",
            "available in",
            "periodic",
            "window",
            "per minute",
            "per second",
        ];
        return Some(if transient.iter().any(|s| lower.contains(s)) {
            "rate_limit"
        } else {
            "billing"
        });
    }
    None
}

/// Plain clause for a classified reason; `None` when the reason has no gloss.
///
/// One reason → "what happened" table shared with chat and subagent notices in
/// upstream `agent/turn_failure_copy.py`; reasons absent here are not
/// provider-shaped and callers fall back to the raw error text.
pub fn failure_cause_gloss(reason: &str, subject: &str, possessive: &str) -> Option<String> {
    if reason.is_empty() {
        return None;
    }
    let template = FAILURE_CAUSE_GLOSS
        .iter()
        .find(|(key, _)| *key == reason)
        .map(|(_, template)| *template)?;
    Some(
        template
            .replace("{subject}", subject)
            .replace("{possessive}", possessive),
    )
}

/// The shared gloss table (`agent/turn_failure_copy.py:305-332`).
const FAILURE_CAUSE_GLOSS: &[(&str, &str)] = &[
    ("timeout", "the AI model service did not respond in time"),
    (
        "rate_limit",
        "the AI model service was rate-limited (too many requests)",
    ),
    (
        "upstream_rate_limit",
        "the AI model service was rate-limited (too many requests)",
    ),
    ("overloaded", "the AI model service is overloaded right now"),
    ("server_error", "the AI model service returned an internal error"),
    (
        "billing",
        "the AI model service says the account's usage or credit limit is reached",
    ),
    (
        "billing_unverified",
        "the AI model service says the account's usage or credit limit is reached",
    ),
    ("auth", "the AI model service rejected the sign-in"),
    ("auth_permanent", "the AI model service rejected the sign-in"),
    (
        "upstream_blocked",
        "a firewall/CDN in front of the AI model service blocked the request",
    ),
    (
        "region_blocked",
        "the AI model service does not serve requests from this region",
    ),
    (
        "reasoning_configuration",
        "the AI model service does not allow the configured reasoning level for this model",
    ),
    (
        "guardrail_blocked",
        "the AI model service's prompt-injection guardrail rejected the request",
    ),
    (
        "model_not_found",
        "the model {subject} uses was not found at the AI model service",
    ),
    (
        "content_policy_blocked",
        "the AI model service's safety filter rejected the request",
    ),
    (
        "provider_policy_blocked",
        "the AI model service refused the request because of a policy on the account",
    ),
    (
        "data_policy_denied",
        "{possessive} context holds a connected-app result that needs a model that does not train on data",
    ),
    ("context_overflow", "{possessive} request grew too large for the model"),
    ("payload_too_large", "{possessive} request grew too large for the model"),
];

const TRANSIENT_REASONS: &[&str] = &[
    "timeout",
    "rate_limit",
    "upstream_rate_limit",
    "overloaded",
    "server_error",
];

const DEFAULT_FAILURE_ACTION: &str =
    "Run it again with `hermes cron run {job_id}`, or edit it with `hermes cron edit {job_id}`.";
const DISCONTINUED_LOGIN_ACTION: &str = "{remedy} If this job pins its provider, change it with `hermes cron edit {job_id} --provider <name>`, then `hermes cron run {job_id}` to retry.";

const PROVIDER_FAILURE_ACTION: &[(&str, &str)] = &[
    (
        "billing",
        "Top up or wait for the limit to reset, or pin another provider with `hermes cron edit {job_id} --provider <name>`.",
    ),
    (
        "auth",
        "Sign in again with /login (or `{relogin}` in a terminal), or pin a working provider with `hermes cron edit {job_id} --provider <name>`, then `hermes cron run {job_id}` to retry.",
    ),
    (
        "model_not_found",
        "Pick another model with `hermes cron edit {job_id} --model <name>`.",
    ),
    (
        "upstream_blocked",
        "A firewall in front of the provider blocked the request (not your key): set a User-Agent via `extra_headers` on the provider's custom_providers entry, or pin another provider with `hermes cron edit {job_id} --provider <name>`.",
    ),
    (
        "context_overflow",
        "Shorten the job's prompt with `hermes cron edit {job_id} --prompt <text>`.",
    ),
    (
        "content_policy_blocked",
        "Reword the job's prompt with `hermes cron edit {job_id} --prompt <text>`, or pick another model with `hermes cron edit {job_id} --model <name>`.",
    ),
    (
        "provider_policy_blocked",
        "Retrying won't help: check the account's status and data/privacy settings with the provider, or pin another model with `hermes cron edit {job_id} --model <name>`.",
    ),
    (
        "region_blocked",
        "Retrying won't help from here: pin a provider or model that serves this region with `hermes cron edit {job_id} --provider <name>` and `--model <name>`.",
    ),
    (
        "reasoning_configuration",
        "Retrying won't help: set a reasoning effort this model allows (the `reasoning_effort` setting), or pin another model with `hermes cron edit {job_id} --model <name>`.",
    ),
    (
        "guardrail_blocked",
        "The provider's prompt-injection guardrail blocked the request (not your key; tool output is scanned too): set it to Redact or Flag in the provider's settings (OpenRouter: Workspaces → Guardrails), or pin another provider with `hermes cron edit {job_id} --provider <name>`.",
    ),
];

fn provider_failure_action(reason: &str) -> &'static str {
    match reason {
        "auth_permanent" => {
            PROVIDER_FAILURE_ACTION.iter().find(|(r, _)| *r == "auth").map(|(_, a)| *a).unwrap()
        }
        "billing_unverified" => PROVIDER_FAILURE_ACTION
            .iter()
            .find(|(r, _)| *r == "billing")
            .map(|(_, a)| *a)
            .unwrap(),
        "payload_too_large" => PROVIDER_FAILURE_ACTION
            .iter()
            .find(|(r, _)| *r == "context_overflow")
            .map(|(_, a)| *a)
            .unwrap(),
        _ => PROVIDER_FAILURE_ACTION
            .iter()
            .find(|(r, _)| *r == reason)
            .map(|(_, a)| *a)
            .unwrap_or(DEFAULT_FAILURE_ACTION),
    }
}

/// The notice for a provider-shaped reason, or `None` when the reason is not one.
///
/// `provider` is the job's pinned slug (if any), so the auth action names its
/// exact sign-in.
pub fn provider_failure_notice(
    job_name: &str,
    job_id: &str,
    reason: &str,
    backup_provider_phrase: &str,
    provider: Option<&str>,
) -> Option<String> {
    let cause = failure_cause_gloss(reason, "this job", "the job's")?;
    let action = if TRANSIENT_REASONS.contains(&reason) {
        format!(
            "{backup_provider_phrase} It will run again at its next scheduled time; `hermes cron run {job_id}` tries now."
        )
    } else {
        let template = provider_failure_action(reason);
        let mut action = template
            .replace("{job_id}", job_id)
            .replace("{relogin}", &relogin_command_hint(provider));
        if template.contains("{relogin}") {
            let (slug, command) = match provider.filter(|p| !p.trim().is_empty()) {
                Some(_) => (String::new(), String::new()),
                None => inherited_discontinued_login(),
            };
            let remedy = discontinued_login_remedy(
                provider.filter(|p| !p.trim().is_empty()).unwrap_or(&slug),
                &command,
            );
            if !remedy.is_empty() {
                action = DISCONTINUED_LOGIN_ACTION
                    .replace("{remedy}", &remedy)
                    .replace("{job_id}", job_id);
            }
        }
        action
    };
    Some(format!(
        "⚠️ Cron '{job_name}' failed: {cause}. {action} Run log: `hermes cron runs {job_id}`."
    ))
}

fn profile_cli_selector() -> String {
    let home = hermes_constants::get_hermes_home();
    if home
        .parent()
        .and_then(|parent| parent.file_name())
        .is_some_and(|name| name == "profiles")
    {
        if let Some(name) = home.file_name().and_then(|name| name.to_str()) {
            if name != "default" {
                return format!("-p {name} ");
            }
        }
    }
    let sticky =
        std::fs::read_to_string(hermes_constants::get_default_hermes_root().join("active_profile"))
            .unwrap_or_default();
    let sticky = sticky.trim_start_matches('\u{feff}').trim().to_owned();
    if !sticky.is_empty() && sticky != "default" {
        "-p default ".to_owned()
    } else {
        String::new()
    }
}

fn relogin_command_hint(provider: Option<&str>) -> String {
    let slug = provider.unwrap_or("").trim().to_ascii_lowercase();
    let selector = profile_cli_selector();
    if slug.is_empty() {
        return format!("hermes {selector}auth add <provider>");
    }
    match slug.as_str() {
        "nous" => format!("hermes {selector}portal"),
        "qwen-oauth" => format!("hermes {selector}model"),
        _ if OAUTH_SLUGS.contains(&slug.as_str()) => {
            format!("hermes {selector}auth add {slug} --type oauth")
        }
        _ => format!("hermes {selector}auth add {slug}"),
    }
}

const OAUTH_SLUGS: &[&str] = &[
    "openai-codex",
    "xai-oauth",
    "minimax-oauth",
    "claude-code",
    "kimi-coding",
    "vertex",
];

fn discontinued_login_remedy(provider: &str, command: &str) -> String {
    if provider.trim().to_ascii_lowercase() != "qwen-oauth" {
        return String::new();
    }
    let labels = [
        ("alibaba-token-plan", "Alibaba Cloud (Token Plan)"),
        ("alibaba-coding-plan", "Alibaba Cloud (Coding Plan)"),
        ("alibaba", "Qwen Cloud"),
    ];
    let rendered: Vec<String> = labels
        .iter()
        .map(|(slug, label)| {
            if command.is_empty() {
                (*label).to_owned()
            } else {
                format!("{label} (`{slug}`)")
            }
        })
        .collect();
    let command = if command.is_empty() {
        format!("hermes {}model", profile_cli_selector())
    } else {
        command.to_owned()
    };
    format!(
        "Qwen OAuth sign-in was discontinued, so Hermes can't sign you in again: switch to an API-key Qwen provider with `{command}`: {}, {} or {}.",
        rendered[0], rendered[1], rendered[2]
    )
}

/// `(slug, command)` for an unpinned job whose default sign-in was discontinued.
///
/// `command` is set when the slug came from `cron.model_provider`: the job
/// reads that key before `model.provider`, and `hermes model` writes only the
/// latter.
fn inherited_discontinued_login() -> (String, String) {
    let config: Value = std::fs::read_to_string(get_config_path())
        .ok()
        .and_then(|text| serde_yaml::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let cron_slug = config
        .get("cron")
        .and_then(|cron| cron.get("model_provider"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let slug = if !cron_slug.is_empty() {
        cron_slug.clone()
    } else {
        config
            .get("model")
            .and_then(|model| model.get("provider"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    if discontinued_login_remedy(&slug, "").is_empty() {
        return (String::new(), String::new());
    }
    let hermes = format!("hermes {}", profile_cli_selector());
    let command = if !cron_slug.is_empty() {
        format!(
            "{hermes}config set cron.model_provider <provider>` and its model with `{hermes}config set cron.model <model>"
        )
    } else {
        String::new()
    };
    (slug, command)
}

/// Unclassified failure: the cleaned error text plus where to look and what to do.
pub fn generic_failure_notice(job_name: &str, job_id: &str, cleaned_error: &str) -> String {
    format!(
        "⚠️ Cron '{job_name}' failed: {cleaned_error}. See the full run with `hermes cron runs {job_id}` (output saved under {}); run it again with `hermes cron run {job_id}`, edit it with `hermes cron edit {job_id}`, or pause it with `hermes cron pause {job_id}`.",
        cron_output_dir_display(job_id)
    )
}

pub fn script_timeout_notice(job_name: &str, job_id: &str) -> String {
    format!(
        "⚠️ Cron '{job_name}' failed: its script timed out. No model was invoked. Check the script's output under {} or `hermes cron runs {job_id}`, then run it again with `hermes cron run {job_id}`.",
        cron_output_dir_display(job_id)
    )
}

pub fn inactivity_notice(job_name: &str, job_id: &str) -> String {
    format!(
        "⚠️ Cron '{job_name}' failed: the job stalled — it stopped doing anything for too long and was cut off. Check what it was doing in the saved output under {} (`hermes cron runs {job_id}`), then run it again with `hermes cron run {job_id}`.",
        cron_output_dir_display(job_id)
    )
}

/// One-time notice when the pre-run configuration check refused to start the job.
pub fn blocked_config_notice(job_name: &str, reason: &str) -> String {
    let reason = reason.trim_end();
    let reason = if !reason.is_empty() && !matches!(reason.chars().last(), Some('.' | '!' | '?')) {
        format!("{reason}.")
    } else {
        reason.to_owned()
    };
    format!(
        "⛔ Cron '{job_name}' did not run: {reason} Nothing was charged. Hermes will try again at the next scheduled time and will not repeat this alert; check with `hermes cron doctor`."
    )
}
