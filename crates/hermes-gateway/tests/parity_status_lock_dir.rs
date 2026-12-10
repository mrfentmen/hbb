//! Parity tests for `gateway/status_lock_dir.py` @ a6d60ed, mirroring
//! `tests/gateway/test_scoped_lock_dir_unusable.py` (the adapter parking and
//! startup cases belong to `gateway.status`/`gateway.platforms.base`, which
//! are not ported).
//!
//! The `io::Error` passed in is the upstream `PermissionError` value; this
//! module only classifies and reports it, so no lock file is needed. Log
//! records are captured in-process because upstream asserts the WARNING once
//! then DEBUG policy through `caplog`.

use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, Once};

use hermes_gateway::status_lock_dir::{
    reset_unusable_lock_dir_reports, unusable_lock_dir, unusable_lock_dir_recovered,
    unusable_lock_dir_reported,
};
use log::Level;

static TEST_LOCK: Mutex<()> = Mutex::new(());
static RECORDS: Mutex<Vec<(Level, String)>> = Mutex::new(Vec::new());
static LOGGER_INIT: Once = Once::new();

struct CaptureLogger;

impl log::Log for CaptureLogger {
    fn enabled(&self, _meta: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        if record.target() == "gateway.status" {
            RECORDS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((record.level(), record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

static LOGGER: CaptureLogger = CaptureLogger;

/// Serialize tests: the reported-dir set and the capture sink are global.
fn setup() -> MutexGuard<'static, ()> {
    let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    LOGGER_INIT.call_once(|| {
        log::set_logger(&LOGGER).expect("capture logger installs once");
        log::set_max_level(log::LevelFilter::Trace);
    });
    RECORDS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    reset_unusable_lock_dir_reports();
    guard
}

fn permission_error() -> io::Error {
    io::Error::from_raw_os_error(libc::EACCES)
}

#[test]
fn unusable_lock_dir_returns_a_typed_retryable_error() {
    let _guard = setup();
    let dir = Path::new("/hermes-test/gateway-locks");

    let err = unusable_lock_dir(dir, &permission_error());

    assert_eq!(err.errno, Some(libc::EACCES));
    assert_eq!(err.lock_dir.as_path(), dir);
    assert!(err
        .message
        .starts_with("gateway lock directory is not usable: "));
    assert!(err.to_string().contains("'/hermes-test/gateway-locks'"));
    assert!(unusable_lock_dir_reported(dir));
    // Callers keep their existing error handling through the Error trait.
    let _: &dyn std::error::Error = &err;
}

#[test]
fn warning_is_once_per_dir_then_debug_and_reset_rearms_it() {
    let _guard = setup();
    let first = Path::new("/hermes-test/locks-first");
    let second = Path::new("/hermes-test/locks-second");
    let exc = permission_error();

    unusable_lock_dir(first, &exc);
    unusable_lock_dir(first, &exc);
    unusable_lock_dir(second, &exc);

    let records = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let levels: Vec<Level> = records.iter().map(|(level, _)| *level).collect();
    assert_eq!(levels, vec![Level::Warning, Level::Debug, Level::Warning]);
    drop(records);

    reset_unusable_lock_dir_reports();
    assert!(!unusable_lock_dir_reported(first));
    assert!(!unusable_lock_dir_reported(second));
    unusable_lock_dir(first, &exc);
    let records = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(records.last().map(|(level, _)| *level), Some(Level::Warning));
}

#[test]
fn warning_names_the_dir_and_the_repair() {
    let _guard = setup();
    let dir = Path::new("/hermes-test/gateway-locks");

    unusable_lock_dir(dir, &permission_error());

    let records = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let (level, message) = records.first().expect("one report");
    assert_eq!(*level, Level::Warning);
    assert!(message.contains(
        "Gateway lock directory /hermes-test/gateway-locks is not usable by this process"
    ));
    assert!(message.contains(
        "Platforms that need a token lock stay down until it is repaired"
    ));
    if cfg!(windows) {
        assert!(
            message.contains("icacls \"/hermes-test/gateway-locks\" /reset /t"),
            "{message}"
        );
    } else {
        assert!(
            message.contains("sudo chown -R \"$(id -un)\" \"/hermes-test/gateway-locks\""),
            "{message}"
        );
    }
}

#[test]
fn recovery_rearms_only_the_dir_that_recovered() {
    let _guard = setup();
    let first = Path::new("/hermes-test/locks-a");
    let second = Path::new("/hermes-test/locks-b");
    let exc = permission_error();

    unusable_lock_dir(first, &exc);
    unusable_lock_dir(second, &exc);
    unusable_lock_dir_recovered(first);
    assert!(!unusable_lock_dir_reported(first));
    assert!(unusable_lock_dir_reported(second));

    unusable_lock_dir(first, &exc);
    unusable_lock_dir(second, &exc);
    let records = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let levels: Vec<Level> = records.iter().map(|(level, _)| *level).collect();
    assert_eq!(
        levels,
        vec![Level::Warning, Level::Warning, Level::Warning, Level::Debug]
    );
}
