//! Headless tick gate (`cron/scheduler_gateway_gate.py` @ a6d60ed). Upstream
//! behavior test: `tests/cron/test_tick_without_gateway.py`.
//!
//! A headless tick must never spawn a gateway. Agent jobs are held when no
//! ready owner serves the home; `no_agent` script jobs still fire. A held job
//! keeps its due instant, loses the dispatch marks the due scan wrote, and
//! carries a visible `last_fire_error` — skipped, not failed.
//!
//! Divergences (RULES §2, documented because these contracts are not ported):
//! - Gateway discovery and the jobs store live outside this crate. The caller
//!   injects the discovery verdict and owns the jobs lock/save; the mutation
//!   here is the real stamp logic, not a fixture-backed success path.
//! - `get_hermes_home().resolve()` is passed in as `home`; the env var
//!   `HERMES_TUI_GATEWAY_URL` is passed in as `explicit_url`.
//! - The 5-second probe budget is exposed as a constant for the caller.

use std::collections::HashSet;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

/// Shown in `hermes cron list` when no gateway serves the home (`:21-24`).
pub const GATEWAY_DOWN_HINT: &str = "the gateway is not running, so agent jobs cannot fire; they run at the next tick once it is up. Start it with `hermes gateway start` (or `hermes gateway install` for a service).";
/// A crontab minute is the budget; a starting owner must not eat it (`:26`).
pub const HEADLESS_PROBE_TIMEOUT_S: f64 = 5.0;

const MAX_DETAIL_CHARS: usize = 500;

/// The slice of `GatewayDiscovery` the gate reads
/// (`hermes_cli/gateway_runtime.py:41-50`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayDiscovery {
    pub state: String,
    pub reason_code: Option<String>,
}

impl GatewayDiscovery {
    pub fn new(state: &str, reason_code: Option<&str>) -> Self {
        Self {
            state: state.to_owned(),
            reason_code: reason_code.map(str::to_owned),
        }
    }
}

fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_none_or(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(items)) => !items.is_empty(),
    }
}

/// `_gateway_unavailable` (`:29-45`): why a headless tick must hold its agent
/// jobs, or None when a ready owner (or an explicit remote gateway) serves it.
pub fn gateway_unavailable(
    home: &Path,
    explicit_url: Option<&str>,
    observe: impl FnOnce(&Path, f64) -> GatewayDiscovery,
) -> Option<String> {
    if explicit_url.is_some_and(|url| !url.trim().is_empty()) {
        return None; // connect_gateway never spawns for an explicit remote URL
    }
    let observed = observe(home, HEADLESS_PROBE_TIMEOUT_S);
    match observed.state.as_str() {
        "ready" => None,
        "absent" => Some(GATEWAY_DOWN_HINT.to_owned()),
        state => {
            let reason = match observed.reason_code {
                Some(code) if !code.is_empty() => format!("{state} ({code})"),
                _ => state.to_owned(),
            };
            Some(format!(
                "the gateway is {reason}, so agent jobs cannot fire; they run at the next tick once it is ready. Check it with `hermes gateway status`."
            ))
        }
    }
}

/// `_note_fire_refused` (`:48-63`): stamp the reason and drop the dispatch marks
/// the due scan wrote. The slot itself (`next_run_at`) is untouched.
pub fn note_fire_refused(
    jobs: &mut [Map<String, Value>],
    job_ids: &[String],
    detail: &str,
    now: DateTime<Utc>,
) {
    let ids: HashSet<&str> = job_ids.iter().map(String::as_str).collect();
    let truncated: String = detail.chars().take(MAX_DETAIL_CHARS).collect();
    for job in jobs.iter_mut() {
        let id = job.get("id").map(py_string).unwrap_or_default();
        if !ids.contains(id.as_str()) {
            continue;
        }
        job.insert(
            "last_fire_error".to_owned(),
            serde_json::json!({
                "at": now.to_rfc3339(),
                "detail": truncated,
            }),
        );
        job.remove("pending_slot");
        if job.contains_key("run_claim") {
            job.insert("run_claim".to_owned(), Value::Null);
        }
    }
}

/// `refuse_agent_jobs_without_gateway` (`:66-83`): the due jobs a headless tick
/// may dispatch. Agent jobs are skipped (not failed) when no ready gateway
/// serves the home; one warning covers the whole tick.
pub fn refuse_agent_jobs_without_gateway(
    due_jobs: Vec<Map<String, Value>>,
    stored_jobs: &mut [Map<String, Value>],
    home: &Path,
    explicit_url: Option<&str>,
    now: DateTime<Utc>,
    observe: impl FnOnce(&Path, f64) -> GatewayDiscovery,
) -> Vec<Map<String, Value>> {
    let has_agent_jobs = due_jobs
        .iter()
        .any(|job| !truthy(job.get("no_agent")));
    if !has_agent_jobs {
        return due_jobs;
    }
    let Some(hint) = gateway_unavailable(home, explicit_url, observe) else {
        return due_jobs;
    };
    let ids: Vec<String> = due_jobs
        .iter()
        .filter(|job| !truthy(job.get("no_agent")))
        .map(|job| job.get("id").map(py_string).unwrap_or_default())
        .collect();
    let detail = format!("Skipped: {hint}");
    note_fire_refused(stored_jobs, &ids, &detail, now);
    log::warn!(
        "Cron tick for {} skipped {} agent job(s) ({}): {}",
        home.display(),
        ids.len(),
        ids.join(", "),
        hint
    );
    due_jobs
        .into_iter()
        .filter(|job| truthy(job.get("no_agent")))
        .collect()
}
