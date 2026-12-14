//! Parity oracles for inventory key `tests.tools.test_process_registry`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_process_registry.py —
//! the file-backed output-log half (`test_failed_reader_wait_still_records_known_exit_status`,
//! `test_read_full_log`, `test_recover_dead_pid`, checkpoint redaction seam).
//! The in-memory ProcessRegistry reader/kill paths have no Rust production
//! surface in hermes-tools; those cases stay with the port lane.

use std::fs;
use std::sync::Mutex;

use hermes_tools::process_registry_output_log::{
    adoptable_log, exit_path, open_output_log, record_exit_command, recorded_exit_code,
    worker_output_log, RESULT_RETENTION_SECONDS, TAIL_SECONDS,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn recorded_exit_code_accepts_integer_and_bom() {
    // Upstream: test_failed_reader_wait_still_records_known_exit_status.
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("proc_abc.log");
    assert_eq!(recorded_exit_code(&log), None);

    let exit = exit_path(&log);
    assert_eq!(exit, dir.path().join("proc_abc.exit"));
    fs::write(&exit, "7\n").expect("write exit status");
    assert_eq!(recorded_exit_code(&log), Some(7));

    fs::write(&exit, b"\xEF\xBB\xBF-1\n").expect("write BOM exit status");
    assert_eq!(recorded_exit_code(&log), Some(-1));

    fs::write(&exit, "not-an-integer\n").expect("write broken status");
    assert_eq!(recorded_exit_code(&log), None);
}

#[test]
fn record_exit_command_quotes_exit_path() {
    // Upstream: the shell trap that lets a adopting interpreter observe the
    // child's exit status; a path with spaces must stay one shell word.
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("proc with spaces.log");
    let command = record_exit_command(&log, "echo hello");
    assert!(command.starts_with("__hermes_exit_file="));
    assert!(command.contains("trap 'printf"));
    assert!(command.contains("' EXIT\n"));
    assert!(command.ends_with("\necho hello"));
}

#[test]
fn adoptable_log_accepts_only_this_profiles_output_dir() {
    // Upstream: test_recover_dead_pid / checkpoint adoption path.
    let _guard = ENV_LOCK.lock().expect("env lock");
    let home = tempfile::tempdir().expect("tempdir");
    let token = hermes_constants::set_hermes_home_override(Some(home.path()));
    let dir = hermes_tools::process_registry_output_log::output_dir();
    let good = dir.join("proc_owned.log");
    assert_eq!(
        adoptable_log(good.to_str().expect("utf8 path")),
        good.to_str().expect("utf8 path")
    );
    assert_eq!(adoptable_log(""), "");
    assert_eq!(adoptable_log(".log"), "");
    assert_eq!(
        adoptable_log(dir.join("proc_owned.exit").to_str().expect("utf8 path")),
        ""
    );
    assert_eq!(adoptable_log("/tmp/foreign/proc_owned.log"), "");

    assert_eq!(worker_output_log("proc_owned", false), None);
    assert_eq!(worker_output_log("proc_owned", true), Some(good.clone()));

    let file = open_output_log(&good).expect("open log");
    drop(file);
    assert_eq!(RESULT_RETENTION_SECONDS, 7 * 24 * 60 * 60);
    assert_eq!(TAIL_SECONDS.as_millis(), 200);

    hermes_constants::reset_hermes_home_override(token);
}
