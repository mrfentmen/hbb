//! Parity oracles for terminal_backends/environment_wait.py @ a6d60ed.
//!
//! Upstream has NO dedicated test file for `_WaitTrace` (the module code is
//! the oracle); these tests mirror its documented event format, no-op gate and
//! 30-second heartbeat behavior from the pinned source.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_environment_wait

use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use hermes_tools::environment_wait::WaitTrace;
use hermes_tools::interrupt::{clear_current_thread_interrupt, set_interrupt};
use log::{Level, LevelFilter, Log, Metadata, Record};

static TEST_LOCK: Mutex<()> = Mutex::new(());
static LOG_LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LOGGER: Capture = Capture;
static INIT: Once = Once::new();

struct Capture;

impl Log for Capture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= Level::Info
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            LOG_LINES.lock().unwrap().push(format!("{}", record.args()));
        }
    }

    fn flush(&self) {}
}

fn init() {
    INIT.call_once(|| {
        log::set_logger(&LOGGER).expect("install capture logger");
        log::set_max_level(LevelFilter::Info);
    });
    LOG_LINES.lock().unwrap().clear();
    clear_current_thread_interrupt();
}

fn trace_lines() -> Vec<String> {
    LOG_LINES
        .lock()
        .unwrap()
        .iter()
        .filter(|line| line.starts_with("[interrupt-debug] _wait_for_process"))
        .cloned()
        .collect()
}

#[test]
fn disabled_trace_is_silent() {
    let _guard = TEST_LOCK.lock().unwrap();
    init();
    let cb = Arc::new(Mutex::new(false));
    let clock = Arc::new(Mutex::new(Instant::now()));
    let mut trace = WaitTrace::new(
        None,
        1,
        false,
        move || *cb.lock().unwrap(),
        move || *clock.lock().unwrap(),
    );

    trace.enter();
    trace.iterations += 1;
    trace.interrupted();
    trace.timed_out();
    trace.heartbeat();
    trace.exception_exit();
    trace.natural_exit(0);

    assert!(trace_lines().is_empty(), "disabled trace must not log");
}

#[test]
fn enabled_events_match_upstream_format() {
    let _guard = TEST_LOCK.lock().unwrap();
    init();
    set_interrupt(true, None);

    let base = Instant::now();
    let cb = Arc::new(Mutex::new(true));
    let clock = Arc::new(Mutex::new(base));
    let mut trace = WaitTrace::new(
        Some(4242),
        120,
        true,
        move || *cb.lock().unwrap(),
        move || *clock.lock().unwrap(),
    );

    trace.enter();
    *clock.lock().unwrap() = base + Duration::from_millis(1500);
    trace.iterations = 3;
    trace.interrupted();
    trace.timed_out();
    trace.exception_exit();
    trace.natural_exit(7);

    let tid = format!("{:?}", std::thread::current().id());
    assert_eq!(
        trace_lines(),
        vec![
            format!(
                "[interrupt-debug] _wait_for_process ENTER tid={} pid=4242 timeout=120s activity_cb=set initial_interrupt=True",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process INTERRUPT DETECTED tid={} pid=4242 iter=3 elapsed=1.5s — killing process group",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process TIMEOUT tid={} pid=4242 iter=3 timeout=120s",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process EXCEPTION_EXIT tid={} pid=4242 iter=3 elapsed=1.5s — killing subprocess group before re-raise",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process EXIT (natural) tid={} pid=4242 iter=3 elapsed=1.5s returncode=7",
                tid
            ),
        ]
    );
    clear_current_thread_interrupt();
}

#[test]
fn heartbeat_fires_every_30s_and_flags_lost_callback() {
    let _guard = TEST_LOCK.lock().unwrap();
    init();

    let base = Instant::now();
    let cb = Arc::new(Mutex::new(true));
    let clock = Arc::new(Mutex::new(base));
    let cb_for_trace = Arc::clone(&cb);
    let clock_for_trace = Arc::clone(&clock);
    let mut trace = WaitTrace::new(
        None,
        120,
        true,
        move || *cb_for_trace.lock().unwrap(),
        move || *clock_for_trace.lock().unwrap(),
    );

    trace.iterations = 5;
    trace.enter();

    *clock.lock().unwrap() = base + Duration::from_millis(29_999);
    trace.heartbeat();
    assert_eq!(trace_lines().len(), 1, "no heartbeat before 30s");

    *clock.lock().unwrap() = base + Duration::from_secs(30);
    trace.heartbeat();

    *clock.lock().unwrap() = base + Duration::from_secs(30);
    trace.heartbeat();
    assert_eq!(trace_lines().len(), 2, "one heartbeat per 30s window");

    *cb.lock().unwrap() = true;
    *clock.lock().unwrap() = base + Duration::from_secs(60);
    trace.heartbeat();

    *cb.lock().unwrap() = false;
    *clock.lock().unwrap() = base + Duration::from_secs(90);
    trace.heartbeat();

    let tid = format!("{:?}", std::thread::current().id());
    assert_eq!(
        trace_lines(),
        vec![
            format!(
                "[interrupt-debug] _wait_for_process ENTER tid={} pid=None timeout=120s activity_cb=set initial_interrupt=False",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process HEARTBEAT tid={} pid=None iter=5 elapsed=30s interrupt=False activity_cb=MISSING (LOST during run)",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process HEARTBEAT tid={} pid=None iter=5 elapsed=60s interrupt=False activity_cb=set",
                tid
            ),
            format!(
                "[interrupt-debug] _wait_for_process HEARTBEAT tid={} pid=None iter=5 elapsed=90s interrupt=False activity_cb=MISSING (LOST during run)",
                tid
            ),
        ]
    );
}
