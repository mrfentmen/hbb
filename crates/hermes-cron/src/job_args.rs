//! Cron job argument normalization, validation and result shaping.
//!
//! PARITY: `cron/job_args.py` @ a6d60ed. Upstream behavior tests:
//! `tests/cron/test_job_args.py` (script-path validation),
//! `tests/cron/test_cron_origin_synthetic_thread.py`,
//! `tests/cron/test_cron_non_push_origin.py`,
//! `tests/cron/test_cron_provider_pin.py`.
//!
//! Upstream reads process-global session context, the provider registry, the
//! machine-local profile roster and the redaction service. This module takes
//! those values as arguments instead: the caller resolves them once from the
//! real scope and passes them in. No default substitute is invented here.
//!
//! Divergences (RULES §2, documented because the contracts are not ported):
//! - `_validate_bot_chat_deliver` needs the profile roster and profile-name
//!   normalizer (`hermes_cli.profiles`, machine-local).
//! - `_validate_cron_base_url` / `_custom_stored_key_error` /
//!   `cron_send_base_url` need the scoped secret store and provider registry
//!   (`agent.secret_scope`, `hermes_cli.runtime_provider`). Credential
//!   exfiltration refusal must not be reimplemented from a guessed registry.
//! - `_gateway_liveness_notice` takes the tri-state probe result rather than
//!   calling the CLI probe itself.

use std::collections::HashSet;
use std::path::Path;

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{Map, Value};

use crate::parse::{parse_schedule, ParseContext};
use crate::schedule::Schedule;

/// `_THREAD_HORIZON_MINUTES` (`cron/job_args.py:20`).
pub const THREAD_HORIZON_MINUTES: i64 = 60;

/// Session values the origin stamp and context-delivery resolver read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionEnv {
    pub platform: Option<String>,
    pub chat_id: Option<String>,
    pub chat_name: Option<String>,
    pub thread_id: Option<String>,
    pub message_id: Option<String>,
    pub user_id: Option<String>,
    pub scope_id: Option<String>,
    pub async_delivery_supported: bool,
    pub cron_session: bool,
    pub cron_auto_platform: Option<String>,
    pub cron_auto_chat_id: Option<String>,
    pub cron_auto_thread_id: Option<String>,
}

/// Delivery targets resolved by the scheduler for a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryTargets {
    /// `_resolve_delivery_targets` returned its list.
    Resolved(Vec<DeliveryTarget>),
    /// The resolver was unavailable and the origin signal must be used.
    Unavailable,
}

/// The slice of a resolved target the local-delivery notice reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryTarget {
    pub platform: String,
    pub chat_id: String,
    pub resolved_from_origin_fallback: bool,
}

/// Python `str()` for the JSON scalar types that arrive in job arguments.
fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Python truthiness of a JSON value.
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn chars_prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `_clean_str_list` (`cron/job_args.py:221-228`).
pub fn clean_str_list(value: Option<&Value>) -> Vec<String> {
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| py_string(item).trim().to_owned())
            .filter(|item| !item.is_empty())
            .collect(),
        Some(value) => {
            let item = py_string(value).trim().to_owned();
            if item.is_empty() {
                Vec::new()
            } else {
                vec![item]
            }
        }
    }
}

/// `_canonical_skills` (`cron/job_args.py:230-236`): stripped, de-duplicated,
/// first occurrence wins. A `None` list entry drops out via `item or ""`.
pub fn canonical_skills(skill: Option<&str>, skills: Option<&Value>) -> Vec<String> {
    let inputs: Vec<String> = match skills {
        None => skill.map(str::to_owned).into_iter().collect(),
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                if py_truthy(item) {
                    py_string(item)
                } else {
                    String::new()
                }
            })
            .collect(),
        Some(value) => vec![py_string(value)],
    };
    let mut seen = HashSet::new();
    inputs
        .into_iter()
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty() && seen.insert(item.clone()))
        .collect()
}

/// `_normalize_optional_job_value` (`cron/job_args.py:239-245`).
pub fn normalize_optional_job_value(
    value: Option<&Value>,
    strip_trailing_slash: bool,
) -> Option<String> {
    let value = value?;
    if matches!(value, Value::Null) {
        return None;
    }
    let mut result = py_string(value).trim().to_owned();
    if strip_trailing_slash {
        result = result.trim_end_matches('/').to_owned();
    }
    (!result.is_empty()).then_some(result)
}

/// `_normalize_deliver_param` (`cron/job_args.py:248-255`). A list from an MCP
/// client is joined, not stringified as `["telegram"]`.
pub fn normalize_deliver_param(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Array(_)) => {
            let parts = clean_str_list(value);
            (!parts.is_empty()).then(|| parts.join(","))
        }
        Some(value) => {
            let result = py_string(value).trim().to_owned();
            (!result.is_empty()).then_some(result)
        }
    }
}

/// `_split_monitor_arg` (`cron/job_args.py:192-209`). `None` = unchanged,
/// `""` = clear both, a URL clears the script and vice versa.
pub fn split_monitor_arg(
    monitor: Option<&str>,
    monitor_script: Option<&str>,
    monitor_url: Option<&str>,
) -> (Option<String>, Option<String>) {
    let Some(value) = monitor else {
        return (
            monitor_script.map(|s| s.to_owned()),
            monitor_url.map(|s| s.to_owned()),
        );
    };
    let value = value.trim();
    if value.is_empty() {
        return (Some(String::new()), Some(String::new()));
    }
    let lowered = value.to_ascii_lowercase();
    if lowered.starts_with("http://") || lowered.starts_with("https://") {
        (Some(String::new()), Some(value.to_owned()))
    } else {
        (Some(value.to_owned()), Some(String::new()))
    }
}

/// `_repeat_display` (`cron/job_args.py:211-218`).
pub fn repeat_display(job: &Map<String, Value>) -> String {
    let rep = job.get("repeat").filter(|v| v.is_object());
    let Some(times) = rep
        .and_then(|r| r.get("times"))
        .filter(|v| !matches!(v, Value::Null))
    else {
        return "forever".to_owned();
    };
    let completed = rep.and_then(|r| r.get("completed"));
    let times_text = py_string(times);
    if times.as_i64() == Some(1) {
        let done = completed.is_some_and(py_truthy);
        return if done {
            "1/1".to_owned()
        } else {
            "once".to_owned()
        };
    }
    if completed.is_some_and(py_truthy) {
        format!("{}/{}", py_string(completed.unwrap()), times_text)
    } else {
        format!("{times_text} times")
    }
}

/// `_apply_continuity` (`cron/job_args.py:478-488`).
pub fn apply_continuity(context_from: Option<&Value>, continuity: bool) -> Option<Vec<String>> {
    let mut refs = clean_str_list(context_from);
    let has_self = refs.iter().any(|r| r.eq_ignore_ascii_case("self"));
    if continuity && !has_self {
        refs.push("self".to_owned());
    } else if !continuity && has_self {
        refs.retain(|r| !r.eq_ignore_ascii_case("self"));
    }
    (!refs.is_empty()).then_some(refs)
}

/// `_validate_context_from_refs` (`cron/job_args.py:491-503`). `job_exists`
/// is the real store lookup; `"self"` resolves at run time and is not checked.
pub fn validate_context_from_refs(
    refs: &[String],
    job_exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    for ref_id in refs {
        if ref_id.trim().eq_ignore_ascii_case("self") {
            continue;
        }
        if !job_exists(ref_id) {
            return Some(format!(
                "context_from job '{ref_id}' not found. Use cronjob(action='list') to see available jobs."
            ));
        }
    }
    None
}

/// `_mode_guidance_notes` (`cron/job_args.py:149-189`).
pub fn mode_guidance_notes(job: &Map<String, Value>, user_deliver: Option<&str>) -> Vec<String> {
    let mut notes = Vec::new();
    if job.get("monitor_script").is_some_and(py_truthy)
        || job.get("monitor_url").is_some_and(py_truthy)
    {
        notes.push(
            "Monitor mode: the source runs first each tick and its output is hashed as exact bytes — unchanged output suppresses the agent run (silent no_change tick), changed output injects a MONITOR CHANGE DETECTED diff into the prompt. The first tick always runs as baseline. The source must emit STABLE output (no timestamps, no random ordering) or every tick will look changed.".to_owned(),
        );
    }
    if job.get("no_agent").is_some_and(py_truthy) {
        notes.push(
            "no_agent mode: stdout is delivered verbatim; EMPTY stdout sends nothing at all (watchdog pattern — script should stay quiet when there is nothing to report). Non-zero exit or timeout sends an error alert. prompt/skills are ignored.".to_owned(),
        );
    }
    let deliver = user_deliver.unwrap_or("").trim().to_ascii_lowercase();
    if deliver.is_empty() {
        return notes;
    }
    if deliver.split(',').any(|part| part == "all") {
        notes.push(
            "deliver='all' resolves at fire time and never includes bot-chat targets — channels connected later are picked up automatically.".to_owned(),
        );
    }
    if deliver.starts_with("bot-chat:") {
        notes.push(
            "Targeting another profile's Bot Chat costs that bot an agent turn per run.".to_owned(),
        );
    }
    for target in deliver.split(',') {
        let parts: Vec<&str> = target.trim().split(':').collect();
        if parts.len() == 2
            && !matches!(parts[0], "bot-chat" | "room" | "sms")
            && !parts[1].is_empty()
            && !parts[1].starts_with('#')
        {
            notes.push(format!(
                "deliver target '{}' has no :thread_id segment — on thread/topic platforms the delivery lands in the main chat, not a topic.",
                target.trim()
            ));
            break;
        }
    }
    notes
}

fn parse_instant(value: &str) -> Option<DateTime<Utc>> {
    let value = value.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(value) {
        return Some(dt.with_timezone(&Utc));
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(value, format) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    Some(Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0)?))
}

/// `_first_fire_within_thread_horizon` (`cron/job_args.py:23-57`). Only a
/// near-future one-shot keeps the creating conversation's thread alive.
pub fn first_fire_within_thread_horizon(schedule: Option<&Value>, now: DateTime<Utc>) -> bool {
    let Some(schedule) = schedule else {
        return false;
    };
    let (kind, run_at) = match schedule {
        Value::Object(_) => (
            text_of(schedule, "kind"),
            schedule.get("run_at").cloned().unwrap_or(Value::Null),
        ),
        Value::String(text) => match parse_schedule(text, now, &ParseContext::default()) {
            Ok(Schedule::Once { run_at }) => ("once".to_owned(), Value::String(run_at)),
            _ => return false,
        },
        _ => return false,
    };
    if kind != "once" || !py_truthy(&run_at) {
        return false;
    }
    let Some(fire_at) = parse_instant(&py_string(&run_at)) else {
        return false;
    };
    let delta = fire_at.signed_duration_since(now);
    delta >= Duration::zero() && delta <= Duration::minutes(THREAD_HORIZON_MINUTES)
}

fn text_of(value: &Value, key: &str) -> String {
    value.get(key).map(text).unwrap_or_default()
}

/// `_origin_from_env` (`cron/job_args.py:60-108`). The caller supplies the
/// scoped session values and the async-delivery capability probe.
pub fn origin_from_env(
    session: &SessionEnv,
    schedule: Option<&Value>,
    now: DateTime<Utc>,
) -> Option<Map<String, Value>> {
    let (platform, chat_id) = match (&session.platform, &session.chat_id) {
        (Some(platform), Some(chat_id)) if !platform.is_empty() && !chat_id.is_empty() => {
            (platform, chat_id)
        }
        _ => return None,
    };
    if !session.async_delivery_supported {
        return None;
    }
    let mut thread_id = session
        .thread_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    if let Some(id) = &thread_id {
        if platform == "slack" {
            if let Some(message_id) = session.message_id.as_deref().filter(|id| !id.is_empty()) {
                if id == message_id && !first_fire_within_thread_horizon(schedule, now) {
                    thread_id = None;
                }
            }
        }
    }
    let optional = |value: &Option<String>| match value {
        Some(value) if !value.is_empty() => Value::String(value.clone()),
        _ => Value::Null,
    };
    let mut origin = Map::new();
    origin.insert("platform".to_owned(), Value::String(platform.clone()));
    origin.insert("chat_id".to_owned(), Value::String(chat_id.clone()));
    origin.insert("chat_name".to_owned(), optional(&session.chat_name));
    origin.insert("thread_id".to_owned(), optional(&thread_id));
    origin.insert("user_id".to_owned(), optional(&session.user_id));
    origin.insert("scope_id".to_owned(), optional(&session.scope_id));
    Some(origin)
}

const LOCAL_ONLY_NOTICE: &str = "This is a local-only cron job: its output is saved (view it with cronjob(action='list')) but will NOT be delivered back into this session — CLI/TUI and stateless HTTP API sessions have no live-delivery channel. To be notified when it runs, recreate or update the job with deliver set to a gateway-connected platform, e.g. deliver='telegram' or deliver='all'.";

/// `_local_delivery_notice` (`cron/job_args.py:111-147`).
pub fn local_delivery_notice(
    job: &Map<String, Value>,
    user_deliver: Option<&str>,
    targets: DeliveryTargets,
    session: &SessionEnv,
) -> Option<String> {
    if user_deliver
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("local")
    {
        return None;
    }
    if let DeliveryTargets::Resolved(targets) = targets {
        if !targets.is_empty() {
            if let Some(fallback) = targets.iter().find(|t| t.resolved_from_origin_fallback) {
                if session.platform.as_deref().is_some_and(|p| !p.is_empty())
                    && !session.async_delivery_supported
                {
                    return Some(format!(
                        "Note: this stateless HTTP API session cannot receive cron delivery, so this job will report to the home channel {}:{} instead of back here.",
                        fallback.platform, fallback.chat_id
                    ));
                }
            }
            return None;
        }
    } else if job.get("origin").is_some_and(py_truthy) {
        return None;
    }
    Some(LOCAL_ONLY_NOTICE.to_owned())
}

fn creator_target(session: &SessionEnv) -> String {
    let platform = session.cron_auto_platform.as_deref().unwrap_or("").trim();
    let chat_id = session.cron_auto_chat_id.as_deref().unwrap_or("").trim();
    if platform.is_empty() || chat_id.is_empty() {
        return "local".to_owned();
    }
    let thread_id = session.cron_auto_thread_id.as_deref().unwrap_or("").trim();
    if thread_id.is_empty() {
        format!("{platform}:{chat_id}")
    } else {
        format!("{platform}:{chat_id}:{thread_id}")
    }
}

/// `_resolve_cron_context_deliver` (`cron/job_args.py:286-309`).
pub fn resolve_cron_context_deliver(deliver: Option<&str>, session: &SessionEnv) -> Option<String> {
    if !session.cron_session {
        return deliver.filter(|d| !d.is_empty()).map(str::to_owned);
    }
    let target = creator_target(session);
    let Some(deliver) = deliver else {
        return Some(target);
    };
    let mut seen = HashSet::new();
    let parts: Vec<String> = deliver
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            if part.eq_ignore_ascii_case("origin") {
                target.clone()
            } else {
                part.to_owned()
            }
        })
        .filter(|part| seen.insert(part.clone()))
        .collect();
    (!parts.is_empty()).then(|| parts.join(","))
}

/// `_format_job` (`cron/job_args.py:511-561`). `state` is the
/// `effective_job_state` of the record; `redact` is the real redactor for
/// `last_error` (with force and URL-credential redaction enabled by caller).
pub fn format_job(
    job: &Map<String, Value>,
    state: &str,
    redact: &dyn Fn(&str) -> String,
) -> Map<String, Value> {
    let prompt_value = job.get("prompt").filter(|v| py_truthy(v));
    let prompt = prompt_value.map(py_string).unwrap_or_default();
    let skills = canonical_skills(
        job.get("skill")
            .filter(|v| py_truthy(v))
            .and_then(Value::as_str),
        job.get("skills"),
    );
    let id = job.get("id").filter(|v| py_truthy(v)).map(py_string);
    let job_id = id.clone().unwrap_or_else(|| "unknown".to_owned());
    let name = job
        .get("name")
        .filter(|v| py_truthy(v))
        .map(py_string)
        .or_else(|| {
            let preview = chars_prefix(&prompt, 50);
            (!preview.is_empty()).then_some(preview)
        })
        .or_else(|| skills.first().cloned())
        .or(id)
        .unwrap_or_else(|| "cron job".to_owned());
    let prompt_preview = if prompt.chars().count() > 100 {
        format!("{}...", chars_prefix(&prompt, 100))
    } else {
        prompt
    };

    let mut result = Map::new();
    result.insert("job_id".to_owned(), Value::String(job_id));
    result.insert("name".to_owned(), Value::String(name));
    result.insert(
        "skill".to_owned(),
        skills
            .first()
            .map(|s| Value::String(s.clone()))
            .unwrap_or(Value::Null),
    );
    result.insert(
        "skills".to_owned(),
        Value::Array(skills.into_iter().map(Value::String).collect()),
    );
    result.insert("prompt_preview".to_owned(), Value::String(prompt_preview));
    for key in ["model", "provider", "base_url"] {
        result.insert(key.to_owned(), job.get(key).cloned().unwrap_or(Value::Null));
    }
    result.insert(
        "pinned".to_owned(),
        Value::Bool(
            !job.get("model")
                .filter(|v| py_truthy(v))
                .map(py_string)
                .unwrap_or_default()
                .trim()
                .is_empty(),
        ),
    );
    result.insert(
        "schedule".to_owned(),
        job.get("schedule_display")
            .filter(|v| py_truthy(v))
            .cloned()
            .unwrap_or_else(|| Value::String("?".to_owned())),
    );
    result.insert("repeat".to_owned(), Value::String(repeat_display(job)));
    result.insert(
        "deliver".to_owned(),
        job.get("deliver")
            .cloned()
            .unwrap_or_else(|| Value::String("local".to_owned())),
    );
    for key in [
        "next_run_at",
        "last_run_at",
        "last_status",
        "last_delivery_error",
        "last_delivery_unverified",
        "last_fire_error",
    ] {
        result.insert(key.to_owned(), job.get(key).cloned().unwrap_or(Value::Null));
    }
    let last_error = job.get("last_error").cloned().unwrap_or(Value::Null);
    let last_error = if py_truthy(&last_error) {
        Value::String(redact(&py_string(&last_error)))
    } else {
        last_error
    };
    result.insert("last_error".to_owned(), last_error);
    result.insert(
        "enabled".to_owned(),
        job.get("enabled").cloned().unwrap_or(Value::Bool(true)),
    );
    result.insert("state".to_owned(), Value::String(state.to_owned()));
    result.insert(
        "paused_at".to_owned(),
        job.get("paused_at").cloned().unwrap_or(Value::Null),
    );
    result.insert(
        "paused_reason".to_owned(),
        job.get("paused_reason").cloned().unwrap_or(Value::Null),
    );
    for key in [
        "script",
        "reasoning_effort",
        "monitor_script",
        "monitor_url",
        "monitor_state",
        "no_agent",
        "enabled_toolsets",
        "workdir",
        "interpreter",
        "timezone",
    ] {
        if let Some(value) = job.get(key).filter(|v| py_truthy(v)) {
            result.insert(
                key.to_owned(),
                if key == "no_agent" {
                    Value::Bool(true)
                } else {
                    value.clone()
                },
            );
        }
    }

    let stored_refs: Vec<Value> = match job.get("context_from") {
        Some(Value::String(s)) => vec![Value::String(s.clone())],
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let job_id_value = job.get("id").cloned().unwrap_or(Value::Null);
    let is_self =
        |r: &Value| py_string(r).trim().eq_ignore_ascii_case("self") || *r == job_id_value;
    if stored_refs.iter().any(is_self) {
        result.insert("continuity".to_owned(), Value::Bool(true));
    }
    let external: Vec<Value> = stored_refs.into_iter().filter(|r| !is_self(r)).collect();
    if !external.is_empty() {
        result.insert("context_from".to_owned(), Value::Array(external));
    }
    if let Some(value) = job.get("attach_to_session").and_then(Value::as_bool) {
        result.insert("attach_to_session".to_owned(), Value::Bool(value));
    }
    result
}

/// `_gateway_liveness_notice` (`cron/job_args.py:564-587`). `liveness` is the
/// tri-state result of the real gateway probe (None = probe failed).
pub fn gateway_liveness_notice(plural: bool, liveness: Option<bool>) -> Map<String, Value> {
    let mut result = Map::new();
    match liveness {
        None => {
            result.insert("gateway_running".to_owned(), Value::Null);
        }
        Some(true) => {
            result.insert("gateway_running".to_owned(), Value::Bool(true));
        }
        Some(false) => {
            result.insert("gateway_running".to_owned(), Value::Bool(false));
            let subject = if plural {
                "these jobs are saved"
            } else {
                "this job is saved"
            };
            result.insert(
                "warning".to_owned(),
                Value::String(format!(
                    "The Hermes gateway is not running — {subject} but will NOT fire until the gateway is started (hermes gateway install / hermes gateway start). Tell the user the task is scheduled but not active yet."
                )),
            );
        }
    }
    result
}

/// `_validate_cron_script_path` (`cron/job_args.py:451-475`). Scripts live
/// under `<hermes home>/scripts/`; absolute paths, home-relative paths,
/// traversal and missing files are refused at creation time. The caller
/// passes the resolved profile's scripts directory (`get_hermes_home()`).
pub fn validate_cron_script_path(script: Option<&str>, scripts_dir: &Path) -> Result<(), String> {
    let Some(raw) = script else {
        return Ok(());
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(());
    }
    let dir = scripts_dir.display().to_string();
    if raw.starts_with('/') || raw.starts_with('~') || (raw.len() >= 2 && raw.as_bytes()[1] == b':')
    {
        return Err(format!(
            "Script path must be relative to {dir}/. Got absolute or home-relative path: {raw:?}. Place scripts in {dir}/ and use just the filename."
        ));
    }
    let resolved = scripts_dir.join(raw);
    let is_file = resolved.is_file();
    std::fs::create_dir_all(scripts_dir)
        .map_err(|e| format!("Script directory unavailable: {dir}: {e}"))?;
    let root = std::fs::canonicalize(scripts_dir).map_err(|e| {
        format!(
            "Script file not found: {}. Create it in {dir}/ first: {e}",
            resolved.display()
        )
    })?;
    // Resolve the deepest existing path: `Path.resolve()` follows ancestors
    // even when the final file is missing.
    let check = if is_file {
        resolved.clone()
    } else {
        resolved
            .parent()
            .map_or(resolved.clone(), Path::to_path_buf)
    };
    let check = std::fs::canonicalize(&check).map_err(|e| {
        format!(
            "Script file not found: {}. Create it in {dir}/ first: {e}",
            resolved.display()
        )
    })?;
    if !check.starts_with(&root) {
        return Err(format!(
            "Script path escapes the scripts directory via traversal: {raw:?}"
        ));
    }
    if !is_file {
        return Err(format!(
            "Script file not found: {}. Create it in {dir}/ first.",
            resolved.display()
        ));
    }
    Ok(())
}
