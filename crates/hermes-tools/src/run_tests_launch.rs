//! Start one test file's pytest process for the parallel runner.
//!
//! PARITY: `scripts/run_tests_launch.py` @ a6d60ed (182 LOC).
//!
//! Upstream `start_pytest` returns the process and the process group the
//! runner kills on a timeout. By default it is a fresh `python -m pytest
//! <file>` in a session of its own; with `HERMES_TEST_FORKSERVER=1` on Linux
//! it is a child of one multiprocessing fork server, which imports pytest
//! and the common third-party modules once for the whole run (see
//! `run_tests_fork_child` for what each child resets). Stdlib only, like the
//! runner: it runs before any test environment exists.
//!
//! Chosen name: `run_tests_launch` (bare leaf, no `scripts_` prefix),
//! matching the `portal_errors` leaf pattern on `origin/main`
//! (`portal/errors.py` became `portal_errors`). No collision: no existing
//! `run_tests_*` module in `hermes-tools` on `origin/main`.
//!
//! DOCUMENTED DIVERGENCE: this module is side-effect free. It carries the
//! validated launch spec and the exact fork-server values; the caller applies
//! `setsid`, the scratch-file `dup2`, `chdir`, env replacement, spawn, wait,
//! and `SIGKILL`. Python's `multiprocessing.get_context("forkserver")` has no
//! Rust equivalent, so the "forked" path is described as the same observable
//! spec (same `argv`, `cwd`, `env`, `sys_path`, `o-` output file, pid-as-pgid
//! after `setsid`) and the caller spawns it as a direct child writing to that
//! file; import sharing is a performance detail with no observable output.
//! The globals `_fork_server`, `_fork_server_checked`, and `_fork_lock`
//! become explicit caller-held `checked`/`server` arguments (borrow-checked,
//! like `sudo_askpass_supported_once`), so the once-per-run start stays
//! unit-testable without forking. `TimeoutExpired` is carried as
//! [`LaunchTimeout`] data. `stderr=STDOUT` merging is the caller's pipe
//! wiring; [`decode_scratch_bytes`] matches the `utf-8-sig`/`replace` read.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Knob the runner pops to enable the fork server (never seen by tests).
pub const FORKSERVER_ENV_VAR: &str = "HERMES_TEST_FORKSERVER";
/// Value that enables the fork server.
pub const FORKSERVER_ENABLED_VALUE: &str = "1";
/// The only platform the fork server supports, like upstream.
pub const SUPPORTED_PLATFORM: &str = "linux";
/// Platform on which the pgid is always `None`, like upstream.
pub const WINDOWS_PLATFORM: &str = "win32";
/// Prefix upstream `mkstemp`s the forked child's output file with.
pub const SCRATCH_PREFIX: &str = "o-";
/// Notice the runner prints when it starts the fork server (no newline).
pub const FORKSERVER_NOTICE: &str =
    "  fork server: on (third-party imports shared; each file still a fresh process)";
/// Probe that resolves what `python -m pytest` would put on `sys.path`.
pub const SYS_PATH_PROBE_CODE: &str = "import json, sys; print(json.dumps(sys.path[1:]))";
/// Timeout in seconds for the `sys.path` probe, like upstream.
pub const SYS_PATH_PROBE_TIMEOUT_SECS: u64 = 60;
/// Flag pair that turns the interpreter into the pytest runner.
pub const PYTEST_MODULE_FLAG: [&str; 2] = ["-m", "pytest"];
/// Name a resolved `pytest.__file__` is converted to for `argv[0]`.
pub const PYTEST_MAIN_MODULE: &str = "__main__.py";

/// Third-party modules nearly every test file imports. The fork server
/// imports them once; product code and `tests/conftest.py` stay out so each
/// file imports them fresh. pytest plugins (anyio, pytest_asyncio) stay out
/// too: pytest must import them itself to rewrite their asserts.
pub const FORK_PRELOAD: [&str; 14] = [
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
];

/// The fork-server preload: `"__main__"` (so children never re-run the
/// runner as `__mp_main__`) followed by [`FORK_PRELOAD`].
pub fn forkserver_preload() -> Vec<String> {
    std::iter::once("__main__".to_string())
        .chain(FORK_PRELOAD.iter().map(|entry| entry.to_string()))
        .collect()
}

/// The fork server runs only on Linux, like upstream.
pub fn is_supported_platform(platform: &str) -> bool {
    platform == SUPPORTED_PLATFORM
}

/// Upstream `sys.platform == "win32"` branch, where the pgid is `None`.
pub fn is_windows_platform(platform: &str) -> bool {
    platform == WINDOWS_PLATFORM
}

/// True when the popped knob value plus the platform enable the fork server.
pub fn fork_server_requested(env_value: Option<&str>, platform: &str) -> bool {
    env_value == Some(FORKSERVER_ENABLED_VALUE) && is_supported_platform(platform)
}

/// Remove the fork-server knob from a per-file env so no test ever sees it.
/// Returns the removed value, like `dict.pop` (whose return upstream drops).
pub fn pop_fork_server_flag(env: &mut BTreeMap<String, String>) -> Option<String> {
    env.remove(FORKSERVER_ENV_VAR)
}

/// What the run's fork server was started with, mirroring `_ForkServer`:
/// the shared context plus what each child sets up (`sys.path`, `argv0`).
/// The context itself is the caller's spawn machinery and is not data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkServerConfig {
    sys_path: Vec<String>,
    argv0: String,
}

/// Typed rejection for a fork-server config the runner never builds
/// (it always passes `[repo_root, *base]` and the resolved `__main__.py`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    /// `sys_path` is empty; upstream always passes `[repo_root, *base]`.
    EmptySysPath,
    /// `argv0` is empty; upstream always passes the resolved `__main__.py`.
    EmptyArgv0,
    /// The test file is empty; upstream always passes one file.
    EmptyFile,
    /// The repo root is empty; upstream always passes it as `cwd`.
    EmptyRepoRoot,
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySysPath => write!(f, "sys_path must hold repo_root plus base"),
            Self::EmptyArgv0 => write!(f, "argv0 must hold the pytest __main__.py"),
            Self::EmptyFile => write!(f, "file must not be empty"),
            Self::EmptyRepoRoot => write!(f, "repo_root must not be empty"),
        }
    }
}

impl std::error::Error for LaunchError {}

impl ForkServerConfig {
    /// Build and validate the fork-server context description.
    pub fn new(sys_path: Vec<String>, argv0: String) -> Result<Self, LaunchError> {
        if sys_path.is_empty() {
            return Err(LaunchError::EmptySysPath);
        }
        if argv0.is_empty() {
            return Err(LaunchError::EmptyArgv0);
        }
        Ok(Self { sys_path, argv0 })
    }

    /// Whole `sys.path` replacement (`[repo_root, *interpreter_base]`).
    pub fn sys_path(&self) -> &[String] {
        &self.sys_path
    }

    /// The resolved pytest `__main__.py` used as the forked `argv[0]`.
    pub fn argv0(&self) -> &str {
        &self.argv0
    }
}

/// The run's fork server, started by the first file when the knob and the
/// platform agree. `checked`/`server` are caller-held (borrow-checked, so the
/// start and the status reads cannot race the way the upstream `_fork_lock`
/// guards); `env` is the process env copy whose knob is popped exactly once.
/// `start` builds the config (running the `sys.path` probe); tests pass a
/// canned config, production passes the real probe.
pub fn fork_server_for_run(
    checked: &mut bool,
    server: &mut Option<ForkServerConfig>,
    env: &mut BTreeMap<String, String>,
    platform: &str,
    start: impl FnOnce() -> ForkServerConfig,
) -> Option<ForkServerConfig> {
    if *checked {
        return server.clone();
    }
    *checked = true;
    let knob = pop_fork_server_flag(env);
    if fork_server_requested(knob.as_deref(), platform) {
        let config = start();
        *server = Some(config.clone());
        return Some(config);
    }
    None
}

/// Validate the `start_pytest` target: upstream always passes one test file
/// with the repo root as `cwd`.
pub fn validate_launch_target(file: &str, repo_root: &str) -> Result<(), LaunchError> {
    if file.is_empty() {
        return Err(LaunchError::EmptyFile);
    }
    if repo_root.is_empty() {
        return Err(LaunchError::EmptyRepoRoot);
    }
    Ok(())
}

/// Forked `argv`: `[server.argv0, file, *pytest_args]`.
pub fn forked_child_argv(argv0: &str, file: &str, pytest_args: &[String]) -> Vec<String> {
    std::iter::once(argv0.to_string())
        .chain(std::iter::once(file.to_string()))
        .chain(pytest_args.iter().cloned())
        .collect()
}

/// Direct `argv`: `[python, -m, pytest, file, *pytest_args]`.
pub fn direct_pytest_argv(python_exe: &str, file: &str, pytest_args: &[String]) -> Vec<String> {
    let mut argv = Vec::with_capacity(3 + pytest_args.len() + 1);
    argv.push(python_exe.to_string());
    argv.extend(PYTEST_MODULE_FLAG.iter().map(|flag| flag.to_string()));
    argv.push(file.to_string());
    argv.extend(pytest_args.iter().cloned());
    argv
}

/// What `python -m pytest` would put on `sys.path`: the repo root first, then
/// the interpreter's own entries (never the runner's directory).
pub fn child_sys_path(repo_root: &str, base: &[String]) -> Vec<String> {
    std::iter::once(repo_root.to_string())
        .chain(base.iter().cloned())
        .collect()
}

/// `Path(pytest.__file__).with_name("__main__.py")`, as a path.
pub fn pytest_main_path(pytest_file: &Path) -> PathBuf {
    pytest_file.with_file_name(PYTEST_MAIN_MODULE)
}

/// The forked child's first act is `setsid()`, so its pid is its group.
/// Upstream never calls `getpgid` here: until `setsid` runs it would report
/// the fork server's own group, which is the runner's.
pub fn forked_pgid(pid: u32) -> u32 {
    pid
}

/// Map a captured pgid to the `start_pytest` return: `None` on Windows,
/// where the pgid concept does not apply (callers map `getpgid`
/// `ProcessLookupError`/`PermissionError` to `None` before calling).
pub fn pgid_for_platform(is_windows: bool, pgid: Option<u32>) -> Option<u32> {
    if is_windows {
        None
    } else {
        pgid
    }
}

/// Whether `kill()` acts: a no-op once the child was reaped (`returncode`
/// set), because the pid may already belong to another process.
pub fn should_kill(returncode: Option<i32>) -> bool {
    returncode.is_none()
}

/// `timeout or 0` in the `TimeoutExpired` the forked `communicate` raises.
pub fn timeout_or_zero(timeout: Option<f64>) -> f64 {
    timeout.unwrap_or(0.0)
}

/// The `TimeoutExpired(str(out_path), timeout or 0)` forked `communicate`
/// raises when the wait misses its deadline, as data.
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchTimeout {
    /// Scratch output file whose wait timed out.
    pub out_path: String,
    /// Deadline that missed, with `None` normalized to `0`.
    pub timeout_secs: f64,
}

impl LaunchTimeout {
    /// Build the timeout, normalizing `None` to `0` like `timeout or 0`.
    pub fn new(out_path: String, timeout: Option<f64>) -> Self {
        Self {
            out_path,
            timeout_secs: timeout_or_zero(timeout),
        }
    }
}

impl fmt::Display for LaunchTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "pytest output {} timed out after {}s",
            self.out_path, self.timeout_secs
        )
    }
}

impl std::error::Error for LaunchTimeout {}

/// Strip the UTF-8 BOM, matching the `utf-8-sig` read of the scratch file.
pub fn strip_utf8_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Decode scratch-file bytes like the forked `communicate` read:
/// UTF-8 with invalid sequences replaced, BOM stripped.
pub fn decode_scratch_bytes(bytes: &[u8]) -> String {
    strip_utf8_bom(&String::from_utf8_lossy(bytes)).to_owned()
}
