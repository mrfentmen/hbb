//! Parity oracles for `scripts/run_tests_launch.py` @ a6d60ed.
//!
//! Upstream has no direct unit test for the launcher itself; its observable
//! contract lives in the module plus the parallel-runner suites
//! (`tests/scripts/test_run_tests_parallel*.py`,
//! `test_run_tests_require_paths.py`, `test_run_tests_shell.py`): the fork
//! preload list, the `HERMES_TEST_FORKSERVER=1`-on-Linux gate with the knob
//! popped so no test sees it, `argv=[__main__.py, file, *pytest_args]` (or
//! `[python, -m, pytest, file, *pytest_args]` direct), `sys_path=[repo_root,
//! *base]`, the resolved `__main__.py`, pid-as-pgid after `setsid`, `None`
//! pgid on Windows or on `getpgid` failure, the `o-` scratch file read as
//! `utf-8-sig`/`replace` and unlinked, and the `TimeoutExpired(out, timeout
//! or 0)` on a missed deadline. Each test below pins one of those steps.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::run_tests_launch::{
    child_sys_path, decode_scratch_bytes, direct_pytest_argv, fork_server_for_run,
    fork_server_requested, forked_child_argv, forked_pgid, forkserver_preload,
    is_supported_platform, is_windows_platform, pgid_for_platform, pop_fork_server_flag,
    pytest_main_path, should_kill, strip_utf8_bom, timeout_or_zero, validate_launch_target,
    ForkServerConfig, LaunchError, LaunchTimeout, FORK_PRELOAD, FORKSERVER_ENABLED_VALUE,
    FORKSERVER_ENV_VAR, FORKSERVER_NOTICE, PYTEST_MODULE_FLAG, SCRATCH_PREFIX, SUPPORTED_PLATFORM,
    SYS_PATH_PROBE_CODE, SYS_PATH_PROBE_TIMEOUT_SECS, WINDOWS_PLATFORM,
};
use std::collections::BTreeMap;
use std::path::Path;

fn file_env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn fork_preload_lists_the_exact_third_party_modules() {
    assert_eq!(
        FORK_PRELOAD,
        [
            "pytest",
            "_pytest.python",
            "_pytest.fixtures",
            "_pytest.assertion.rewrite",
            "asyncio",
            "email.message",
            "importlib.metadata",
            "psutil",
            "pygments",
            "pydantic",
            "httpx",
            "urllib3",
            "rich",
            "ruamel.yaml",
        ]
    );
    assert_eq!(FORK_PRELOAD.len(), 14);
}

#[test]
fn forkserver_preload_puts_main_first() {
    let preload = forkserver_preload();
    assert_eq!(preload.len(), FORK_PRELOAD.len() + 1);
    assert_eq!(preload[0], "__main__");
    assert_eq!(
        &preload[1..],
        &[
            "pytest".to_string(),
            "_pytest.python".to_string(),
            "_pytest.fixtures".to_string(),
            "_pytest.assertion.rewrite".to_string(),
            "asyncio".to_string(),
            "email.message".to_string(),
            "importlib.metadata".to_string(),
            "psutil".to_string(),
            "pygments".to_string(),
            "pydantic".to_string(),
            "httpx".to_string(),
            "urllib3".to_string(),
            "rich".to_string(),
            "ruamel.yaml".to_string(),
        ]
    );
}

#[test]
fn fork_gate_needs_the_knob_and_linux() {
    assert_eq!(FORKSERVER_ENV_VAR, "HERMES_TEST_FORKSERVER");
    assert_eq!(FORKSERVER_ENABLED_VALUE, "1");
    assert_eq!(SUPPORTED_PLATFORM, "linux");
    assert!(is_supported_platform("linux"));
    assert!(!is_supported_platform("darwin"));
    assert!(!is_supported_platform("win32"));
    assert!(fork_server_requested(Some("1"), "linux"));
    for (value, platform) in [
        (None, "linux"),
        (Some(""), "linux"),
        (Some("0"), "linux"),
        (Some("true"), "linux"),
        (Some(" 1"), "linux"),
        (Some("1"), "darwin"),
        (Some("1"), "win32"),
        (Some("1"), ""),
    ] {
        assert!(
            !fork_server_requested(value, platform),
            "value={value:?} platform={platform:?}"
        );
    }
}

#[test]
fn per_file_env_pops_the_knob_so_no_test_sees_it() {
    let mut env = file_env(&[(FORKSERVER_ENV_VAR, "1"), ("TMPDIR", "/tmp/t-file")]);
    assert_eq!(pop_fork_server_flag(&mut env), Some("1".to_string()));
    assert!(!env.contains_key(FORKSERVER_ENV_VAR));
    assert_eq!(env.get("TMPDIR").map(String::as_str), Some("/tmp/t-file"));
    assert_eq!(pop_fork_server_flag(&mut env), None);
}

#[test]
fn fork_server_starts_once_and_pops_the_process_knob() {
    let mut checked = false;
    let mut server: Option<ForkServerConfig> = None;
    let mut process_env = file_env(&[(FORKSERVER_ENV_VAR, "1")]);
    let mut starts = 0;
    let first = fork_server_for_run(&mut checked, &mut server, &mut process_env, "linux", || {
        starts += 1;
        ForkServerConfig::new(
            vec!["/repo".to_string(), "/usr/lib/python3.11".to_string()],
            "/repo/pytest.__main__.py".to_string(),
        )
        .expect("fixture config must validate")
    });
    assert!(checked);
    assert_eq!(starts, 1);
    assert!(!process_env.contains_key(FORKSERVER_ENV_VAR));
    let config = first.expect("fork server must start");
    assert_eq!(
        config.sys_path(),
        &["/repo".to_string(), "/usr/lib/python3.11".to_string()]
    );
    assert_eq!(config.argv0(), "/repo/pytest.__main__.py");
    // The first files copied os.environ before the knob was popped; the
    // second call reuses the server without touching the env again.
    let mut process_env = file_env(&[(FORKSERVER_ENV_VAR, "1")]);
    let second = fork_server_for_run(&mut checked, &mut server, &mut process_env, "linux", || {
        panic!("starter must run once per run")
    });
    assert_eq!(second, Some(config));
    assert!(process_env.contains_key(FORKSERVER_ENV_VAR));
}

#[test]
fn fork_server_stays_off_without_knob_or_linux() {
    for (pairs, platform) in [
        (vec![], "linux"),
        (vec![(FORKSERVER_ENV_VAR, "0")], "linux"),
        (vec![(FORKSERVER_ENV_VAR, "1")], "darwin"),
    ] {
        let mut checked = false;
        let mut server: Option<ForkServerConfig> = None;
        let mut env = file_env(&pairs);
        let started = fork_server_for_run(&mut checked, &mut server, &mut env, platform, || {
            panic!("starter must not run when gated off")
        });
        assert_eq!(started, None);
        assert!(checked);
        assert_eq!(server, None);
    }
    assert_eq!(
        ForkServerConfig::new(vec![], "m".to_string()),
        Err(LaunchError::EmptySysPath)
    );
    assert_eq!(
        ForkServerConfig::new(vec!["/repo".to_string()], String::new()),
        Err(LaunchError::EmptyArgv0)
    );
    assert_eq!(
        LaunchError::EmptySysPath.to_string(),
        "sys_path must hold repo_root plus base"
    );
}

#[test]
fn launch_argvs_match_the_python_minus_m_forms() {
    assert_eq!(PYTEST_MODULE_FLAG, ["-m", "pytest"]);
    let args = vec!["-q".to_string(), "-x".to_string()];
    assert_eq!(
        forked_child_argv("/repo/pytest.__main__.py", "tests/test_x.py", &args),
        vec![
            "/repo/pytest.__main__.py".to_string(),
            "tests/test_x.py".to_string(),
            "-q".to_string(),
            "-x".to_string(),
        ]
    );
    assert_eq!(
        direct_pytest_argv("/usr/bin/python3", "tests/test_x.py", &args),
        vec![
            "/usr/bin/python3".to_string(),
            "-m".to_string(),
            "pytest".to_string(),
            "tests/test_x.py".to_string(),
            "-q".to_string(),
            "-x".to_string(),
        ]
    );
    assert_eq!(
        direct_pytest_argv("/usr/bin/python3", "tests/test_x.py", &[]).len(),
        4
    );
    assert_eq!(validate_launch_target("tests/test_x.py", "/repo"), Ok(()));
    assert_eq!(
        validate_launch_target("", "/repo"),
        Err(LaunchError::EmptyFile)
    );
    assert_eq!(
        validate_launch_target("tests/test_x.py", ""),
        Err(LaunchError::EmptyRepoRoot)
    );
}

#[test]
fn sys_path_probe_shape_and_main_resolution() {
    assert_eq!(
        SYS_PATH_PROBE_CODE,
        "import json, sys; print(json.dumps(sys.path[1:]))"
    );
    assert_eq!(SYS_PATH_PROBE_TIMEOUT_SECS, 60);
    assert_eq!(
        child_sys_path("/repo", &["/usr/lib/python3.11".to_string()]),
        vec!["/repo".to_string(), "/usr/lib/python3.11".to_string()]
    );
    assert_eq!(
        pytest_main_path(Path::new("/repo/pytest/__init__.py")),
        Path::new("/repo/pytest/__main__.py")
    );
    assert_eq!(
        FORKSERVER_NOTICE,
        "  fork server: on (third-party imports shared; each file still a fresh process)"
    );
}

#[test]
fn pgid_rules_match_start_new_session_and_windows() {
    assert_eq!(WINDOWS_PLATFORM, "win32");
    assert!(is_windows_platform("win32"));
    assert!(!is_windows_platform("linux"));
    // The forked child's first act is setsid(): pid is its group, and the
    // launcher never asks getpgid (it would report the fork server's group).
    assert_eq!(forked_pgid(4242), 4242);
    // Windows maps to a missing group; getpgid lookup/permission failures
    // map to None before this call (direct path, captured before reap).
    assert_eq!(pgid_for_platform(true, Some(7)), None);
    assert_eq!(pgid_for_platform(false, Some(7)), Some(7));
    assert_eq!(pgid_for_platform(false, None), None);
    // kill() is a no-op once the child was reaped: the pid may be another
    // process by then.
    assert!(should_kill(None));
    assert!(!should_kill(Some(0)));
    assert!(!should_kill(Some(1)));
}

#[test]
fn scratch_read_strips_bom_replaces_and_timeout_defaults_to_zero() {
    assert_eq!(SCRATCH_PREFIX, "o-");
    assert_eq!(strip_utf8_bom("\u{FEFF}ok\n"), "ok\n");
    assert_eq!(strip_utf8_bom("ok\n"), "ok\n");
    assert_eq!(decode_scratch_bytes("ok\n".as_bytes()), "ok\n");
    assert_eq!(decode_scratch_bytes("\u{FEFF}ok\n".as_bytes()), "ok\n");
    // errors="replace": invalid sequences become U+FFFD, never an error.
    assert_eq!(decode_scratch_bytes(&[0xff, b'\n']), "\u{FFFD}\n");
    assert_eq!(timeout_or_zero(Some(2.5)), 2.5);
    assert_eq!(timeout_or_zero(None), 0.0);
    let timeout = LaunchTimeout::new("/tmp/scratch/o-abc".to_string(), None);
    assert_eq!(timeout.timeout_secs, 0.0);
    assert_eq!(timeout.out_path, "/tmp/scratch/o-abc");
    let display = timeout.to_string();
    assert!(display.contains("/tmp/scratch/o-abc"));
}
