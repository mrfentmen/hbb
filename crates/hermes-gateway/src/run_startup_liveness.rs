//! Gateway loop liveness guard startup.
//!
//! PARITY: `gateway/run_startup_liveness.py` @ a6d60ed (whole module).
//!
//! Translation note: upstream arms an asyncio selector timer and a daemon
//! watchdog thread through late imports. This crate has no runtime yet, so
//! the port owns the startup policy: install the session-db loop guard with
//! the user config, decide which guards are missing, and hand resolved
//! watchdog parameters to the runner's real implementations through
//! [`LivenessRuntime`]. No timer, watchdog, or guard handle is fabricated
//! here; the opt-out and failure paths are the behavior under test upstream.

use std::path::Path;

use hermes_constants::get_hermes_home;
use serde_yaml::Value;

/// PARITY: `DEFAULT_LOOP_FLOOR_TIMER_INTERVAL_S` in
/// `gateway/shutdown_watchdog.py`.
pub const DEFAULT_LOOP_FLOOR_TIMER_INTERVAL_S: f64 = 5.0;
/// PARITY: `DEFAULT_LOOP_WATCHDOG_INTERVAL_S` in `gateway/shutdown_watchdog.py`.
pub const DEFAULT_LOOP_WATCHDOG_INTERVAL_S: f64 = 30.0;
/// PARITY: `DEFAULT_LOOP_WATCHDOG_TIMEOUT_S` in `gateway/shutdown_watchdog.py`.
pub const DEFAULT_LOOP_WATCHDOG_TIMEOUT_S: f64 = 10.0;
/// PARITY: `DEFAULT_LOOP_WATCHDOG_MAX_STRIKES` in `gateway/shutdown_watchdog.py`.
pub const DEFAULT_LOOP_WATCHDOG_MAX_STRIKES: i64 = 3;

/// Upstream `logging.getLogger("gateway.run")`.
pub const LOG_TARGET: &str = "gateway.run";
/// PARITY: message passed to `_log_suppressed` for the floor timer.
pub const FLOOR_TIMER_ARM_FAILURE_LOG: &str = "Failed to arm gateway loop floor timer";
/// PARITY: message logged when the watchdog cannot start.
pub const WATCHDOG_START_FAILURE_LOG: &str = "Failed to start gateway loop liveness watchdog";

/// The `self.config` attributes read by `start_loop_liveness_guards`.
/// `GatewayConfig` has already coerced and clamped the loaded values; the
/// defaults are the `getattr` fallbacks for `config=None` test paths.
#[derive(Debug, Clone, PartialEq)]
pub struct LoopLivenessConfig {
    pub loop_watchdog: bool,
    pub probe_interval_s: f64,
    pub probe_timeout_s: f64,
    pub max_strikes: i64,
}

impl Default for LoopLivenessConfig {
    fn default() -> Self {
        Self {
            loop_watchdog: true,
            probe_interval_s: DEFAULT_LOOP_WATCHDOG_INTERVAL_S,
            probe_timeout_s: DEFAULT_LOOP_WATCHDOG_TIMEOUT_S,
            max_strikes: DEFAULT_LOOP_WATCHDOG_MAX_STRIKES,
        }
    }
}

fn yaml_float(value: Option<&Value>, default: f64) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
        _ => default,
    }
}

fn yaml_int(value: Option<&Value>, default: i64) -> i64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().map(|n| n as i64).unwrap_or(default),
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .map(|n| n as i64)
            .unwrap_or(default),
        _ => default,
    }
}

impl LoopLivenessConfig {
    /// Read the `gateway` section of a YAML config, applying the same
    /// fallback defaults as the upstream `getattr` calls. Bools are only
    /// accepted as YAML bools, matching `GatewayConfig`'s coercion.
    pub fn from_gateway_value(value: Option<&Value>) -> Self {
        Self {
            loop_watchdog: value
                .and_then(|v| v.get("loop_watchdog"))
                .and_then(Value::as_bool)
                .unwrap_or(true),
            probe_interval_s: yaml_float(
                value.and_then(|v| v.get("loop_watchdog_probe_interval_s")),
                DEFAULT_LOOP_WATCHDOG_INTERVAL_S,
            ),
            probe_timeout_s: yaml_float(
                value.and_then(|v| v.get("loop_watchdog_probe_timeout_s")),
                DEFAULT_LOOP_WATCHDOG_TIMEOUT_S,
            ),
            max_strikes: yaml_int(
                value.and_then(|v| v.get("loop_watchdog_max_strikes")),
                DEFAULT_LOOP_WATCHDOG_MAX_STRIKES,
            ),
        }
    }
}

/// PARITY: the keyword arguments passed to `start_loop_liveness_watchdog`.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchdogParams {
    pub probe_interval_s: f64,
    pub probe_timeout_s: f64,
    pub max_strikes: i64,
}

impl From<&LoopLivenessConfig> for WatchdogParams {
    fn from(config: &LoopLivenessConfig) -> Self {
        Self {
            probe_interval_s: config.probe_interval_s,
            probe_timeout_s: config.probe_timeout_s,
            max_strikes: config.max_strikes,
        }
    }
}

/// The three late-imported collaborators plus the debug logger. A real
/// gateway runner implements this with its timer, watchdog thread, and
/// session-db guard installer; the module itself keeps no fake fallback.
pub trait LivenessRuntime {
    type Timer;
    type Watchdog;

    fn install_from_config(&self, user_config: &Value);
    fn arm_floor_timer(&self) -> Result<Self::Timer, ()>;
    fn is_alive(&self, watchdog: &Self::Watchdog) -> bool;
    fn start_watchdog(&self, params: WatchdogParams) -> Result<Self::Watchdog, ()>;
    fn debug(&self, message: &str);
}

/// PARITY: the `_loop_floor_timer_handle` and `_loop_liveness_watchdog`
/// attributes on the Python gateway owner.
#[derive(Debug, Default)]
pub struct LoopLivenessState<T, W> {
    pub loop_floor_timer_handle: Option<T>,
    pub loop_liveness_watchdog: Option<W>,
}

/// PARITY: `_load_gateway_config()`'s user config file. Missing, unreadable,
/// or invalid YAML stays null, like the readiness probe's config read.
pub fn load_user_config_at(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_yaml::from_str::<Value>(&raw).ok())
        .unwrap_or(Value::Null)
}

/// User config from `HERMES_HOME/config.yaml`, passed to
/// `install_from_config` before any watchdog decision.
pub fn load_user_config() -> Value {
    load_user_config_at(&get_hermes_home().join("config.yaml"))
}

/// PARITY: `start_loop_liveness_guards` (upstream lines 14-47).
///
/// The session-db guard is installed first even when the watchdog is
/// disabled. A present floor timer is never re-armed; a live watchdog is
/// never restarted. Both startup failures are swallowed at DEBUG.
pub fn start_loop_liveness_guards<R: LivenessRuntime>(
    state: &mut LoopLivenessState<R::Timer, R::Watchdog>,
    config: Option<&LoopLivenessConfig>,
    user_config: &Value,
    runtime: &R,
) {
    runtime.install_from_config(user_config);

    let fallback = LoopLivenessConfig::default();
    let config = config.unwrap_or(&fallback);
    if !config.loop_watchdog {
        return;
    }

    if state.loop_floor_timer_handle.is_none() {
        match runtime.arm_floor_timer() {
            Ok(timer) => state.loop_floor_timer_handle = Some(timer),
            Err(()) => runtime.debug(FLOOR_TIMER_ARM_FAILURE_LOG),
        }
    }

    let needs_watchdog = state
        .loop_liveness_watchdog
        .as_ref()
        .is_none_or(|watchdog| !runtime.is_alive(watchdog));
    if needs_watchdog {
        match runtime.start_watchdog(WatchdogParams::from(config)) {
            Ok(watchdog) => state.loop_liveness_watchdog = Some(watchdog),
            Err(()) => runtime.debug(WATCHDOG_START_FAILURE_LOG),
        }
    }
}
