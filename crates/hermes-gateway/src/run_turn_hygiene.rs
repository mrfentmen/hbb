//! Session-hygiene phases of a gateway turn.
//!
//! PARITY: `gateway/run_turn_hygiene.py` @ a6d60ed (whole module, 847 LOC).
//!
//! A pathological transcript is compressed before the live agent starts. The
//! decisions here are load-bearing: a compressor that did not commit must never
//! replace the stored transcript with its summary (#21301), a compressor that
//! never lands must not feed the whole uncompressed transcript to the model
//! (#111988), a cancelled commit fence must not be waited on (#96953), and a
//! failure cooldown must survive gateway restarts (#74136).
//!
//! LAYERING NOTE: upstream is a mixin over a live `GatewayRunner`, config loader,
//! SQLite store, agent builder and asyncio loop. This crate owns none of those
//! yet, so the side effects cross [`HygieneFlow`], [`HygieneWorker`] and
//! [`AdoptSink`]. Every branch, threshold, ordering and fail-closed decision
//! lives here; the host only performs the I/O and supplies the current clock.
//! User notices are returned as i18n keys, never as invented English copy.

use std::fmt;

use serde_json::{Map, Value};

/// PARITY: default settings in `_hygiene_default_settings`.
const DEFAULT_MODEL: &str = "anthropic/claude-sonnet-4.6";
const DEFAULT_THRESHOLD_PCT: f64 = 0.85;
const WARN_FRACTION: f64 = 0.95;

/// PARITY: `_HYGIENE_TURNHOLD_RETRY_SECONDS` (flat spacing after abandonment).
pub const HYGIENE_TURNHOLD_RETRY_SECONDS: f64 = 60.0;
/// PARITY: `run_codex_hygiene_compaction` and the detached attempt pass this label.
pub const HYGIENE_COMPRESSION_TRIGGER: &str = "gateway_hygiene";
/// PARITY: `_HYGIENE_SETUP_ROLES` in `gateway/run_turn.py`.
pub const HYGIENE_SETUP_ROLES: [&str; 2] = ["system", "session_meta"];

const COOLDOWN_MULTIPLIERS: [f64; 3] = [1.0, 3.0, 9.0];
const COOLDOWN_MAX_SECONDS: f64 = 3600.0;
const MIN_WAIT_SLICE: f64 = 0.005;
const MAX_WAIT_SLICE: f64 = 0.25;
const CANCEL_POLL_SECONDS: f64 = 0.025;
const EXTENSION_EPSILON: f64 = 1e-9;

/// PARITY: `GatewayRunner._HygieneSettings`.
#[derive(Debug, Clone, PartialEq)]
pub struct HygieneSettings {
    pub model: String,
    pub threshold_pct: f64,
    pub compression_enabled: bool,
    pub hard_msg_limit: usize,
    pub timeout_seconds: f64,
    pub total_ceiling_seconds: f64,
    pub max_turn_hold_seconds: f64,
    pub failure_cooldown_seconds: f64,
    pub config_context_length: Option<i64>,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl Default for HygieneSettings {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.to_string(),
            threshold_pct: DEFAULT_THRESHOLD_PCT,
            compression_enabled: true,
            hard_msg_limit: 5000,
            timeout_seconds: 30.0,
            total_ceiling_seconds: 600.0,
            max_turn_hold_seconds: 10.0,
            failure_cooldown_seconds: 300.0,
            config_context_length: None,
            provider: None,
            base_url: None,
            api_key: None,
        }
    }
}

/// The runtime a resolved session uses. Upstream `_resolve_session_agent_runtime`
/// returns `(model, runtime_dict)`; both halves live here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentRuntime {
    pub model: String,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub api_mode: String,
}

/// PARITY: `GatewayRunner._HygieneAttempt`. `published` is the Rust form of
/// "the compressor wrote a new transcript onto `attempt.history`": only then
/// may the turn continue on it (#111988).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Attempt {
    pub history: Vec<Value>,
    pub published: bool,
}

/// PARITY: `SessionEntry.session_id` / `last_prompt_tokens`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionEntry {
    pub session_id: String,
    pub last_prompt_tokens: i64,
}

/// PARITY: `GatewayRunner._HygienePlan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HygienePlan {
    pub needs_compress: bool,
    pub approx_tokens: i64,
    pub msg_count: usize,
    pub warn_token_threshold: i64,
}

/// PARITY: the `_token_source` label in `_hmwa_hygiene_plan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSource {
    Actual,
    Anchored,
    Estimated,
}

/// PARITY: `HygieneTurnHoldExceeded` and `asyncio.TimeoutError` at the wait seam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HygieneError {
    TimedOut,
    TurnHoldExceeded(String),
}

impl fmt::Display for HygieneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut => f.write_str("hygiene compression wait timed out"),
            Self::TurnHoldExceeded(detail) => f.write_str(detail),
        }
    }
}

impl std::error::Error for HygieneError {}

/// Python `str(value).lower()` for the JSON scalars config uses.
fn py_lower(value: &Value) -> String {
    match value {
        Value::Null => "none".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.to_lowercase(),
        other => other.to_string().to_lowercase(),
    }
}

/// PARITY: `str(_comp_cfg.get("enabled", True)).lower() in {"true", "1", "yes"}`.
fn config_enabled(value: &Value) -> bool {
    matches!(py_lower(value).as_str(), "true" | "1" | "yes")
}

/// Python `int(raw)` for JSON scalars: numbers truncate toward zero, numeric
/// strings parse as integers, bools are 1/0. Bad values are `None` so the
/// caller keeps the current value.
fn py_int(value: &Value) -> Option<i64> {
    match value {
        Value::Null => None,
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|n| i64::try_from(n).ok()))
            .or_else(|| {
                number
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .map(|n| n.trunc() as i64)
            }),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Python `float(raw)` for JSON scalars.
fn py_float(value: &Value) -> Option<f64> {
    match value {
        Value::Null => None,
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::Number(number) => number.as_f64().filter(|n| n.is_finite()),
        Value::String(text) => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
        _ => None,
    }
}

fn int_knob(data: &Map<String, Value>, key: &str, current: i64) -> i64 {
    match data.get(key).and_then(py_int) {
        Some(parsed) if parsed > 0 => parsed,
        _ => current,
    }
}

fn float_knob(data: &Map<String, Value>, key: &str, current: f64, allow_zero: bool) -> f64 {
    match data.get(key).and_then(py_float) {
        Some(parsed) if (if allow_zero { parsed >= 0.0 } else { parsed > 0.0 }) => parsed,
        _ => current,
    }
}

fn nonempty_str(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

/// PARITY: `_hmwa_hygiene_read_config` (upstream lines 52-92).
pub fn read_hygiene_config(settings: &mut HygieneSettings, data: &Value) {
    let Some(data) = data.as_object() else {
        return;
    };

    match data.get("model") {
        Some(Value::String(model)) => settings.model = model.clone(),
        Some(Value::Object(model_cfg)) => {
            settings.model = nonempty_str(model_cfg.get("default"))
                .or_else(|| nonempty_str(model_cfg.get("model")))
                .unwrap_or_else(|| settings.model.clone());
            if let Some(raw) = model_cfg.get("context_length") {
                if let Some(parsed) = py_int(raw) {
                    settings.config_context_length = Some(parsed);
                }
            }
            settings.provider = nonempty_str(model_cfg.get("provider"));
            settings.base_url = nonempty_str(model_cfg.get("base_url"));
        }
        _ => {}
    }

    let Some(comp) = data.get("compression").and_then(Value::as_object) else {
        return;
    };
    settings.compression_enabled = comp
        .get("enabled")
        .map(config_enabled)
        .unwrap_or(true);

    settings.hard_msg_limit = int_knob(comp, "hygiene_hard_message_limit", settings.hard_msg_limit as i64)
        as usize;
    settings.timeout_seconds = float_knob(comp, "hygiene_timeout_seconds", settings.timeout_seconds, false);
    settings.total_ceiling_seconds = float_knob(
        comp,
        "hygiene_total_ceiling_seconds",
        settings.total_ceiling_seconds,
        false,
    );
    // The ceiling can never be tighter than one idle window.
    settings.total_ceiling_seconds = settings.total_ceiling_seconds.max(settings.timeout_seconds);
    settings.max_turn_hold_seconds = float_knob(
        comp,
        "hygiene_max_turn_hold_seconds",
        settings.max_turn_hold_seconds,
        false,
    );
    settings.failure_cooldown_seconds = float_knob(
        comp,
        "hygiene_failure_cooldown_seconds",
        settings.failure_cooldown_seconds,
        true,
    );
}

/// PARITY: `_hygiene_turn_hold_budget` (upstream lines 102-110): only the hold
/// knob is read; no model or credential resolution is paid for.
pub fn turn_hold_budget(data: Option<&Value>) -> f64 {
    let mut settings = HygieneSettings::default();
    if let Some(data) = data {
        read_hygiene_config(&mut settings, data);
    }
    settings.max_turn_hold_seconds
}

/// Parse a raw gateway config file (upstream `_load_gateway_config` reads YAML).
pub fn parse_config(yaml: &str) -> Option<Value> {
    serde_yaml::from_str::<Value>(yaml).ok()
}

/// PARITY: `_hmwa_hygiene_settings` (upstream lines 112-167), fail-soft.
/// `clear_context_pin` is `should_clear_context_pin_async`; `custom_context`
/// is the `custom_providers` per-model fallback.
pub fn resolve_settings(
    data: Option<&Value>,
    runtime: Option<AgentRuntime>,
    clear_context_pin: bool,
    custom_context: Option<i64>,
) -> HygieneSettings {
    let mut settings = HygieneSettings::default();
    if let Some(data) = data {
        read_hygiene_config(&mut settings, data);
    }
    if let Some(runtime) = runtime {
        if !runtime.model.is_empty() {
            settings.model = runtime.model;
        }
        settings.provider = runtime.provider.or(settings.provider);
        settings.base_url = runtime.base_url.or(settings.base_url);
        settings.api_key = runtime.api_key;
    }

    if clear_context_pin
        || (settings.config_context_length.is_none()
            && settings.base_url.is_some()
            && custom_context.is_some())
    {
        // A route change clears the pin; otherwise the custom-provider value
        // becomes the context length (the pin stays None).
        settings.config_context_length = if clear_context_pin { None } else { custom_context };
    }

    settings
}

/// PARITY: `get_model_context_length_async` consumers in `_hmwa_hygiene_plan`
/// (upstream lines 172-179): compress at 85%, warn at 95%.
pub fn compression_thresholds(context_length: i64, threshold_pct: f64) -> (i64, i64) {
    (
        (context_length as f64 * threshold_pct) as i64,
        (context_length as f64 * WARN_FRACTION) as i64,
    )
}

/// PARITY: the token-source selection in `_hmwa_hygiene_plan` (lines 181-198).
pub fn resolve_token_count(
    last_prompt_tokens: i64,
    anchor: Option<i64>,
    estimate: i64,
) -> (i64, TokenSource) {
    if last_prompt_tokens > 0 {
        (last_prompt_tokens, TokenSource::Actual)
    } else if let Some(anchor) = anchor {
        (anchor, TokenSource::Anchored)
    } else {
        (estimate, TokenSource::Estimated)
    }
}

/// PARITY: `_hmwa_hygiene_plan` (upstream lines 169-238). `cooldown_remaining`
/// and `in_flight` are only consulted once a threshold fires.
pub fn make_plan(
    settings: &HygieneSettings,
    context_length: i64,
    msg_count: usize,
    tokens: (i64, TokenSource),
    cooldown_remaining: Option<f64>,
    in_flight: bool,
) -> HygienePlan {
    let (compress_threshold, warn_threshold) =
        compression_thresholds(context_length, settings.threshold_pct);
    let (approx_tokens, _source) = tokens;
    let mut needs = approx_tokens >= compress_threshold
        || msg_count >= settings.hard_msg_limit;

    if needs && cooldown_remaining.is_some_and(|remaining| remaining > 0.0) {
        log::info!(
            "Session hygiene: skipping compression; previous failure cooldown active"
        );
        needs = false;
    }
    if needs && in_flight {
        log::info!("Session hygiene: skipping compression; another compression is already in flight");
        needs = false;
    }

    HygienePlan {
        needs_compress: needs,
        approx_tokens,
        msg_count,
        warn_token_threshold: warn_threshold,
    }
}

/// PARITY: `effective_ceiling` (upstream line 60-64 of
/// `agent/conversation_compression_deadline.py`): a moved fence deadline wins.
pub fn effective_ceiling(fence: &FenceState, ceiling: f64, wait_started: f64) -> f64 {
    match fence.deadline_monotonic {
        Some(deadline) => ceiling.max(deadline - wait_started),
        None => ceiling,
    }
}

/// PARITY: `hygiene_wait_should_extend` (`gateway/run.py` lines 284-293).
pub fn hygiene_wait_should_extend(
    idle: f64,
    timeout: f64,
    waited: f64,
    ceiling: f64,
    fence_cancelled: bool,
) -> bool {
    !fence_cancelled && idle < timeout && waited < ceiling
}

/// The commit fence as the wait seam sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FenceState {
    pub is_cancelled: bool,
    pub commit_in_flight: bool,
    pub deadline_monotonic: Option<f64>,
    pub deadline_exceeded: bool,
    pub progress_observed: bool,
    pub commit_watermark_fenced: bool,
    pub seconds_since_progress: f64,
}

impl Default for FenceState {
    fn default() -> Self {
        Self {
            is_cancelled: false,
            commit_in_flight: false,
            deadline_monotonic: None,
            deadline_exceeded: false,
            progress_observed: false,
            commit_watermark_fenced: false,
            seconds_since_progress: 0.0,
        }
    }
}

/// PARITY: the slice and timeout decisions inside
/// `_hmwa_hygiene_wait_for_summary` (upstream lines 248-296).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaitAction {
    Wait(f64),
    TurnHoldExceeded(f64),
    TimedOut,
}

/// PARITY: upstream lines 249-263, the slice before one short poll.
pub fn next_wait_action(
    now: f64,
    wait_started: f64,
    fence: &FenceState,
    settings: &HygieneSettings,
) -> WaitAction {
    if fence.is_cancelled {
        return WaitAction::TimedOut;
    }
    let waited = now - wait_started;
    let ceiling = effective_ceiling(fence, settings.total_ceiling_seconds, wait_started);
    let idle_left = (settings.timeout_seconds - fence.seconds_since_progress).max(MIN_WAIT_SLICE);
    let mut slice = idle_left.min((ceiling - waited).max(MIN_WAIT_SLICE));
    let hold_remaining = settings.max_turn_hold_seconds - waited;
    slice = if hold_remaining <= 0.0 {
        MIN_WAIT_SLICE
    } else {
        slice.min(hold_remaining.max(MIN_WAIT_SLICE))
    };
    WaitAction::Wait(slice.min(MAX_WAIT_SLICE))
}

/// PARITY: upstream lines 266-296, the decision after a slice times out.
pub fn after_wait_timeout(
    now: f64,
    wait_started: f64,
    fence: &FenceState,
    settings: &HygieneSettings,
    slice: f64,
    idle_left: f64,
) -> WaitAction {
    if fence.is_cancelled {
        return WaitAction::TimedOut;
    }
    let waited = now - wait_started;
    let ceiling = effective_ceiling(fence, settings.total_ceiling_seconds, wait_started);
    if waited >= settings.max_turn_hold_seconds {
        return WaitAction::TurnHoldExceeded(waited);
    }
    if hygiene_wait_should_extend(
        fence.seconds_since_progress,
        settings.timeout_seconds,
        waited,
        ceiling,
        fence.is_cancelled,
    ) {
        if slice >= idle_left - EXTENSION_EPSILON {
            log::info!("Session hygiene: summary still streaming; extending wait");
        }
        return WaitAction::Wait(slice);
    }
    WaitAction::TimedOut
}

/// The worker's answer for one short poll.
#[derive(Debug, Clone, PartialEq)]
pub enum PollResult {
    Pending,
    Ready(Vec<Value>),
}

/// The detached compressor as the wait loop sees it. `poll_slice` advances the
/// host's clock or stream state for `slice` seconds and returns the summary if
/// it finished inside that slice.
pub trait HygieneWorker {
    fn now(&self) -> f64;
    fn fence(&self) -> FenceState;
    fn poll_slice(&mut self, slice: f64) -> PollResult;
}

/// PARITY: `_hmwa_hygiene_wait_for_summary`, driven through [`HygieneWorker`].
pub fn wait_for_summary<W: HygieneWorker>(
    worker: &mut W,
    settings: &HygieneSettings,
    wait_started: f64,
) -> Result<Vec<Value>, HygieneError> {
    loop {
        let now = worker.now();
        let fence = worker.fence();
        let slice = match next_wait_action(now, wait_started, &fence, settings) {
            WaitAction::Wait(slice) => slice,
            WaitAction::TurnHoldExceeded(waited) => {
                return Err(HygieneError::TurnHoldExceeded(format!(
                    "turn-hold budget {:.1}s elapsed after {:.1}s",
                    settings.max_turn_hold_seconds, waited
                )))
            }
            WaitAction::TimedOut => return Err(HygieneError::TimedOut),
        };
        let idle_left =
            (settings.timeout_seconds - fence.seconds_since_progress).max(MIN_WAIT_SLICE);
        match worker.poll_slice(slice) {
            PollResult::Ready(compressed) => return Ok(compressed),
            PollResult::Pending => {
                let now = worker.now();
                let fence = worker.fence();
                match after_wait_timeout(
                    now,
                    wait_started,
                    &fence,
                    settings,
                    slice,
                    idle_left,
                ) {
                    WaitAction::Wait(_) => continue,
                    WaitAction::TurnHoldExceeded(waited) => {
                        return Err(HygieneError::TurnHoldExceeded(format!(
                            "turn-hold budget {:.1}s elapsed after {:.1}s",
                            settings.max_turn_hold_seconds, waited
                        )))
                    }
                    WaitAction::TimedOut => return Err(HygieneError::TimedOut),
                }
            }
        }
    }
}

/// PARITY: `_hmwa_hygiene_cancel_or_adopt` (upstream lines 298-316).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelDecision {
    Retry,
    Cancelled,
    Adopt,
}

pub fn cancel_decision(fence: &FenceState, try_cancel: Option<bool>) -> CancelDecision {
    if fence.commit_in_flight {
        return CancelDecision::Adopt;
    }
    match try_cancel {
        None => CancelDecision::Retry,
        Some(true) => CancelDecision::Cancelled,
        Some(false) => CancelDecision::Adopt,
    }
}

/// PARITY: `CANCEL_POLL_SECONDS` inside `_hmwa_hygiene_cancel_or_adopt`.
pub fn cancel_poll_seconds() -> f64 {
    CANCEL_POLL_SECONDS
}

/// PARITY: `_hygiene_cooldown_for_failure` (upstream lines 119-154 of
/// `gateway/run.py`): streak 1/2/3+ maps to x1/x3/x9, capped at one hour.
pub fn cooldown_for_failure(streak: i64, base_seconds: f64) -> f64 {
    let index = (streak.max(1) as usize).min(COOLDOWN_MULTIPLIERS.len()) - 1;
    (base_seconds * COOLDOWN_MULTIPLIERS[index]).min(COOLDOWN_MAX_SECONDS)
}

/// PARITY: `compression_made_progress` (`agent/turn_context.py` lines 414-429).
pub fn compression_made_progress(
    orig_len: usize,
    new_len: usize,
    orig_tokens: i64,
    new_tokens: i64,
) -> bool {
    new_len < orig_len || (orig_tokens > 0 && (new_tokens as f64) < (orig_tokens as f64) * 0.95)
}

/// PARITY: `hygiene_compaction_recovered` (upstream lines 175-192).
pub fn hygiene_compaction_recovered(
    aborted: bool,
    rotated: bool,
    in_place: bool,
    msg_count: usize,
    new_count: usize,
    approx_tokens: i64,
    new_tokens: i64,
) -> bool {
    if aborted || !(rotated || in_place) {
        return false;
    }
    compression_made_progress(msg_count, new_count, approx_tokens, new_tokens)
}

/// PARITY: `hygiene_no_commit_reason` (`gateway/run_turn.py` lines 120-141).
/// Read the per-attempt signals in the same order: a DB-less agent is only one
/// of several reasons a session id stayed unchanged.
pub fn no_commit_reason(signals: &CompressionSignals) -> String {
    if !signals.attempt_recorded {
        return "compression did not run".to_string();
    }
    if signals.skipped_due_to_lock.is_some() {
        return "attempt skipped: compression lease held by another process".to_string();
    }
    if let Some(blocked) = &signals.blocked_transient {
        if !blocked.is_empty() {
            return format!("attempt blocked: {blocked}");
        }
    }
    if signals.last_attempt_in_place.is_none() {
        let detail = if signals.last_compression_timed_out {
            "summary timed out"
        } else {
            "aborted before commit"
        };
        return match &signals.summary_warning {
            Some(warning) if !warning.is_empty() => {
                format!("attempt {detail}: {warning}")
            }
            _ => format!("attempt {detail}"),
        };
    }
    if !signals.has_session_db {
        return "no session_db on the hygiene agent".to_string();
    }
    "in-place commit did not complete".to_string()
}

/// Per-attempt signals set by the compressor for the adopt step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompressionSignals {
    pub session_id: String,
    pub last_compaction_in_place: bool,
    pub last_compress_aborted: bool,
    pub last_summary_error: Option<String>,
    pub last_aux_model_failure_model: Option<String>,
    pub last_aux_model_failure_error: Option<String>,
    pub attempt_recorded: bool,
    pub last_attempt_in_place: Option<bool>,
    pub skipped_due_to_lock: Option<String>,
    pub blocked_transient: Option<String>,
    pub last_compression_timed_out: bool,
    pub summary_warning: Option<String>,
    pub has_session_db: bool,
}

/// PARITY: `bound_model_input_without_hygiene` (`gateway/run_turn.py` lines
/// 94-117). Keeps the setup head and newest tail, never starts the tail on an
/// orphan tool result, and never mutates the source transcript.
pub fn bound_model_input_without_hygiene(history: &[Value], limit: usize) -> Vec<Value> {
    if history.len() <= limit {
        return history.to_vec();
    }
    let mut head_end = 0;
    while head_end < history.len()
        && history[head_end]
            .get("role")
            .and_then(Value::as_str)
            .is_some_and(|role| HYGIENE_SETUP_ROLES.contains(&role))
    {
        head_end += 1;
    }
    head_end = head_end.min(limit.saturating_sub(1));
    let mut tail_start = history.len() - (limit - head_end);
    while tail_start < history.len()
        && history[tail_start]
            .get("role")
            .and_then(Value::as_str)
            == Some("tool")
    {
        tail_start += 1;
    }
    let mut bounded = Vec::with_capacity(head_end + history.len() - tail_start);
    bounded.extend_from_slice(&history[..head_end]);
    bounded.extend_from_slice(&history[tail_start..]);
    bounded
}

/// PARITY: `codex_app_server_auto` resolution in
/// `_hmwa_hygiene_codex_compaction` (upstream lines 661-664) plus the mode
/// normalization in `run_codex_hygiene_compaction`.
pub fn codex_auto_mode(data: Option<&Value>) -> String {
    let configured = data
        .and_then(Value::as_object)
        .and_then(|data| data.get("compression"))
        .and_then(Value::as_object)
        .and_then(|comp| comp.get("codex_app_server_auto"))
        .and_then(|value| nonempty_str(Some(value)))
        .unwrap_or_else(|| "native".to_string())
        .to_lowercase();
    if matches!(configured.as_str(), "native" | "hermes" | "off") {
        configured
    } else {
        "native".to_string()
    }
}

/// PARITY: the `_hyg_msgs` filter in `_hmwa_run_session_hygiene` (line 815).
pub fn compression_messages(history: &[Value]) -> Vec<Value> {
    history
        .iter()
        .filter(|message| {
            matches!(
                message.get("role").and_then(Value::as_str),
                Some("user") | Some("assistant") | Some("tool")
            )
        })
        .cloned()
        .collect()
}

/// PARITY: `task_id=session_entry.session_id or "default"` in the detached and
/// codex compression submissions.
pub fn compression_task_id(session_id: &str) -> &str {
    if session_id.is_empty() {
        "default"
    } else {
        session_id
    }
}

/// PARITY: the result of `_hmwa_hygiene_adopt_transcript` (lines 509-594).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Adoption {
    pub rotated: bool,
    pub in_place: bool,
    pub new_count: usize,
    pub new_tokens: i64,
}

/// I/O seam of the adopt step: token estimate, durable child write, and the
/// session/lease rebinding that follows a successful rotation.
pub trait AdoptSink {
    fn estimate_tokens(&self, messages: &[Value]) -> i64;
    fn persist_rotated_child(&self, old_id: &str, new_id: &str, compressed: &[Value]) -> bool;
    fn on_rotated(&self, old_id: &str, new_id: &str);
}

/// Inputs of one adopt step, bundled to keep the call site short.
pub struct AdoptContext {
    pub plan: HygienePlan,
    pub signals: CompressionSignals,
    pub history: Vec<Value>,
    pub compressed: Vec<Value>,
}

/// PARITY: `_hmwa_hygiene_adopt_transcript` (upstream lines 509-594). The
/// write-before-repoint order and the anti-growth guard are both load-bearing:
/// a failed child write leaves the live session on the original id.
pub fn adopt_transcript<S: AdoptSink>(
    attempt: &mut Attempt,
    entry: &mut SessionEntry,
    context: AdoptContext,
    sink: &S,
) -> Adoption {
    let mut rotated = context.signals.session_id != entry.session_id;
    let mut in_place = context.signals.last_compaction_in_place;
    let mut compressed = context.compressed;

    let in_tokens = sink.estimate_tokens(&context.history);
    let out_tokens = sink.estimate_tokens(&compressed);
    if rotated && out_tokens > in_tokens {
        log::warn!(
            "Gateway hygiene compression would grow the transcript; keeping the original"
        );
        rotated = false;
        compressed = context.history.clone();
    }

    if rotated {
        if !sink.persist_rotated_child(&entry.session_id, &context.signals.session_id, &compressed) {
            log::error!("Session hygiene: failed to persist the compressed transcript; keeping the live entry");
            rotated = false;
            in_place = false;
        } else {
            let old_id = entry.session_id.clone();
            entry.session_id = context.signals.session_id.clone();
            sink.on_rotated(&old_id, &entry.session_id);
        }
    }

    let (new_count, new_tokens) = if rotated || in_place {
        entry.last_prompt_tokens = 0;
        attempt.history = compressed;
        attempt.published = true;
        let count = attempt.history.len();
        (count, sink.estimate_tokens(&attempt.history))
    } else {
        log::warn!(
            "Gateway hygiene compression did not rotate or compact in place ({})",
            no_commit_reason(&context.signals)
        );
        (context.plan.msg_count, context.plan.approx_tokens)
    };

    log::info!(
        "Session hygiene: compressed {} → {} msgs",
        context.plan.msg_count,
        new_count
    );
    if new_tokens >= context.plan.warn_token_threshold {
        log::warn!("Session hygiene: still large after compression");
    }
    Adoption {
        rotated,
        in_place,
        new_count,
        new_tokens,
    }
}

/// PARITY: the branch decisions in `_hmwa_hygiene_apply_result` (lines 596-651)
/// and `_hmwa_hygiene_on_turn_hold` / `_on_timeout` / `_on_unwind`.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyOutcome {
    pub reset_streak: bool,
    pub cooldown_seconds: Option<f64>,
    pub cooldown_reason: Option<String>,
    pub stamp: Option<&'static str>,
    pub notice: Option<Notice>,
}

/// Notice keys are i18n keys; the owning delivery layer resolves them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    TurnHoldDeferred,
    Timeout { total_exhausted: bool },
    Abort,
    AuxModelFailure,
}

/// PARITY: the turn-hold handler (upstream lines 350-430). A watermark-fenced
/// worker keeps commit admission; without the fence it must be cancelled.
pub fn turn_hold_outcome(
    fence: &FenceState,
    adopted: bool,
    session_id: &str,
) -> ApplyOutcome {
    let keep_admission = fence.commit_watermark_fenced && !fence.is_cancelled;
    if keep_admission || adopted {
        return ApplyOutcome {
            reset_streak: false,
            cooldown_seconds: None,
            cooldown_reason: None,
            stamp: Some("AGENT_COMPRESSION_TURNHOLD"),
            notice: Some(Notice::TurnHoldDeferred),
        };
    }
    ApplyOutcome {
        reset_streak: false,
        cooldown_seconds: Some(HYGIENE_TURNHOLD_RETRY_SECONDS),
        cooldown_reason: Some(format!(
            "hygiene compression deferred for {session_id}: turn-hold budget expired while the summary was still streaming"
        )),
        stamp: Some("AGENT_COMPRESSION_TURNHOLD"),
        notice: Some(Notice::TurnHoldDeferred),
    }
}

/// PARITY: the timeout handler (upstream lines 432-489). `retain_lock` tells
/// the host to keep the compression lease until the worker exits.
pub fn timeout_outcome(
    fence: &FenceState,
    adopted: bool,
    failure_cooldown_seconds: f64,
    session_id: &str,
) -> (ApplyOutcome, bool) {
    let retain_lock = fence.deadline_exceeded;
    if adopted {
        return (
            ApplyOutcome {
                reset_streak: false,
                cooldown_seconds: None,
                cooldown_reason: None,
                stamp: None,
                notice: None,
            },
            retain_lock,
        );
    }
    let reason = if fence.is_cancelled {
        "session hygiene compression cancelled at commit fence"
    } else if fence.deadline_exceeded {
        "session hygiene compression total ceiling exhausted"
    } else {
        "session hygiene compression timed out with no output from the summary model"
    };
    let seconds = if fence.is_cancelled {
        None
    } else if failure_cooldown_seconds >= 0.0 {
        Some(failure_cooldown_seconds)
    } else {
        None
    };
    (
        ApplyOutcome {
            reset_streak: false,
            cooldown_seconds: seconds,
            cooldown_reason: Some(format!("{reason} for {session_id}")),
            stamp: Some("AGENT_COMPRESSION_TIMEOUT"),
            notice: if fence.is_cancelled {
                None
            } else {
                Some(Notice::Timeout {
                    total_exhausted: fence.deadline_exceeded,
                })
            },
        },
        retain_lock,
    )
}

/// PARITY: the unwind handler (upstream lines 491-507): revoke commit
/// admission before the host unwinds, and record a cooldown without a notice.
pub fn unwind_outcome(
    failure_cooldown_seconds: f64,
    session_id: &str,
) -> ApplyOutcome {
    ApplyOutcome {
        reset_streak: false,
        cooldown_seconds: if failure_cooldown_seconds >= 0.0 {
            Some(failure_cooldown_seconds)
        } else {
            None
        },
        cooldown_reason: Some(format!(
            "session hygiene compression cancelled at commit fence for {session_id}"
        )),
        stamp: None,
        notice: None,
    }
}

/// PARITY: `_hmwa_hygiene_apply_result` (upstream lines 596-651).
pub fn apply_result_outcome(
    signals: &CompressionSignals,
    plan: &HygienePlan,
    adoption: &Adoption,
    fence_cancelled: bool,
    failure_cooldown_seconds: f64,
) -> ApplyOutcome {
    let fence_noop = fence_cancelled && !adoption.rotated && !adoption.in_place;
    let aborted = signals.last_compress_aborted || fence_noop;
    if aborted {
        let reason = if fence_noop {
            "session hygiene compression cancelled at commit fence".to_string()
        } else {
            signals
                .last_summary_error
                .clone()
                .unwrap_or_else(|| "gateway.shared.unknown_error".to_string())
        };
        return ApplyOutcome {
            reset_streak: false,
            cooldown_seconds: if failure_cooldown_seconds >= 0.0 {
                Some(failure_cooldown_seconds)
            } else {
                None
            },
            cooldown_reason: Some(reason),
            stamp: Some("AGENT_COMPRESSION_COOLDOWN"),
            notice: if fence_noop { None } else { Some(Notice::Abort) },
        };
    }

    let mut outcome = ApplyOutcome {
        reset_streak: recovery_after_adoption(signals, plan, adoption),
        cooldown_seconds: None,
        cooldown_reason: None,
        stamp: None,
        notice: None,
    };
    if signals.last_aux_model_failure_model.is_some() {
        outcome.notice = Some(Notice::AuxModelFailure);
    }
    outcome
}

/// Token-aware recovery check, PARITY: the `hygiene_compaction_recovered(...)`
/// call inside `_hmwa_hygiene_apply_result` (lines 619-623).
pub fn recovery_after_adoption(
    signals: &CompressionSignals,
    plan: &HygienePlan,
    adoption: &Adoption,
) -> bool {
    let aborted = signals.last_compress_aborted;
    hygiene_compaction_recovered(
        aborted,
        adoption.rotated,
        adoption.in_place,
        plan.msg_count,
        adoption.new_count,
        plan.approx_tokens,
        adoption.new_tokens,
    )
}

/// One detached attempt as the turn-level flow sees it.
pub struct DetachContext<'a> {
    pub settings: &'a HygieneSettings,
    pub plan: &'a HygienePlan,
    pub history: &'a [Value],
    pub messages: &'a [Value],
    pub runtime: &'a AgentRuntime,
    pub entry: &'a SessionEntry,
    pub session_key: &'a str,
    pub source: &'a str,
}

/// Host seams for the turn-level flow. Upstream reads config, store and agent
/// runtime from `self`; here the caller supplies those reads.
pub trait HygieneFlow {
    fn settings(&self, source: &str, session_key: &str) -> HygieneSettings;
    fn plan(
        &self,
        settings: &HygieneSettings,
        history: &[Value],
        entry: &SessionEntry,
    ) -> HygienePlan;
    fn runtime(
        &self,
        source: &str,
        session_key: &str,
        settings: &HygieneSettings,
    ) -> AgentRuntime;
    fn codex_compaction(
        &self,
        settings: &HygieneSettings,
        plan: &HygienePlan,
        history: &[Value],
        runtime: &AgentRuntime,
    );
    fn detached_attempt(
        &self,
        context: &DetachContext<'_>,
        attempt: &mut Attempt,
    ) -> Result<(), HygieneError>;
}

/// PARITY: `_hmwa_run_session_hygiene` (upstream lines 784-833). Returns the
/// transcript the turn must continue with: a landed compression is byte-
/// identical to what the compressor published; every miss is fail-closed
/// payload-bound, never the full uncompressed transcript.
pub fn run_session_hygiene<F: HygieneFlow>(
    flow: &F,
    source: &str,
    session_key: &str,
    history: &[Value],
    entry: &SessionEntry,
) -> Vec<Value> {
    if history.len() < 4 {
        return history.to_vec();
    }
    let settings = flow.settings(source, session_key);
    if !settings.compression_enabled {
        return bound_model_input_without_hygiene(history, settings.hard_msg_limit);
    }
    let plan = flow.plan(&settings, history, entry);
    if !plan.needs_compress {
        return bound_model_input_without_hygiene(history, settings.hard_msg_limit);
    }

    let mut attempt = Attempt {
        history: history.to_vec(),
        published: false,
    };
    let runtime = flow.runtime(source, session_key, &settings);
    if runtime.api_mode.eq_ignore_ascii_case("codex_app_server") {
        flow.codex_compaction(&settings, &plan, history, &runtime);
    } else if runtime.api_key.as_deref().is_some_and(|key| !key.is_empty()) {
        let messages = compression_messages(history);
        if messages.len() >= 4 {
            let context = DetachContext {
                settings: &settings,
                plan: &plan,
                history,
                messages: &messages,
                runtime: &runtime,
                entry,
                session_key,
                source,
            };
            match flow.detached_attempt(&context, &mut attempt) {
                Ok(()) => {}
                Err(HygieneError::TurnHoldExceeded(_)) => {
                    log::info!("Session hygiene turn-hold deferred; continuing without compression");
                }
                Err(HygieneError::TimedOut) => {
                    log::warn!("Session hygiene auto-compress failed; continuing without compression");
                }
            }
        }
    }

    if attempt.published {
        attempt.history
    } else {
        bound_model_input_without_hygiene(history, settings.hard_msg_limit)
    }
}
