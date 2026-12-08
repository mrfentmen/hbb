//! Parity tests for `gateway/run_startup_liveness.py` @ a6d60ed, mirroring
//! `tests/gateway/test_loop_guard_cleanup_parity.py` and
//! `tests/gateway/test_sessiondb_loop_guard.py`. The Python tests monkeypatch
//! late imports; here the test runtime records the calls instead.

use std::cell::{Cell, RefCell};

use hermes_gateway::run_startup_liveness::{
    load_user_config_at, start_loop_liveness_guards, LoopLivenessConfig, LoopLivenessState,
    LivenessRuntime, WatchdogParams, DEFAULT_LOOP_FLOOR_TIMER_INTERVAL_S,
    DEFAULT_LOOP_WATCHDOG_INTERVAL_S, DEFAULT_LOOP_WATCHDOG_MAX_STRIKES,
    DEFAULT_LOOP_WATCHDOG_TIMEOUT_S, FLOOR_TIMER_ARM_FAILURE_LOG, LOG_TARGET,
    WATCHDOG_START_FAILURE_LOG,
};
use serde_yaml::Value;

#[derive(Default)]
struct RecordingRuntime {
    installed: RefCell<Vec<Value>>,
    timers_armed: Cell<usize>,
    watchdogs: RefCell<Vec<WatchdogParams>>,
    alive: Cell<bool>,
    fail_timer: Cell<bool>,
    fail_watchdog: Cell<bool>,
    debug: RefCell<Vec<String>>,
}

impl LivenessRuntime for RecordingRuntime {
    type Timer = &'static str;
    type Watchdog = &'static str;

    fn install_from_config(&self, user_config: &Value) {
        self.installed.borrow_mut().push(user_config.clone());
    }

    fn arm_floor_timer(&self) -> Result<Self::Timer, ()> {
        self.timers_armed.set(self.timers_armed.get() + 1);
        if self.fail_timer.get() {
            Err(())
        } else {
            Ok("timer")
        }
    }

    fn is_alive(&self, _watchdog: &Self::Watchdog) -> bool {
        self.alive.get()
    }

    fn start_watchdog(&self, params: WatchdogParams) -> Result<Self::Watchdog, ()> {
        if self.fail_watchdog.get() {
            Err(())
        } else {
            self.watchdogs.borrow_mut().push(params);
            Ok("watchdog")
        }
    }

    fn debug(&self, message: &str) {
        self.debug.borrow_mut().push(message.to_string());
    }
}

#[test]
fn disabled_watchdog_still_installs_sessiondb_guard() {
    let config = LoopLivenessConfig {
        loop_watchdog: false,
        ..LoopLivenessConfig::default()
    };
    let user: Value = serde_yaml::from_str("gateway:\n  sessiondb_loop_guard: warn\n").unwrap();
    let runtime = RecordingRuntime::default();
    let mut state = LoopLivenessState::default();

    start_loop_liveness_guards(&mut state, Some(&config), &user, &runtime);

    assert_eq!(*runtime.installed.borrow(), vec![user]);
    assert_eq!(runtime.timers_armed.get(), 0);
    assert!(runtime.watchdogs.borrow().is_empty());
    assert!(state.loop_floor_timer_handle.is_none());
    assert!(state.loop_liveness_watchdog.is_none());
}

#[test]
fn default_config_arms_both_missing_guards_once() {
    let runtime = RecordingRuntime::default();
    let mut state = LoopLivenessState::default();
    let user = Value::Null;

    start_loop_liveness_guards(&mut state, None, &user, &runtime);

    assert_eq!(runtime.timers_armed.get(), 1);
    assert_eq!(
        *runtime.watchdogs.borrow(),
        vec![WatchdogParams {
            probe_interval_s: DEFAULT_LOOP_WATCHDOG_INTERVAL_S,
            probe_timeout_s: DEFAULT_LOOP_WATCHDOG_TIMEOUT_S,
            max_strikes: DEFAULT_LOOP_WATCHDOG_MAX_STRIKES,
        }]
    );
    assert_eq!(state.loop_floor_timer_handle, Some("timer"));
    assert_eq!(state.loop_liveness_watchdog, Some("watchdog"));

    runtime.alive.set(true);
    start_loop_liveness_guards(&mut state, None, &user, &runtime);
    assert_eq!(runtime.timers_armed.get(), 1);
    assert_eq!(runtime.watchdogs.borrow().len(), 1);
}

#[test]
fn dead_watchdog_restarts_with_config_values_but_timer_is_kept() {
    let gateway: Value = serde_yaml::from_str(
        "loop_watchdog: true\n\
         loop_watchdog_probe_interval_s: 7.5\n\
         loop_watchdog_probe_timeout_s: 2.5\n\
         loop_watchdog_max_strikes: 5\n",
    )
    .unwrap();
    let config = LoopLivenessConfig::from_gateway_value(Some(&gateway));
    let runtime = RecordingRuntime::default();
    let mut state = LoopLivenessState {
        loop_floor_timer_handle: Some("existing timer"),
        loop_liveness_watchdog: Some("dead watchdog"),
    };

    start_loop_liveness_guards(&mut state, Some(&config), &Value::Null, &runtime);

    assert_eq!(runtime.timers_armed.get(), 0);
    assert_eq!(
        *runtime.watchdogs.borrow(),
        vec![WatchdogParams {
            probe_interval_s: 7.5,
            probe_timeout_s: 2.5,
            max_strikes: 5,
        }]
    );
    assert_eq!(state.loop_floor_timer_handle, Some("existing timer"));
    assert_eq!(state.loop_liveness_watchdog, Some("watchdog"));
}

#[test]
fn watchdog_start_failure_logs_at_gateway_run_debug() {
    assert_eq!(LOG_TARGET, "gateway.run");
    let runtime = RecordingRuntime {
        fail_watchdog: Cell::new(true),
        ..RecordingRuntime::default()
    };
    let mut state = LoopLivenessState::default();

    start_loop_liveness_guards(&mut state, None, &Value::Null, &runtime);

    assert_eq!(runtime.timers_armed.get(), 1);
    assert!(state.loop_liveness_watchdog.is_none());
    assert_eq!(*runtime.debug.borrow(), vec![WATCHDOG_START_FAILURE_LOG]);
}

#[test]
fn floor_timer_failure_is_suppressed_without_blocking_watchdog() {
    let runtime = RecordingRuntime {
        fail_timer: Cell::new(true),
        ..RecordingRuntime::default()
    };
    let mut state = LoopLivenessState::default();

    start_loop_liveness_guards(&mut state, None, &Value::Null, &runtime);

    assert!(state.loop_floor_timer_handle.is_none());
    assert_eq!(state.loop_liveness_watchdog, Some("watchdog"));
    assert_eq!(*runtime.debug.borrow(), vec![FLOOR_TIMER_ARM_FAILURE_LOG]);
}

#[test]
fn loads_sessiondb_guard_config_from_config_yaml() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.yaml");
    std::fs::write(&path, "gateway:\n  sessiondb_loop_guard: warn\n").unwrap();

    let config = load_user_config_at(&path);
    assert_eq!(config["gateway"]["sessiondb_loop_guard"].as_str(), Some("warn"));
    assert_eq!(load_user_config_at(&dir.path().join("missing.yaml")), Value::Null);
}
