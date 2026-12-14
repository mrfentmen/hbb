//! Private embedded cua-driver daemon for non-standard permission modes.
//! PARITY: tools/computer_use/cua_backend_daemon.py @ a6d60ed (220 LOC, ported 1:1).
//!
//! A cua-driver permission mode is immutable after daemon startup, so reusing
//! the machine-wide daemon would let one session's YOLO choice affect another.
//! A private daemon gives the session its own socket, runtime and launch-time
//! authorization; on macOS it is launched through CuaDriver.app so TCC stays
//! attached to `com.trycua.driver`. `unrestricted` = explicit Hermes YOLO
//! (`--dangerously-bypass-approvals`); `bounded` = a user-reviewed capability
//! manifest approved at launch is the authorization boundary, not a runtime
//! prompt. The manifest is a ceiling, not a mode: it can narrow a profile but
//! never widen it, so a configured v3 manifest is forwarded even for
//! `unrestricted`. Mandatory for `bounded`, optional everywhere else.
//!
//! DOCUMENTED SEAMS (same names as upstream; behavior identical, owner differs):
//! - Driver selection (`resolve_cua_driver_cmd`), the MCP invocation
//!   (`_resolve_mcp_invocation`), the overlay flag
//!   (`_mcp_args_with_overlay_flag`), the child-env base
//!   (`cua_driver_child_env`), probes (`_run_quiet`, `_run_driver`), config
//!   (`_computer_use_cfg`) and manifest policy (`_manifest_is_mode_independent`)
//!   are separate helpers upstream. Here the pure decision logic takes those
//!   values as parameters; `start` takes the resolved command, MCP args,
//!   sanitized base env and overlay decision as arguments.
//! - Env sanitizing (`terminal_backends.local._sanitize_subprocess_env`) and
//!   process-group ownership (`spawn_owned` /
//!   `release_process_group_once_empty`) live outside this crate: the caller
//!   passes an already-sanitized base env. `Command` spawns with stdin/stdout
//!   null and stderr piped, argv directly, never a shell string.
//! - The private-socket token uses pid + clock + an atomic counter formatted
//!   as 12 lowercase hex chars (no `rand` dependency) instead of
//!   `uuid.uuid4().hex[:12]`; uniqueness scope is one host, which is all the
//!   socket path needs.
//! - The stop-probe output is captured and dropped instead of redirected to
//!   DEVNULL; observably identical (no output either way).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The only bundle identity the private daemon may launch through (TCC rows
/// and the private daemon are keyed to it).
pub const CUA_DRIVER_BUNDLE_ID: &str = "com.trycua.driver";

/// Teams that sign official releases. Exact matches only: a suffixed
/// identifier or other team is an impostor.
pub const CUA_DRIVER_TEAM_IDS: &[&str] = &["4YEC26S9KF", "YCK386LBJ7"];

/// `TeamIdentifier` values meaning "no real team" (ad-hoc dev builds).
pub const UNSIGNED_TEAM_IDS: &[&str] = &["", "not set"];

/// Marker splitting a resolved driver binary path from its bundle path.
pub const APP_BUNDLE_MARKER: &str = ".app/Contents/MacOS/";

/// Env key carrying the permission mode to every cua-driver child.
pub const PERMISSION_MODE_ENV: &str = "CUA_DRIVER_PERMISSION_MODE";

/// Env key arming approval bypass inside an `unrestricted` daemon only.
pub const BYPASS_APPROVALS_ENV: &str = "CUA_DRIVER_DANGEROUSLY_BYPASS_APPROVALS";

/// Fallback stdio MCP args when the driver has no `manifest` verb.
pub const FALLBACK_MCP_ARGS: &[&str] = &["mcp"];

/// How long `start` waits for the private socket to answer.
pub const START_TIMEOUT: Duration = Duration::from_secs(15);

/// `status --socket` probe budget inside `start`.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(2);

/// `stop --socket` probe budget inside `stop`.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// `codesign -dv` budget inside `validate_cua_driver_app_signature`.
pub const CODESIGN_TIMEOUT: Duration = Duration::from_secs(15);

/// Graceful-exit wait before terminate, then kill (`_wait_or_kill`).
pub const STOP_GRACE: Duration = Duration::from_secs(5);
/// Settle wait after terminate before kill (`_wait_or_kill`).
pub const TERMINATE_GRACE: Duration = Duration::from_secs(2);
/// Settle wait after kill (`_wait_or_kill`).
pub const KILL_GRACE: Duration = Duration::from_secs(2);

/// Readiness poll interval inside `start`.
pub const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Bounded stderr tail kept for startup-failure diagnostics.
pub const STDERR_TAIL_MAX: usize = 20;

/// Hint reported when no driver command is available at `start`.
pub const CUA_DRIVER_INSTALL_HINT: &str = "cua-driver is not installed. Install the pinned driver with:\n  hermes computer-use install\nOr run `hermes tools` and enable the Computer Use toolset to install it automatically.";

/// Non-standard permission mode the private daemon is launched for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    /// Explicit Hermes YOLO (`--dangerously-bypass-approvals`).
    Unrestricted,
    /// A user-reviewed capability manifest is the authorization boundary.
    Bounded,
}

impl PermissionMode {
    /// Parse a mode name; anything else is a constructor error upstream too.
    pub fn parse(value: &str) -> Result<Self, DaemonError> {
        match value {
            "unrestricted" => Ok(Self::Unrestricted),
            "bounded" => Ok(Self::Bounded),
            _ => Err(DaemonError::Invalid(
                "embedded permission override supports unrestricted or bounded only".to_string(),
            )),
        }
    }

    /// Wire name used in argv and the child env.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unrestricted => "unrestricted",
            Self::Bounded => "bounded",
        }
    }
}

/// Failure of daemon construction, validation or startup.
#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    /// Bad mode, manifest, bundle identity, or missing launcher (upstream
    /// `ValueError` / fail-closed `RuntimeError` before the daemon runs).
    #[error("{0}")]
    Invalid(String),
    /// The daemon exited during startup or never became ready (upstream
    /// `RuntimeError` from `_startup_failure`).
    #[error("{0}")]
    Startup(String),
    /// `proxy_invocation` while the daemon is not running.
    #[error("embedded cua-driver daemon is not running")]
    NotRunning,
}

/// Output of a short probe verb (`subprocess.run` equivalent).
#[derive(Debug, Clone)]
pub struct QuietResult {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Run a short probe verb: stdin null, output captured, `None` on spawn
/// failure or timeout (upstream `_run_quiet` with a swallow set).
pub fn run_quiet(
    argv: &[String],
    env: Option<&HashMap<String, String>>,
    timeout: Duration,
) -> Option<QuietResult> {
    if argv.is_empty() {
        return None;
    }
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]);
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    if let Some(vars) = env {
        command.envs(vars);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Err(_) => return None,
            Ok(Some(status)) => {
                let output = child.wait_with_output().ok()?;
                return Some(QuietResult {
                    returncode: status.code().unwrap_or(-1),
                    stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
                });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Wait 5s for a graceful exit, then terminate (2s), then kill (upstream
/// `_wait_or_kill`).
pub fn wait_or_kill(child: &mut Child) {
    if wait_for_exit(child, STOP_GRACE) {
        return;
    }
    terminate_child(child);
    if wait_for_exit(child, TERMINATE_GRACE) {
        return;
    }
    let _ = child.kill();
    wait_for_exit(child, KILL_GRACE);
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return true,
        }
    }
}

#[cfg(unix)]
fn terminate_child(child: &mut Child) {
    // SIGTERM first so a supervisor can reap its own tree; `Child::kill`
    // below is the SIGKILL fallback.
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
}

#[cfg(not(unix))]
fn terminate_child(child: &mut Child) {
    let _ = child.kill();
}

/// Bundle path for an already-resolved driver binary path, if the path runs
/// inside a `.app/Contents/MacOS/` bundle. Pure string split: no
/// `/Applications` fallback, which could be a different install than the one
/// the manifest resolved.
pub fn app_path_for_realpath(realpath: &str) -> Option<String> {
    realpath
        .split_once(APP_BUNDLE_MARKER)
        .map(|(head, _)| format!("{head}.app"))
}

/// Return the CuaDriver.app bundle carrying `driver_cmd`, if any. The path is
/// canonicalized first (follows symlinks like `os.path.realpath`), then the
/// bundle executable must exist and be executable.
pub fn resolve_cua_driver_app_path(driver_cmd: &str) -> Option<String> {
    let real = std::fs::canonicalize(driver_cmd).ok()?;
    let real = real.to_string_lossy();
    let app = app_path_for_realpath(&real)?;
    let executable = Path::new(&app).join("Contents").join("MacOS").join("cua-driver");
    if is_executable_file(&executable) {
        Some(app)
    } else {
        None
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Parse `codesign -dv` stderr into `key -> value` fields. `codesign`
/// reports on stderr as `Key=Value` lines; the first occurrence of a key
/// wins (upstream iterates the reversed pairs and keeps the existing entry).
pub fn parse_codesign_fields(stderr: &str) -> HashMap<String, String> {
    let mut pairs = Vec::new();
    for line in stderr.lines() {
        if let Some((key, value)) = line.split_once('=') {
            pairs.push((key.trim().to_string(), value.trim().to_string()));
        }
    }
    let mut fields = HashMap::new();
    for (key, value) in pairs.into_iter().rev() {
        fields.entry(key).or_insert(value);
    }
    fields
}

/// Fail closed unless a codesign report proves `app_path` is the genuinely
/// signed CuaDriver.app: exact `Identifier=com.trycua.driver` and an
/// official team. `TeamIdentifier=not set` (ad-hoc dev builds) is allowed
/// only with `allow_unsigned_driver`.
pub fn check_cua_driver_signature_output(
    app_path: &str,
    returncode: i32,
    stderr: &str,
    allow_unsigned: bool,
) -> Result<(), DaemonError> {
    if returncode != 0 {
        return Err(DaemonError::Invalid(format!(
            "CuaDriver.app at {app_path} is not code-signed; refusing to launch it ({})",
            stderr.trim()
        )));
    }
    let fields = parse_codesign_fields(stderr);
    let identifier = fields.get("Identifier").map(String::as_str).unwrap_or("");
    let team = fields.get("TeamIdentifier").map(String::as_str).unwrap_or("");
    if identifier != CUA_DRIVER_BUNDLE_ID {
        return Err(DaemonError::Invalid(format!(
            "CuaDriver.app at {app_path} has identifier '{identifier}', expected '{CUA_DRIVER_BUNDLE_ID}'; refusing to launch it."
        )));
    }
    if CUA_DRIVER_TEAM_IDS.contains(&team)
        || (UNSIGNED_TEAM_IDS.contains(&team) && allow_unsigned)
    {
        return Ok(());
    }
    Err(DaemonError::Invalid(format!(
        "CuaDriver.app at {app_path} is signed by team '{team}', expected one of ('4YEC26S9KF', 'YCK386LBJ7'); refusing to launch it. \
         (Set computer_use.allow_unsigned_driver: true in config.yaml for local unsigned driver builds.)"
    )))
}

/// Locate `codesign` on `path_var` (a `PATH`-shaped list).
pub fn find_codesign_on_path(path_var: &str) -> Option<PathBuf> {
    for dir in std::env::split_paths(path_var) {
        let candidate = dir.join("codesign");
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join("codesign.exe");
            if is_executable_file(&exe) {
                return Some(exe);
            }
        }
    }
    None
}

/// Fail closed unless `app_path` is the genuinely-signed CuaDriver.app.
/// Runs `codesign -dv` for real; use `check_cua_driver_signature_output` for
/// the pure contract.
pub fn validate_cua_driver_app_signature(
    app_path: &str,
    allow_unsigned: bool,
) -> Result<(), DaemonError> {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let Some(codesign) = find_codesign_on_path(&path_var.to_string_lossy()) else {
        return Err(DaemonError::Invalid(
            "codesign is required to verify CuaDriver.app before launching it.".to_string(),
        ));
    };
    let argv = vec![
        codesign.to_string_lossy().into_owned(),
        "-dv".to_string(),
        app_path.to_string(),
    ];
    match run_quiet(&argv, None, CODESIGN_TIMEOUT) {
        None => Err(DaemonError::Invalid(format!(
            "could not verify CuaDriver.app signature: probe failed"
        ))),
        Some(report) => {
            check_cua_driver_signature_output(app_path, report.returncode, &report.stderr, allow_unsigned)
        }
    }
}

/// `/usr/bin/open` launcher keeping the macOS TCC identity: `open` hands the
/// bundle to LaunchServices, so the daemon runs as `com.trycua.driver`.
pub fn open_launcher_command(app_path: &str, serve_args: &[String]) -> Vec<String> {
    let mut command = vec![
        "/usr/bin/open".to_string(),
        "-n".to_string(),
        "-g".to_string(),
        "-a".to_string(),
        app_path.to_string(),
        "--args".to_string(),
    ];
    command.extend(serve_args.iter().cloned());
    command
}

/// Build the private-daemon launch while preserving macOS TCC identity.
/// Non-Darwin launches the driver directly; Darwin requires the resolved
/// bundle path (already signature-verified by the caller, mirroring the
/// upstream resolve-then-verify order).
pub fn embedded_daemon_spawn_command(
    driver_cmd: &str,
    serve_args: &[String],
    platform: &str,
    resolved_app: Option<&str>,
) -> Result<Vec<String>, DaemonError> {
    if platform != "darwin" {
        let mut command = vec![driver_cmd.to_string()];
        command.extend(serve_args.iter().cloned());
        return Ok(command);
    }
    match resolved_app {
        Some(app) => Ok(open_launcher_command(app, serve_args)),
        None => Err(DaemonError::Invalid(
            "CuaDriver.app is required for private computer-use sessions on macOS. Run `hermes computer-use install` to restore it.".to_string(),
        )),
    }
}

/// Read the top-level `version` of a capability manifest. Only a bare
/// integer counts (upstream `yaml.safe_load` yields an int; quoted strings,
/// bools and floats fail the `isinstance(version, int)` check). Indented
/// (nested) keys are ignored, matching the top-level `parsed.get("version")`.
pub fn parse_manifest_version(contents: &str) -> Option<i64> {
    for line in contents.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, raw_value)) = trimmed.split_once(':') else {
            continue;
        };
        if key.trim() != "version" {
            continue;
        }
        let mut value = raw_value.trim();
        if let Some((before, _)) = value.split_once(" #") {
            value = before.trim();
        }
        if value.is_empty() {
            return None;
        }
        let digits = value.strip_prefix('+').unwrap_or(value);
        let digits = digits.strip_prefix('-').unwrap_or(digits);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        return value.parse::<i64>().ok();
    }
    None
}

/// True when a manifest may accompany any permission mode: v3 has no mode
/// and is the ceiling the driver accepts alongside any mode; v1/v2 declare
/// `mode: bounded` and abort startup under an unrestricted runtime.
pub fn manifest_is_mode_independent_contents(contents: &str) -> bool {
    matches!(parse_manifest_version(contents), Some(v) if v >= 3)
}

/// File form of the mode-independence check. Unreadable / unparseable reads
/// `false`: forwarding one would turn a working session into a hard startup
/// failure (bounded forwards unconditionally anyway).
pub fn manifest_is_mode_independent_file(path: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    manifest_is_mode_independent_contents(text.trim_start_matches('\u{FEFF}'))
}

/// Full `serve` argv for the private daemon. The overlay flag travels inside
/// the serve args (before any macOS `open --args` wrapping) so the policy
/// applies to this long-lived serve process, not only its MCP proxy.
pub fn embedded_serve_args(
    socket_path: &str,
    mode: PermissionMode,
    capability_manifest: Option<&str>,
    no_overlay: bool,
) -> Vec<String> {
    let mut args = vec![
        "serve".to_string(),
        "--embedded".to_string(),
        "--socket".to_string(),
        socket_path.to_string(),
        "--no-permissions-gate".to_string(),
        "--permission-mode".to_string(),
        mode.as_str().to_string(),
    ];
    if mode == PermissionMode::Unrestricted {
        args.push("--dangerously-bypass-approvals".to_string());
    }
    if let Some(manifest) = capability_manifest {
        args.push("--capability-manifest".to_string());
        args.push(manifest.to_string());
        args.push("--approve-capability-manifest".to_string());
    }
    if no_overlay {
        args.push("--no-overlay".to_string());
    }
    args
}

/// MCP proxy argv speaking to the private socket.
pub fn proxy_args(mcp_base_args: &[String], socket_path: &str) -> Vec<String> {
    let mut args = mcp_base_args.to_vec();
    args.push("--embedded".to_string());
    args.push("--socket".to_string());
    args.push(socket_path.to_string());
    args
}

/// Child env for the private daemon: the base plus the permission mode, and
/// the bypass flag for `unrestricted` only.
pub fn embedded_child_env(
    base_env: &HashMap<String, String>,
    mode: PermissionMode,
) -> HashMap<String, String> {
    let mut env = base_env.clone();
    env.insert(
        PERMISSION_MODE_ENV.to_string(),
        mode.as_str().to_string(),
    );
    if mode == PermissionMode::Unrestricted {
        env.insert(BYPASS_APPROVALS_ENV.to_string(), "1".to_string());
    }
    env
}

/// `cua-driver status --socket` argv: exits 0 once the daemon accepts
/// connections.
pub fn status_probe_argv(command: &str, socket_path: &str) -> Vec<String> {
    vec![
        command.to_string(),
        "status".to_string(),
        "--socket".to_string(),
        socket_path.to_string(),
    ]
}

/// `cua-driver stop --socket` argv for tearing the private daemon down.
pub fn stop_argv(command: &str, socket_path: &str) -> Vec<String> {
    vec![
        command.to_string(),
        "stop".to_string(),
        "--socket".to_string(),
        socket_path.to_string(),
    ]
}

/// `{what}: {tail or fallback}` startup-failure message.
pub fn startup_failure_message(
    what: &str,
    stderr_tail: &VecDeque<String>,
    fallback: &str,
) -> String {
    let detail = if stderr_tail.is_empty() {
        fallback.to_string()
    } else {
        stderr_tail.iter().cloned().collect::<Vec<_>>().join("; ")
    };
    format!("{what}: {detail}")
}

static SOCKET_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 12 lowercase hex chars of process-unique entropy for the socket name.
fn private_socket_token() -> String {
    let count = SOCKET_COUNTER.fetch_add(1, Ordering::Relaxed) as u128;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mut x = nanos ^ (pid << 64) ^ (count << 96);
    x = x.wrapping_add(0x9E3779B97F4A7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D049BB133111EB);
    x ^= x >> 31;
    format!("{:012x}", x & 0xFFFF_FFFF_FFFF)
}

/// Private socket path: a named pipe on Windows, a temp-dir socket
/// elsewhere.
fn private_socket_path(token: &str) -> String {
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\hermes-cua-{token}")
    }
    #[cfg(not(windows))]
    {
        std::env::temp_dir()
            .join(format!("hc-{token}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Private daemon for a non-standard permission mode. Owns its socket,
/// runtime and launch-time authorization; `stop` tears all three down.
pub struct EmbeddedCuaDaemon {
    /// `unrestricted` or `bounded`.
    pub permission_mode: PermissionMode,
    /// Absolute manifest path, if configured.
    pub capability_manifest: Option<String>,
    /// Whether the manifest is forwarded on the serve command line (always
    /// for `bounded`; only v3 for other modes).
    pub manifest_applies: bool,
    /// Private socket the daemon serves and the proxy dials.
    pub socket_path: String,
    command: String,
    mcp_args: Vec<String>,
    spawn_env: HashMap<String, String>,
    child: Option<Child>,
    owns_runtime: bool,
    running: bool,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl EmbeddedCuaDaemon {
    /// Build the daemon config. `bounded` requires a manifest; a configured
    /// manifest must exist. A legacy (v1/v2) manifest with a non-`bounded`
    /// mode warns and is not forwarded.
    pub fn new(
        driver_cmd: &str,
        permission_mode: &str,
        capability_manifest: Option<&str>,
    ) -> Result<Self, DaemonError> {
        let mode = PermissionMode::parse(permission_mode)?;
        let raw = capability_manifest.unwrap_or("").trim().to_string();
        if raw.is_empty() && mode == PermissionMode::Bounded {
            return Err(DaemonError::Invalid(
                "bounded permission mode requires computer_use.capability_manifest".to_string(),
            ));
        }
        let absolute: Option<String> = if raw.is_empty() {
            None
        } else {
            let expanded = shellexpand::tilde(&raw).into_owned();
            let path = Path::new(&expanded);
            let absolute = if path.is_absolute() {
                path.to_path_buf()
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(path))
                    .unwrap_or_else(|_| path.to_path_buf())
            };
            if !absolute.is_file() {
                return Err(DaemonError::Invalid(format!(
                    "capability manifest not found: {}",
                    absolute.to_string_lossy()
                )));
            }
            Some(absolute.to_string_lossy().into_owned())
        };
        let manifest_applies = match (&mode, &absolute) {
            (_, None) => false,
            (PermissionMode::Bounded, Some(_)) => true,
            (PermissionMode::Unrestricted, Some(path)) => manifest_is_mode_independent_file(path),
        };
        if absolute.is_some() && !manifest_applies {
            log::warn!(
                "computer_use.capability_manifest is a legacy (v1/v2) manifest, which cua-driver only accepts in bounded mode \u{2014} it will NOT bound this {permission_mode} session. Migrate the manifest to version 3 to keep a ceiling on approval-bypassed runs."
            );
        }
        let token = private_socket_token();
        Ok(Self {
            permission_mode: mode,
            capability_manifest: absolute,
            manifest_applies,
            socket_path: private_socket_path(&token),
            command: driver_cmd.to_string(),
            mcp_args: FALLBACK_MCP_ARGS.iter().map(|s| s.to_string()).collect(),
            spawn_env: HashMap::new(),
            child: None,
            owns_runtime: false,
            running: false,
            stderr_tail: Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_MAX))),
        })
    }

    /// Whether the private daemon answered its readiness probe.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Full `serve` argv for this daemon's socket and manifest state.
    pub fn serve_argv(&self, no_overlay: bool) -> Vec<String> {
        embedded_serve_args(
            &self.socket_path,
            self.permission_mode,
            if self.manifest_applies {
                self.capability_manifest.as_deref()
            } else {
                None
            },
            no_overlay,
        )
    }

    /// Child env for this daemon's permission mode.
    pub fn child_env(&self, base_env: &HashMap<String, String>) -> HashMap<String, String> {
        embedded_child_env(base_env, self.permission_mode)
    }

    /// `(command, args)` spawning the MCP proxy against the private socket.
    pub fn proxy_invocation(&self) -> Result<(String, Vec<String>), DaemonError> {
        if !self.running {
            return Err(DaemonError::NotRunning);
        }
        Ok((self.command.clone(), proxy_args(&self.mcp_args, &self.socket_path)))
    }

    /// Start the private daemon and wait (up to 15s) for its socket.
    /// `resolved_command` is the managed driver binary (empty when none is
    /// installed); `mcp_base_args` the resolved MCP invocation args;
    /// `base_env` the already-sanitized child env; `no_overlay` the overlay
    /// policy; `resolved_app` the verified bundle on macOS.
    pub fn start(
        &mut self,
        resolved_command: &str,
        mcp_base_args: &[String],
        base_env: &HashMap<String, String>,
        no_overlay: bool,
        platform: &str,
        resolved_app: Option<&str>,
    ) -> Result<(), DaemonError> {
        if self.running {
            return Ok(());
        }
        if resolved_command.trim().is_empty() {
            return Err(DaemonError::Invalid(CUA_DRIVER_INSTALL_HINT.to_string()));
        }
        self.command = resolved_command.to_string();
        self.mcp_args = mcp_base_args.to_vec();
        let serve = self.serve_argv(no_overlay);
        let argv = embedded_daemon_spawn_command(&self.command, &serve, platform, resolved_app)?;
        let env = self.child_env(base_env);
        let mut spawn = Command::new(&argv[0]);
        spawn.args(&argv[1..]);
        spawn.stdin(Stdio::null());
        spawn.stdout(Stdio::null());
        spawn.stderr(Stdio::piped());
        spawn.envs(&env);
        let mut child = spawn.spawn().map_err(|e| {
            DaemonError::Startup(format!("could not spawn embedded cua-driver: {e}"))
        })?;
        let tail = Arc::clone(&self.stderr_tail);
        if let Some(stderr) = child.stderr.take() {
            thread::Builder::new()
                .name("hermes-cua-daemon-stderr".to_string())
                .spawn(move || drain_stderr(stderr, &tail))
                .ok();
        }
        // `open` hands the daemon to LaunchServices: it is launchd's child,
        // never in our tree, so the daemon's own `--embedded` lifetime is
        // the only bound there.
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            if Instant::now() >= deadline {
                break;
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    let code = status.code().unwrap_or(-1);
                    // `open` exits 0 once LaunchServices took the request: on
                    // macOS only a non-zero exit means the daemon died.
                    if platform != "darwin" || code != 0 {
                        return self.fail_start(
                            child,
                            "embedded cua-driver exited during startup",
                            "no diagnostic output",
                        );
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    return self.fail_start(
                        child,
                        "embedded cua-driver exited during startup",
                        "no diagnostic output",
                    );
                }
            }
            if self.socket_ready(&env) {
                self.child = Some(child);
                self.spawn_env = env;
                self.owns_runtime = true;
                self.running = true;
                return Ok(());
            }
            thread::sleep(POLL_INTERVAL);
        }
        self.fail_start(
            child,
            "embedded cua-driver startup timed out",
            "daemon did not become ready",
        )
    }

    /// `cua-driver status --socket` exits 0 once the daemon accepts
    /// connections.
    fn socket_ready(&self, env: &HashMap<String, String>) -> bool {
        run_quiet(&status_probe_argv(&self.command, &self.socket_path), Some(env), STATUS_TIMEOUT)
            .map(|report| report.returncode == 0)
            .unwrap_or(false)
    }

    fn fail_start(
        &mut self,
        mut child: Child,
        what: &str,
        fallback: &str,
    ) -> Result<(), DaemonError> {
        wait_or_kill(&mut child);
        remove_socket_file(&self.socket_path);
        let tail = self.stderr_tail.lock().map(|t| t.clone()).unwrap_or_default();
        Err(DaemonError::Startup(startup_failure_message(what, &tail, fallback)))
    }

    /// Stop the private daemon and remove its socket. Never raises: mirrors
    /// upstream `stop`, which swallows probe and removal errors.
    pub fn stop(&mut self) {
        let command = std::mem::take(&mut self.command);
        let owns_runtime = std::mem::replace(&mut self.owns_runtime, false);
        self.running = false;
        let mut child = self.child.take();
        if owns_runtime {
            let _ = run_quiet(
                &stop_argv(&command, &self.socket_path),
                Some(&self.spawn_env),
                STOP_TIMEOUT,
            );
        }
        if let Some(handle) = child.as_mut() {
            wait_or_kill(handle);
        }
        remove_socket_file(&self.socket_path);
    }
}

fn drain_stderr(stderr: std::process::ChildStderr, tail: &Arc<Mutex<VecDeque<String>>>) {
    use std::io::{BufRead, BufReader};
    let reader = BufReader::new(stderr);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let text = line.trim().to_string();
        if text.is_empty() {
            continue;
        }
        if let Ok(mut guard) = tail.lock() {
            if guard.len() >= STDERR_TAIL_MAX {
                guard.pop_front();
            }
            guard.push_back(text.clone());
        }
        log::debug!("embedded cua-driver: {text}");
    }
}

fn remove_socket_file(socket_path: &str) {
    #[cfg(not(windows))]
    {
        if std::path::Path::new(socket_path).exists() {
            let _ = std::fs::remove_file(socket_path);
        }
    }
    #[cfg(windows)]
    {
        let _ = socket_path;
    }
}
