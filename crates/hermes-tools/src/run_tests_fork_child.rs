//! Child side of the test runner's fork server, ported from
//! `scripts/run_tests_fork_child.py` @ a6d60ed (71 LOC).
//!
//! Upstream `run()` resets a fork-server child so it looks like a fresh
//! `python -m pytest <file>`: its own session (`setsid`), stdout/stderr
//! redirected to one `0o600` file, `cwd` applied, the environment replaced
//! wholesale, the tempdir cache dropped, `sys.path`/`sys.argv` replaced,
//! the multiprocessing identity reset (`_become_main_process`), then
//! `pytest.main(argv[1:])` with its exit code.
//!
//! Chosen name: `run_tests_fork_child` (bare leaf, no `scripts_` prefix),
//! matching the `portal_errors` leaf pattern on `origin/main` (`portal/errors.py`
//! became `portal_errors`, not `tools_connectors_portal_errors`). No collision:
//! no existing `run_tests_*` module in `hermes-tools`.
//!
//! DOCUMENTED DIVERGENCE: this module is side-effect free. It carries the
//! validated child spec and the exact reset values; the caller (the fork
//! launcher, `scripts/run_tests_launch.py`) applies `setsid`, `dup2`,
//! `chdir`, env replacement, and process exit. Upstream `run()` never
//! returns (it `sys.exit`s with pytest's code); here `ForkChildSpec`
//! describes the same invocation and `become_main_process()` describes the
//! same identity reset as data, so both stay unit-testable without forking.
//! Linux-only like upstream (`HERMES_TEST_FORKSERVER=1` on Linux; see
//! `is_supported_platform`).

use std::collections::BTreeMap;
use std::fmt;

/// Knob the launcher pops to enable the fork server (never seen by tests).
pub const FORKSERVER_ENV_VAR: &str = "HERMES_TEST_FORKSERVER";
/// Name `_become_main_process` gives the reset process.
pub const MAIN_PROCESS_NAME: &str = "MainProcess";
/// Mode upstream opens the combined-output file with (`0o600`).
pub const OUT_FILE_MODE: u32 = 0o600;
/// The only platform the fork server supports, like upstream.
pub const SUPPORTED_PLATFORM: &str = "linux";
/// Module `__main__` is aliased to after the reset (`pytest.__main__`).
pub const MAIN_ALIAS_MODULE: &str = "pytest.__main__";

/// The fork server runs only on Linux.
pub fn is_supported_platform(platform: &str) -> bool {
    platform == SUPPORTED_PLATFORM
}

/// Setup steps in the exact order upstream `run()` applies them, ending in
/// the `pytest.main` invocation (whose exit code becomes the child status).
pub const CHILD_SETUP_STEPS: [&str; 8] = [
    "setsid",
    "redirect-output",
    "chdir",
    "replace-env",
    "reset-tempdir",
    "replace-sys-path-argv",
    "become-main-process",
    "pytest-main",
];

/// Typed rejection for a child spec upstream could never have been given
/// (the launcher always passes a full argv, cwd, sys.path entry, and an
/// output file created with `mkstemp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForkChildError {
    /// `argv` is empty; `argv[0]` must be the pytest `__main__.py`.
    EmptyArgv,
    /// `cwd` is empty; upstream always passes the repo root.
    EmptyCwd,
    /// `out_path` is empty; upstream always passes a `mkstemp` path.
    EmptyOutPath,
    /// `sys_path` is empty; upstream always passes `[repo_root, *base]`.
    EmptySysPath,
}

impl fmt::Display for ForkChildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyArgv => write!(f, "argv must hold the pytest __main__ plus args"),
            Self::EmptyCwd => write!(f, "cwd must not be empty"),
            Self::EmptyOutPath => write!(f, "out_path must not be empty"),
            Self::EmptySysPath => write!(f, "sys_path must not be empty"),
        }
    }
}

impl std::error::Error for ForkChildError {}

/// What one fork-server child resets, mirroring the `kwargs` the launcher
/// passes to `run_tests_fork_child.run` (`_ForkedPytest`: `argv`, `cwd`,
/// `env`, `sys_path`, `out_path`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkChildSpec {
    argv: Vec<String>,
    cwd: String,
    env: BTreeMap<String, String>,
    sys_path: Vec<String>,
    out_path: String,
}

impl ForkChildSpec {
    /// Build and validate the child spec. The environment map replaces the
    /// whole environment (upstream `os.environ.clear()` then `update`).
    pub fn new(
        argv: Vec<String>,
        cwd: String,
        env: BTreeMap<String, String>,
        sys_path: Vec<String>,
        out_path: String,
    ) -> Result<Self, ForkChildError> {
        if argv.is_empty() {
            return Err(ForkChildError::EmptyArgv);
        }
        if cwd.is_empty() {
            return Err(ForkChildError::EmptyCwd);
        }
        if out_path.is_empty() {
            return Err(ForkChildError::EmptyOutPath);
        }
        if sys_path.is_empty() {
            return Err(ForkChildError::EmptySysPath);
        }
        Ok(Self {
            argv,
            cwd,
            env,
            sys_path,
            out_path,
        })
    }

    /// `argv[0]`: the pytest `__main__.py` the launcher resolved.
    pub fn pytest_main(&self) -> &str {
        &self.argv[0]
    }

    /// `argv[1:]`: exactly what upstream hands to `pytest.main`.
    pub fn pytest_args(&self) -> &[String] {
        &self.argv[1..]
    }

    /// Full `sys.argv` replacement, `argv[0]` included.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// Directory upstream `chdir`s into before importing anything.
    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    /// Whole replacement environment (clear-then-update, never merged).
    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    /// Whole `sys.path` replacement (`[repo_root, *interpreter_base]`).
    pub fn sys_path(&self) -> &[String] {
        &self.sys_path
    }

    /// Combined stdout/stderr capture file, opened `O_WRONLY|CREAT|TRUNC`.
    pub fn out_path(&self) -> &str {
        &self.out_path
    }

    /// Permission bits upstream opens `out_path` with.
    pub fn out_file_mode(&self) -> u32 {
        OUT_FILE_MODE
    }
}

/// Identity `_become_main_process` restores: a main process with no parent,
/// a fresh multiprocessing tempdir (the runner's `/tmp/pymp-*` dropped), and
/// `__main__` aliased to `pytest.__main__` so spawned grandchildren re-import
/// what they would under `python -m pytest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainProcessReset {
    /// Always `MainProcess` (upstream `current.name = "MainProcess"`).
    pub process_name: &'static str,
    /// The runner's tempdir entry is dropped (`_config.pop("tempdir")`).
    pub tempdir_dropped: bool,
    /// `_parent_process` is cleared to `None`.
    pub parent_cleared: bool,
    /// `sys.modules["__main__"]` and `["__mp_main__"]` point here.
    pub main_alias: &'static str,
}

/// The exact reset `_become_main_process` performs, as data.
pub fn become_main_process() -> MainProcessReset {
    MainProcessReset {
        process_name: MAIN_PROCESS_NAME,
        tempdir_dropped: true,
        parent_cleared: true,
        main_alias: MAIN_ALIAS_MODULE,
    }
}
