//! Gateway subcommand for the Hermes CLI.
//!
//! PARITY: `hermes_cli/gateway.py` @ a6d60ed (whole module). Handles
//! `hermes gateway [run|start|stop|restart|status|install|uninstall|setup|list|migrate]`.
//!
//! DIVERGENCES (documented per the parity contract):
//! * Upstream imports ~30 sibling modules at import time. The modules that are
//!   separate inventory keys (`gateway_launchd`, `gateway_setup_wizard`,
//!   `gateway_status_notes`, `gateway_windows`, `gateway_service_owner`,
//!   `gateway.*`, ...) are not ported yet; the calls this module makes into
//!   them cross documented seam traits below, installed by the owning crates
//!   exactly like `lifecycle.rs`. An uninstalled seam models the upstream
//!   call-time `ImportError` arm of the surrounding `try`/`except`.
//! * Upstream's dead re-export imports (`Colors`, `color`, `line_input`,
//!   `get_env_value`, `save_env_value`, `write_platform_config_field`, and the
//!   unused `gateway_launchd` / `gateway_setup_wizard` names) have no call
//!   sites in the module body and are not re-declared.
//! * `psutil` has no Rust equivalent. Upstream itself falls back from psutil to
//!   `ps`/`/proc`/wmic probes whenever the import or a call fails; this port
//!   always uses those same subprocess/`/proc` fallbacks. Process start times
//!   (psutil-only) read as `None`, the value upstream's fallbacks produce.
//! * `_make_exit_diag` records the interpreter fields as the Rust runtime
//!   equivalents (`platform` only; upstream also logged the Python version,
//!   which has no meaning in this port).
//! * `run_gateway`'s `sys.path` insert is a Python import bootstrap with no
//!   Rust counterpart and is omitted; the atexit diagnostic hook is modeled as
//!   a drop guard with the same `atexit.hook` tag.
//! * `print` goes to stdout and `file=sys.stderr` to stderr, as upstream.
//!
//! SEAMS (upstream module → trait):
//! * `gateway.status`, `gateway.systemd_scope`,
//!   `gateway.restart.is_gateway_supervisor_process` → [`Status`]
//! * `hermes_cli.profiles` → [`Profiles`]
//! * `hermes_cli.gateway_profile_lifecycle`, `gateway_lifecycle_guards` →
//!   [`ProfileLifecycle`]
//! * `gateway.host_attach`, `hermes_cli.gateway_host_record`,
//!   `agent.secret_scope.is_multiplex_active`,
//!   `gateway.host_rendezvous` → [`HostAttach`]
//! * `gateway.run` → [`Runner`]
//! * `gateway.restart` parse/resolve surface → [`RestartPolicy`]
//! * `hermes_cli.gateway_restart_watcher`, `gateway_restart_env`,
//!   `update_cmd_drain_report`, `gateway_supervised_restart`,
//!   `_subprocess_compat`, `hermes_logging.redact_detached_stdio` →
//!   [`RestartSupport`]
//! * `hermes_cli.gateway_launchd` → [`LaunchdSeam`]
//! * `hermes_cli.gateway_windows` → [`WindowsService`]
//! * `hermes_cli.service_manager` (s6) → [`ServiceManager`]
//! * `hermes_cli.gateway_service_owner` → [`ServiceOwner`]
//! * `hermes_cli.gateway_status_notes`, `gateway_command_errors`,
//!   `gateway_multiplex_mode`, `gateway_multiplex_served`,
//!   `gateway_migrate` → [`StatusNotes`]
//! * `hermes_cli._launchers`, `_startup_fast`, `pm.lock`, `steward` →
//!   [`Launcher`]
//! * `hermes_cli.config` (`is_managed`/`managed_error`) and `gateway.config` →
//!   [`ConfigSource`]; raw config reads go through the ported `hermes-config`
//!   crate (`read_raw_config`), a real dependency.
//! * `hermes_cli.setup` prompts + `gateway_setup_wizard.gateway_setup`,
//!   `gateway_setup_service` → [`SetupUi`]; the `print_*` helpers are the
//!   ported `cli_output` module of this crate.
//! * `hermes_startup_watchdog`, `observability.begin_process` → [`StartupHooks`]
//! * `hermes_cli.update_fleet_scope`, `dashboard_procs`,
//!   `gateway_migrate_guards.pid_is_other_users` → [`FleetScope`]
//!
//! `hermes_constants` surfaces (`get_hermes_home`, `get_real_home`,
//! `is_termux`, `is_wsl`, `is_container`, `display_hermes_home`, node dirs)
//! come from the ported `hermes-constants` crate, the upstream module's own
//! import target.

use parking_lot::RwLock;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// =============================================================================
// Command plumbing: sys.exit / errors / captured processes
// =============================================================================

/// PARITY: `GATEWAY_SERVICE_RESTART_EXIT_CODE` (gateway/restart.py line 13) —
/// EX_TEMPFAIL: ask the service manager to restart after a graceful drain.
pub const GATEWAY_SERVICE_RESTART_EXIT_CODE: i32 = 75;

/// PARITY: `GATEWAY_FATAL_CONFIG_EXIT_CODE` (gateway/restart.py line 17) —
/// EX_CONFIG: fatal configuration error; the s6 finish script maps it to 125.
pub const GATEWAY_FATAL_CONFIG_EXIT_CODE: i32 = 78;

/// PARITY: `EXTERNAL_GATEWAY_SUPERVISOR_ENV` (gateway/restart.py line 37) —
/// set by `hermes gateway run --external-supervisor`.
pub const EXTERNAL_GATEWAY_SUPERVISOR_ENV: &str = "HERMES_GATEWAY_EXTERNAL_SUPERVISOR";

/// A `sys.exit(code)` request from a command handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayExit {
    pub code: i32,
}

/// Errors a gateway command can raise upstream, before `gateway_command`'s
/// `except` clauses translate them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    /// `UserSystemdUnavailableError` — `systemctl --user` cannot reach the
    /// user D-Bus session; the message carries the remediation text.
    UserSystemdUnavailable(String),
    /// `SystemScopeRequiresRootError` — system-scope operation as non-root.
    SystemScopeRequiresRoot(String),
    /// `subprocess.CalledProcessError` — systemctl exited non-zero.
    ServiceProcess(Capture),
    /// `RuntimeError` raised by a ported body.
    Runtime(String),
    /// A `sys.exit(code)` request.
    Exit(GatewayExit),
}

pub type CmdResult = Result<(), GatewayError>;

fn sys_exit(code: i32) -> GatewayError {
    GatewayError::Exit(GatewayExit { code })
}

/// Captured output of one probe process (upstream `_CAPTURE_TEXT` runs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capture {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Capture {
    fn is_success(&self) -> bool {
        self.returncode == 0
    }
}

/// Run `argv` capturing stdout/stderr, killing it after `timeout` (upstream's
/// `subprocess.run(..., timeout=N, **_CAPTURE_TEXT, check=False)`).
///
/// Upstream raises `subprocess.TimeoutExpired` / `FileNotFoundError`; every
/// caller in this module treats both as "probe failed", which `None` models.
/// Output above the OS pipe buffer drains only after exit — the probes here
/// return small listings.
pub fn bounded_capture(argv: &[String], timeout: Duration) -> Option<Capture> {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let start = Instant::now();
    let mut code: Option<i32> = None;
    while start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(status)) => {
                code = Some(status.code().unwrap_or(-1));
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    if code.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let mut out = String::new();
    let mut err = String::new();
    if let Some(mut p) = child.stdout.take() {
        let _ = p.read_to_string(&mut out);
    }
    if let Some(mut p) = child.stderr.take() {
        let _ = p.read_to_string(&mut err);
    }
    Some(Capture {
        returncode: code.unwrap_or(-1),
        stdout: out,
        stderr: err,
    })
}

/// Run `argv` with inherited stdio (upstream's uncaptured `subprocess.run`),
/// killed after `timeout`; `None` on spawn failure or timeout.
fn run_inherit(argv: &[String], timeout: Duration) -> Option<i32> {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    let mut child = cmd.spawn().ok()?;
    let start = Instant::now();
    loop {
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code().unwrap_or(-1)),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    }
}

/// `shutil.which` — PATH search for an executable (documented minimal
/// re-declaration; upstream relies on `shutil.which` throughout).
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// PARITY: `agent.deadline.poll_until` — poll `predicate` every `interval`
/// seconds up to `timeout`; True once it answers True. Re-declared locally
/// (documented minimal re-declaration of the deadline helper).
fn poll_until(predicate: impl Fn() -> bool, timeout: f64, interval: f64) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
    let gap = Duration::from_secs_f64(interval.max(0.0));
    loop {
        if predicate() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(gap);
    }
}

// =============================================================================
// Platform predicates (upstream `is_linux`/`is_macos`/`is_windows` + the
// `hermes_constants` probes). Upstream tests monkeypatch these constantly, so
// the module keeps an override seam: `None` fields fall through to the real
// platform answer, tests install the values the upstream tests patch in.
// =============================================================================

#[derive(Default, Clone, Copy, Debug)]
pub struct PlatformProbe {
    pub linux: Option<bool>,
    pub macos: Option<bool>,
    pub windows: Option<bool>,
    pub termux: Option<bool>,
    pub wsl: Option<bool>,
    pub container: Option<bool>,
}

static PLATFORM: RwLock<PlatformProbe> = RwLock::new(PlatformProbe {
    linux: None,
    macos: None,
    windows: None,
    termux: None,
    wsl: None,
    container: None,
});

/// Install per-predicate overrides (upstream's test monkeypatching); `None`
/// restores the real platform answer.
pub fn set_platform_probe(probe: PlatformProbe) {
    *PLATFORM.write() = probe;
}

fn probe() -> PlatformProbe {
    *PLATFORM.read()
}

/// PARITY: `is_linux` — `sys.platform.startswith("linux")`.
pub fn is_linux() -> bool {
    probe().linux.unwrap_or(cfg!(target_os = "linux"))
}

/// PARITY: `is_macos` — `sys.platform == "darwin"`.
pub fn is_macos() -> bool {
    probe().macos.unwrap_or(cfg!(target_os = "macos"))
}

/// PARITY: `is_windows` — `sys.platform == "win32"`.
pub fn is_windows() -> bool {
    probe().windows.unwrap_or(cfg!(target_os = "windows"))
}

/// PARITY: `hermes_constants.is_termux` (via the ported constants crate).
pub fn is_termux() -> bool {
    probe().termux.unwrap_or(hermes_constants::is_termux())
}

/// PARITY: `hermes_constants.is_wsl` (via the ported constants crate).
pub fn is_wsl() -> bool {
    probe().wsl.unwrap_or(hermes_constants::is_wsl())
}

/// PARITY: `hermes_constants.is_container` (via the ported constants crate).
pub fn is_container() -> bool {
    probe().container.unwrap_or(hermes_constants::is_container())
}

// =============================================================================
// Seams
// =============================================================================

/// Errors `terminate_pid` can raise (upstream `ProcessLookupError`,
/// `PermissionError`, `OSError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PidError {
    Lookup,
    Permission,
    Os(String),
}

/// One respawn-storm observation (`gateway.status.record_start_and_check_storm`).
#[derive(Debug, Clone, PartialEq)]
pub struct StormRecord {
    pub count: i64,
    pub window_s: f64,
    pub backoff_s: f64,
}

/// PARITY: `gateway.status` (+ the supervisor-marker predicates from
/// `gateway.systemd_scope._is_supervised_gateway_process` and
/// `gateway.restart.is_gateway_supervisor_process`).
pub trait Status: Send + Sync {
    /// `terminate_pid(pid, force=..., expected_start_time=...)`.
    fn terminate_pid(
        &self,
        pid: i32,
        force: bool,
        expected_start_time: Option<f64>,
    ) -> Result<(), PidError>;
    /// `get_running_pid(pid_file=None)` — validated live PID of this profile's
    /// gateway; `pid_file` names an explicit profile record.
    fn get_running_pid(&self, pid_file: Option<&Path>) -> Option<i32>;
    /// `get_running_pid_identity_strict(pid_file)` — `(pid, create_time)`;
    /// `None` when the record does not identify a live process.
    fn get_running_pid_identity_strict(&self, pid_file: &Path) -> Option<(i32, f64)>;
    /// `remove_pid_file()`.
    fn remove_pid_file(&self);
    /// `get_process_start_time(pid)` — process start (epoch seconds), `None`
    /// when unknown.
    fn get_process_start_time(&self, pid: i32) -> Option<f64>;
    /// `write_planned_stop_marker(pid)`.
    fn write_planned_stop_marker(&self, pid: i32);
    /// `read_runtime_status()` — the persisted `gateway_state.json` payload.
    fn read_runtime_status(&self) -> Option<Value>;
    /// `runtime_status_is_stale(state)`.
    fn runtime_status_is_stale(&self, state: &Value) -> bool;
    /// `runtime_status_pid_is_live(state)`.
    fn runtime_status_pid_is_live(&self, state: &Value) -> bool;
    /// `runtime_status_heartbeat_age_s(state)`.
    fn runtime_status_heartbeat_age_s(&self, state: &Value) -> Option<f64>;
    /// `parse_active_agents(value)`.
    fn parse_active_agents(&self, value: Option<&Value>) -> usize;
    /// `looks_like_gateway_command_line(command)`.
    fn looks_like_gateway_command_line(&self, command: &str) -> bool;
    /// `looks_like_gateway_runtime_command_line(command)`.
    fn looks_like_gateway_runtime_command_line(&self, command: &str) -> bool;
    /// `profile_flag_value(command)`.
    fn profile_flag_value(&self, command: &str) -> Option<String>;
    /// `hermes_home_assignments(command_lc)` — non-empty when the argv names
    /// a `HERMES_HOME=`.
    fn hermes_home_assignments(&self, command_lc: &str) -> Vec<String>;
    /// `command_line_names_hermes_home(command_lc, home_lc)`.
    fn command_line_names_hermes_home(&self, command_lc: &str, home_lc: &str) -> bool;
    /// `_pid_from_record(record)`.
    fn pid_from_record(&self, record: &Value) -> i32;
    /// `_read_pid_record()`.
    fn read_pid_record(&self) -> Option<Value>;
    /// `_read_gateway_lock_record()`.
    fn read_gateway_lock_record(&self) -> Option<Value>;
    /// `_pid_record_belongs_to_current_profile(record)`.
    fn pid_record_belongs_to_current_profile(&self, record: &Value) -> bool;
    /// `record_start_and_check_storm(max_starts=..., window_s=...)` — `None`
    /// when no storm.
    fn record_start_and_check_storm(&self, max_starts: i64, window_s: f64) -> Option<StormRecord>;
    /// `gateway.systemd_scope._is_supervised_gateway_process()`.
    fn is_supervised_gateway_process(&self) -> bool;
    /// `gateway.restart.is_gateway_supervisor_process()`.
    fn is_gateway_supervisor_process(&self) -> bool;
    /// `gateway.status._get_process_hermes_home()`.
    fn get_process_hermes_home(&self) -> Option<PathBuf>;
    /// `gateway.status._same_hermes_home(a, b)`.
    fn same_hermes_home(&self, a: Option<&Path>, b: Option<&Path>) -> bool;
}

/// PARITY: `hermes_cli.profiles` (list surface used by this module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileInfo {
    pub name: String,
    pub path: PathBuf,
    pub is_default: bool,
    pub gateway_running: bool,
}

pub trait Profiles: Send + Sync {
    /// `list_profiles()`.
    fn list_profiles(&self) -> Vec<ProfileInfo>;
    /// `get_active_profile_name()`.
    fn get_active_profile_name(&self) -> Option<String>;
    /// `normalize_profile_name(name)`.
    fn normalize_profile_name(&self, name: &str) -> String;
    /// `profile_is_standalone(home)`.
    fn profile_is_standalone(&self, home: &Path) -> bool;
}

/// PARITY: `hermes_cli.gateway_profile_lifecycle` +
/// `hermes_cli.gateway_lifecycle_guards`.
pub trait ProfileLifecycle: Send + Sync {
    /// `owned_gateway_pid()`.
    fn owned_gateway_pid(&self) -> Option<i32>;
    /// `mark_planned_stop(pid)`.
    fn mark_planned_stop(&self, pid: i32);
    /// `profile_lifecycle(action, args)` — True when it handled the verb.
    fn profile_lifecycle(&self, action: &str, args: &GatewayCommandArgs) -> bool;
    /// `host_scope_for_all_verb(owner, body)` — runs `body` with the host
    /// root's scope applied (upstream context manager).
    fn host_scope_for_all_verb(&self, owner: Option<&HostGateway>, body: &mut dyn FnMut());
    /// `report_profile_stop_failure()`.
    fn report_profile_stop_failure(&self);
    /// `restart_all_verb_scope(owner)` — performs the enter side effects and
    /// returns the `owe_online_notice` callback the body must invoke once the
    /// old host is gone (upstream context manager, reshaped: the enter step
    /// never aborts the body).
    fn restart_all_verb_scope(&self, owner: Option<&HostGateway>) -> Box<dyn Fn()>;
    /// `gateway_lifecycle_guards.refuse_while_sessions_live(verb, args)`.
    fn refuse_while_sessions_live(&self, verb: &str, args: &GatewayCommandArgs) -> CmdResult;
    /// `print_parked_status()`.
    fn print_parked_status(&self) -> bool;
}

/// Host-attach verdicts (`gateway.host_attach.ATTACH`/`REFUSE`/`REPLACE_HOST`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachOutcome {
    Attach,
    Refuse,
    ReplaceHost,
}

/// PARITY: `gateway.host_attach.decide` result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachDecision {
    pub outcome: AttachOutcome,
    pub message: String,
    pub transient: bool,
}

/// PARITY: `gateway.host_attach.HostGateway`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostGateway {
    pub home: PathBuf,
    pub profile_label: String,
    /// The profiles the host process serves (`record.profiles`).
    pub profiles: Vec<String>,
    pub pid: i32,
}

impl HostGateway {
    /// PARITY: `HostGateway.describe()` — the one-line identity used in CLI
    /// copy; the upstream method formats "gateway for <profiles> on <home>".
    pub fn describe(&self) -> String {
        format!(
            "gateway serving {} (PID {})",
            if self.profiles.is_empty() {
                "unknown".to_string()
            } else {
                self.profiles.join(", ")
            },
            self.pid
        )
    }
}

/// PARITY: `gateway.host_attach` + `hermes_cli.gateway_host_record` + the
/// multiplex identity probes of `agent.secret_scope` / `gateway.host_rendezvous`
/// used by `_restart_argv_is_host_gateway`.
pub trait HostAttach: Send + Sync {
    /// `decide(home, replace=...)`; `Err` models the exception upstream
    /// catches (`decision = None`).
    fn decide(&self, home: &Path, replace: bool) -> Result<AttachDecision, String>;
    /// `host_gateway_serving(profile_name)`; `Err` models the probe failure
    /// upstream swallows.
    fn host_gateway_serving(&self, profile_name: &str) -> Result<Option<HostGateway>, String>;
    /// `launched_by_other_tenant(gateway_home, current_home)`.
    fn launched_by_other_tenant(&self, gateway_home: &Path, current_home: &Path) -> bool;
    /// `standalone_rescan_message(profile_name)`.
    fn standalone_rescan_message(&self, profile_name: &str) -> String;
    /// `host_gateway()` — the live host multiplexer for `--all` verbs.
    fn host_gateway(&self) -> Result<Option<HostGateway>, String>;
    /// `hermes_cli.gateway_host_record._discard_dead_host_record()`.
    fn discard_dead_host_record(&self);
    /// `hermes_cli.gateway_host_record._forget_host_gateway_probe()`.
    fn forget_host_gateway_probe(&self);
    /// `agent.secret_scope.is_multiplex_active()`.
    fn is_multiplex_active(&self) -> bool;
    /// `gateway.host_rendezvous.read_record(ROLE_GATEWAY)` →
    /// `(names_live_owner, profiles)`; `None` when no record.
    fn read_gateway_host_record(&self) -> Option<(bool, Vec<String>)>;
}

/// PARITY: `gateway.run.start_gateway` outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartOutcome {
    /// The coroutine returned its success flag.
    Done(bool),
    /// The coroutine raised `SystemExit(code)` (`code=None` upstream maps to 0).
    Exit(i32),
}

/// PARITY: `gateway.run` — the actual gateway server entry point.
pub trait Runner: Send + Sync {
    /// `start_gateway(replace=..., force=..., verbosity=..., idle_exit=...)`;
    /// `Err` models the exceptions upstream re-raises (`BaseException`).
    fn start_gateway(
        &self,
        replace: bool,
        force: bool,
        verbosity: Option<i32>,
        idle_exit: bool,
    ) -> Result<StartOutcome, String>;
    /// `_exit_after_graceful_shutdown(code)` — the wedge-proof hard exit.
    fn exit_after_graceful_shutdown(&self, code: i32);
}

/// PARITY: `gateway.restart` — the drain/timeout parse and resolve surface
/// this module consumes (the constants live beside it as re-declared consts).
pub trait RestartPolicy: Send + Sync {
    /// `parse_restart_drain_timeout(raw)` — falsy falls back to the default.
    fn parse_restart_drain_timeout(&self, raw: Option<&str>) -> f64;
    /// `parse_cron_drain_timeout(raw)` — `0` is a deliberate opt-out.
    fn parse_cron_drain_timeout(&self, raw: Option<&str>) -> f64;
    /// `parse_restart_after_turn_timeout(raw)`.
    fn parse_restart_after_turn_timeout(&self, raw: Option<&str>) -> f64;
    /// `resolve_restart_exit_wait_budget(drain, after_turn, cron)`.
    fn resolve_restart_exit_wait_budget(&self, drain: f64, after_turn: f64, cron: f64) -> f64;
    /// `resolve_systemd_timeout_stop_sec(drain, cron)`.
    fn resolve_systemd_timeout_stop_sec(&self, drain: f64, cron: f64) -> i64;
}

/// Detach flags for a Windows `CREATE_NO_WINDOW` spawn
/// (`_subprocess_compat.windows_detach_popen_kwargs` reshaped to the single
/// creation-flags value `std::os::windows::process::CommandExt` consumes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsDetach {
    pub creation_flags: u32,
}

/// PARITY: the restart-orchestration helpers from unported modules:
/// `hermes_cli.gateway_restart_watcher.watcher_source`,
/// `hermes_cli.gateway_restart_env.restart_watcher_env`,
/// `hermes_cli.update_cmd_drain_report`,
/// `hermes_cli.gateway_supervised_restart`,
/// `hermes_cli._subprocess_compat`, and
/// `hermes_logging.redact_detached_stdio`.
pub trait RestartSupport: Send + Sync {
    /// `watcher_source(old_pid, respawn_cwd=..., respawn_env_overlay=...,
    /// timeout_s=..., project_root=...)` — the watcher script source.
    fn watcher_source(
        &self,
        old_pid: i32,
        respawn_cwd: &str,
        respawn_env_overlay: &[(String, String)],
        timeout_s: u64,
        project_root: &str,
    ) -> String;
    /// `restart_watcher_env(run_argv, host=..., home=...)` — the watcher
    /// (and therefore gateway child) environment.
    fn restart_watcher_env(
        &self,
        run_argv: &[String],
        host: bool,
        home: Option<&str>,
    ) -> Vec<(String, String)>;
    /// `drain_progress_reporter(budget_s)` reshaped to the per-poll tick the
    /// reporter's closure performs.
    fn drain_report_tick(&self, budget_s: f64);
    /// `leave_restart_pending(pid, label, start_time=...)`.
    fn leave_restart_pending(&self, pid: i32, label: &str, start_time: Option<f64>) -> bool;
    /// `describe_active_work_unit(unit)`.
    fn describe_active_work_unit(&self, unit: &Value) -> String;
    /// `gateway_declares_external_supervisor(pid)`.
    fn gateway_declares_external_supervisor(&self, pid: i32) -> bool;
    /// `refuse_restart_of_service_managed_gateway(pid)`.
    fn refuse_restart_of_service_managed_gateway(&self, pid: Option<i32>) -> CmdResult;
    /// `restart_externally_supervised_gateway(pid)`.
    fn restart_externally_supervised_gateway(&self, pid: i32) -> CmdResult;
    /// `start_restart_replacement(args, force=...)`.
    fn start_restart_replacement(&self, args: &GatewayCommandArgs, force: bool) -> CmdResult;
    /// `windows_detach_popen_kwargs()` (Windows only).
    fn windows_detach_popen_kwargs(&self) -> Option<WindowsDetach>;
    /// `windows_detach_flags_without_breakaway()` (Windows only).
    fn windows_detach_flags_without_breakaway(&self) -> Option<WindowsDetach>;
    /// `windows_hide_flags()` (Windows only).
    fn windows_hide_flags(&self) -> u32;
    /// `_WINDOWS_GATEWAY_BREAKAWAY_ENV` name (Windows only).
    fn windows_gateway_breakaway_env(&self) -> &'static str;
    /// `bounded_probe_run(argv, timeout=..., errors="ignore")` — `None` on
    /// failure/timeout, mirroring the wrapper's contract.
    fn bounded_probe_run(&self, argv: &[String], timeout: f64) -> Option<Capture>;
    /// `hermes_logging.redact_detached_stdio()`.
    fn redact_detached_stdio(&self);
}

/// PARITY: `hermes_cli.gateway_launchd` — only the names this module's ported
/// code calls; the rest of that module's surface ships with its own port.
pub trait LaunchdSeam: Send + Sync {
    /// `get_launchd_label()`.
    fn get_launchd_label(&self) -> String;
    /// `_launchctl_label_supervising_process(label)`.
    fn launchctl_label_supervising_process(&self, label: &str) -> bool;
    /// `_launchd_unsupported_marker_exists()`.
    fn launchd_unsupported_marker_exists(&self) -> bool;
    /// `_spawn_detached_gateway()`.
    fn spawn_detached_gateway(&self) -> bool;
    /// `launchd_install(force, start_now=..., force_unit_path=...)`.
    fn launchd_install(&self, force: bool, start_now: Option<bool>, force_unit_path: bool) -> CmdResult;
    /// `launchd_uninstall()`.
    fn launchd_uninstall(&self) -> CmdResult;
    /// `launchd_start()`.
    fn launchd_start(&self) -> CmdResult;
    /// `launchd_stop()`.
    fn launchd_stop(&self) -> CmdResult;
    /// `launchd_restart()`.
    fn launchd_restart(&self) -> CmdResult;
    /// `launchd_status(deep)`.
    fn launchd_status(&self, deep: bool);
}

/// PARITY: `hermes_cli.gateway_windows` — the Windows service backend.
pub trait WindowsService: Send + Sync {
    /// `is_installed()`.
    fn is_installed(&self) -> bool;
    /// `install(force=..., start_now=..., start_on_login=...,
    /// elevated_handoff=...)`.
    fn install(
        &self,
        force: bool,
        start_now: Option<bool>,
        start_on_login: Option<bool>,
        elevated_handoff: bool,
    ) -> CmdResult;
    /// `start()` / `stop()` / `restart()` / `uninstall()` / `status(deep)`.
    fn start(&self) -> CmdResult;
    fn stop(&self) -> CmdResult;
    fn restart(&self) -> CmdResult;
    fn uninstall(&self) -> CmdResult;
    fn status(&self, deep: bool);
    /// `_drain_gateway_pid(pid, timeout)`.
    fn drain_gateway_pid(&self, pid: i32, timeout: f64) -> bool;
    /// `_force_terminate_known_gateway_pids({pid: expected_start_time})`.
    fn force_terminate_known_gateway_pids(&self, pids: &[(i32, Option<f64>)]);
    /// `_windows_stop_drain_timeout()`.
    fn windows_stop_drain_timeout(&self) -> f64;
    /// `windowless_gateway_restart_spec(run_argv, home=...)` —
    /// `(run_argv, respawn_cwd, respawn_env_overlay)`; `Err` models the
    /// exception upstream falls back from.
    fn windowless_gateway_restart_spec(
        &self,
        run_argv: &[String],
        home: Option<&str>,
    ) -> Result<(Vec<String>, String, Vec<(String, String)>), String>;
    /// `get_task_name()`.
    fn get_task_name(&self) -> String;
    /// `hermes_owns_windows_service(name, binpath, roots)`.
    fn hermes_owns_windows_service(&self, name: &str, binpath: &str, roots: &[PathBuf]) -> bool;
    /// `hermes_service_roots()`.
    fn hermes_service_roots(&self) -> Vec<PathBuf>;
}

/// PARITY: `hermes_cli.service_manager` — the s6 container supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum S6Error {
    GatewayNotRegistered,
    Other(String),
}

pub trait ServiceManager: Send + Sync {
    /// `detect_service_manager()` — `"s6"` or another manager name; `None`
    /// when none.
    fn detect_service_manager(&self) -> Option<String>;
    /// `get_service_manager().scandir` — the slot directory, when exposed.
    fn scandir(&self) -> Option<PathBuf>;
    /// `get_service_manager().is_running(service)`.
    fn is_running(&self, service: &str) -> Result<bool, String>;
    /// `get_service_manager().list_profile_gateways()`.
    fn list_profile_gateways(&self) -> Vec<String>;
    /// `start/stop/restart(service)`; `Err(S6Error::GatewayNotRegistered)`
    /// models `GatewayNotRegisteredError`.
    fn act(&self, action: &str, service: &str) -> Result<(), S6Error>;
    /// `register_unregistered_profile_gateway(mgr, profile)`.
    fn register_unregistered_profile_gateway(&self, profile: &str) -> bool;
}

/// PARITY: `hermes_cli.gateway_service_owner` — unit ownership guards.
pub trait ServiceOwner: Send + Sync {
    /// `unit_belongs_to_caller(unit_path, system, operation, run_as_user)`.
    fn unit_belongs_to_caller(
        &self,
        unit_path: &Path,
        system: bool,
        operation: &str,
        run_as_user: Option<&str>,
    ) -> bool;
    /// `refuse_service_write(new_unit, kind, system=..., run_as_user=...)` —
    /// True when the write must be refused.
    fn refuse_service_write(&self, new_unit: &str, kind: &str, system: bool, run_as_user: Option<&str>) -> bool;
    /// `foreign_systemd_unit_home(system)` — the other install's home the
    /// unit pins, when any.
    fn foreign_systemd_unit_home(&self, system: bool) -> Option<PathBuf>;
    /// `refuse_foreign_systemd_unit(action, system)`.
    fn refuse_foreign_systemd_unit(&self, action: &str, system: bool) -> CmdResult;
}

/// PARITY: `hermes_cli.gateway_status_notes` +
/// `hermes_cli.gateway_command_errors.explain_service_failure` +
/// `hermes_cli.gateway_multiplex_mode` / `gateway_multiplex_served` +
/// `hermes_cli.gateway_migrate` call-ins.
pub trait StatusNotes: Send + Sync {
    /// `print_scrubbed_output(completed)`.
    fn print_scrubbed_output(&self, capture: &Capture);
    /// `print_standalone_by_config()`.
    fn print_standalone_by_config(&self);
    /// `report_incompatible_owner(pids)` — True when the verdict reported an
    /// incompatible (older) gateway.
    fn report_incompatible_owner(&self, pids: &[i32]) -> bool;
    /// `gateway_multiplex_mode.recorded_standalone_warning_lines()`.
    fn recorded_standalone_warning_lines(&self) -> Vec<String>;
    /// `gateway_multiplex_mode.STANDALONE_DEPRECATION_NOTICE`.
    fn standalone_deprecation_notice(&self) -> String;
    /// `gateway_multiplex_served.format_ingress_url_lines(per_platform,
    /// indent=...)`.
    fn format_ingress_url_lines(&self, per_platform: &Value, indent: &str) -> Vec<String>;
    /// `gateway_multiplex_served.served_profile_ingress_urls(profile)`.
    fn served_profile_ingress_urls(&self, profile: Option<&str>) -> Option<Value>;
    /// `gateway_multiplex_served.served_profile_unserved_platforms(profile)`.
    fn served_profile_unserved_platforms(&self, profile: &str) -> Option<Value>;
    /// `gateway_multiplex_served.live_default_gateway_pid()`.
    fn live_default_gateway_pid(&self) -> Option<i32>;
    /// `gateway_multiplex_served.recorded_served_profiles(root)`.
    fn recorded_served_profiles(&self, root: &Path) -> Option<Vec<String>>;
    /// `gateway_multiplex_mode.explicit_multiplex_flag(root)`.
    fn explicit_multiplex_flag(&self, root: &Path) -> Option<bool>;
    /// `gateway_migrate.duplicate_credential_findings()`.
    fn duplicate_credential_findings(&self) -> Vec<String>;
    /// `gateway_migrate.cmd_migrate(args)`.
    fn cmd_migrate(&self, args: &GatewayCommandArgs) -> CmdResult;
    /// `explain_service_failure(exc)` — the guidance lines, or `None` when
    /// the caller should re-raise.
    fn explain_service_failure(&self, error: &GatewayError) -> Option<Vec<String>>;
}

/// PARITY: `hermes_cli._launchers` + `_startup_fast.project_root_str` +
/// `pm.lock.Facts` + `hermes_cli.steward`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationCommand<'a> {
    pub args: &'a [String],
    pub module: Option<&'a str>,
    pub python: &'a str,
    pub home: &'a str,
}

pub trait Launcher: Send + Sync {
    /// `_startup_fast.project_root_str()`.
    fn project_root(&self) -> PathBuf;
    /// `runtime_command(root, args)`.
    fn runtime_command(&self, root: &Path, args: &[String]) -> Vec<String>;
    /// `installation_command(root, ...)` — argv of the install command.
    fn installation_command(&self, root: &Path, spec: &InstallationCommand<'_>) -> Vec<String>;
    /// `resolve_store_python(root)`.
    fn resolve_store_python(&self, root: &Path) -> Option<PathBuf>;
    /// `len(ENTRY_POINTS)`.
    fn entry_points_count(&self) -> usize;
    /// `ensure_install_launchers(root, local)`.
    fn ensure_install_launchers(&self, root: &Path, local: &Path) -> Vec<PathBuf>;
    /// `publishes_service_launcher(root)`.
    fn publishes_service_launcher(&self, root: &Path) -> bool;
    /// `pm.lock.Facts(store / "facts.json").env_for(name, store)["PATH"]`
    /// for `node`/`npm`/`npx`, dirs present on disk.
    fn pm_managed_node_dirs(&self, home: &Path) -> Vec<String>;
    /// `steward.sealed_steward(root) == steward.STEWARD_APT_TERMUX`.
    fn is_apt_termux_steward(&self, root: &Path) -> bool;
}

/// PARITY: `hermes_cli.config` (managed-mode guards) + `gateway.config`
/// (gateway service configuration).
pub trait ConfigSource: Send + Sync {
    /// `is_managed()`.
    fn is_managed(&self) -> bool;
    /// `managed_error(action)` — prints the managed-mode refusal.
    fn managed_error(&self, action: &str);
    /// `load_gateway_config()` → the config document; `Err` models the
    /// exception callers swallow.
    fn load_gateway_config(&self) -> Result<Value, String>;
    /// `coerce_systemd_watchdog_seconds(value)`.
    fn coerce_systemd_watchdog_seconds(&self, value: &Value) -> i64;
    /// `gateway.platforms.api_server.listen_address(extra)` → `(host, port)`.
    fn api_server_listen_address(&self, extra: &Value) -> (String, u16);
}

/// PARITY: `hermes_cli.setup` prompts + `gateway_setup_wizard.gateway_setup`
/// + `hermes_cli.gateway_setup_service`.
pub trait SetupUi: Send + Sync {
    /// `setup.prompt(question, default=...)`.
    fn prompt(&self, question: &str, default: &str) -> String;
    /// `setup.prompt_choice(question, choices, default=...)` — index chosen.
    fn prompt_choice(&self, question: &str, choices: &[String], default: usize) -> usize;
    /// `setup.prompt_yes_no(question, default=...)`.
    fn prompt_yes_no(&self, question: &str, default: bool) -> bool;
    /// `gateway_setup()`.
    fn gateway_setup(&self) -> CmdResult;
    /// `gateway_setup_service.install_after_setup(args)`.
    fn install_after_setup(&self, args: &GatewayCommandArgs) -> bool;
    /// `gateway_setup_service.record_service_choice(choice)`.
    fn record_service_choice(&self, choice: &str);
}

/// PARITY: `hermes_startup_watchdog` +
/// `hermes_cli.observability.shared_metrics_process.begin_process`.
pub trait StartupHooks: Send + Sync {
    /// `ENV_STARTUP_WATCHDOG` name.
    fn env_watchdog(&self) -> &'static str;
    /// `ENV_STARTUP_WATCHDOG_TIMEOUT_S` name.
    fn env_watchdog_timeout(&self) -> &'static str;
    /// `startup_watchdog_disabled()`.
    fn disabled(&self) -> bool;
    /// `arm_startup_watchdog()`.
    fn arm(&self);
    /// `disarm_startup_watchdog()`.
    fn disarm(&self);
    /// `kick_startup_watchdog(extra_s=...)`.
    fn kick(&self, extra_s: f64);
    /// `begin_process("gateway")`.
    fn begin_process(&self, name: &str);
}

/// PARITY: `hermes_cli.update_fleet_scope.partition_gateway_pids_by_scope` +
/// `hermes_cli.dashboard_procs` + `gateway_migrate_guards.pid_is_other_users`.
pub trait FleetScope: Send + Sync {
    /// `partition_gateway_pids_by_scope(pids)` → `(ours, [(pid, home)])`.
    fn partition_gateway_pids_by_scope(&self, pids: &[i32]) -> (Vec<i32>, Vec<(i32, Option<String>)>);
    /// `dashboard_procs._hermes_home_for_pid(pid)`.
    fn hermes_home_for_pid(&self, pid: i32) -> Option<String>;
    /// `dashboard_procs._normalized_home_for_compare(home)`.
    fn normalized_home_for_compare(&self, home: &str) -> String;
    /// `dashboard_procs._process_age_seconds(pid)`.
    fn process_age_seconds(&self, pid: i32) -> Option<f64>;
    /// `gateway_migrate_guards.pid_is_other_users(pid)`.
    fn pid_is_other_users(&self, pid: i32) -> bool;
}

macro_rules! seam {
    ($static_name:ident, $accessor:ident, $setter:ident, $trait:ident, $doc:expr) => {
        static $static_name: RwLock<Option<Arc<dyn $trait>>> = RwLock::new(None);
        #[doc = $doc]
        pub fn $setter(impl_: Option<Arc<dyn $trait>>) {
            *$static_name.write() = impl_;
        }
        fn $accessor() -> Option<Arc<dyn $trait>> {
            $static_name.read().clone()
        }
    };
}

seam!(
    STATUS,
    status,
    set_status,
    Status,
    "Install the `gateway.status` seam (`set_status(Some(Arc::new(...))))`."
);
seam!(
    PROFILES,
    profiles,
    set_profiles,
    Profiles,
    "Install the `hermes_cli.profiles` seam."
);
seam!(
    PROFILE_LIFECYCLE,
    profile_lifecycle_seam,
    set_profile_lifecycle,
    ProfileLifecycle,
    "Install the `gateway_profile_lifecycle`/`gateway_lifecycle_guards` seam."
);
seam!(
    HOST_ATTACH,
    host_attach,
    set_host_attach,
    HostAttach,
    "Install the `gateway.host_attach`/`gateway_host_record` seam."
);
seam!(RUNNER, runner, set_runner, Runner, "Install the `gateway.run` seam.");
seam!(
    RESTART_POLICY,
    restart_policy,
    set_restart_policy,
    RestartPolicy,
    "Install the `gateway.restart` parse/resolve seam."
);
seam!(
    RESTART_SUPPORT,
    restart_support,
    set_restart_support,
    RestartSupport,
    "Install the restart-orchestration helper seam."
);
seam!(
    LAUNCHD,
    launchd_seam,
    set_launchd,
    LaunchdSeam,
    "Install the `hermes_cli.gateway_launchd` seam."
);
seam!(
    WINDOWS_SERVICE,
    windows_service,
    set_windows_service,
    WindowsService,
    "Install the `hermes_cli.gateway_windows` seam."
);
seam!(
    SERVICE_MANAGER,
    service_manager,
    set_service_manager,
    ServiceManager,
    "Install the `hermes_cli.service_manager` (s6) seam."
);
seam!(
    SERVICE_OWNER,
    service_owner,
    set_service_owner,
    ServiceOwner,
    "Install the `hermes_cli.gateway_service_owner` seam."
);
seam!(
    STATUS_NOTES,
    status_notes,
    set_status_notes,
    StatusNotes,
    "Install the status-notes / multiplex / migrate seam."
);
seam!(LAUNCHER, launcher, set_launcher, Launcher, "Install the `_launchers`/`_startup_fast` seam.");
seam!(
    CONFIG_SOURCE,
    config_source,
    set_config_source,
    ConfigSource,
    "Install the managed-mode / gateway-config seam."
);
seam!(
    SETUP_UI,
    setup_ui,
    set_setup_ui,
    SetupUi,
    "Install the setup-wizard prompt seam."
);
seam!(
    STARTUP_HOOKS,
    startup_hooks,
    set_startup_hooks,
    StartupHooks,
    "Install the startup-watchdog / metrics seam."
);
seam!(
    FLEET_SCOPE,
    fleet_scope,
    set_fleet_scope,
    FleetScope,
    "Install the fleet-scope / process-ownership seam."
);

// =============================================================================
// Local re-declarations of tiny upstream helpers (documented per the parity
// contract; each names its upstream source).
// =============================================================================

/// PARITY: `hermes_constants.PROFILE_ID_RE` (hermes_constants.py line 415) —
/// the canonical named-profile id grammar.
pub const PROFILE_ID_PATTERN: &str = r"^[a-z0-9][a-z0-9_-]{0,63}$";

fn profile_id_matches(name: &str) -> bool {
    // Single compiled pattern; anchored both ends like upstream.
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(PROFILE_ID_PATTERN).expect("static profile-id regex"))
        .is_match(name)
}

/// PARITY: `gateway.shutdown_watchdog._HEARTBEAT_RELATIVE` —
/// `<HERMES_HOME>/state/gateway.heartbeat`.
pub fn loop_heartbeat_path(home: Option<&Path>) -> PathBuf {
    process_hermes_home_fallback(home).join("state").join("gateway.heartbeat")
}

/// PARITY: `gateway.shutdown_watchdog.get_loop_tick_socket_path` —
/// `<HERMES_HOME>/state/gateway.loop-tick.<pid>.sock`, PID-suffixed so a
/// stale node from a dead process is never mistaken for this gateway's
/// witness.
pub fn loop_tick_socket_path(home: Option<&Path>, pid: i32) -> PathBuf {
    process_hermes_home_fallback(home)
        .join("state")
        .join(format!("gateway.loop-tick.{pid}.sock"))
}

/// `shutdown_watchdog._home`: explicit home, else the process-level Hermes
/// home (`HERMES_HOME` when set, else `get_hermes_home()`).
fn process_hermes_home_fallback(home: Option<&Path>) -> PathBuf {
    if let Some(home) = home {
        return home.to_path_buf();
    }
    if std::env::var("HERMES_HOME").map(|v| !v.trim().is_empty()).unwrap_or(false) {
        hermes_constants::get_process_hermes_home()
    } else {
        hermes_constants::get_hermes_home()
    }
}

/// PARITY: `gateway.status._pid_exists` — minimal local re-declaration: Unix
/// `kill(pid, 0)` (ESRCH gone, EPERM alive-owned-by-other); Windows
/// `OpenProcess` + `GetExitCodeProcess == STILL_ACTIVE`.
pub fn pid_exists(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let result = unsafe { libc::kill(pid, 0) };
        if result == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(windows)]
    {
        windows_pid_alive(pid)
    }
}

#[cfg(windows)]
fn windows_pid_alive(pid: i32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn GetExitCodeProcess(handle: isize, code: *mut u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
        if handle == 0 {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == STILL_ACTIVE
    }
}

/// PARITY: `getpass.getuser` — env fallbacks, then the passwd database.
fn getpass_user() -> Option<String> {
    for key in ["LOGNAME", "USER", "LNAME", "USERNAME"] {
        if let Ok(value) = std::env::var(key) {
            if !value.trim().is_empty() {
                return Some(value);
            }
        }
    }
    #[cfg(unix)]
    {
        passwd_for_uid(libc::getuid()).map(|(name, _, _, _)| name)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// `(name, group, dir, uid)` for `name`, from the passwd database
/// (upstream `pwd.getpwnam` + `grp.getgrgid`).
#[cfg(unix)]
fn passwd_for_name(name: &str) -> Option<(String, String, PathBuf, u32)> {
    let c = std::ffi::CString::new(name).ok()?;
    let pw = unsafe { libc::getpwnam(c.as_ptr()) };
    if pw.is_null() {
        return None;
    }
    unsafe {
        let name = std::ffi::CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned();
        let group = group_name_for_gid((*pw).pw_gid);
        let dir = PathBuf::from(std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned());
        Some((name, group, dir, (*pw).pw_uid))
    }
}

/// `(name, group, dir, uid)` for `uid` (upstream `pwd.getpwuid`).
#[cfg(unix)]
fn passwd_for_uid(uid: u32) -> Option<(String, String, PathBuf, u32)> {
    let pw = unsafe { libc::getpwuid(uid) };
    if pw.is_null() {
        return None;
    }
    unsafe {
        let name = std::ffi::CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned();
        let gid = (*pw).pw_gid;
        let dir = PathBuf::from(std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned());
        Some((name, group_name_for_gid(gid), dir, uid))
    }
}

#[cfg(unix)]
fn group_name_for_gid(gid: u32) -> String {
    let gr = unsafe { libc::getgrgid(gid) };
    if gr.is_null() {
        return String::new();
    }
    unsafe { std::ffi::CStr::from_ptr((*gr).gr_name).to_string_lossy().into_owned() }
}

// =============================================================================
// Process Management (for manual gateway runs)
// =============================================================================

/// PARITY: `GatewayRuntimeSnapshot` — unified view of gateway liveness for
/// the current profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GatewayRuntimeSnapshot {
    pub manager: String,
    pub service_installed: bool,
    pub service_running: bool,
    pub gateway_pids: Vec<i32>,
    pub service_scope: Option<String>,
}

impl GatewayRuntimeSnapshot {
    /// PARITY: the `running` property.
    pub fn running(&self) -> bool {
        self.service_running || !self.gateway_pids.is_empty()
    }

    /// PARITY: the `has_process_service_mismatch` property.
    pub fn has_process_service_mismatch(&self) -> bool {
        self.service_installed && self.running() && !self.service_running
    }
}

/// PARITY: `ProfileGatewayProcess`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileGatewayProcess {
    pub profile: String,
    pub path: PathBuf,
    pub pid: i32,
    /// Upstream default `0.0` (unknown without psutil).
    pub create_time: f64,
}

/// PARITY: `WindowsGatewayService` — a real Windows service supervising a
/// profile gateway process tree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowsGatewayService {
    pub name: String,
    pub profile: String,
    pub service_pid: i32,
    pub gateway_pid: i32,
    pub descendant_pids: Vec<i32>,
    pub descendant_identities: Vec<(i32, f64)>,
    pub service_create_time: f64,
    pub gateway_create_time: f64,
}

/// PARITY: `_get_service_pids` — PIDs managed by systemd/launchd gateway
/// services (excluded from stale-process sweeps). `all_profiles` widens the
/// current profile's unit/label to the whole fleet so update/reaper never
/// kill a sibling's service gateway as "manual".
pub fn _get_service_pids(all_profiles: bool) -> std::collections::BTreeSet<i32> {
    let mut pids: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();

    // --- systemd (Linux): user and system scopes ---
    if supports_systemd_services() {
        let pattern = if all_profiles {
            "hermes-gateway*".to_string()
        } else {
            get_service_name()
        };
        for scope_args in [["systemctl", "--user"], ["systemctl"]] {
            // Belt-and-suspenders for the EXCLUDE use case (#74075): a bare
            // `launchctl list` prefix scan also catches agents the label
            // derivation can't map; over-inclusion is safe here — these PIDs
            // are only ever protected from the kill sweep, never targeted.
            let mut list_argv: Vec<String> = scope_args.iter().map(|s| s.to_string()).collect();
            list_argv.push("list-units".to_string());
            list_argv.push(pattern.clone());
            list_argv.push("--plain".to_string());
            list_argv.push("--no-legend".to_string());
            list_argv.push("--no-pager".to_string());
            let result = match bounded_capture(&list_argv, Duration::from_secs(5)) {
                Some(result) => result,
                None => continue,
            };
            for line in result.stdout.trim().lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                let Some(&svc) = parts.first() else { continue };
                if !svc.ends_with(".service") {
                    continue;
                }
                let mut show_argv: Vec<String> = scope_args.iter().map(|s| s.to_string()).collect();
                show_argv.push("show".to_string());
                show_argv.push(svc.to_string());
                show_argv.push("--property=MainPID".to_string());
                show_argv.push("--value".to_string());
                if let Some(show) = bounded_capture(&show_argv, Duration::from_secs(5)) {
                    if let Ok(pid) = show.stdout.trim().parse::<i32>() {
                        if pid > 0 {
                            pids.insert(pid);
                        }
                    }
                }
            }
        }
    }

    // --- launchd (macOS) ---
    if is_macos() {
        let mut labels: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        if let Some(launchd) = launchd_seam() {
            labels.insert(launchd.get_launchd_label());
        }
        if all_profiles {
            // Whole fleet, mirroring the systemd `hermes-gateway*` glob above:
            // the update path restarts the whole fleet, and its stale-process
            // sweep must not mistake a sibling service's fresh PID for a
            // manual gateway it should kill (#41403).
            labels.extend(launchd_gateway_labels_for_install());
        }
        for label in &labels {
            match _locate_launchd_gateway_service(label) {
                Err(_) => continue, // TimeoutExpired: a wedged launchctl is skipped here
                Ok((_domain, Some(pid))) if pid > 0 => {
                    pids.insert(pid);
                }
                Ok(_) => {}
            }
        }
        if all_profiles {
            // Prefix scan also catches ai.hermes.gateway* agents the label
            // derivation can't map (renamed profiles, other installs).
            // Over-inclusion is safe: PIDs are only protected.
            if let Some(result) = bounded_capture(
                &["launchctl".to_string(), "list".to_string()],
                Duration::from_secs(5),
            ) {
                if result.is_success() {
                    for line in result.stdout.trim().lines() {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 3 && parts.last().is_some_and(|p| p.starts_with("ai.hermes.gateway")) {
                            if let Ok(pid) = parts[0].parse::<i32>() {
                                if pid > 0 {
                                    pids.insert(pid);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    pids
}

/// PARITY: `_get_parent_pid` — parent PID for `pid`, or None. Upstream tries
/// psutil first and falls back to `ps -o ppid=` on POSIX; without a psutil
/// equivalent this port always takes the fallback (psutil-less behavior), and
/// Windows without psutil yields None exactly like upstream's ImportError arm.
pub fn _get_parent_pid(pid: i32) -> Option<i32> {
    if pid <= 1 {
        return None;
    }
    if is_windows() || which("ps").is_none() {
        // POSIX-only fallback: Git Bash's ps.exe would flash a console from
        // the windowless backend.
        return None;
    }
    let argv = vec!["ps".to_string(), "-o".to_string(), "ppid=".to_string(), "-p".to_string(), pid.to_string()];
    let result = bounded_capture(&argv, Duration::from_secs(5))?;
    let raw = result.stdout.trim().to_string();
    if !result.is_success() || raw.is_empty() {
        return None;
    }
    match raw.lines().last().and_then(|l| l.trim().parse::<i32>().ok()) {
        Some(parent_pid) if parent_pid > 0 => Some(parent_pid),
        _ => None,
    }
}

/// PARITY: `_is_pid_ancestor_of_current_process` — True when `target_pid` is
/// this process or one of its ancestors.
pub fn _is_pid_ancestor_of_current_process(target_pid: i32) -> bool {
    if target_pid <= 0 {
        return false;
    }
    let mut pid = current_pid();
    let mut seen: std::collections::HashSet<i32> = std::collections::HashSet::new();
    while pid != 0 && seen.insert(pid) {
        if pid == target_pid {
            return true;
        }
        pid = _get_parent_pid(pid).unwrap_or(0);
    }
    false
}

fn current_pid() -> i32 {
    std::process::id() as i32
}

/// PARITY: `_request_gateway_self_restart` — ask a running gateway ancestor
/// to restart itself asynchronously via SIGUSR1 (no SIGUSR1 on Windows, like
/// upstream's `hasattr(signal, "SIGUSR1")` guard).
pub fn _request_gateway_self_restart(pid: i32) -> bool {
    #[cfg(unix)]
    {
        if pid <= 0 || !_is_pid_ancestor_of_current_process(pid) {
            return false;
        }
        // SAFETY: signal send only; mirrors os.kill(pid, SIGUSR1).
        unsafe { libc::kill(pid, libc::SIGUSR1) == 0 }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// PARITY: `_graceful_restart_via_sigusr1` — SIGUSR1 (drain-aware restart) a
/// gateway PID and wait for exit; False if unsent or it outlived the timeout.
/// `on_progress` runs on every poll so a long wait can report what the
/// gateway is still holding for.
pub fn _graceful_restart_via_sigusr1(
    pid: i32,
    drain_timeout: f64,
    on_progress: Option<&dyn Fn()>,
) -> bool {
    #[cfg(unix)]
    {
        if pid <= 0 {
            return false;
        }
        // SAFETY: signal send only.
        let sent = unsafe { libc::kill(pid, libc::SIGUSR1) };
        if sent != 0 {
            match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::ESRCH) => return true,
                _ => return false,
            }
        }
        _wait_for_pid_exit(pid, drain_timeout.max(1.0), on_progress)
    }
    #[cfg(not(unix))]
    {
        let _ = (pid, drain_timeout, on_progress);
        false
    }
}

/// PARITY: `_wait_for_pid_exit` — wait up to `timeout`s for `pid` to exit;
/// True once gone. (`launchctl bootstrap` fails EIO while the previous
/// instance still drains, so teardown callers must wait for the real exit.)
pub fn _wait_for_pid_exit(pid: i32, timeout: f64, on_progress: Option<&dyn Fn()>) -> bool {
    if pid <= 0 {
        return true;
    }
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
    loop {
        if !pid_exists(pid) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        if let Some(progress) = on_progress {
            progress();
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// PARITY: `GATEWAY_LOOP_ALIVE` / `GATEWAY_LOOP_WEDGED` /
/// `GATEWAY_LOOP_UNKNOWN` — the loop-liveness classifications.
pub const GATEWAY_LOOP_ALIVE: &str = "alive";
pub const GATEWAY_LOOP_WEDGED: &str = "wedged";
pub const GATEWAY_LOOP_UNKNOWN: &str = "unknown";

/// PARITY: `DEFAULT_LOOP_LIVENESS_STALE_AFTER_S` — 3 missed 30s beats
/// (gateway.shutdown_watchdog.DEFAULT_HEARTBEAT_INTERVAL_S): decisive, not
/// one slow write.
pub const DEFAULT_LOOP_LIVENESS_STALE_AFTER_S: f64 = 90.0;

/// Upstream's `_LOOP_TICK_ABSENT` sentinel, typed: whether the heartbeat
/// payload declared the tick-socket witness armed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickArmed {
    Armed,
    Disarmed,
    /// The producer never wrote the witness flag (legacy payload).
    Absent,
}

/// PARITY: `_probe_loop_tick_socket` — ping the loop-tick witness socket:
/// `Some(true)` answered, `Some(false)` node present but silent, `None` no
/// node (not evidence).
fn _probe_loop_tick_socket(pid: i32, home: Option<&Path>, timeout: f64) -> Option<bool> {
    #[cfg(unix)]
    {
        let path = loop_tick_socket_path(home, pid);
        if !is_socket(&path) {
            return None;
        }
        Some(_ping_loop_tick_witness_unix(&path, timeout))
    }
    #[cfg(not(unix))]
    {
        let _ = (pid, home, timeout);
        None
    }
}

#[cfg(unix)]
fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata(path)
        .map(|m| m.file_type().is_socket())
        .unwrap_or(false)
}

/// PARITY: `_ping_loop_tick_witness` — connect to a loop-tick witness and
/// expect one byte `"1"`; False on refusal/timeout/any error.
#[cfg(unix)]
fn _ping_loop_tick_witness_unix(path: &Path, timeout: f64) -> bool {
    use std::os::unix::net::UnixStream;
    let Ok(stream) = UnixStream::connect_timeout(path, Duration::from_secs_f64(timeout.max(0.0)))
    else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs_f64(timeout.max(0.0))));
    let mut stream = stream;
    let mut byte = [0u8; 1];
    match stream.read(&mut byte) {
        Ok(1) => byte[0] == b'1',
        _ => false,
    }
}

/// PARITY: `_ping_loop_tick_witness` for the TCP-loopback witness.
fn _ping_loop_tick_witness_tcp(addr: &std::net::SocketAddr, timeout: f64) -> bool {
    match std::net::TcpStream::connect_timeout(addr, Duration::from_secs_f64(timeout.max(0.0))) {
        Ok(mut stream) => {
            let _ = stream.set_read_timeout(Some(Duration::from_secs_f64(timeout.max(0.0))));
            let mut byte = [0u8; 1];
            match stream.read(&mut byte) {
                Ok(1) => byte[0] == b'1',
                _ => false,
            }
        }
        Err(_) => false,
    }
}

/// PARITY: `_probe_loop_tick_tcp` — TCP-loopback variant of the tick probe
/// for Windows (no AF_UNIX in asyncio); same semantics, `None` on invalid
/// port.
fn _probe_loop_tick_tcp(port: i64, timeout: f64) -> Option<bool> {
    if port <= 0 || port > 65535 {
        return None;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port as u16));
    Some(_ping_loop_tick_witness_tcp(&addr, timeout))
}

/// PARITY: `_probe_loop_tick_socket_sustained` — probe the tick socket up to
/// `strikes` times, `gap_s` apart: `Some(true)` once answered, `Some(false)`
/// if a node stayed silent the whole window, `None` if the node vanished
/// (not evidence). One silent probe is not destructive evidence — a transient
/// synchronous stall can outlast one recv timeout.
fn _probe_loop_tick_socket_sustained(
    pid: i32,
    home: Option<&Path>,
    timeout: f64,
    strikes: i64,
    gap_s: f64,
    tcp_port: Option<i64>,
) -> Option<bool> {
    let total = strikes.max(0);
    for attempt in 0..total {
        let result = match tcp_port {
            Some(port) => _probe_loop_tick_tcp(port, timeout),
            None => _probe_loop_tick_socket(pid, home, timeout),
        };
        if result == Some(true) {
            return Some(true);
        }
        if result.is_none() {
            // No node: ambiguity, never a wedge — absence is not a miss.
            return None;
        }
        if attempt < total - 1 && gap_s > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(gap_s));
        }
    }
    Some(false)
}

fn json_int(value: Option<&Value>) -> Option<i64> {
    match value {
        None => None,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else {
                n.as_f64().map(|f| f as i64)
            }
        }
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        Some(Value::Bool(true)) => Some(1),
        Some(Value::Bool(false)) => Some(0),
        Some(Value::Null) => Some(0),
        _ => None,
    }
}

/// Python truthiness over the JSON shapes the runtime-status payload and the
/// config document carry (same shape rules as `lifecycle.rs`).
fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// PARITY: `probe_gateway_loop_liveness` — classify a gateway PID's event
/// loop as alive / wedged / unknown. Stale heartbeat is `wedged` only when
/// the payload declares the tick socket armed AND it stays silent across
/// `tick_strikes` misses; any answer is `alive`; ambiguity is `unknown`.
pub fn probe_gateway_loop_liveness(
    pid: i32,
    stale_after: f64,
    home: Option<&Path>,
    tick_timeout: f64,
    tick_strikes: i64,
    tick_gap_s: f64,
) -> &'static str {
    let path = loop_heartbeat_path(home);
    let (mtime, payload) = match read_heartbeat(&path) {
        Some(pair) => pair,
        None => return GATEWAY_LOOP_UNKNOWN,
    };
    let heartbeat_pid = json_int(payload.get("pid")).unwrap_or(0);
    if heartbeat_pid <= 0 || pid <= 0 || heartbeat_pid != pid as i64 {
        // Heartbeat is not this process's (old version, starting up, stale
        // file): not evidence.
        return GATEWAY_LOOP_UNKNOWN;
    }

    // TCP loopback witness (Windows) takes priority when published; else the
    // AF_UNIX socket.
    let tcp_port_int = match payload.get("loop_tick_tcp_port") {
        Some(Value::Null) | None => None,
        Some(other) => json_int(Some(other)),
    };
    let tick_armed;
    let witness;
    if tcp_port_int.is_some_and(|p| p > 0) {
        witness = _probe_loop_tick_tcp(tcp_port_int.unwrap(), tick_timeout);
        tick_armed = TickArmed::Armed;
    } else {
        witness = _probe_loop_tick_socket(pid, home, tick_timeout);
        tick_armed = match payload.get("loop_tick_socket") {
            None => TickArmed::Absent,
            Some(Value::Bool(true)) => TickArmed::Armed,
            // `false` and any malformed flag: the witness exists in the
            // payload but is not armed.
            Some(_) => TickArmed::Disarmed,
        };
    }
    if witness == Some(true) {
        // Loop answered: a stale file is a stalled write, not a wedge.
        return GATEWAY_LOOP_ALIVE;
    }
    let age = match mtime.duration_since(UNIX_EPOCH) {
        Ok(since) => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|now| now.as_secs_f64() - since.as_secs_f64())
            .unwrap_or(0.0),
        Err(_) => return GATEWAY_LOOP_UNKNOWN,
    };
    if age <= stale_after.max(0.0) {
        if witness == Some(false) {
            // Fresh file but silent loop: an off-loop write can land after
            // the loop froze.
            return GATEWAY_LOOP_UNKNOWN;
        }
        return GATEWAY_LOOP_ALIVE;
    }

    // Stale past the budget; the verdict depends on what the producer
    // promised about its witness.
    if tick_armed == TickArmed::Absent {
        // Legacy on-loop writer: staleness proves the loop stopped
        // scheduling.
        return GATEWAY_LOOP_WEDGED;
    }
    if tick_armed != TickArmed::Armed {
        // Witness could not be armed (bind failed); off-loop write means
        // staleness is not proof.
        return GATEWAY_LOOP_UNKNOWN;
    }
    if witness == Some(false) {
        // First miss. The probe above is miss #1, so `tick_strikes - 1` more
        // attempts follow. One silent probe is NOT destructive authority: a
        // short transient synchronous stall can outlast a single recv
        // timeout, and killing a live gateway on it would be the exact false
        // wedge #90502 exists to prevent.
        let sustained = _probe_loop_tick_socket_sustained(
            pid,
            home,
            tick_timeout,
            tick_strikes - 1,
            tick_gap_s,
            tcp_port_int,
        );
        if sustained == Some(false) {
            return GATEWAY_LOOP_WEDGED;
        }
        if sustained == Some(true) {
            return GATEWAY_LOOP_ALIVE; // Transient stall, not a wedge.
        }
        return GATEWAY_LOOP_UNKNOWN; // Witness vanished mid-window: ambiguity.
    }
    GATEWAY_LOOP_UNKNOWN // Armed but unreachable socket: ambiguity.
}

/// Read the heartbeat payload with its mtime, tolerating every error the
/// upstream `try/except` swallows (`utf-8-sig` BOM tolerated).
fn read_heartbeat(path: &Path) -> Option<(SystemTime, serde_json::Map<String, Value>)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let payload = serde_json::from_str::<Value>(text).ok()?;
    let map = payload.as_object()?.clone();
    Some((mtime, map))
}

/// PARITY: `_escalate_wedged_gateway` — bounded stop (SIGTERM, `term_grace`,
/// SIGKILL, `kill_wait`) for a provably dead loop; True once gone. Callers
/// MUST have classified `GATEWAY_LOOP_WEDGED` first.
pub fn _escalate_wedged_gateway(pid: i32, term_grace: f64, kill_wait: f64) -> bool {
    let expected_start_time = status().and_then(|s| s.get_process_start_time(pid));
    let terminate = |force: bool| -> Result<(), PidError> {
        match status() {
            Some(status) => status.terminate_pid(pid, force, expected_start_time),
            None => Err(PidError::Os("gateway.status seam not installed".to_string())),
        }
    };
    if terminate(false).is_err() {
        return _wait_for_pid_exit(pid, 1.0, None);
    }
    if _wait_for_pid_exit(pid, term_grace.max(0.0), None) {
        return true;
    }
    if terminate(true).is_ok() {
        println!("⚠ Gateway PID {pid} unresponsive to SIGTERM; sent SIGKILL");
    }
    _wait_for_pid_exit(pid, kill_wait.max(0.0), None)
}

/// PARITY: `_get_ancestor_pids` — PIDs of this process and its ancestors, so
/// scans never count the invoking `hermes` CLI as a gateway (#13242).
pub fn _get_ancestor_pids() -> std::collections::HashSet<i32> {
    let mut ancestors: std::collections::HashSet<i32> = std::collections::HashSet::new();
    let mut pid = current_pid();
    for _ in 0..64 {
        ancestors.insert(pid);
        let parent = match _get_parent_pid(pid) {
            Some(parent) if parent > 0 && !ancestors.contains(&parent) => parent,
            _ => break,
        };
        pid = parent;
    }
    ancestors
}

/// PARITY: `_append_unique_pid`.
fn _append_unique_pid(pids: &mut Vec<i32>, pid: Option<i32>, exclude_pids: &std::collections::HashSet<i32>) {
    if let Some(pid) = pid {
        if pid > 0 && pid != current_pid() && !exclude_pids.contains(&pid) && !pids.contains(&pid) {
            pids.push(pid);
        }
    }
}

/// PARITY: `_iter_proc_cmdlines` — yield `(pid, cmdline)` from `/proc`
/// (Docker without procps); `Err` when /proc is unusable.
fn _iter_proc_cmdlines(
    exclude_pids: &std::collections::HashSet<i32>,
) -> std::io::Result<Vec<(i32, String)>> {
    let my_pid = current_pid();
    let mut pairs = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.chars().all(|c| c.is_ascii_digit()) || name.is_empty() {
            continue;
        }
        let Ok(pid) = name.parse::<i32>() else { continue };
        if pid == my_pid || exclude_pids.contains(&pid) {
            continue;
        }
        match std::fs::read(format!("/proc/{pid}/cmdline")) {
            Ok(bytes) => pairs.push((pid, String::from_utf8_lossy(&bytes).replace('\0', " "))),
            Err(_) => continue,
        }
    }
    Ok(pairs)
}

/// PARITY: `_scan_gateway_pids` — best-effort process-table scan for gateway
/// PIDs (backs up a stale/missing PID file; `--all` sweeps).
pub fn _scan_gateway_pids(
    exclude_pids: std::collections::HashSet<i32>,
    all_profiles: bool,
    include_restart_managers: bool,
) -> Vec<i32> {
    // Exclude the whole ancestor chain: the invoking CLI (`hermes gateway
    // status`) is not a gateway (#13242).
    let exclude_pids: std::collections::HashSet<i32> =
        exclude_pids.union(&_get_ancestor_pids()).copied().collect();
    let mut pids: Vec<i32> = Vec::new();

    let current_home_path = hermes_constants::resolve_tolerant(&hermes_constants::get_hermes_home());
    let current_home = current_home_path.to_string_lossy().into_owned();
    // Forward slashes on both sides of the HERMES_HOME= match (mirrors
    // gateway.status), and no trailing separator.
    let current_home_lc = current_home.to_lowercase().replace('\\', "/");
    let current_home_lc = current_home_lc.trim_end_matches('/').to_string();
    let current_profile_arg = _profile_arg(Some(&current_home_path), None);
    let current_profile_name = current_profile_arg.split_whitespace().last().unwrap_or("").to_string();
    let current_profile_name_lc = current_profile_name.to_lowercase();
    // `_profile_arg` is "" for ANY root, and get_default_hermes_root() calls a
    // temp or Docker HERMES_HOME "the root itself", so only the home owning
    // the bare service name is the default one.
    let current_home_is_native = current_profile_name.is_empty()
        && _home_owns_bare_service_name(&current_home_path);

    let matches_current_profile = |pid: i32, command: &str| -> bool {
        let command_lc = command.to_lowercase().replace('\\', "/");
        if !current_profile_name.is_empty() {
            // Token equality, not substring: `-p ops` must not claim (or
            // SIGTERM) an `-p ops-2` gateway.
            if status().and_then(|s| s.profile_flag_value(command)).as_deref() == Some(current_profile_name_lc.as_str()) {
                return true;
            }
            return status()
                .map(|s| s.command_line_names_hermes_home(&command_lc, &current_home_lc))
                .unwrap_or(false);
        }
        // Root home: reject argv that advertises another profile in any
        // spelling the CLI pre-parser accepts, or a HERMES_HOME= naming
        // another home. An explicit `--profile default` names this home
        // (#100817).
        let flag = status().and_then(|s| s.profile_flag_value(command));
        if flag.as_deref().is_some_and(|name| name != "default") {
            return false;
        }
        let has_home_assignment = status()
            .map(|s| !s.hermes_home_assignments(&command_lc).is_empty())
            .unwrap_or(false);
        if has_home_assignment {
            return status()
                .map(|s| s.command_line_names_hermes_home(&command_lc, &current_home_lc))
                .unwrap_or(false);
        }
        // No home on argv: it came through the environment (launchd plist,
        // systemd unit, a test's child), so argv proves nothing. The
        // process's own environment decides.
        if let Some(owner_home) = fleet_scope().and_then(|f| f.hermes_home_for_pid(pid)) {
            let norm = |home: &str| {
                fleet_scope()
                    .map(|f| f.normalized_home_for_compare(home))
                    .unwrap_or_else(|| home.to_string())
            };
            return norm(&owner_home) == norm(&current_home);
        }
        // Unreadable environment (another user, hardened /proc, an elevated
        // process behind the wmic/CIM listing): only the native default home
        // keeps the legacy bare-argv claim.
        current_home_is_native
    };

    let mut consider = |pid: i32, command: &str, pids: &mut Vec<i32>| {
        let matches_runtime = status()
            .map(|s| {
                s.looks_like_gateway_command_line(command)
                    || (include_restart_managers && s.looks_like_gateway_runtime_command_line(command))
            })
            .unwrap_or(false);
        let other_users = fleet_scope().map(|f| f.pid_is_other_users(pid)).unwrap_or(false);
        if matches_runtime
            && !other_users
            && (all_profiles || matches_current_profile(pid, command))
        {
            _append_unique_pid(pids, Some(pid), &exclude_pids);
        }
    };

    let outcome: Result<(), ()> = (|| {
        if is_windows() {
            let listing = match _windows_process_listing() {
                Some(listing) => listing,
                None => return Err(()),
            };
            for (pid, command) in _iter_windows_list_processes(&listing) {
                consider(pid, &command, &mut pids);
            }
        } else {
            // /proc first (Docker without procps), then `ps -Aww`.
            let mut found_via_proc = false;
            if Path::new("/proc").is_dir() {
                if let Ok(pairs) = _iter_proc_cmdlines(&exclude_pids) {
                    for (pid, command) in pairs {
                        consider(pid, &command, &mut pids);
                    }
                    found_via_proc = true;
                }
            }
            if !found_via_proc {
                // `-Aww` not `-A eww`: BSD/macOS ps rejects `e`; `-ww` =
                // unlimited width.
                let argv = vec![
                    "ps".to_string(),
                    "-Aww".to_string(),
                    "-o".to_string(),
                    "pid=,command=".to_string(),
                ];
                let Some(result) = bounded_capture(&argv, Duration::from_secs(10)) else {
                    return Err(());
                };
                if !result.is_success() {
                    return Err(());
                }
                for line in result.stdout.split('\n') {
                    if let Some((pid, command)) = _parse_ps_line(line) {
                        consider(pid, &command, &mut pids);
                    }
                }
            }
        }
        Ok(())
    })();
    if outcome.is_err() {
        return Vec::new();
    }

    // Windows: a venv `pythonw.exe` is a launcher stub that spawns the base
    // Python with the same command line, so each gateway yields two matched
    // PIDs. Drop a matched PID that parents another.
    if is_windows() && pids.len() > 1 {
        pids = _filter_venv_launcher_stubs(pids);
    }

    pids
}

/// PARITY: `_parse_ps_line` — `(pid, command)` from one
/// `ps -o pid=,command=` line; also accepts `ps aux` rows.
pub fn _parse_ps_line(line: &str) -> Option<(i32, String)> {
    let stripped = line.trim();
    if stripped.is_empty() || stripped.contains("grep") {
        return None;
    }
    let mut first_space = stripped.splitn(2, char::is_whitespace);
    if let (Some(pid_part), Some(rest)) = (first_space.next(), first_space.next()) {
        if let Ok(pid) = pid_part.parse::<i32>() {
            return Some((pid, rest.to_string()));
        }
    }
    let aux_parts: Vec<&str> = stripped.split_whitespace().collect();
    if aux_parts.len() > 10 && aux_parts[1].chars().all(|c| c.is_ascii_digit()) && !aux_parts[1].is_empty() {
        return Some((
            aux_parts[1].parse::<i32>().ok()?,
            aux_parts[10..].join(" "),
        ));
    }
    None
}

/// PARITY: `_iter_windows_list_processes` — yield `(pid, command_line)` from
/// wmic/CIM `/FORMAT:LIST` output.
pub fn _iter_windows_list_processes(listing: &str) -> Vec<(i32, String)> {
    let mut pairs = Vec::new();
    let mut current_cmd = String::new();
    for line in listing.split('\n') {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("CommandLine=") {
            current_cmd = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("ProcessId=") {
            if let Ok(pid) = rest.parse::<i32>() {
                pairs.push((pid, current_cmd.clone()));
            }
            current_cmd = String::new();
        }
    }
    pairs
}

/// PARITY: `_windows_process_listing` — `CommandLine=`/`ProcessId=` LIST
/// output for every Windows process (wmic, else Get-CimInstance), or None.
/// Uses the bounded probe, NOT a bare timeout: run()'s post-timeout cleanup
/// joins pipe readers unbounded and a conhost.exe holding duplicated handles
/// wedges the caller forever; it also hides the console window this
/// windowless backend would flash.
fn _windows_process_listing() -> Option<String> {
    let mut result: Option<Capture> = None;
    if let Some(wmic_path) = which("wmic").map(|p| p.to_string_lossy().into_owned()) {
        let mut wmic_argv = vec![wmic_path];
        wmic_argv.extend(
            ["process", "get", "ProcessId,CommandLine", "/FORMAT:LIST"]
                .iter()
                .map(|s| s.to_string()),
        );
        result = restart_support().and_then(|s| s.bounded_probe_run(&wmic_argv, 10.0));
    }
    let mut result = result;
    let failed = result
        .as_ref()
        .map(|r| !r.is_success() || r.stdout.is_empty())
        .unwrap_or(true);
    if failed {
        let powershell = which("powershell")
            .or_else(|| which("pwsh"))
            .map(|p| p.to_string_lossy().into_owned())?;
        let ps_cmd = concat!(
            "Get-CimInstance Win32_Process | ",
            "ForEach-Object { ",
            "  'CommandLine=' + ($_.CommandLine -replace \"`r`n\",' ' -replace \"`n\",' '); ",
            "  'ProcessId=' + $_.ProcessId; ",
            "  '' ",
            "}"
        );
        let ps_argv = vec![
            powershell,
            "-NoProfile".to_string(),
            "-Command".to_string(),
            ps_cmd.to_string(),
        ];
        result = restart_support().and_then(|s| s.bounded_probe_run(&ps_argv, 15.0))?;
    }
    match result {
        Some(capture) if capture.is_success() && !capture.stdout.is_empty() => Some(capture.stdout),
        _ => None,
    }
}

/// PARITY: `_filter_venv_launcher_stubs` — drop venv-launcher `pythonw.exe`
/// stubs that parent another matched PID. psutil is unavailable here, so the
/// parent lookup goes through the module's `ps` fallback (None on Windows:
/// no stubs can be identified, every match is kept).
pub fn _filter_venv_launcher_stubs(pids: Vec<i32>) -> Vec<i32> {
    let pid_set: std::collections::HashSet<i32> = pids.iter().copied().collect();
    let mut drop: std::collections::HashSet<i32> = std::collections::HashSet::new();
    for pid in &pids {
        if let Some(ppid) = _get_parent_pid(*pid) {
            if pid_set.contains(&ppid) {
                drop.insert(ppid);
            }
        }
    }
    pids.into_iter().filter(|p| !drop.contains(p)).collect()
}

/// PARITY: `find_gateway_pids` — find running gateway PIDs for the current
/// profile, or every profile with `all_profiles` (`hermes update`).
pub fn find_gateway_pids(
    exclude_pids: Option<std::collections::HashSet<i32>>,
    all_profiles: bool,
) -> Vec<i32> {
    let exclude: std::collections::HashSet<i32> = exclude_pids.unwrap_or_default();
    let mut pids: Vec<i32> = Vec::new();
    if !all_profiles {
        if let Some(lifecycle) = profile_lifecycle_seam() {
            _append_unique_pid(&mut pids, lifecycle.owned_gateway_pid(), &exclude);
        }
    }
    for pid in _get_service_pids(all_profiles) {
        _append_unique_pid(&mut pids, Some(pid), &exclude);
    }
    // Upstream wraps this in try/except Exception → False; the Rust probe is
    // total, so the guard is structurally guaranteed.
    let include_restart_managers = !supports_systemd_services();
    for pid in _scan_gateway_pids(exclude.clone(), all_profiles, include_restart_managers) {
        _append_unique_pid(&mut pids, Some(pid), &exclude);
    }
    pids
}

/// PARITY: `find_profile_gateway_processes` — return running gateway PIDs
/// mapped to Hermes profiles via PID files. `strict=True` propagates listing
/// and inspection failures (`Err`), matching the upstream `RuntimeError`.
pub fn find_profile_gateway_processes(
    exclude_pids: Option<std::collections::HashSet<i32>>,
    strict: bool,
) -> Result<Vec<ProfileGatewayProcess>, String> {
    let exclude = exclude_pids.unwrap_or_default();
    let mut processes: Vec<ProfileGatewayProcess> = Vec::new();
    let Some(status) = status() else {
        return if strict {
            Err("gateway.status not installed".to_string())
        } else {
            Ok(processes)
        };
    };
    let Some(profiles_seam) = profiles() else {
        return if strict {
            Err("hermes_cli.profiles not installed".to_string())
        } else {
            Ok(processes)
        };
    };
    let profiles_list = match profiles_seam.list_profiles_checked() {
        Ok(list) => list,
        Err(error) => {
            return if strict { Err(error) } else { Ok(processes) };
        }
    };
    let mut seen: std::collections::HashSet<i32> = std::collections::HashSet::new();
    for profile in profiles_list {
        let pid_file = profile.path.join("gateway.pid");
        let inspection: Result<Option<(i32, f64)>, String> = if strict {
            match status.get_running_pid_identity_strict(&pid_file) {
                Some(identity) => Ok(Some(identity)),
                None => Ok(None),
            }
        } else {
            Ok(status.get_running_pid(Some(&pid_file)).map(|pid| (pid, 0.0)))
        };
        let (pid, create_time) = match inspection {
            Ok(pair) => match pair {
                Some((pid, create_time)) => (Some(pid), create_time),
                None => (None, 0.0),
            },
            Err(error) => {
                if strict {
                    return Err(format!(
                        "Could not inspect gateway PID for profile {}: {error}",
                        profile.name
                    ));
                }
                continue;
            }
        };
        let Some(pid) = pid else { continue };
        if pid <= 0 || exclude.contains(&pid) || seen.contains(&pid) {
            continue;
        }
        seen.insert(pid);
        processes.push(ProfileGatewayProcess {
            profile: profile.name.clone(),
            path: profile.path.clone(),
            pid,
            create_time,
        });
    }
    Ok(processes)
}

/// PARITY: `_gateway_run_args_for_profile`.
fn _gateway_run_args_for_profile(profile: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    if profile != "default" {
        args.push("--profile".to_string());
        args.push(profile.to_string());
    }
    args.extend(["gateway".to_string(), "run".to_string(), "--replace".to_string()]);
    match launcher() {
        Some(launcher) => launcher.runtime_command(&launcher.project_root(), &args),
        None => args,
    }
}

/// PARITY: `_capture_gateway_argv` — live argv of a running gateway
/// (snapshotted before update kills so unmapped gateways can respawn); None
/// if the process is gone/denied or the argv isn't a gateway command. The
/// psutil cmdline read crosses as `/proc/<pid>/cmdline` on Linux; on other
/// platforms there is no argv source in std, matching upstream's ImportError
/// arm.
pub fn _capture_gateway_argv(pid: i32) -> Option<Vec<String>> {
    if pid <= 1 {
        return None;
    }
    let argv = capture_proc_cmdline(pid)?;
    if argv.is_empty() {
        return None;
    }
    // Never respawn an unrelated process the scan happened to report.
    if let Some(status) = status() {
        if !status.looks_like_gateway_command_line(&argv.join(" ")) {
            return None;
        }
    }
    Some(argv)
}

/// The live argv from `/proc/<pid>/cmdline`; `None` when unreadable. Other
/// platforms have no std argv source — upstream without psutil returns None
/// there too (the ImportError arm).
#[cfg(target_os = "linux")]
fn capture_proc_cmdline(pid: i32) -> Option<Vec<String>> {
    let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let raw = String::from_utf8_lossy(&bytes);
    Some(
        raw.split('\0')
            .filter(|p| !p.is_empty())
            .map(|p| p.to_string())
            .collect(),
    )
}

#[cfg(not(target_os = "linux"))]
fn capture_proc_cmdline(_pid: i32) -> Option<Vec<String>> {
    None
}

/// PARITY: `_prepare_profile_gateway_update_restart` — choose who relaunches
/// a profile gateway after `hermes update`: `--external-supervisor` gateways
/// exit back to their manager (a detached watcher would race its
/// replacement); otherwise arm the profile-derived detached watcher, falling
/// back to replaying the captured command line.
pub fn _prepare_profile_gateway_update_restart(profile: &str, pid: i32) -> Option<String> {
    let argv = _capture_gateway_argv(pid);
    if argv.as_ref().is_some_and(|argv| argv.iter().any(|a| a == "--external-supervisor")) {
        return Some("external-supervisor".to_string());
    }
    if launch_detached_profile_gateway_restart(profile, pid) {
        return Some("detached".to_string());
    }
    if argv
        .as_ref()
        .is_some_and(|argv| launch_detached_gateway_restart_by_cmdline(pid, argv.clone(), None))
    {
        return Some("detached-cmdline".to_string());
    }
    None
}

/// PARITY: `launch_detached_gateway_restart_by_cmdline` — relaunch a gateway
/// with no profile→PID-file mapping by replaying its captured argv (on
/// Windows under `home`, the one it ran on) after exit.
pub fn launch_detached_gateway_restart_by_cmdline(
    old_pid: i32,
    run_argv: Vec<String>,
    home: Option<&str>,
) -> bool {
    old_pid > 0 && !run_argv.is_empty() && _spawn_gateway_restart_watcher(old_pid, run_argv, None, home)
}

/// PARITY: `launch_detached_profile_gateway_restart` — relaunch a
/// manually-run profile gateway after its current PID exits.
pub fn launch_detached_profile_gateway_restart(profile: &str, old_pid: i32) -> bool {
    old_pid > 0
        && _spawn_gateway_restart_watcher(
            old_pid,
            _gateway_run_args_for_profile(profile),
            Some(profile == "default"),
            None,
        )
}

/// PARITY: `GATEWAY_RESTART_WATCHER_TIMEOUT_S` — Windows only: the watcher's
/// wait for the old PID (POSIX waits for exit: a restart-pending gateway is
/// busy).
pub const GATEWAY_RESTART_WATCHER_TIMEOUT_S: u64 = 120;

/// PARITY: `_restart_argv_is_host_gateway` — True when `argv` relaunches the
/// host multiplexer, not a named profile's own gateway. A selector-less argv
/// is decided by ALREADY-SETTLED identity, never ambient coordinates alone
/// (#93943).
pub fn _restart_argv_is_host_gateway(argv: &[String]) -> bool {
    if argv.is_empty() || !argv.iter().any(|part| part == "gateway") {
        return false;
    }
    for flag in ["--profile", "-p"] {
        if let Some(idx) = argv.iter().position(|part| part == flag) {
            let name = argv.get(idx + 1).map(|s| s.as_str()).unwrap_or("");
            return name == "default";
        }
    }
    if argv.iter().any(|part| part == "--profile=default") {
        return true;
    }
    if argv
        .iter()
        .any(|part| part.starts_with("--profile=") && !part.ends_with("=default"))
    {
        return false;
    }
    if host_attach().map(|h| h.is_multiplex_active()).unwrap_or(false) {
        return true;
    }
    // The publishing gateway's SETTLED served set, not this process's ambient
    // home: a host launched from a named profile must be replayed as the host
    // even though the replaying process (the updater) sits on the named
    // profile's home.
    if let Some((names_live_owner, profiles)) = host_attach().and_then(|h| h.read_gateway_host_record()) {
        if names_live_owner && profiles.len() > 1 {
            return true;
        }
    }
    hermes_constants::resolve_tolerant(&hermes_constants::get_hermes_home())
        == hermes_constants::resolve_tolerant(&hermes_constants::get_default_hermes_root())
}

/// PARITY: `_spawn_gateway_restart_watcher` — spawn the detached watcher that
/// respawns `run_argv` once `old_pid` exits. Watcher and respawn both need
/// platform-appropriate detach: POSIX setsid (`process_group(0)`); on Windows
/// `start_new_session` does NOT detach, so the compat seam supplies flags.
fn _spawn_gateway_restart_watcher(
    old_pid: i32,
    run_argv: Vec<String>,
    host: Option<bool>,
    home: Option<&str>,
) -> bool {
    if old_pid <= 0 || run_argv.is_empty() {
        return false;
    }
    // Windows: `run_argv` leads with the venv's console python.exe — the
    // interpreter we want; the spec helper normalizes the interpreter and
    // captures a stable cwd + env overlay. No-op on POSIX.
    let mut run_argv = run_argv;
    let mut respawn_cwd = String::new();
    let mut respawn_env_overlay: Vec<(String, String)> = Vec::new();
    if is_windows() {
        if let Some(windows) = windows_service() {
            if let Ok((argv, cwd, overlay)) = windows.windowless_gateway_restart_spec(&run_argv, home) {
                run_argv = argv;
                respawn_cwd = cwd;
                respawn_env_overlay = overlay;
            }
            // Fall back to the original argv: a visible window beats a failed
            // respawn.
        }
    }

    let project_root = launcher()
        .map(|l| l.project_root().to_string_lossy().into_owned())
        .unwrap_or_default();
    let watcher_argv: Vec<String> = {
        let Some(support) = restart_support() else {
            return false;
        };
        let watcher = support.watcher_source(
            old_pid,
            &respawn_cwd,
            &respawn_env_overlay,
            GATEWAY_RESTART_WATCHER_TIMEOUT_S,
            &project_root,
        );
        let mut argv = vec![
            std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "-c".to_string(),
            watcher,
            old_pid.to_string(),
        ];
        argv.extend(run_argv.iter().cloned());
        argv
    };
    let host = host.unwrap_or_else(|| _restart_argv_is_host_gateway(&run_argv));
    let env_pairs = restart_support()
        .map(|s| s.restart_watcher_env(&run_argv, host, home))
        .unwrap_or_default();

    let spawn = |creation_flags: Option<u32>| -> std::io::Result<()> {
        let _ = creation_flags; // unused on POSIX (detach is `process_group`)
        let mut cmd = Command::new(&watcher_argv[0]);
        cmd.args(&watcher_argv[1..])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if !env_pairs.is_empty() {
            for (key, value) in &env_pairs {
                cmd.env(key, value);
            }
        }
        if !respawn_cwd.is_empty() {
            cmd.current_dir(&respawn_cwd);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            if let Some(flags) = creation_flags {
                cmd.creation_flags(flags);
            }
        }
        cmd.spawn().map(|_| ())
    };

    let windows_flags = restart_support().and_then(|s| s.windows_detach_popen_kwargs());
    let first_try = if is_windows() {
        spawn(windows_flags.map(|d| d.creation_flags))
    } else {
        spawn(None)
    };
    match first_try {
        Ok(()) => true,
        Err(_) => {
            // Parent job object rejected CREATE_BREAKAWAY_FROM_JOB; retry
            // without it (Windows only — POSIX `process_group` cannot raise).
            if is_windows() {
                let fallback = restart_support()
                    .and_then(|s| s.windows_detach_flags_without_breakaway())
                    .map(|d| d.creation_flags);
                spawn(fallback).is_ok()
            } else {
                false
            }
        }
    }
}

// =============================================================================
// Systemd (Linux) — probes
// =============================================================================

/// PARITY: `_run_systemctl` — run systemctl; raise `RuntimeError`
/// (`SystemctlUnavailableError`) if the binary is missing, for callers
/// bypassing `supports_systemd_services()`.
pub enum SystemctlError {
    /// `SystemctlUnavailableError` (FileNotFoundError).
    Unavailable,
    /// `subprocess.TimeoutExpired`.
    Timeout,
    /// `subprocess.CalledProcessError` (only with `check = true`).
    CalledProcess(Capture),
}

fn run_systemctl(args: &[&str], system: bool, check: bool, timeout: f64) -> Result<Capture, SystemctlError> {
    let mut argv: Vec<String> = _systemctl_cmd(system);
    argv.extend(args.iter().map(|s| s.to_string()));
    let Some(capture) = bounded_capture(&argv, Duration::from_secs_f64(timeout)) else {
        // A timeout and a spawn failure both surface as failures; upstream
        // distinguishes TimeoutExpired (retried as failure) from
        // SystemctlUnavailableError — both are caught as RuntimeError-family
        // by every caller here, so the folded shape is behavior-neutral.
        return Err(SystemctlError::Unavailable);
    };
    if check && !capture.is_success() {
        return Err(SystemctlError::CalledProcess(capture));
    }
    Ok(capture)
}

/// PARITY: `_systemctl_cmd` — user scope first ensures the user D-Bus env.
fn _systemctl_cmd(system: bool) -> Vec<String> {
    if !system {
        _ensure_user_systemd_env();
    }
    if system {
        vec!["systemctl".to_string()]
    } else {
        vec!["systemctl".to_string(), "--user".to_string()]
    }
}

/// PARITY: `_service_scope_label`.
fn _service_scope_label(system: bool) -> &'static str {
    if system {
        "system"
    } else {
        "user"
    }
}

/// PARITY: `_systemd_cli_bits` — `(sudo_prefix, scope_flag, user_flag)` for
/// printed hints.
fn _systemd_cli_bits(system: bool) -> (&'static str, &'static str, &'static str) {
    if system {
        ("sudo ", " --system", "")
    } else {
        ("", "", "--user ")
    }
}

/// PARITY: `_systemd_unit_is_active` — `systemctl is-active` == "active" for
/// the installed unit in `system` scope, else False.
fn _systemd_unit_is_active(system: bool) -> bool {
    if !get_systemd_unit_path(system).exists() {
        return false;
    }
    match run_systemctl(&["is-active", &get_service_name()], system, false, 10.0) {
        Ok(result) => result.stdout.trim() == "active",
        Err(_) => false,
    }
}

/// PARITY: `_probe_systemd_service_running` — `(selected_system, running)`.
fn _probe_systemd_service_running(system: bool) -> (bool, bool) {
    let selected_system = _select_systemd_scope(system);
    (selected_system, _systemd_unit_is_active(selected_system))
}

/// PARITY: `_parse_kv_pairs` — `{key: value}` from `KEY=VALUE` strings (later
/// keys win; values stripped).
pub fn _parse_kv_pairs<'a>(items: impl IntoIterator<Item = &'a str>) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    for item in items {
        if let Some((key, value)) = item.split_once('=') {
            map.insert(key.to_string(), value.trim().to_string());
        }
    }
    map
}

/// PARITY: `_systemctl_show` — `systemctl show --property a,b` for the
/// gateway unit as `{key: value}`; `{}` on failure.
fn _systemctl_show(properties: &[&str], system: bool) -> std::collections::BTreeMap<String, String> {
    let props = properties.join(",");
    let selected = _select_systemd_scope(system);
    let result = match run_systemctl(
        &["show", &get_service_name(), "--no-pager", "--property", &props],
        selected,
        false,
        10.0,
    ) {
        Ok(result) => result,
        Err(_) => return std::collections::BTreeMap::new(),
    };
    if result.is_success() {
        _parse_kv_pairs(result.stdout.lines())
    } else {
        std::collections::BTreeMap::new()
    }
}

/// PARITY: `_unit_environment_value` — value of one `Environment="NAME=…"`
/// directive in the unit file at `unit_path`, with systemd's `\"`/`\\`/`%%`
/// quoting undone; None when the file or the key is absent.
pub fn _unit_environment_value(unit_path: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(unit_path).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let needle = format!("{name}=");
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("Environment=") {
            continue;
        }
        let mut body = trimmed["Environment=".len()..].trim().to_string();
        if body.starts_with('"') && body.ends_with('"') && body.len() >= 2 {
            body = body[1..body.len() - 1]
                .replace("\\\"", "\"")
                .replace("\\\\", "\\")
                .replace("%%", "%");
        }
        if body.starts_with(&needle) {
            let value = body.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
            return if value.is_empty() { None } else { Some(value.to_string()) };
        }
    }
    None
}

/// PARITY: `_hermes_home_pinned_by_unit`.
fn _hermes_home_pinned_by_unit(unit_path: &Path) -> Option<String> {
    _unit_environment_value(unit_path, "HERMES_HOME")
}

/// PARITY: `_hermes_home_from_systemd_unit_file` — `HERMES_HOME` from the
/// on-disk unit file, reliable under `sudo`.
fn _hermes_home_from_systemd_unit_file(system: bool) -> Option<String> {
    _hermes_home_pinned_by_unit(&get_systemd_unit_path(system))
}

/// PARITY: `_sync_hermes_home_from_systemd_unit` — adopt a system-scope
/// unit's `HERMES_HOME`: under `sudo` it is stripped and HOME=/root, so
/// `get_hermes_home()` would pick the wrong profile for runtime-status/PID
/// reads.
fn _sync_hermes_home_from_systemd_unit(system: bool) {
    if !system {
        return;
    }
    // On-disk unit first; `systemctl show` for units that only exist in the
    // manager.
    let mut unit_home = _hermes_home_from_systemd_unit_file(true).unwrap_or_default().trim().to_string();
    if unit_home.is_empty() {
        let env_line = _systemctl_show(&["Environment"], true)
            .get("Environment")
            .cloned()
            .unwrap_or_default();
        unit_home = _parse_kv_pairs(env_line.split_whitespace())
            .get("HERMES_HOME")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string();
    }
    if !unit_home.is_empty() {
        let current = std::env::var("HERMES_HOME").unwrap_or_default();
        if current.trim() != unit_home {
            std::env::set_var("HERMES_HOME", &unit_home);
        }
    }
}

/// PARITY: `_read_systemd_unit_properties` — selected `systemctl show`
/// properties for the gateway unit.
fn _read_systemd_unit_properties(system: bool) -> std::collections::BTreeMap<String, String> {
    _systemctl_show(&["ActiveState", "SubState", "Result", "ExecMainStatus", "MainPID"], system)
}

/// PARITY: `_positive_pid` — `int(value)` when it parses and is > 0, else
/// None.
pub fn _positive_pid(value: Option<&str>) -> Option<i32> {
    let value = value.unwrap_or("0");
    if value.trim().is_empty() {
        return None;
    }
    match value.trim().parse::<i32>() {
        Ok(pid) if pid > 0 => Some(pid),
        _ => None,
    }
}

/// PARITY: `_systemd_main_pid_from_props`.
fn _systemd_main_pid_from_props(props: &std::collections::BTreeMap<String, String>) -> Option<i32> {
    let raw = props.get("MainPID").map(|s| s.as_str()).unwrap_or("0");
    _positive_pid(Some(if raw.is_empty() { "0" } else { raw }))
}

/// PARITY: `_runtime_state_pid` — `pid` recorded in a runtime-status dict; 0
/// when absent, unparsable, or non-positive.
fn _runtime_state_pid(state: Option<&Value>) -> i32 {
    let pid = state
        .and_then(|state| state.get("pid"))
        .and_then(|value| json_int(Some(value)));
    match pid {
        Some(pid) if pid > 0 => pid as i32,
        _ => 0,
    }
}

/// PARITY: `_systemd_main_pid`.
fn _systemd_main_pid(system: bool) -> Option<i32> {
    _systemd_main_pid_from_props(&_read_systemd_unit_properties(system))
}

/// PARITY: `_read_gateway_runtime_status` — `gateway.status.read_runtime_status()`
/// through the seam; `None` when the seam is missing or the state is not a
/// JSON object.
fn _read_gateway_runtime_status() -> Option<Value> {
    let state = status()?.read_runtime_status()?;
    if state.is_object() {
        Some(state)
    } else {
        None
    }
}

/// PARITY: `_wait_for_systemd_service_restart` — wait for the gateway service
/// to become active after a restart handoff. `replacement_observed` is the
/// upstream one-shot flag list, reshaped to a shared `Vec<bool>` (empty =
/// not yet observed).
fn _wait_for_systemd_service_restart(
    system: bool,
    previous_pid: Option<i32>,
    timeout: Option<f64>,
    replacement_observed: Option<&std::sync::Mutex<Vec<bool>>>,
) -> bool {
    let svc = get_service_name();
    let scope_label = capitalize(_service_scope_label(system));
    let timeout = timeout.unwrap_or_else(|| _systemd_restart_wait_timeout(system));
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
    let mut printed_runtime_wait = false;

    while Instant::now() < deadline {
        let props = _read_systemd_unit_properties(system);
        let active_state = props.get("ActiveState").cloned().unwrap_or_default();
        let sub_state = props.get("SubState").cloned().unwrap_or_default();
        let seam_pid = status().and_then(|s| s.get_running_pid(None));
        let new_pid = seam_pid.or_else(|| _systemd_main_pid_from_props(&props));

        let runtime_state = _read_gateway_runtime_status();
        let runtime_pid = _runtime_state_pid(runtime_state.as_ref());
        if let Some(observed) = replacement_observed {
            let mut observed = observed.lock().expect("replacement_observed lock");
            if previous_pid.is_some()
                && observed.is_empty()
                && [new_pid.unwrap_or(0), runtime_pid]
                    .iter()
                    .any(|p| *p > 0 && Some(*p) != previous_pid)
            {
                observed.push(true);
            }
        }

        if active_state == "active"
            && new_pid.is_some()
            && (previous_pid.is_none() || new_pid != previous_pid)
        {
            let new_pid = new_pid.unwrap_or(0);
            let mut runtime_state = runtime_state;
            if runtime_pid != new_pid {
                runtime_state = _read_gateway_runtime_status();
                if runtime_state
                    .as_ref()
                    .map(|state| _runtime_state_pid(Some(state)) != new_pid)
                    .unwrap_or(false)
                {
                    runtime_state = None;
                }
            }
            let gateway_state = runtime_state
                .as_ref()
                .and_then(|state| state.get("gateway_state"))
                .and_then(|value| value.as_str())
                .map(|s| s.to_string());
            let gateway_state = gateway_state.as_deref();
            if gateway_state == Some("running") || gateway_state == Some("degraded") {
                println!("✓ {scope_label} service restarted (PID {new_pid})");
                if gateway_state == Some("degraded") {
                    // Serving, but a configured platform is parked or
                    // retrying: a real restart, not a failure — say so
                    // instead of waiting out the timeout and reporting one.
                    println!("⚠ {scope_label} gateway is DEGRADED — see `hermes gateway status`");
                }
                return true;
            }
            if gateway_state == Some("startup_failed") {
                let reason = runtime_state
                    .as_ref()
                    .and_then(|state| state.get("exit_reason"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("startup failed");
                println!(
                    "⚠ {scope_label} service process restarted (PID {new_pid}), but gateway startup failed: {reason}"
                );
                return false;
            }
            if !printed_runtime_wait {
                println!("⏳ {scope_label} service process started (PID {new_pid}); waiting for gateway runtime...");
                printed_runtime_wait = true;
            }
        }

        if active_state == "activating" && sub_state == "auto-restart" {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }

        if _systemd_unit_is_start_limited(&props) {
            _print_systemd_start_limit_wait(system);
            return false;
        }

        std::thread::sleep(Duration::from_secs(2));
    }

    let (sudo, _, user_flag) = _systemd_cli_bits(system);
    println!(
        "⚠ {scope_label} service did not become active within {}s.\n  Check status: {sudo}hermes gateway status\n  Check logs:   journalctl {user_flag}-u {svc} -l --since '2 min ago'",
        timeout as i64
    );
    false
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// PARITY: `_systemd_restart_wait_timeout` — cover systemd's relaunch delays
/// before applying the runtime wait floor.
fn _systemd_restart_wait_timeout(system: bool) -> f64 {
    let props = _read_systemd_unit_properties(system);
    let mut supervisor_budget = 0.0;
    for name in ["RestartUSec", "TimeoutStartUSec"] {
        let raw = props.get(name).cloned().unwrap_or_default();
        // `int(raw) if raw.isdigit()` — plain microsecond integers pass
        // through; anything else goes through the duration parser.
        let duration_us = if raw.chars().all(|c| c.is_ascii_digit()) && !raw.is_empty() {
            raw.parse::<i64>().ok()
        } else {
            // PARITY: `gateway.shutdown_forensics.parse_systemd_duration_to_us`
            // (minimal local re-declaration of the common systemd spellings:
            // `Ns`/`us`/`ms`/`s`/`min`/`h`/`d` and bare integers).
            parse_systemd_duration_to_us(&raw)
        };
        if let Some(duration_us) = duration_us {
            supervisor_budget += duration_us as f64 / 1_000_000.0;
        }
    }
    60.0 + supervisor_budget
}

/// PARITY: `gateway.shutdown_forensics.parse_systemd_duration_to_us` —
/// minimal local re-declaration of the systemd time-span parser (integer
/// microseconds, or `<n><unit>` with the standard suffixes; None otherwise).
fn parse_systemd_duration_to_us(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (digits, unit) = raw.split_at(raw.find(|c: char| !c.is_ascii_digit()).unwrap_or(raw.len()));
    let value: i64 = digits.parse().ok()?;
    let factor = match unit.trim() {
        "" | "us" | "µs" => 1,
        "ms" => 1_000,
        "s" | "sec" | "seconds" => 1_000_000,
        "min" | "m" => 60_000_000,
        "h" | "hr" | "hour" | "hours" => 3_600_000_000,
        "d" | "day" | "days" => 86_400_000_000,
        "w" | "week" | "weeks" => 604_800_000_000,
        _ => return None,
    };
    Some(value * factor)
}

/// PARITY: `_systemd_unit_is_start_limited`.
fn _systemd_unit_is_start_limited(props: &std::collections::BTreeMap<String, String>) -> bool {
    let result = props.get("Result").cloned().unwrap_or_default().to_lowercase();
    let sub = props.get("SubState").cloned().unwrap_or_default().to_lowercase();
    result.contains("start-limit-hit") || sub.contains("start-limit-hit")
}

/// PARITY: `_systemd_error_indicates_start_limit`.
fn _systemd_error_indicates_start_limit(error: &SystemctlError) -> bool {
    let mut parts: Vec<String> = Vec::new();
    if let SystemctlError::CalledProcess(capture) = error {
        if !capture.stderr.is_empty() {
            parts.push(capture.stderr.clone());
        }
        if !capture.stdout.is_empty() {
            parts.push(capture.stdout.clone());
        }
    }
    let text = parts.join("\n").to_lowercase();
    text.contains("start-limit-hit")
        || text.contains("start request repeated too quickly")
        || text.contains("start-limit")
}

/// PARITY: `_systemd_service_is_start_limited`.
fn _systemd_service_is_start_limited(system: bool) -> bool {
    _systemd_unit_is_start_limited(&_read_systemd_unit_properties(system))
}

/// PARITY: `_print_systemd_start_limit_wait`.
fn _print_systemd_start_limit_wait(system: bool) {
    let svc = get_service_name();
    let scope_label = capitalize(_service_scope_label(system));
    let (sudo, _, user_flag) = _systemd_cli_bits(system);
    println!("⏳ {scope_label} service is temporarily rate-limited by systemd.");
    println!("  systemd is refusing another immediate start after repeated exits.");
    println!("  Wait for the start-limit window to expire, then run: {sudo}hermes gateway restart");
    println!("  Or clear the failed state manually: systemctl {user_flag}reset-failed {svc}");
    println!("  Check logs: journalctl {user_flag}-u {svc} -l --since '5 min ago'");
}

/// PARITY: `_recover_pending_systemd_restart` — recover a planned service
/// restart that is stuck in systemd state.
fn _recover_pending_systemd_restart(system: bool, previous_pid: Option<i32>) -> bool {
    let props = _read_systemd_unit_properties(system);
    if props.is_empty() {
        return false;
    }
    let Some(status) = status() else {
        return false;
    };
    let requested = status
        .read_runtime_status()
        .and_then(|state| state.get("restart_requested").cloned())
        .map(|value| python_truthy(&value))
        .unwrap_or(false);
    if !requested {
        return false;
    }

    let active_state = props.get("ActiveState").cloned().unwrap_or_default();
    if active_state == "activating" && props.get("SubState").cloned().as_deref() == Some("auto-restart") {
        println!("⏳ Service restart already pending — waiting for systemd relaunch...");
        return _wait_for_systemd_service_restart(system, previous_pid, None, None);
    }

    if active_state == "failed"
        && (props.get("ExecMainStatus").cloned().unwrap_or_default() == GATEWAY_SERVICE_RESTART_EXIT_CODE.to_string()
            || props.get("Result").cloned().as_deref() == Some("exit-code"))
    {
        let svc = get_service_name();
        println!("↻ Clearing failed state for pending {} service restart...", _service_scope_label(system));
        let _ = run_systemctl(&["reset-failed", &svc], system, false, 30.0);
        let _ = run_systemctl(&["start", &svc], system, false, 90.0);
        return _wait_for_systemd_service_restart(system, previous_pid, None, None);
    }

    false
}

// =============================================================================
// Launchd (macOS) — parse helpers owned by this module
// =============================================================================

/// PARITY: `_parse_launchd_pid_from_list_output` — PID from
/// `launchctl list <label>` (`"PID" = <n>;`); None if absent (registered, not
/// running) or non-positive (crashed).
pub fn _parse_launchd_pid_from_list_output(output: &str) -> Option<i32> {
    for line in output.lines() {
        let stripped = line.trim();
        let quoted = stripped.starts_with("\"PID\"");
        let bare = stripped.starts_with("PID");
        if (quoted || bare) && stripped.contains('=') {
            let value = stripped.split_once('=').map(|(_, v)| v).unwrap_or("");
            return _positive_pid(Some(value.trim().trim_end_matches(';').trim_matches('"')));
        }
    }
    None
}

/// PARITY: `_parse_launchd_pid_from_print_output` — live PID from
/// `launchctl print` (first `pid = <N>` line wins); None if absent or
/// non-positive.
pub fn _parse_launchd_pid_from_print_output(output: &str) -> Option<i32> {
    for line in output.lines() {
        let stripped = line.trim();
        if let Some(rest) = stripped.strip_prefix("pid = ") {
            return _positive_pid(Some(rest.trim()));
        }
    }
    None
}

/// PARITY: `_launchd_print_service_pid` — `(loaded, pid)` for
/// `domain/label` via `launchctl print` (domain-explicit; `launchctl list`
/// infers it from caller context). A wedged launchctl is not "unloaded" —
/// `Err` models the `TimeoutExpired` that propagates to fleet-restart
/// callers' per-label failure accounting.
fn _launchd_print_service_pid(domain: &str, label: &str) -> Result<(bool, Option<i32>), SystemctlError> {
    let argv = vec!["launchctl".to_string(), "print".to_string(), format!("{domain}/{label}")];
    let Some(result) = bounded_capture(&argv, Duration::from_secs(5)) else {
        return Err(SystemctlError::Timeout);
    };
    if !result.is_success() {
        return Ok((false, None));
    }
    Ok((true, _parse_launchd_pid_from_print_output(&result.stdout)))
}

/// PARITY: `_launchd_service_registered` — True when launchd knows `label`
/// (`launchctl list` exit 0). Domain-agnostic, so still true on macOS 26+
/// hosts whose per-user domains reject management.
pub fn _launchd_service_registered(label: &str) -> Result<bool, SystemctlError> {
    let argv = vec!["launchctl".to_string(), "list".to_string(), label.to_string()];
    let Some(result) = bounded_capture(&argv, Duration::from_secs(5)) else {
        return Err(SystemctlError::Timeout);
    };
    Ok(result.is_success())
}

/// PARITY: `_locate_launchd_gateway_service` — `(domain, pid)` for `label`,
/// probing `gui/<uid>` then `user/<uid>`. Never uses the current profile's
/// cached `_launchd_domain()` — a fleet can mix domains. A wedged launchctl
/// propagates (`Err`).
fn _locate_launchd_gateway_service(label: &str) -> Result<(Option<String>, Option<i32>), SystemctlError> {
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0u32;
    for domain in [format!("gui/{uid}"), format!("user/{uid}")] {
        let (loaded, pid) = _launchd_print_service_pid(&domain, label)?;
        if loaded {
            return Ok((Some(domain), pid));
        }
    }
    Ok((None, None))
}

/// PARITY: `_probe_launchd_service_running` — True when the plist exists AND
/// launchd is running a process for the current label.
fn _probe_launchd_service_running() -> bool {
    get_launchd_plist_path().exists()
        && launchd_seam()
            .map(|launchd| launchd.launchctl_label_supervising_process(&launchd.get_launchd_label()))
            .unwrap_or(false)
}

// =============================================================================
// Runtime snapshot and status rendering
// =============================================================================

/// PARITY: `_s6_gateway_snapshot` — snapshot for an s6-supervised container
/// gateway, or None when s6 isn't the service manager.
fn _s6_gateway_snapshot(gateway_pids: Vec<i32>) -> Option<GatewayRuntimeSnapshot> {
    let manager = service_manager()?;
    if manager.detect_service_manager().as_deref() != Some("s6") {
        return None;
    }
    let service_name = format!("gateway-{}", _current_profile_name());
    let mut service_installed = false;
    let mut service_running = false;
    if let Some(service_dir) = manager.scandir() {
        service_installed = service_dir.join(&service_name).is_dir();
    }
    if service_installed {
        service_running = manager.is_running(&service_name).unwrap_or(false);
    }
    Some(GatewayRuntimeSnapshot {
        manager: "s6 (container supervisor)".to_string(),
        service_installed,
        service_running,
        gateway_pids,
        service_scope: Some("s6".to_string()),
    })
}

/// PARITY: `get_gateway_runtime_snapshot` — return a unified view of gateway
/// liveness for the current profile.
pub fn get_gateway_runtime_snapshot(system: bool) -> GatewayRuntimeSnapshot {
    let gateway_pids = find_gateway_pids(None, false);
    if is_termux() {
        return GatewayRuntimeSnapshot {
            manager: "Termux / manual process".to_string(),
            service_installed: false,
            service_running: false,
            gateway_pids,
            service_scope: None,
        };
    }

    if is_linux() && is_container() {
        // Report s6 supervision under our /init; other container runtimes
        // keep "docker (foreground)".
        if let Some(snapshot) = _s6_gateway_snapshot(gateway_pids.clone()) {
            return snapshot;
        }
        // Fall through to the legacy label on any detection error.
        return GatewayRuntimeSnapshot {
            manager: "docker (foreground)".to_string(),
            service_installed: false,
            service_running: false,
            gateway_pids,
            service_scope: None,
        };
    }

    if supports_systemd_services() {
        let (selected_system, service_running) = _probe_systemd_service_running(system);
        let scope_label = _service_scope_label(selected_system).to_string();
        return GatewayRuntimeSnapshot {
            manager: format!("systemd ({scope_label})"),
            service_installed: get_systemd_unit_path(selected_system).exists(),
            service_running,
            gateway_pids,
            service_scope: Some(scope_label),
        };
    }

    if is_macos() {
        return GatewayRuntimeSnapshot {
            manager: "launchd".to_string(),
            service_installed: get_launchd_plist_path().exists(),
            service_running: _probe_launchd_service_running(),
            gateway_pids,
            service_scope: Some("launchd".to_string()),
        };
    }

    GatewayRuntimeSnapshot {
        manager: "manual process".to_string(),
        service_installed: false,
        service_running: false,
        gateway_pids,
        service_scope: None,
    }
}

/// PARITY: `_format_gateway_pids`.
pub fn _format_gateway_pids(pids: &[i32], limit: Option<usize>) -> String {
    let taken: Vec<String> = pids
        .iter()
        .take(limit.unwrap_or(pids.len()))
        .filter(|pid| **pid > 0)
        .map(|pid| pid.to_string())
        .collect();
    let mut rendered = taken;
    if limit.is_some() && pids.len() > limit.unwrap_or(0) {
        rendered.push("...".to_string());
    }
    rendered.join(", ")
}

/// PARITY: `_print_gateway_process_mismatch`.
pub fn _print_gateway_process_mismatch(snapshot: &GatewayRuntimeSnapshot) {
    if !snapshot.has_process_service_mismatch() {
        return;
    }
    println!();
    let pids_line = format!("  PID(s): {}", _format_gateway_pids(&snapshot.gateway_pids, None));
    // Managed detached fallback (launchd exit-5 path) vs. a genuinely manual run.
    if launchd_seam().map(|launchd| launchd.launchd_unsupported_marker_exists()).unwrap_or(false) {
        println!("⚠ Gateway is running as a detached fallback process — launchd cannot supervise it");
        println!("{pids_line}");
        println!("  Auto-start at login and auto-restart on crash are NOT available.");
        println!("  Stop it with: hermes gateway stop");
    } else {
        println!("⚠ Gateway process is running for this profile, but the service is not active");
        println!("{pids_line}");
        println!("  This is usually a manual foreground/tmux/nohup run, so `hermes gateway`");
        println!("  can refuse to start another copy until this process stops.");
    }
}

/// PARITY: `_print_multiplex_standalone_reason` — the boot guard kept an
/// unset-default gateway standalone: say so in status, with the remedy.
fn _print_multiplex_standalone_reason() {
    if let Some(notes) = status_notes() {
        for line in notes.recorded_standalone_warning_lines() {
            println!("{line}");
        }
    }
}

/// PARITY: `_print_served_ingress_urls` — callback URLs of inbound-port
/// platforms the live multiplexer serves for secondary profiles.
fn _print_served_ingress_urls(profile: Option<&str>) {
    let Some(notes) = status_notes() else { return };
    let Some(urls) = notes.served_profile_ingress_urls(profile) else {
        return;
    };
    let Some(urls) = urls.as_object() else { return };
    if urls.is_empty() {
        return;
    }
    println!();
    println!("Inbound callback URLs on the shared listener:");
    let mut names: Vec<&String> = urls.keys().collect();
    names.sort();
    for name in names {
        let per_platform = &urls[name];
        let indent = if profile.is_none() {
            format!("  {name}/")
        } else {
            "  ".to_string()
        };
        for line in notes.format_ingress_url_lines(per_platform, &indent) {
            println!("{line}");
        }
    }
}

/// PARITY: `_print_unserved_shared_ingress` — shared-ingress platforms
/// (WhatsApp/Relay) this served profile enabled that the multiplexer runs
/// only on the default profile.
fn _print_unserved_shared_ingress(profile: &str) {
    let Some(notes) = status_notes() else { return };
    let Some(unserved) = notes.served_profile_unserved_platforms(profile) else {
        return;
    };
    let Some(unserved) = unserved.as_object() else { return };
    if unserved.is_empty() {
        return;
    }
    println!();
    let mut keys: Vec<&String> = unserved.keys().collect();
    keys.sort();
    for platform in keys {
        let reason = unserved[platform].as_str().unwrap_or("");
        println!("  ⚠ {platform}: {reason}");
    }
    println!("  Enable it on the default profile (shared ingress serves every profile), or disable it here.");
}

/// PARITY: `_print_other_profiles_gateway_status` — print other profiles'
/// running gateways at the bottom of `hermes gateway status`.
fn _print_other_profiles_gateway_status() {
    let Some(profiles_seam) = profiles() else { return };
    let current = profiles_seam.get_active_profile_name();
    let Ok(processes) = find_profile_gateway_processes(None, false) else {
        return;
    };
    let other_processes: Vec<&ProfileGatewayProcess> = processes
        .iter()
        .filter(|p| Some(p.profile.as_str()) != current.as_deref())
        .collect();
    if other_processes.is_empty() {
        return;
    }
    println!();
    println!("Other profiles:");
    for proc in other_processes {
        println!("  ✓ {:<16} — PID {}", proc.profile, proc.pid);
    }
}

/// PARITY: `_print_duplicate_credential_warnings` — the migrate preflight's
/// duplicate-credential findings, so `gateway status` explains a parked or
/// racing bot with the same words as `migrate --dry-run`.
fn _print_duplicate_credential_warnings() {
    let Some(notes) = status_notes() else { return };
    let lines = notes.duplicate_credential_findings();
    if !lines.is_empty() {
        println!();
        for line in lines {
            println!("⚠ {line}");
        }
    }
}

/// PARITY: `_gateway_list` — list every profile and whether its gateway is
/// running.
pub fn _gateway_list() {
    let Some(profiles_seam) = profiles() else {
        println!("Unable to list profiles.");
        return;
    };
    let profiles_list = profiles_seam.list_profiles();
    if profiles_list.is_empty() {
        println!("No profiles found.");
        return;
    }
    let current = profiles_seam.get_active_profile_name();

    println!("Gateways:");
    for prof in &profiles_list {
        let marker = if prof.gateway_running { "✓" } else { "✗" };
        let label = if Some(prof.name.as_str()) == current.as_deref() {
            format!("{} (current)", prof.name)
        } else {
            prof.name.clone()
        };
        let mut parts = vec![format!("  {marker} {label:<24}")];
        if prof.gateway_running {
            let pid = status().and_then(|s| s.get_running_pid(Some(&prof.path.join("gateway.pid"))));
            if let Some(pid) = pid {
                parts.push(format!("PID {pid}"));
            } else if named_profile_served_by_running_multiplexer(None) && &prof.name == current.as_deref().unwrap_or("") && prof.name != "default" {
                parts.push("served by the default multiplexer".to_string());
            } else if named_profile_served_by_running_multiplexer(Some(&prof.name)) {
                parts.push("served by the default multiplexer".to_string());
            }
        } else {
            parts.push("not running".to_string());
        }
        println!("{}", parts.join(" — "));
    }
}

/// PARITY: `kill_gateway_processes` — kill running gateway processes
/// (force-kill if `force`); `exclude_pids` skips e.g. just-restarted service
/// PIDs. Returns count killed. `all_profiles` sweeps only gateways whose
/// live home is this install's root or one of its profiles.
pub fn kill_gateway_processes(
    force: bool,
    exclude_pids: Option<std::collections::HashSet<i32>>,
    all_profiles: bool,
) -> usize {
    let mut killed = 0usize;
    let mut pids = find_gateway_pids(exclude_pids, all_profiles);
    if all_profiles {
        if let Some(fleet) = fleet_scope() {
            let (ours, foreign) = fleet.partition_gateway_pids_by_scope(&pids);
            pids = ours;
            for (pid, home) in foreign {
                let label = match home {
                    Some(home) => format!("another Hermes home ({home})"),
                    None => "an unreadable home".to_string(),
                };
                println!("↷ PID {pid}: gateway of {label} — left alone");
            }
        }
    }
    for pid in pids {
        if force {
            // Re-verify the LIVE cmdline at kill time: a PID recycled since
            // the scan must never be tree-killed (#89614 class).
            if _capture_gateway_argv(pid).is_none() {
                continue;
            }
        }
        let expected_start_time = if force {
            status().and_then(|s| s.get_process_start_time(pid))
        } else {
            None
        };
        let result = match status() {
            Some(status) => status.terminate_pid(pid, force, expected_start_time),
            None => Err(PidError::Os("gateway.status seam not installed".to_string())),
        };
        match result {
            Ok(()) => killed += 1,
            Err(PidError::Lookup) => {}
            Err(PidError::Permission) => println!("⚠ Permission denied to kill PID {pid}"),
            Err(PidError::Os(error)) => println!("Failed to kill PID {pid}: {error}"),
        }
    }
    killed
}

/// PARITY: `_REAPER_SUPERVISOR_WALK_LIMIT`.
const _REAPER_SUPERVISOR_WALK_LIMIT: usize = 12;

/// PARITY: `_reaper_candidate_is_supervisor_owned` — True when `pid`'s
/// parent chain reaches `services.exe` (Task Scheduler-owned gateway).
/// Windows-only reaper backstop; deliberately NOT applied on POSIX, where
/// every process has PID 1 in its ancestry and supervisor-name ancestry
/// carries zero signal (#51325, #75936).
fn _reaper_candidate_is_supervisor_owned(_pid: i32) -> bool {
    // Upstream walks psutil parents looking for `services.exe`; this port has
    // no psutil, and on Windows the module's own process listing supplies no
    // reliable parent chain — the check is structurally False, which matches
    // the documented fail-open once the Task's bootstrap parent exits. POSIX
    // callers never reach it.
    false
}

/// PARITY: `_reap_unsupervised_gateway_orphans` — kill no-supervisor gateway
/// orphans the pidfile/runtime record can't see. `extra_exclude`:
/// already-killed PIDs. `min_age_s` spares a candidate younger than the
/// grace (#122533).
pub fn _reap_unsupervised_gateway_orphans(
    extra_exclude: Option<std::collections::HashSet<i32>>,
    min_age_s: f64,
) -> bool {
    let supervised_host = supports_systemd_services();
    if supervised_host {
        return false;
    }

    // Task Scheduler is a supervisor too; its state beats a parent-chain walk.
    if is_windows() {
        let task_name = windows_service()
            .map(|w| w.get_task_name())
            .unwrap_or_else(|| "Hermes_Gateway".to_string());
        if _windows_scheduled_task_supervises(&task_name) {
            return false;
        }
    }

    let own = _reaper_exclusion_pids(extra_exclude);
    let orphans: Vec<i32> = find_gateway_pids(Some(own.clone()), false)
        .into_iter()
        .filter(|p| *p > 0 && !_reaper_candidate_is_supervisor_owned(*p))
        .collect();
    let mut orphans = orphans;
    if min_age_s > 0.0 {
        orphans.retain(|pid| {
            // An undeterminable age must never widen the reap.
            fleet_scope()
                .and_then(|f| f.process_age_seconds(*pid))
                .map(|age| age >= min_age_s)
                .unwrap_or(false)
        });
    }
    if orphans.is_empty() {
        return false;
    }

    // Pin each orphan's identity NOW: the cmdline scan above matched at
    // scan-time only, and the SIGKILL escalation below fires seconds later.
    // A PID recycled inside that window must never be force-killed (#89614
    // class). Fingerprint capture is best-effort.
    let mut orphan_identity: std::collections::HashMap<i32, f64> = std::collections::HashMap::new();
    for pid in &orphans {
        if let Some(start) = status().and_then(|s| s.get_process_start_time(*pid)) {
            orphan_identity.insert(*pid, start);
        }
    }

    let mut reaped = false;
    for pid in &orphans {
        if let Some(status) = status() {
            status.write_planned_stop_marker(*pid);
        }
        // `os.kill(..., SIGTERM)` maps to TerminateProcess on Windows, so it
        // would kill the gateway before its marker watcher can drain and
        // close state cleanly. Let the bounded survivor wait below escalate
        // instead.
        if is_windows() {
            reaped = true;
            continue;
        }
        #[cfg(unix)]
        {
            // SAFETY: signal send only.
            let sent = unsafe { libc::kill(*pid, libc::SIGTERM) };
            if sent != 0 {
                match std::io::Error::last_os_error().raw_os_error() {
                    Some(libc::ESRCH) => continue,
                    Some(libc::EPERM) => {
                        println!("⚠ Permission denied to kill orphaned gateway PID {pid}");
                        continue;
                    }
                    _ => {}
                }
            }
            reaped = true;
        }
    }

    // Wait, then force-kill survivors so the replacement can bind the port
    // cleanly. Fail-closed: SIGKILL only a PID that still names the process
    // fingerprinted at scan time.
    let survivors: Vec<i32> = _await_gateway_exit(&orphans, pid_exists, None, None, None);
    let to_kill: Vec<i32> = survivors
        .into_iter()
        .filter(|pid| {
            orphan_identity.get(pid).map(|expected| {
                status()
                    .and_then(|s| s.get_process_start_time(*pid))
                    .map(|actual| (actual - expected).abs() < f64::EPSILON)
                    .unwrap_or(false)
            }).unwrap_or(false)
        })
        .collect();
    _force_kill_survivors(&to_kill, None);
    reaped
}

/// PARITY: `_reaper_exclusion_pids` — PIDs the orphan reaper must never kill:
/// self, caller extras, service-managed, recorded.
fn _reaper_exclusion_pids(extra_exclude: Option<std::collections::HashSet<i32>>) -> std::collections::HashSet<i32> {
    let mut own: std::collections::HashSet<i32> = std::collections::HashSet::new();
    own.insert(current_pid());
    if let Some(extra) = extra_exclude {
        own.extend(extra);
    }
    // Service-managed gateways are never orphans; all_profiles because the
    // scan sees siblings too (#83683, #85344, #73626).
    for pid in _get_service_pids(true) {
        own.insert(pid);
    }
    // Exempt the recorded gateway PID and its parent chain: use the RAW
    // pidfile + lock records, not only the validated probe — a stale PID at
    // worst spares one process; a false negative kills a live gateway.
    if let Some(status) = status() {
        let records = [status.read_pid_record(), status.read_gateway_lock_record()];
        let mut recorded_pids: Vec<i32> = records
            .iter()
            .filter_map(|record| record.as_ref())
            .map(|record| status.pid_from_record(record))
            .collect();
        recorded_pids.push(status.get_running_pid(None).unwrap_or(0));
        for recorded in recorded_pids {
            if recorded <= 0 {
                continue;
            }
            own.insert(recorded);
            let mut parent = _get_parent_pid(recorded);
            while let Some(ppid) = parent {
                own.insert(ppid);
                parent = _get_parent_pid(ppid);
            }
        }
    }
    own
}

/// PARITY: `_ORPHAN_EXIT_GRACE_SECONDS` / `_ORPHAN_EXIT_POLL_SECONDS` — a
/// retiring gateway runs a PASSIVE WAL checkpoint in `SessionDB.close()`;
/// a SIGKILL mid-checkpoint corrupts `state.db`.
pub const _ORPHAN_EXIT_GRACE_SECONDS: f64 = 30.0;
pub const _ORPHAN_EXIT_POLL_SECONDS: f64 = 0.2;

/// PARITY: `_await_gateway_exit` — poll up to `grace_s` for `pids` to exit;
/// return survivors. `pid_exists`/`sleep` injectable for tests (upstream
/// passes the same injectables).
pub fn _await_gateway_exit(
    pids: &[i32],
    pid_exists_fn: impl Fn(i32) -> bool,
    sleep: Option<&dyn Fn(f64)>,
    grace_s: Option<f64>,
    poll_s: Option<f64>,
) -> Vec<i32> {
    let grace_s = grace_s.unwrap_or(_ORPHAN_EXIT_GRACE_SECONDS);
    let poll_s = poll_s.unwrap_or(_ORPHAN_EXIT_POLL_SECONDS);
    let no_sleep = |_: f64| {};
    let sleep = sleep.unwrap_or(&no_sleep);
    let mut survivors: Vec<i32> = pids.to_vec();
    let iterations = (grace_s / poll_s).max(1.0) as usize;
    let mut exited_after_last_sleep = false;
    for _ in 0..iterations {
        survivors.retain(|pid| pid_exists_fn(*pid));
        if survivors.is_empty() {
            break;
        }
        sleep(poll_s);
        exited_after_last_sleep = true;
    }
    if exited_after_last_sleep {
        // Re-check after the LAST sleep, or a recycled PID could get the
        // SIGKILL.
        survivors.retain(|pid| pid_exists_fn(*pid));
    }
    survivors
}

/// PARITY: `_force_kill_survivors` — SIGKILL processes that outlasted the
/// grace period, loudly — a force-kill can tear the store, so it must leave
/// a trace. `kill` injectable (upstream passes `os.kill`).
pub fn _force_kill_survivors(survivors: &[i32], kill: Option<&dyn Fn(i32)>) {
    for pid in survivors {
        log::warn!(
            "Gateway PID {} did not exit within {:.0}s of the stop request (SIGTERM, or the planned-stop marker on Windows) — sending SIGKILL. A kill during a WAL checkpoint can corrupt state.db; the next start will run an integrity check.",
            pid,
            _ORPHAN_EXIT_GRACE_SECONDS,
        );
        if let Some(kill) = kill {
            kill(*pid);
            continue;
        }
        #[cfg(unix)]
        {
            // SAFETY: signal send only; SIGKILL equivalent of upstream
            // `kill(pid, getattr(signal, "SIGKILL", signal.SIGTERM))`.
            let _ = unsafe { libc::kill(*pid, libc::SIGKILL) };
        }
        #[cfg(not(unix))]
        {
            // No std kill-by-pid on Windows; the status seam owns
            // TerminateProcess there.
            if let Some(status) = status() {
                let _ = status.terminate_pid(*pid, true, None);
            }
        }
    }
}

/// PARITY: `stop_profile_gateway` — stop only this profile's gateway via its
/// PID file; True if a process was stopped. Without a supervisor the pidfile
/// can be stale while a live orphan holds the webhook port, so fall back to
/// the orphan-aware scan rather than stacking a duplicate.
pub fn stop_profile_gateway() -> bool {
    let Some(status) = status() else {
        return false;
    };
    let pid = profile_lifecycle_seam().and_then(|lifecycle| lifecycle.owned_gateway_pid());
    if pid.is_none() {
        return if status.get_running_pid(None).is_some() {
            false
        } else {
            _reap_unsupervised_gateway_orphans(None, 0.0)
        };
    }
    let pid = pid.unwrap_or(0);

    if is_windows() {
        // Windows maps SIGTERM to TerminateProcess. The marker watcher is
        // the gateway's graceful-stop IPC, so wait for it before
        // force-killing a wedged process.
        let expected_start_time = status.get_process_start_time(pid);
        let drained = windows_service()
            .map(|w| w.drain_gateway_pid(pid, w.windows_stop_drain_timeout()))
            .unwrap_or(false);
        if !drained {
            windows_service()
                .map(|w| w.force_terminate_known_gateway_pids(&[(pid, expected_start_time)]));
        }
    } else {
        if let Some(lifecycle) = profile_lifecycle_seam() {
            lifecycle.mark_planned_stop(pid);
        }
        #[cfg(unix)]
        {
            // SAFETY: signal send only.
            let sent = unsafe { libc::kill(pid, libc::SIGTERM) };
            if sent != 0 {
                match std::io::Error::last_os_error().raw_os_error() {
                    Some(libc::ESRCH) => {} // Already gone
                    Some(libc::EPERM) => {
                        println!("⚠ Permission denied to kill PID {pid}");
                        return false;
                    }
                    _ => {}
                }
            }
        }
    }

    for _ in 0..20 {
        if !pid_exists(pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    if status.get_running_pid(None).is_none() {
        status.remove_pid_file();
    }

    // Reap orphans from prior restarts whose pidfile entry was overwritten;
    // skip the PID just killed so the sweep doesn't double-kill a process
    // that's still tearing down (#75936).
    let mut extra = std::collections::HashSet::new();
    if pid > 0 {
        extra.insert(pid);
    }
    let _ = _reap_unsupervised_gateway_orphans(Some(extra), 0.0);
    true
}

// =============================================================================
// Platform and service-manager detection
// =============================================================================

/// PARITY: `_wsl_systemd_operational`.
fn _wsl_systemd_operational() -> bool {
    _systemd_operational(true)
}

/// PARITY: `_systemd_operational` — True when the requested systemd scope is
/// usable. "running", "degraded", "starting" all mean systemd is PID 1.
fn _systemd_operational(system: bool) -> bool {
    match run_systemctl(&["is-system-running"], system, false, 5.0) {
        Ok(result) => ["running", "degraded", "starting", "initializing"]
            .contains(&result.stdout.trim().to_lowercase().as_str()),
        Err(_) => false,
    }
}

/// PARITY: `supports_systemd_services`.
pub fn supports_systemd_services() -> bool {
    if !is_linux() || is_termux() || which("systemctl").is_none() {
        return false;
    }
    if is_wsl() {
        return _wsl_systemd_operational();
    }
    if is_container() {
        // A container whose init is systemd (nspawn, some k8s pods) behaves
        // like a host.
        return _systemd_operational(false) || _systemd_operational(true);
    }
    true
}

/// PARITY: `_gw_windows` — lazily resolve the Windows service backend seam.
fn _gw_windows() -> Option<Arc<dyn WindowsService>> {
    windows_service()
}

/// PARITY: `_WINDOWS_TASK_SUPERVISOR_STATES` — Task Scheduler states meaning
/// "still supervised" (Ready = steady state after the launcher exits;
/// Disabled/MISSING are not supervisors; see #87001).
const _WINDOWS_TASK_SUPERVISOR_STATES: [&str; 3] = ["Running", "Ready", "Queued"];

/// PARITY: `_windows_scheduled_task_state` — locale-independent Task
/// Scheduler state, or None on failure. Queried through the COM API via
/// PowerShell (Get-ScheduledTask auto-loads the CIM module, which can stall
/// desktop backend startup for the entire ten-second timeout).
pub fn _windows_scheduled_task_state(task_name: &str) -> Option<String> {
    if !is_windows() {
        return None;
    }
    let quoted_name = task_name.replace('\'', "''");
    // TASK_STATE values are stable, unlike localized schtasks.exe output.
    // DIVERGENCE: upstream passes `_subprocess_compat.windows_hide_flags()`
    // as creationflags so the console-subsystem powershell.exe never flashes
    // a window (#117781); std has no creationflags hook here, so that
    // cosmetic suppression rides with the `_subprocess_compat` port.
    let ps_cmd = "$ErrorActionPreference = 'Stop'; \
        $s = [Activator]::CreateInstance([type]::GetTypeFromProgID('Schedule.Service')); \
        $s.Connect(); \
        try { $t = $s.GetFolder('\\').GetTask('{NAME}'); \
        @('Unknown', 'Disabled', 'Queued', 'Ready', 'Running')[[int]$t.State] } catch { \
        $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }; \
        if ($e.HResult -in @(-2147024894, -2147024893)) { 'MISSING' } else { throw } }"
        .replace("{NAME}", &quoted_name);
    let powershell = which("powershell").or_else(|| which("pwsh"))?;
    let argv = vec![
        powershell.to_string_lossy().into_owned(),
        "-NoProfile".to_string(),
        "-NonInteractive".to_string(),
        "-Command".to_string(),
        ps_cmd,
    ];
    let Some(result) = bounded_capture(&argv, Duration::from_secs(10)) else {
        return None;
    };
    if !result.is_success() {
        return None;
    }
    let trimmed = result.stdout.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// PARITY: `_windows_scheduled_task_supervises` — True when Task Scheduler
/// still owns this profile's gateway (Ready counts). Any failure returns
/// False so callers fall back to pidfile / parent-chain (#86098, #87001).
pub fn _windows_scheduled_task_supervises(task_name: &str) -> bool {
    _windows_scheduled_task_state(task_name)
        .map(|state| _WINDOWS_TASK_SUPERVISOR_STATES.contains(&state.as_str()))
        .unwrap_or(false)
}

/// PARITY: `_gateway_detached_env`.
fn _gateway_detached_env() -> bool {
    _truthy_env(std::env::var("HERMES_GATEWAY_DETACHED").ok().as_deref())
}

/// PARITY: `_truthy_env` — `str(value or "").strip().lower() in
/// {"1","true","yes","on"}`.
pub fn _truthy_env(value: Option<&str>) -> bool {
    matches!(
        value.unwrap_or("").trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// PARITY: `_stdin_is_tty` — `sys.stdin.isatty()`; None when stdin is
/// closed/invalid.
pub fn _stdin_is_tty() -> Option<bool> {
    #[cfg(unix)]
    {
        Some(unsafe { libc::isatty(libc::STDIN_FILENO) != 0 })
    }
    #[cfg(not(unix))]
    {
        Some(false)
    }
}

/// PARITY: `_windows_gateway_should_absorb_console_controls` — True for
/// detached Windows gateway runs that should ignore Ctrl+C
/// (`HERMES_GATEWAY_DETACHED=1` or no interactive stdin); foreground runs
/// stay interruptible.
pub fn _windows_gateway_should_absorb_console_controls() -> bool {
    if !is_windows() {
        return false;
    }
    if _gateway_detached_env() {
        return true;
    }
    _stdin_is_tty().map(|tty| !tty).unwrap_or(true)
}

/// PARITY: `_windows_console_window_attached` — whether Windows assigned this
/// process a console window; None off Windows.
pub fn _windows_console_window_attached() -> Option<bool> {
    if !is_windows() {
        return None;
    }
    #[cfg(windows)]
    {
        extern "system" {
            fn GetConsoleWindow() -> isize;
        }
        Some(unsafe { GetConsoleWindow() != 0 })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// PARITY: `_windows_gateway_breakaway_state` — consume private spawn
/// metadata without guessing for older launchers; `None` when unset. The env
/// var name comes from `_subprocess_compat` (seam).
pub fn _windows_gateway_breakaway_state() -> Option<bool> {
    if !is_windows() {
        return None;
    }
    let name = restart_support()?.windows_gateway_breakaway_env();
    let value = std::env::var(name).ok()?;
    match value.as_str() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

// =============================================================================
// Service Configuration
// =============================================================================

/// PARITY: `_SERVICE_BASE`.
pub const _SERVICE_BASE: &str = "hermes-gateway";

/// PARITY: `SERVICE_DESCRIPTION`.
pub const SERVICE_DESCRIPTION: &str = "Hermes Agent Gateway - Messaging Platform Integration";

/// PARITY: `_SYSTEM_UNIT_DIR`.
pub fn _system_unit_dir() -> PathBuf {
    PathBuf::from("/etc/systemd/system")
}

/// PARITY: `_profile_name_from_home` — profile name when `home` is
/// `<default>/profiles/<name>` with a service-safe name, else None.
pub fn _profile_name_from_home(home: &Path, default: &Path) -> Option<String> {
    let profiles_root = hermes_constants::resolve_tolerant(&default.join("profiles"));
    let Ok(rel) = home.strip_prefix(&profiles_root) else {
        return None;
    };
    let parts: Vec<std::ffi::OsString> = rel.components().map(|c| c.as_os_str().to_os_string()).collect();
    if parts.len() == 1 {
        let name = parts[0].to_string_lossy().into_owned();
        if profile_id_matches(&name) {
            return Some(name);
        }
    }
    None
}

/// PARITY: `hermes_constants.account_default_hermes_home` (minimal local
/// re-declaration: the account's real home, never a profile process HOME).
fn account_default_hermes_home() -> PathBuf {
    PathBuf::from(hermes_constants::get_real_home(None)).join(".hermes")
}

/// PARITY: `hermes_constants.sudo_invoker_default_home` — the invoking
/// user's native `~/.hermes` when this process is root under `sudo`, else
/// None. sudo strips HERMES_HOME and sets HOME=/root, so the profile store
/// and the system service being operated on belong to SUDO_USER.
fn sudo_invoker_default_home() -> Option<PathBuf> {
    #[cfg(unix)]
    {
        if unsafe { libc::geteuid() } != 0 {
            return None;
        }
        let sudo_user = std::env::var("SUDO_USER").unwrap_or_default().trim().to_string();
        if sudo_user.is_empty() || sudo_user == "root" {
            return None;
        }
        passwd_for_name(&sudo_user).map(|(_, _, dir, _)| dir.join(".hermes"))
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// PARITY: `_native_service_homes` — the account's native default home plus,
/// when root under sudo, the invoking user's (the ACCOUNT home, not the
/// process HOME: the unit dir follows the account).
fn _native_service_homes() -> std::collections::HashSet<PathBuf> {
    let mut homes = std::collections::HashSet::new();
    homes.insert(hermes_constants::resolve_tolerant(&account_default_hermes_home()));
    if let Some(sudo_home) = sudo_invoker_default_home() {
        homes.insert(hermes_constants::resolve_tolerant(&sudo_home));
    }
    homes
}

/// PARITY: `_bare_unit_pinned_home` — resolved `HERMES_HOME` pinned by an
/// installed `hermes-gateway.service`, or None. Linux-gated: a systemd unit
/// is not an identity authority for launchd labels, Windows scheduled tasks,
/// or s6 slots.
pub fn _bare_unit_pinned_home() -> Option<PathBuf> {
    if !is_linux() {
        return None;
    }
    #[cfg(unix)]
    let is_root = unsafe { libc::geteuid() } == 0;
    #[cfg(not(unix))]
    let is_root = false;
    let unit_dir = if is_root { _system_unit_dir() } else { user_systemd_unit_dir() };
    let pinned = _hermes_home_pinned_by_unit(&unit_dir.join(format!("{_SERVICE_BASE}.service")))?;
    // `~nouser` (unresolvable user) or an embedded NUL: hand-edited unit,
    // treated as unpinned.
    let expanded = shelx_expanduser(&pinned)?;
    Some(hermes_constants::resolve_tolerant(&expanded))
}

/// `Path.expanduser` — leading `~` / `~user` (only `~` is resolved; a named
/// user whose passwd entry is missing leaves the path, matching upstream's
/// failure to expand).
fn shelx_expanduser(path: &str) -> Option<PathBuf> {
    if path == "~" {
        #[cfg(unix)]
        {
            return passwd_for_uid(unsafe { libc::getuid() }).map(|(_, _, dir, _)| dir);
        }
        #[cfg(not(unix))]
        {
            return std::env::var_os("HOME").map(PathBuf::from);
        }
    }
    if let Some(rest) = path.strip_prefix("~/") {
        let home = shelx_expanduser("~")?;
        return Some(home.join(rest));
    }
    if path.starts_with('~') {
        // `~user` — upstream's expanduser raises/keeps as-is when the user is
        // unknown; callers treat an unexpanded path as unpinned.
        return None;
    }
    Some(PathBuf::from(path))
}

/// PARITY: `_home_owns_bare_service_name`.
pub fn _home_owns_bare_service_name(home: &Path) -> bool {
    let resolved = hermes_constants::resolve_tolerant(home);
    _native_service_homes().contains(&resolved) || Some(resolved) == _bare_unit_pinned_home()
}

/// PARITY: `_profile_suffix` — service-name suffix for HERMES_HOME: "" for a
/// home that owns the bare name, the profile name for
/// `<root>/profiles/<name>`, else a short hash of the path.
pub fn _profile_suffix() -> String {
    use sha2::{Digest, Sha256};
    let home = hermes_constants::resolve_tolerant(&hermes_constants::get_hermes_home());
    if _home_owns_bare_service_name(&home) {
        return String::new();
    }
    let default_root = hermes_constants::resolve_tolerant(&hermes_constants::get_default_hermes_root());
    let name = _profile_name_from_home(&home, &default_root);
    name.unwrap_or_else(|| {
        let digest = Sha256::digest(home.to_string_lossy().as_bytes());
        format!("{:x}", digest)[..8].to_string()
    })
}

/// PARITY: `_current_profile_name` — profile id relative to the profile
/// ROOT: `default` for the root itself (Docker's /opt/data included),
/// `<name>` for `<root>/profiles/<name>`, else the service hash.
pub fn _current_profile_name() -> String {
    profile_name_for_home(&hermes_constants::get_hermes_home()).unwrap_or_else(_profile_suffix)
}

/// PARITY: `hermes_constants.profile_name_for_home` (minimal local
/// re-declaration of the profile-home → id resolution: default root, named
/// `<root>/profiles/<name>` homes, else None).
pub fn profile_name_for_home(path: &Path) -> Option<String> {
    if path.to_string_lossy().trim().is_empty() {
        return None;
    }
    let current = shelx_expanduser(&path.to_string_lossy())?;
    let default_root = hermes_constants::get_default_hermes_root();
    for candidate in [current.clone(), hermes_constants::resolve_tolerant(&current)] {
        if candidate == default_root || hermes_constants::resolve_tolerant(&candidate) == hermes_constants::resolve_tolerant(&default_root) {
            return Some("default".to_string());
        }
        if let Some(name) = named_profile_home(&candidate) {
            return Some(name.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        }
        // A stored profile home is authoritative: its owner already resolved
        // it, so the <root>/profiles/<name> shape names the profile even
        // when <root> carries no markers.
        if candidate.parent().map(|p| p.file_name().map(|n| n == "profiles").unwrap_or(false)).unwrap_or(false)
            && !candidate.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(true)
        {
            return candidate.file_name().map(|n| n.to_string_lossy().into_owned());
        }
    }
    None
}

/// PARITY: `hermes_constants.named_profile_home` (minimal local
/// re-declaration) — `<root>/profiles/<name>` when the path is that home or
/// under it, the id matches the grammar, the profiles parent is a real
/// Hermes home (carries an identity marker), and the profile is not
/// tombstoned under `profiles/.deleted/`.
pub fn named_profile_home(path: &Path) -> Option<PathBuf> {
    const _PROFILE_IDENTITY_MARKERS: [&str; 6] =
        ["config.yaml", ".env", "SOUL.md", "profile.yaml", "auth.json", "state.db"];
    let mut candidate = Some(path.to_path_buf());
    while let Some(current) = candidate {
        let parent = current.parent()?.to_path_buf();
        if parent.file_name().map(|n| n == "profiles").unwrap_or(false)
            && !current.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(true)
            && _is_hermes_profiles_root(&parent)
        {
            let name = current.file_name()?.to_string_lossy().into_owned();
            if profile_id_matches(&name)
                && _PROFILE_IDENTITY_MARKERS.iter().any(|marker| current.join(marker).exists())
                && !current
                    .parent()
                    .map(|profiles| profiles.join(".deleted").join(&name).exists())
                    .unwrap_or(false)
            {
                return Some(current);
            }
            return None;
        }
        if current.file_name().map(|n| n == ".hermes").unwrap_or(false) {
            // default home: a coincidental profiles/ ancestor is not a root
            return None;
        }
        candidate = current.parent().map(|p| p.to_path_buf());
    }
    None
}

/// `_is_hermes_profiles_root` — the profiles parent is a real Hermes home.
fn _is_hermes_profiles_root(profiles_dir: &Path) -> bool {
    const _PROFILE_IDENTITY_MARKERS: [&str; 6] =
        ["config.yaml", ".env", "SOUL.md", "profile.yaml", "auth.json", "state.db"];
    let root = profiles_dir.parent()?;
    root.file_name().map(|n| n == ".hermes").unwrap_or(false)
        || _PROFILE_IDENTITY_MARKERS.iter().any(|marker| root.join(marker).exists())
}

/// PARITY: `_profile_arg` — `--profile <name>` for `<root>/profiles/<name>`,
/// else "". `hermes_home`/`default_root` let a sudo/root process generate a
/// unit for another user (the defaults would refer to root).
pub fn _profile_arg(hermes_home: Option<&Path>, default_root: Option<&Path>) -> String {
    let home = match hermes_home {
        Some(home) => hermes_constants::resolve_tolerant(&shelx_expanduser(&home.to_string_lossy()).unwrap_or_else(|| home.to_path_buf())),
        None => hermes_constants::resolve_tolerant(&hermes_constants::get_hermes_home()),
    };
    let default = match default_root {
        Some(root) => hermes_constants::resolve_tolerant(root),
        None => hermes_constants::resolve_tolerant(&hermes_constants::get_default_hermes_root()),
    };
    if home == default {
        return String::new();
    }
    match _profile_name_from_home(&home, &default) {
        Some(name) => format!("--profile {name}"),
        None => String::new(),
    }
}

/// PARITY: `get_service_name` — systemd service name: `hermes-gateway` for
/// default HERMES_HOME, `hermes-gateway-<profile>` or `-<hash>` otherwise.
pub fn get_service_name() -> String {
    let suffix = _profile_suffix();
    if suffix.is_empty() {
        _SERVICE_BASE.to_string()
    } else {
        format!("{_SERVICE_BASE}-{suffix}")
    }
}

/// PARITY: `user_systemd_unit_dir` — `$XDG_CONFIG_HOME/systemd/user`
/// (`~/.config` only as the spec's default), `~` being the ACCOUNT home, not
/// the process HOME.
pub fn user_systemd_unit_dir() -> PathBuf {
    let config_home = std::env::var("XDG_CONFIG_HOME").unwrap_or_default().trim().to_string();
    let base = if config_home.is_empty() {
        PathBuf::from(hermes_constants::get_real_home(None)).join(".config")
    } else {
        PathBuf::from(config_home)
    };
    base.join("systemd").join("user")
}

/// PARITY: `get_systemd_unit_path`.
pub fn get_systemd_unit_path(system: bool) -> PathBuf {
    let name = get_service_name();
    if system {
        _system_unit_dir().join(format!("{name}.service"))
    } else {
        user_systemd_unit_dir().join(format!("{name}.service"))
    }
}

/// PARITY: `UserSystemdUnavailableError` — `systemctl --user` cannot reach
/// the user D-Bus session (fresh SSH sessions with linger off, so
/// `/run/user/$UID/bus` never exists).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSystemdUnavailableError {
    pub message: String,
}

impl std::fmt::Display for UserSystemdUnavailableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// PARITY: `SystemScopeRequiresRootError` — system-scope gateway operation
/// attempted as non-root. Typed (not `sys.exit(1)`) so the setup wizard can
/// print remediation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemScopeRequiresRootError {
    pub message: String,
    pub action: String,
}

impl std::fmt::Display for SystemScopeRequiresRootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// PARITY: `_user_runtime_dir` — `$XDG_RUNTIME_DIR` or `/run/user/<uid>`
/// (regardless of existence).
fn _user_runtime_dir() -> PathBuf {
    let xdg = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    if !xdg.is_empty() {
        return PathBuf::from(xdg);
    }
    #[cfg(unix)]
    {
        PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from("/run/user/0")
    }
}

/// PARITY: `_user_dbus_socket_path`.
fn _user_dbus_socket_path() -> PathBuf {
    _user_runtime_dir().join("bus")
}

/// PARITY: `_user_systemd_private_socket_path`.
fn _user_systemd_private_socket_path() -> PathBuf {
    _user_runtime_dir().join("systemd").join("private")
}

/// PARITY: `_path_exists_safe` — `Path.exists()` treating an inaccessible
/// path as absent: a leaked `XDG_RUNTIME_DIR` from another user would
/// otherwise crash the preflight with EACCES (#86558).
fn _path_exists_safe(path: &Path) -> bool {
    // std's `exists` already swallows EACCES (it reports false for any
    // metadata error), which is the behavior upstream asks for here.
    path.exists()
}

/// PARITY: `_runtime_dir_is_ours` — True when `runtime_dir` exists and is
/// owned by our uid (a leaked foreign XDG_RUNTIME_DIR must not be trusted).
#[cfg(unix)]
fn _runtime_dir_is_ours(runtime_dir: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(runtime_dir)
        .map(|m| m.uid() == unsafe { libc::getuid() })
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn _runtime_dir_is_ours(_runtime_dir: &str) -> bool {
    false
}

/// PARITY: `_user_systemd_socket_ready` — True when the user D-Bus socket OR
/// the per-user systemd private socket exists. Inaccessible counts as
/// not-ready.
fn _user_systemd_socket_ready() -> bool {
    _path_exists_safe(&_user_dbus_socket_path()) || _path_exists_safe(&_user_systemd_private_socket_path())
}

/// PARITY: `_ensure_user_systemd_env` — set XDG_RUNTIME_DIR /
/// DBUS_SESSION_BUS_ADDRESS so `systemctl --user` works on headless (SSH)
/// hosts; an XDG_RUNTIME_DIR leaked from another user is replaced with our
/// own `/run/user/{uid}` (#86558).
fn _ensure_user_systemd_env() {
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0u32;
    let xdg = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    if (xdg.is_empty() || !_runtime_dir_is_ours(&xdg))
        && _runtime_dir_is_ours(&format!("/run/user/{uid}"))
    {
        std::env::set_var("XDG_RUNTIME_DIR", format!("/run/user/{uid}"));
    }
    if std::env::var("DBUS_SESSION_BUS_ADDRESS").is_err() {
        let xdg = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
        let bus_path = PathBuf::from(xdg).join("bus");
        if _path_exists_safe(&bus_path) {
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", bus_path.to_string_lossy()));
        }
    }
}

/// PARITY: `_wait_for_user_dbus_socket` — poll up to `timeout`s for a user
/// systemd control socket (user@.service takes a moment after
/// enable-linger).
fn _wait_for_user_dbus_socket(timeout: f64) -> bool {
    if !poll_until(_user_systemd_socket_ready, timeout, 0.2) {
        return false;
    }
    _ensure_user_systemd_env();
    true
}

/// PARITY: `_wait_for_target_user_bus` — poll for `/run/user/<uid>/bus` of
/// ANOTHER account (the system unit's `User=` while root installs). Only the
/// D-Bus socket counts. Never adopts anything into our env.
fn _wait_for_target_user_bus(uid: u32, timeout: f64) -> bool {
    let bus = PathBuf::from(format!("/run/user/{uid}/bus"));
    poll_until(|| _path_exists_safe(&bus), timeout, 0.2)
}

/// PARITY: `_loginctl_enable_linger` — `loginctl enable-linger <username>`
/// (check=False, 30s); errors propagate to the caller as `Err`.
fn _loginctl_enable_linger(username: &str) -> Result<Capture, SystemctlError> {
    let argv = vec![
        "loginctl".to_string(),
        "enable-linger".to_string(),
        username.to_string(),
    ];
    bounded_capture(&argv, Duration::from_secs(30)).ok_or(SystemctlError::Unavailable)
}

/// PARITY: `_completed_process_detail` — stderr, else stdout, else
/// `exit <rc>` — stripped.
pub fn _completed_process_detail(result: &Capture) -> String {
    let detail = if !result.stderr.is_empty() {
        result.stderr.clone()
    } else if !result.stdout.is_empty() {
        result.stdout.clone()
    } else {
        format!("exit {}", result.returncode)
    };
    detail.trim().to_string()
}

/// PARITY: `_preflight_user_systemd` — ensure `systemctl --user` can reach
/// user-scope systemd; raise `UserSystemdUnavailableError` otherwise. No-op
/// when a control socket exists; else wait briefly if linger is on, or
/// (`auto_enable_linger`) try `loginctl enable-linger` (non-root works when
/// polkit permits).
fn _preflight_user_systemd(auto_enable_linger: bool) -> Result<(), GatewayError> {
    _ensure_user_systemd_env();
    if _user_systemd_socket_ready() {
        return Ok(());
    }

    let username = getpass_user().unwrap_or_default();
    let (linger_enabled, linger_detail) = get_systemd_linger_status(None);
    let sudo_hint = format!("  sudo loginctl enable-linger {username}");

    if linger_enabled == Some(true) {
        if _wait_for_user_dbus_socket(3.0) {
            return Ok(());
        }
        // Linger is on but socket still missing — unusual; fall through to
        // error.
        #[cfg(unix)]
        let user_service_hint = format!(
            "  systemctl start user@{}.service\n  (may require sudo; try again after the command succeeds)",
            unsafe { libc::getuid() }
        );
        #[cfg(not(unix))]
        let user_service_hint = String::from("  systemctl start user@0.service");
        return Err(_raise_user_systemd_unavailable(
            &username,
            "User systemd control sockets are missing even though linger is enabled.",
            &user_service_hint,
        ));
    }

    if auto_enable_linger && which("loginctl").is_some() {
        let result = match _loginctl_enable_linger(&username) {
            Ok(result) => result,
            Err(error) => {
                return Err(_raise_user_systemd_unavailable(
                    &username,
                    &format!("loginctl enable-linger failed ({error})."),
                    &sudo_hint,
                ));
            }
        };
        if result.is_success() {
            if _wait_for_user_dbus_socket(5.0) {
                println!("✓ Enabled linger for {username} — user D-Bus now available");
                return Ok(());
            }
            // enable-linger succeeded but the socket never appeared.
            return Err(_raise_user_systemd_unavailable(
                &username,
                "Linger was enabled, but the user D-Bus socket did not appear.",
                "  Log out and log back in, then re-run the command.\n  Or reboot and run: systemctl --user start hermes-gateway",
            ));
        }
        return Err(_raise_user_systemd_unavailable(
            &username,
            &format!(
                "loginctl enable-linger was denied: {}",
                _completed_process_detail(&result)
            ),
            &sudo_hint,
        ));
    }

    Err(_raise_user_systemd_unavailable(
        &username,
        &format!(
            "User D-Bus session is not available ({}).",
            if linger_detail.is_empty() { "linger disabled" } else { &linger_detail }
        ),
        &sudo_hint,
    ))
}

/// PARITY: `_raise_user_systemd_unavailable` — build the user-facing error
/// message (upstream raises; here it returns the error to raise).
fn _raise_user_systemd_unavailable(_username: &str, reason: &str, fix_hint: &str) -> GatewayError {
    GatewayError::UserSystemdUnavailable(format!(
        "{reason}\n  systemctl --user cannot reach the user D-Bus session in this shell.\n\n  To fix:\n{fix_hint}\n\n  Alternative: run the gateway in the foreground (stays up until\n  you exit / close the terminal):\n    hermes gateway run"
    ))
}

/// PARITY: `_require_root_for_system_service`.
fn _require_root_for_system_service(action: &str) -> Result<(), GatewayError> {
    #[cfg(unix)]
    let is_root = unsafe { libc::geteuid() } == 0;
    #[cfg(not(unix))]
    let is_root = false;
    if !is_root {
        return Err(GatewayError::SystemScopeRequiresRoot(format!(
            "System gateway {action} requires root. Re-run with sudo."
        )));
    }
    Ok(())
}

/// PARITY: `_system_service_identity` — `(username, group, home, uid)` for
/// the system service. Root without `--run-as-user` is refused; an explicit
/// `--run-as-user root` prints the LXC guidance.
fn _system_service_identity(run_as_user: Option<&str>) -> Result<(String, String, PathBuf, u32), GatewayError> {
    let username = run_as_user
        .map(|s| s.to_string())
        .or_else(|| std::env::var("SUDO_USER").ok())
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("LOGNAME").ok())
        .or_else(|| getpass_user())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if username.is_empty() {
        return Err(GatewayError::Runtime(
            "Could not determine which user the gateway service should run as".to_string(),
        ));
    }
    if username == "root" && run_as_user.is_none() {
        return Err(GatewayError::Runtime(
            "Refusing to install the gateway system service as root; pass --run-as-user root to override (e.g. in LXC containers)"
                .to_string(),
        ));
    }
    if username == "root" {
        crate::cli_output::print_warning("Installing gateway service to run as root.");
        crate::cli_output::print_info(
            "This is fine for LXC/container environments but not recommended on bare-metal hosts.",
        );
    }
    #[cfg(unix)]
    {
        match passwd_for_name(&username) {
            Some((name, group, dir, uid)) => Ok((name, group, dir, uid)),
            None => Err(GatewayError::Runtime(format!("Unknown user: {username}"))),
        }
    }
    #[cfg(not(unix))]
    {
        Err(GatewayError::Runtime(format!("Unknown user: {username}")))
    }
}

/// PARITY: `_read_systemd_user_from_unit`.
fn _read_systemd_user_from_unit(unit_path: &Path) -> Option<String> {
    if !unit_path.exists() {
        return None;
    }
    let text = std::fs::read_to_string(unit_path).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("User=") {
            let value = rest.trim();
            return if value.is_empty() { None } else { Some(value.to_string()) };
        }
    }
    None
}

/// PARITY: `_default_system_service_user`.
fn _default_system_service_user() -> Option<String> {
    for candidate in [
        std::env::var("SUDO_USER").ok(),
        std::env::var("USER").ok(),
        std::env::var("LOGNAME").ok(),
    ] {
        let candidate = candidate.unwrap_or_default().trim().to_string();
        if !candidate.is_empty() && candidate != "root" {
            return Some(candidate);
        }
    }
    None
}

/// PARITY: `prompt_linux_gateway_install_scope` — only root can create a
/// boot-time system service; never hand a non-root user a "re-run under
/// sudo" recipe. Returns `"user"` / `"system"` / `None` (skip).
pub fn prompt_linux_gateway_install_scope() -> Option<String> {
    #[cfg(unix)]
    let is_root = unsafe { libc::geteuid() } == 0;
    #[cfg(not(unix))]
    let is_root = false;
    let mut options = vec![
        "User service (no sudo; best for laptops/dev boxes; may need linger after logout)".to_string(),
    ];
    let mut values: Vec<Option<String>> = vec![Some("user".to_string())];
    if is_root {
        options.push("System service (starts on boot; runs as your chosen user)".to_string());
        values.push(Some("system".to_string()));
    }
    options.push("Skip service install for now".to_string());
    values.push(None);
    let choice = setup_ui().map(|ui| ui.prompt_choice(
        "  Choose how the gateway should run in the background:",
        &options,
        0,
    ))?;
    if !is_root && choice == 0 {
        crate::cli_output::print_info(
            "Tip: for a boot-time system service, re-run setup as root (e.g. from a root shell or `sudo -i`).",
        );
    }
    values.get(choice).cloned().flatten()
}

/// PARITY: `install_linux_gateway_from_setup`.
pub fn install_linux_gateway_from_setup(force: bool, enable_on_startup: bool) -> Result<(Option<String>, bool), GatewayError> {
    let scope = prompt_linux_gateway_install_scope();
    let Some(scope) = scope else {
        return Ok((None, false));
    };

    if scope == "system" {
        let mut run_as_user = _default_system_service_user();
        #[cfg(unix)]
        let is_root = unsafe { libc::geteuid() } == 0;
        #[cfg(not(unix))]
        let is_root = false;
        if !is_root {
            // Unreachable from the wizard (system scope only offered to
            // root); defensive guard for direct callers.
            crate::cli_output::print_warning(
                "System service install requires root. Re-run setup from a root shell, or install a user service instead: hermes gateway install",
            );
            return Ok((Some(scope), false));
        }
        while run_as_user.is_none() || run_as_user.as_deref() == Some("") {
            let answer = setup_ui()
                .map(|ui| ui.prompt("  Run the system gateway service as which user?", ""))
                .unwrap_or_default();
            let answer = answer.trim().to_string();
            run_as_user = if answer.is_empty() {
                crate::cli_output::print_error("Enter a username.");
                None
            } else {
                Some(answer)
            };
        }
        systemd_install(
            force,
            true,
            run_as_user.as_deref(),
            enable_on_startup,
            false,
            false,
        )?;
        return Ok((Some(scope), true));
    }

    if refuses_container_user_scope_install(false) {
        return Ok((Some(scope), false));
    }
    systemd_install(force, false, None, enable_on_startup, false, false)?;
    Ok((Some(scope), true))
}

/// PARITY: `get_systemd_linger_status` — linger status for `username` or the
/// current user when omitted. `(Some(enabled), "")` / `(None, detail)`.
pub fn get_systemd_linger_status(username: Option<&str>) -> (Option<bool>, String) {
    if is_termux() {
        return (None, "not supported in Termux".to_string());
    }
    if !is_linux() {
        return (None, "not supported on this platform".to_string());
    }
    if which("loginctl").is_none() {
        return (None, "loginctl not found".to_string());
    }

    let mut username = username
        .map(|s| s.to_string())
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("LOGNAME").ok())
        .unwrap_or_default();
    if username.trim().is_empty() {
        #[cfg(unix)]
        {
            username = getpass_user().unwrap_or_default();
        }
        if username.trim().is_empty() {
            return (None, "could not determine current user".to_string());
        }
    }

    let argv = vec![
        "loginctl".to_string(),
        "show-user".to_string(),
        username,
        "--property=Linger".to_string(),
        "--value".to_string(),
    ];
    let Some(result) = bounded_capture(&argv, Duration::from_secs(10)) else {
        return (None, "loginctl query failed".to_string());
    };
    if !result.is_success() {
        let detail = _completed_process_detail(&result);
        return (None, if detail.is_empty() { "loginctl query failed".to_string() } else { detail });
    }

    let value = result.stdout.trim().to_lowercase();
    if ["yes", "true", "1"].contains(&value.as_str()) {
        return (Some(true), String::new());
    }
    if ["no", "false", "0"].contains(&value.as_str()) {
        return (Some(false), String::new());
    }
    let shown = if value.is_empty() { "<empty>".to_string() } else { value };
    (None, format!("unexpected loginctl output: {shown}"))
}

/// PARITY: `get_launchd_plist_path` —
/// `~/Library/LaunchAgents/ai.hermes.gateway[-<profile>].plist` under the
/// real account home.
pub fn get_launchd_plist_path() -> PathBuf {
    let suffix = _profile_suffix();
    let name = if suffix.is_empty() {
        "ai.hermes.gateway".to_string()
    } else {
        format!("ai.hermes.gateway-{suffix}")
    };
    // Real account home: profile mode may point HOME at a profile dir.
    // Sandboxed/app-hosted shells can expose a UID that pwd cannot resolve
    // (#57292); fall back to the shared real-home resolver (HERMES_REAL_HOME
    // → HOME → pwd → ~, profile home skipped) instead of crashing launchd
    // commands.
    #[cfg(unix)]
    let home = passwd_for_uid(unsafe { libc::getuid() })
        .map(|(_, _, dir, _)| dir)
        .unwrap_or_else(|| PathBuf::from(hermes_constants::get_real_home(None)));
    #[cfg(not(unix))]
    let home = PathBuf::from(hermes_constants::get_real_home(None));
    home.join("Library").join("LaunchAgents").join(format!("{name}.plist"))
}

/// PARITY: `launchd_gateway_labels_for_install` — launchd labels for every
/// profile of THIS install (root first, then profiles by name). Derived from
/// the profile layout, NOT by globbing `~/Library/LaunchAgents`, so a
/// sandboxed HERMES_HOME never restarts another install's fleet. Names that
/// can't map to a suffix are skipped.
pub fn launchd_gateway_labels_for_install() -> Vec<String> {
    let Some(profiles_seam) = profiles() else {
        return Vec::new();
    };
    let mut root_label: Vec<String> = Vec::new();
    let mut profile_labels: Vec<String> = Vec::new();
    for profile in profiles_seam.list_profiles() {
        if profile.is_default {
            root_label.push("ai.hermes.gateway".to_string());
        } else if profile_id_matches(&profile.name) {
            profile_labels.push(format!("ai.hermes.gateway-{}", profile.name));
        }
    }
    profile_labels.sort();
    let mut labels = root_label;
    labels.extend(profile_labels);
    labels
}

/// PARITY: `legacy_launchd_labels_for_install` — launchd labels of THIS
/// install that the profile-layout derivation can't map (#115254). Credits a
/// plist only when its pinned `HERMES_HOME` is this install's root or one of
/// its `profiles/<name>` homes — ownership judged from the plist's content.
/// DIVERGENCE: upstream reads the plist with `plistlib` (XML and binary);
/// this port parses the XML plists this module's own generator writes (the
/// binary form is not produced by Hermes installs).
pub fn legacy_launchd_labels_for_install(exclude: &[String]) -> Vec<String> {
    use sha2::{Digest, Sha256};
    let _ = Sha256::digest(b""); // keep the hashing dep declared only where used
    #[cfg(unix)]
    let home = passwd_for_uid(unsafe { libc::getuid() }).map(|(_, _, dir, _)| dir);
    #[cfg(not(unix))]
    let home: Option<PathBuf> = None;
    let Some(home) = home else {
        return Vec::new();
    };
    let root = hermes_constants::resolve_tolerant(&hermes_constants::get_default_hermes_root());
    let agents_dir = home.join("Library").join("LaunchAgents");
    if !agents_dir.is_dir() {
        return Vec::new();
    }
    let excluded: std::collections::HashSet<&String> = exclude.iter().collect();
    let mut labels: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut plists: Vec<PathBuf> = std::fs::read_dir(&agents_dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .map(|n| {
                            let n = n.to_string_lossy();
                            n.starts_with("ai.hermes.gateway") && n.ends_with(".plist")
                        })
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    plists.sort();
    for plist_path in plists {
        let Ok(text) = std::fs::read_to_string(&plist_path) else {
            continue; // unreadable plist: not ours — fail closed
        };
        let Some((label, pinned)) = parse_plist_label_and_home(&text) else {
            continue;
        };
        let pinned = match shelx_expanduser(&pinned) {
            Some(path) => hermes_constants::resolve_tolerant(&path),
            None => continue,
        };
        let rel_ok = pinned == root
            || pinned
                .strip_prefix(&root)
                .ok()
                .and_then(|rel| {
                    let parts: Vec<_> = rel.components().collect();
                    match parts.len() {
                        1 => Some(true),                                     // the root itself
                        2 if parts[0].as_os_str() == "profiles" => Some(true), // a profile home
                        _ => None,
                    }
                })
                .unwrap_or(false);
        if !rel_ok {
            continue;
        }
        if excluded.contains(&label) || !label.starts_with("ai.hermes.gateway") {
            continue;
        }
        labels.insert(label);
    }
    labels.into_iter().collect()
}

/// Minimal XML-plist reader for the two keys `legacy_launchd_labels_for_install`
/// needs (`Label`, `EnvironmentVariables.HERMES_HOME`); documented local
/// re-declaration standing in for `plistlib` on the XML plists Hermes writes.
fn parse_plist_label_and_home(text: &str) -> Option<(String, String)> {
    let label = xml_plist_string(text, "Label")?;
    let hermes_home = xml_plist_dict_string(text, "EnvironmentVariables", "HERMES_HOME")?;
    Some((label, hermes_home))
}

fn xml_plist_string(text: &str, key: &str) -> Option<String> {
    let marker = format!("<key>{key}</key>");
    let idx = text.find(&marker)?;
    let rest = &text[idx + marker.len()..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")? + start;
    Some(rest[start..end].to_string())
}

fn xml_plist_dict_string(text: &str, dict_key: &str, inner_key: &str) -> Option<String> {
    let marker = format!("<key>{dict_key}</key>");
    let idx = text.find(&marker)?;
    let rest = &text[idx + marker.len()..];
    let start = rest.find("<dict>")? + "<dict>".len();
    let end = rest[start..].find("</dict>")? + start;
    xml_plist_string(&rest[start..end], inner_key)
}

/// PARITY: `get_python_path` — the interpreter the service units exec. The
/// store-resolved python comes from `_launchers.resolve_store_python`
/// (seam); the fallback is this process's own executable (upstream:
/// `sys.executable`).
pub fn get_python_path() -> String {
    let root = launcher().map(|l| l.project_root()).unwrap_or_default();
    launcher()
        .and_then(|l| l.resolve_store_python(&root))
        .or_else(|| std::env::current_exe().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}
