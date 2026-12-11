//! Parity oracles for `scripts/run_tests_fork_child.py` @ a6d60ed.
//!
//! Upstream has no direct unit test for the child module itself; its
//! observable contract lives in the launcher (`scripts/run_tests_launch.py`):
//! `_ForkedPytest` passes `argv=[__main__.py, file, *pytest_args]`,
//! `cwd=repo_root`, the per-file `env` (with `HERMES_TEST_FORKSERVER` popped),
//! `sys_path=[repo_root, *interpreter_base]`, and a `mkstemp` output file;
//! the child then applies them in `run()` order and resets the
//! multiprocessing identity in `_become_main_process` before calling
//! `pytest.main(argv[1:])`. Each test below pins one of those steps.

use hermes_tools::run_tests_fork_child::{
    become_main_process, is_supported_platform, ForkChildError, ForkChildSpec,
    CHILD_SETUP_STEPS, FORKSERVER_ENV_VAR, MAIN_ALIAS_MODULE, MAIN_PROCESS_NAME, OUT_FILE_MODE,
    SUPPORTED_PLATFORM,
};
use std::collections::BTreeMap;

fn spec() -> ForkChildSpec {
    let env: BTreeMap<String, String> = [("TMPDIR".to_string(), "/tmp/t-file".to_string())]
        .into_iter()
        .collect();
    ForkChildSpec::new(
        vec![
            "/repo/pytest.__main__.py".to_string(),
            "tests/test_x.py".to_string(),
            "-q".to_string(),
        ],
        "/repo".to_string(),
        env,
        vec!["/repo".to_string(), "/usr/lib/python3.11".to_string()],
        "/tmp/scratch/o-abc".to_string(),
    )
    .expect("fixture spec must validate")
}

#[test]
fn argv_splits_main_from_pytest_args() {
    let s = spec();
    // Launcher contract: argv[0] is the resolved pytest __main__.py.
    assert_eq!(s.pytest_main(), "/repo/pytest.__main__.py");
    // Upstream pytest.main(argv[1:]): the file plus extra pytest args.
    assert_eq!(s.pytest_args(), &["tests/test_x.py".to_string(), "-q".to_string()]);
    assert_eq!(s.argv().len(), 3);
}

#[test]
fn env_is_carried_verbatim_for_wholesale_replacement() {
    let s = spec();
    // Upstream clears then updates: no merge with the server environment.
    assert_eq!(s.env().len(), 1);
    assert_eq!(s.env().get("TMPDIR").map(String::as_str), Some("/tmp/t-file"));
    // The launcher pops the knob before the child ever sees it.
    assert!(!s.env().contains_key(FORKSERVER_ENV_VAR));
}

#[test]
fn sys_path_cwd_and_out_path_are_carried_whole() {
    let s = spec();
    assert_eq!(s.sys_path(), &["/repo".to_string(), "/usr/lib/python3.11".to_string()]);
    assert_eq!(s.cwd(), "/repo");
    assert_eq!(s.out_path(), "/tmp/scratch/o-abc");
    // Combined stdout/stderr file is created 0o600 (no group/other bits).
    assert_eq!(s.out_file_mode(), 0o600);
    assert_eq!(OUT_FILE_MODE, 0o600);
}

#[test]
fn rejects_specs_the_launcher_never_sends() {
    let env: BTreeMap<String, String> = BTreeMap::new();
    let err = ForkChildSpec::new(vec![], "/repo".into(), env.clone(), vec!["/repo".into()], "/o".into())
        .expect_err("empty argv");
    assert_eq!(err, ForkChildError::EmptyArgv);
    let err = ForkChildSpec::new(
        vec!["m".into()],
        String::new(),
        env.clone(),
        vec!["/repo".into()],
        "/o".into(),
    )
    .expect_err("empty cwd");
    assert_eq!(err, ForkChildError::EmptyCwd);
    let err = ForkChildSpec::new(vec!["m".into()], "/repo".into(), env.clone(), vec![], "/o".into())
        .expect_err("empty sys_path");
    assert_eq!(err, ForkChildError::EmptySysPath);
    let err = ForkChildSpec::new(
        vec!["m".into()],
        "/repo".into(),
        env,
        vec!["/repo".into()],
        String::new(),
    )
    .expect_err("empty out_path");
    assert_eq!(err, ForkChildError::EmptyOutPath);
    assert_eq!(
        ForkChildError::EmptyArgv.to_string(),
        "argv must hold the pytest __main__ plus args"
    );
}

#[test]
fn main_process_reset_matches_become_main_process() {
    let reset = become_main_process();
    assert_eq!(reset.process_name, MAIN_PROCESS_NAME);
    assert_eq!(reset.process_name, "MainProcess");
    assert!(reset.tempdir_dropped);
    assert!(reset.parent_cleared);
    // Spawned grandchildren re-import pytest's __main__, as under -m.
    assert_eq!(reset.main_alias, MAIN_ALIAS_MODULE);
    assert_eq!(reset.main_alias, "pytest.__main__");
}

#[test]
fn fork_server_is_linux_only_in_run_order() {
    assert_eq!(SUPPORTED_PLATFORM, "linux");
    assert!(is_supported_platform("linux"));
    assert!(!is_supported_platform("darwin"));
    assert!(!is_supported_platform("win32"));
    // The child setup order in run(): session, redirect, chdir, env,
    // tempdir, path/argv, identity reset, then pytest.main.
    assert_eq!(
        CHILD_SETUP_STEPS,
        [
            "setsid",
            "redirect-output",
            "chdir",
            "replace-env",
            "reset-tempdir",
            "replace-sys-path-argv",
            "become-main-process",
            "pytest-main",
        ]
    );
}
