//! Config.yaml readers for the Discord adapter: DM role-auth guild opt-in, button-view timeout,
//! and exec-approval admin gate.
//!
//! PARITY: `plugins/platforms/discord/adapter_config_readers.py` @ `a6d60ed`.
//! Upstream re-exports these from `plugins.platforms.discord.adapter`; here they are re-exported
//! from [`crate::discord`] as well.
//!
//! Seam: upstream calls `hermes_cli.config.read_raw_config()` at call time and degrades to
//! defaults on any exception. The Rust config crate is not owned here, so the caller supplies
//! that raw mapping as `Option<&serde_json::Value>`: `None` is the upstream fail-open path.

use std::collections::BTreeSet;

use serde_json::Value;

/// Default from `approvals.discord_prompt_timeout` (and `config_defaults.py`).
pub const DISCORD_PROMPT_TIMEOUT_DEFAULT: i64 = 300;
/// Shortest clickable view lifetime.
pub const DISCORD_PROMPT_TIMEOUT_MIN: i64 = 30;
/// `int(agent.deadline.MAX_SAFE_TIMEOUT_S)` @ `a6d60ed`: DWORD-ms cap on Windows, 365 days elsewhere.
#[cfg(windows)]
pub const DISCORD_PROMPT_TIMEOUT_MAX: i64 = 4_294_966;
/// `int(agent.deadline.MAX_SAFE_TIMEOUT_S)` @ `a6d60ed`: DWORD-ms cap on Windows, 365 days elsewhere.
#[cfg(not(windows))]
pub const DISCORD_PROMPT_TIMEOUT_MAX: i64 = 31_536_000;

/// `cfg.get(section, {}) or {}` — only a mapping yields keys; anything else is the empty/failed read.
fn section<'a>(config: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    config?
        .as_object()?
        .get(key)
        .filter(|section| section.is_object())
}

/// `raw is None or raw == ""` in the upstream readers.
fn is_absent(raw: &Value) -> bool {
    match raw {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// Python `int(raw)` over the JSON shapes YAML can hand us: integral/float numbers, numeric
/// strings, and booleans. Other shapes raise upstream; `None` is the fallback.
fn parse_int(raw: &Value) -> Option<i64> {
    match raw {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|v| i64::try_from(v).ok()))
            .or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        _ => None,
    }
}

/// Guild ID opted into DM role-based auth, or `None` (secure default).
///
/// Reads `discord.dm_role_auth_guild` only; int or numeric string, positive only.
/// PARITY: `_read_dm_role_auth_guild` (lines 11–27).
pub fn read_dm_role_auth_guild(config: Option<&Value>) -> Option<i64> {
    let raw = section(config, "discord")?
        .as_object()?
        .get("dm_role_auth_guild")?;
    if is_absent(raw) {
        return None;
    }
    parse_int(raw).filter(|&guild_id| guild_id > 0)
}

/// Timeout (seconds) for Discord button views from `approvals.discord_prompt_timeout`.
///
/// Default 300, clamped to `[MIN, MAX]` so a typo cannot make prompts disappear or outlive the
/// platform-safe cap. Command approval waits use their own timeout.
/// PARITY: `_read_discord_prompt_timeout` (lines 30–57).
pub fn read_discord_prompt_timeout(config: Option<&Value>) -> i64 {
    let Some(raw) = section(config, "approvals")
        .and_then(Value::as_object)
        .and_then(|approvals| approvals.get("discord_prompt_timeout"))
    else {
        return DISCORD_PROMPT_TIMEOUT_DEFAULT;
    };
    if is_absent(raw) {
        return DISCORD_PROMPT_TIMEOUT_DEFAULT;
    }
    parse_int(raw)
        .unwrap_or(DISCORD_PROMPT_TIMEOUT_DEFAULT)
        .clamp(DISCORD_PROMPT_TIMEOUT_MIN, DISCORD_PROMPT_TIMEOUT_MAX)
}

/// Python `str(value).strip().lower() in {"true", "1", "yes"}`.
fn is_truthy_toggle(raw: &Value) -> bool {
    match raw {
        Value::Bool(b) => *b,
        Value::Number(n) => n.to_string() == "1",
        Value::String(s) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
        }
        _ => false,
    }
}

/// Python `str(value)` for the scalar shapes `gateway.slash_access._coerce_list` accepts.
fn py_scalar_str(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(if *b { "True" } else { "False" }.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `_coerce_id_list`: CSV string, list, or single scalar → stripped, non-empty strings.
fn coerce_id_list(raw: &Value) -> BTreeSet<String> {
    let items: Vec<String> = match raw {
        Value::Null => Vec::new(),
        Value::String(s) => s.split(',').map(|part| part.to_string()).collect(),
        Value::Array(values) => values.iter().filter_map(py_scalar_str).collect(),
        other => py_scalar_str(other).into_iter().collect(),
    };
    items
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// Resolve the exec-approval admin gate from the platform's `extra` mapping.
///
/// Default OFF (user-scope buttons). On with no admins → `(true, empty)` (fail closed).
/// PARITY: `_resolve_exec_approval_admin_gate` (lines 60–75).
pub fn resolve_exec_approval_admin_gate(
    config_extra: Option<&Value>,
) -> (bool, BTreeSet<String>) {
    let Some(extra) = config_extra.and_then(Value::as_object) else {
        return (false, BTreeSet::new());
    };
    let require_admin = extra
        .get("require_admin_for_exec_approval")
        .map(is_truthy_toggle)
        .unwrap_or(false);
    if !require_admin {
        return (false, BTreeSet::new());
    }
    let admin_user_ids = extra
        .get("allow_admin_from")
        .map(coerce_id_list)
        .unwrap_or_default();
    (true, admin_user_ids)
}
