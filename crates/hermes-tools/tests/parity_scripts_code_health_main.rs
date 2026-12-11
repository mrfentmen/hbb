//! Parity oracles for `scripts/code_health/__main__.py` @ a6d60ed.
//! Upstream has no direct unit test for the three-line shim; its contract
//! is in the callers: `scripts/code_health/cli.py` (`run` returns 0 for
//! clean/off/advisory/report and 1 for blocking findings, `main` returns 2
//! for `RuntimeError`/tooling failure) and
//! `tests/scripts/test_code_health_cli.py`, which asserts the status
//! through the process edge (e.g. `returncode == 2` for the broken run,
//! 0/1 for the enforcement-switch matrix).

use hermes_tools::scripts_code_health_main::{
    EXIT_BROKEN, EXIT_FINDINGS, EXIT_OK, SystemExit, run_main,
};
use std::cell::Cell;

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn clean_status_propagates_as_zero() {
    // cli.run returns 0 for clean, off, advisory, --report, --print-pins.
    assert_eq!(run_main(|| EXIT_OK), SystemExit::new(0));
    assert_eq!(run_main(|| EXIT_OK).code(), 0);
}

#[test]
fn blocking_findings_propagate_as_one() {
    // cli.run: blocking findings in blocking mode -> 1.
    assert_eq!(run_main(|| EXIT_FINDINGS).code(), 1);
}

#[test]
fn broken_run_propagates_as_two() {
    // cli.main: RuntimeError or measurement-tooling failure -> 2.
    assert_eq!(run_main(|| EXIT_BROKEN).code(), 2);
}

#[test]
fn entry_point_runs_exactly_once() {
    let calls = Cell::new(0);
    let exit = run_main(|| {
        calls.set(calls.get() + 1);
        EXIT_OK
    });
    assert_eq!(calls.get(), 1);
    assert_eq!(exit.code(), EXIT_OK);
}

#[test]
fn display_matches_str_of_system_exit_code() {
    // `str(SystemExit(code))` is `str(code)`.
    assert_eq!(SystemExit::new(0).to_string(), "0");
    assert_eq!(SystemExit::new(1).to_string(), "1");
    assert_eq!(SystemExit::new(2).to_string(), "2");
}

#[test]
fn status_constants_match_cli_contract() {
    assert_eq!(EXIT_OK, 0);
    assert_eq!(EXIT_FINDINGS, 1);
    assert_eq!(EXIT_BROKEN, 2);
}

#[test]
fn system_exit_is_a_std_error() {
    assert_std_error(&SystemExit::new(1));
}
