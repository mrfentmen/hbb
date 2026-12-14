//! Child-process environment for execute_code: env scrubbing, interpreter and cwd resolution.
//!
//! PARITY: tools/code_execution_env.py @ a6d60ed (whole module, 316 LOC).
//!
//! Both the per-call remote path and the local session kernel build their child
//! env through the same scrub so the security rules (secret scrubbing,
//! PYTHONPATH hygiene, UTF-8 forcing, TZ) cannot drift between them.
//!
//! DEFERRED SEAMS (unported subsystems; callers supply them explicitly —
//! never faked inside this module):
//! - `terminal_backends.env_passthrough` (`is_env_passthrough`,
//!   `resolve_passthrough_value`, `scoped_passthrough_additions`) — caller
//!   supplies `is_passthrough` / `resolve_passthrough` / `scoped_additions`
//!   closures. The default (no passthrough, no additions) is the upstream
//!   `except Exception` fail-open path.
//! - `agent.session_client_env` (`toolchain_environ`, `tool_env`) — caller
//!   supplies the merged toolchain env map and the toolchain name set; this
//!   module never reads the process env for it.
//! - `agent.delegation_context` (`delegated_child_subprocess_env`,
//!   `DELEGATED_CHILD_ENV_MARKER`) — caller supplies `is_delegated_child`
//!   (the ContextVar) and `fenced_root` (the lineage board root, `"1"` when
//!   unresolvable, exactly like upstream `_fenced_kanban_root`). Env-marker
//!   checks run on the passed map, never on ambient `std::env`.
//! - `hermes_constants` (`apply_subprocess_home_env`,
//!   `get_hermes_home_override`, `apply_scratch_tmp_env`) and `hermes_time`
//!   (`get_timezone_name`) — `build_child_env` takes `timezone`,
//!   `hermes_home_override`, and `apply_home` / `apply_scratch` /
//!   `strip_hermes_owned` hooks. Production wires
//!   `hermes_constants::apply_subprocess_home_env` (via HashMap conversion)
//!   and `hermes_time::get_timezone_name()`; until then the hooks are explicit.
//! - `terminal_backends.local_pythonpath` (`_strip_hermes_owned_pythonpath`,
//!   `_validated_runtime_venv`, `_same_path`), `pm.environments`
//!   (`site_packages`), `hermes_cli._startup_fast` (`project_root_str`) —
//!   caller supplies `runtime_site` (already validated + same-path checked),
//!   `uses_hermes_env`, and `project_root`. No path is invented here.
//! - `agent.runtime_cwd` (`scope_terminal_cwd`), `tools.terminal_tool`
//!   (`get_session_cwd`), `terminal_backends.workspace_paths`
//!   (`_registered_task_cwd_override`) — `resolve_child_cwd` takes the
//!   resolved strings as inputs; it never reads ambient env.
//!
//! Logger name parity: upstream logs as `tools.code_execution_tool`; this
//! module logs through `log` with target `tools.code_execution_tool` at the
//! two upstream call sites (dropped-HERMES debug, external-interpreter info,
//! broken-interpreter info).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use indexmap::IndexMap;

/// Safe-name prefixes that pass the scrub (upstream `_SAFE_ENV_PREFIXES`).
pub const SAFE_ENV_PREFIXES: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_",
    "TERM",
    "TMPDIR",
    "TMP",
    "TEMP",
    "SHELL",
    "LOGNAME",
    "XDG_",
    "PYTHONPATH",
    "VIRTUAL_ENV",
    "CONDA",
];

/// Credential-name substrings (upper-folded). `"PASS"` is deliberately absent:
/// it false-positives on BYPASS_CACHE / COMPASS_DIR / PASSENGER_HOST while
/// PASSWORD/PASSWD already cover credentials (upstream `_SECRET_SUBSTRINGS`).
pub const SECRET_SUBSTRINGS: &[&str] = &[
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "CREDENTIAL",
    "PASSWD",
    "AUTH",
    "DSN",
    "WEBHOOK",
    "CREDS",
    "BEARER",
    "APIKEY",
    "COOKIE",
];

/// Non-secret runtime-location flags a sandbox script may read at import time
/// (upstream `_HERMES_CHILD_ALLOWED`).
pub const HERMES_CHILD_ALLOWED: &[&str] = &[
    "HERMES_HOME",
    "HERMES_PROFILE",
    "HERMES_CONFIG",
    "HERMES_ENV",
    "HERMES_DELEGATED_CHILD_CONTEXT",
];

/// Windows-only OS-essential names (upper-folded). Without these the CRT
/// itself fails (WinError 10106, cmd.exe resolution). The secret-substring
/// block still runs first (upstream `_WINDOWS_ESSENTIAL_ENV_VARS`).
pub const WINDOWS_ESSENTIAL_ENV_VARS: &[&str] = &[
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "PUBLIC",
    "ALLUSERSPROFILE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "USERDOMAIN",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "COMPUTERNAME",
];

/// Marker a delegated descendant carries (upstream `DELEGATED_CHILD_ENV_MARKER`).
pub const DELEGATED_CHILD_ENV_MARKER: &str = "HERMES_DELEGATED_CHILD_CONTEXT";

/// Worker identity keys stripped from descendants (upstream `KANBAN_ENV_KEYS`).
pub const KANBAN_ENV_KEYS: &[&str] = &[
    "HERMES_KANBAN_TASK",
    "HERMES_KANBAN_RUN_ID",
    "HERMES_KANBAN_CLAIM_LOCK",
    "HERMES_KANBAN_GOAL_MODE",
    "HERMES_KANBAN_GOAL_MAX_TURNS",
];

/// Keys preserved alongside the fence marker when a descendant fence is present
/// (upstream `_scrub_child_env` preservation list).
pub const DELEGATED_PRESERVED_KEYS: &[&str] = &[
    DELEGATED_CHILD_ENV_MARKER,
    "HERMES_KANBAN_DB",
    "HERMES_KANBAN_BOARD",
];

/// Interpreter-probe cache cap (upstream `_PROBE_CACHE_MAX`).
pub const PROBE_CACHE_MAX: usize = 32;

/// The credential-name policy, shared with a local session's client environment.
///
/// PARITY: `is_secret_env_name` — substring match on the upper-folded name.
pub fn is_secret_env_name(name: &str) -> bool {
    let upper = name.to_uppercase();
    SECRET_SUBSTRINGS.iter().any(|s| upper.contains(s))
}

/// Whether `name` is a Windows OS-essential allowlist entry (upper-folded).
pub fn is_windows_essential(name: &str) -> bool {
    let upper = name.to_uppercase();
    WINDOWS_ESSENTIAL_ENV_VARS.contains(&upper.as_str())
}

/// Remove worker identity, retaining board/location and an inherited write fence.
///
/// PARITY: `agent/delegation_context.py::scrub_kanban_env` @ a6d60ed, scoped to
/// what `code_execution_env` needs. `fenced_root` is upstream
/// `_fenced_kanban_root()` (`"1"` when the board root is unresolvable).
pub fn scrub_kanban_env(
    env: &BTreeMap<String, String>,
    fenced_root: &str,
) -> BTreeMap<String, String> {
    let mut cleaned = BTreeMap::new();
    for (k, v) in env {
        if KANBAN_ENV_KEYS.contains(&k.as_str()) {
            continue;
        }
        // Only the gateway mints `kanban` sessions.
        if k == "HERMES_SESSION_SOURCE" && v == "kanban" {
            continue;
        }
        cleaned.insert(k.clone(), v.clone());
    }
    let inherited = env
        .get(DELEGATED_CHILD_ENV_MARKER)
        .map(String::as_str)
        .unwrap_or("");
    if !inherited.is_empty() && inherited != "1" {
        cleaned.insert(
            DELEGATED_CHILD_ENV_MARKER.to_string(),
            inherited.to_string(),
        );
    } else {
        cleaned.insert(
            DELEGATED_CHILD_ENV_MARKER.to_string(),
            fenced_root.to_string(),
        );
    }
    cleaned
}

/// Carry worker/delegate descendant denial across a real process spawn.
///
/// PARITY: `delegated_child_subprocess_env` @ a6d60ed. `is_delegated` is the
/// in-process ContextVar (`is_delegated_child_process_context` minus the env
/// part, which is checked on `env` directly). Location and credentials are
/// untouched; callers retain their existing secret policy.
pub fn delegated_child_subprocess_env(
    env: &BTreeMap<String, String>,
    is_delegated: bool,
    fenced_root: &str,
) -> BTreeMap<String, String> {
    let has_task = env
        .get("HERMES_KANBAN_TASK")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let has_marker = env
        .get(DELEGATED_CHILD_ENV_MARKER)
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if !(is_delegated || has_task || has_marker) {
        return env.clone();
    }
    scrub_kanban_env(env, fenced_root)
}

/// Produce the scrubbed child-process env for execute_code.
///
/// Rules, in order (upstream `_scrub_child_env`):
/// 1. passthrough vars (skill/config-declared) resolve through the active
///    profile secret scope — an absent scoped value is omitted;
/// 2. secret-substring names are blocked;
/// 3. safe prefixes pass, as do a local session's client `toolchain` names;
/// 4. operational HERMES_* pass by exact name;
/// 5. on Windows the OS-essential allowlist passes by exact (upper-folded) name.
/// Non-allowlisted HERMES_* are dropped and debug-logged (target
/// `tools.code_execution_tool`, like upstream). Afterwards the delegated-child
/// fence runs: an explicit passthrough cannot re-grant a delegated child the
/// parent's board mutation capability.
#[allow(clippy::too_many_arguments)]
pub fn scrub_child_env(
    source: &BTreeMap<String, String>,
    is_passthrough: impl Fn(&str) -> bool,
    resolve_passthrough: impl Fn(&str, &str) -> Option<String>,
    scoped_additions: impl Fn(&BTreeMap<String, String>) -> BTreeMap<String, String>,
    is_windows: bool,
    toolchain: &BTreeSet<String>,
    is_delegated: bool,
    fenced_root: &str,
) -> BTreeMap<String, String> {
    let mut scrubbed = BTreeMap::new();
    let mut dropped_hermes: Vec<String> = Vec::new();
    for (k, v) in source {
        if is_passthrough(k) {
            if let Some(resolved) = resolve_passthrough(k, v) {
                scrubbed.insert(k.clone(), resolved);
            }
            continue;
        }
        if is_secret_env_name(k) {
            continue;
        }
        if SAFE_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
            || toolchain.contains(k)
            || HERMES_CHILD_ALLOWED.contains(&k.as_str())
            || (is_windows && is_windows_essential(k))
        {
            scrubbed.insert(k.clone(), v.clone());
        } else if k.starts_with("HERMES_") {
            dropped_hermes.push(k.clone());
        }
    }
    // Declared names only the bound profile scope holds (a routed profile's
    // own .env never enters the process env).
    let additions = scoped_additions(&scrubbed);
    for (k, v) in additions {
        if is_passthrough(&k) {
            scrubbed.insert(k, v);
        }
    }
    if !dropped_hermes.is_empty() {
        dropped_hermes.sort();
        log::debug!(
            target: "tools.code_execution_tool",
            "execute_code: dropped {} non-allowlisted HERMES_* var(s) from the sandbox child env ({}). This is intentional hardening (#27303); if a sandbox script legitimately needs one, declare it via env_passthrough in the skill/config so it passes by explicit opt-in.",
            dropped_hermes.len(),
            dropped_hermes.join(", ")
        );
    }
    // Strip dispatcher-owned Kanban vars AFTER the scrub so an explicit
    // passthrough cannot re-grant a delegated child the parent's board
    // mutation capability. Preserve location only when carrying the
    // descendant fence.
    let scoped = delegated_child_subprocess_env(source, is_delegated, fenced_root);
    let has_fence = scoped
        .get(DELEGATED_CHILD_ENV_MARKER)
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if has_fence {
        for key in DELEGATED_PRESERVED_KEYS {
            if let Some(val) = scoped.get(*key) {
                scrubbed.insert((*key).to_string(), val.clone());
            }
        }
    }
    delegated_child_subprocess_env(&scrubbed, is_delegated, fenced_root)
}

// ---------------------------------------------------------------------------
// Interpreter probes (success-only bounded caches, FIFO-evicted at the cap)
// ---------------------------------------------------------------------------

/// Captured probe result: exit code + decoded stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOutput {
    pub returncode: i32,
    pub stdout: String,
}

/// Upstream `_probe_python` seam: `python_path -c code` with a 5s timeout.
/// `None` when missing, unspawnable, or past the timeout.
pub type ProbeRunner = dyn Fn(&str, &str) -> Option<ProbeOutput> + Send + Sync;

static USABLE_CACHE: OnceLock<Mutex<IndexMap<String, bool>>> = OnceLock::new();
static PREFIX_CACHE: OnceLock<Mutex<IndexMap<String, String>>> = OnceLock::new();
static EXTERNAL_LOGGED: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
static PROBE_RUNNER_OVERRIDE: OnceLock<Mutex<Option<Arc<ProbeRunner>>>> = OnceLock::new();

fn usable_cache() -> &'static Mutex<IndexMap<String, bool>> {
    USABLE_CACHE.get_or_init(|| Mutex::new(IndexMap::new()))
}

fn prefix_cache() -> &'static Mutex<IndexMap<String, String>> {
    PREFIX_CACHE.get_or_init(|| Mutex::new(IndexMap::new()))
}

fn external_logged() -> &'static Mutex<BTreeSet<String>> {
    EXTERNAL_LOGGED.get_or_init(|| Mutex::new(BTreeSet::new()))
}

fn probe_override() -> &'static Mutex<Option<Arc<ProbeRunner>>> {
    PROBE_RUNNER_OVERRIDE.get_or_init(|| Mutex::new(None))
}

/// Test seam: force the probe runner (stands in for monkeypatching
/// `subprocess.run`). `None` restores the real subprocess probe.
pub fn set_probe_runner_for_test(hook: Option<Arc<ProbeRunner>>) {
    *probe_override().lock().expect("probe hook poisoned") = hook;
}

/// Test helper: clear the success-only probe caches and the once-per-
/// interpreter external-env log set (mirrors upstream cache `.clear()`).
pub fn clear_probe_caches_for_test() {
    usable_cache()
        .lock()
        .expect("usable cache poisoned")
        .clear();
    prefix_cache()
        .lock()
        .expect("prefix cache poisoned")
        .clear();
    external_logged()
        .lock()
        .expect("external log poisoned")
        .clear();
}

fn cache_bool(key: &str, value: bool) {
    let mut cache = usable_cache().lock().expect("usable cache poisoned");
    if cache.len() >= PROBE_CACHE_MAX {
        cache.shift_remove_index(0);
    }
    cache.insert(key.to_string(), value);
}

fn cache_prefix(key: &str, value: &str) {
    let mut cache = prefix_cache().lock().expect("prefix cache poisoned");
    if cache.len() >= PROBE_CACHE_MAX {
        cache.shift_remove_index(0);
    }
    cache.insert(key.to_string(), value.to_string());
}

/// Whether `python_path` was already reported as outside the Hermes
/// environment (upstream `_external_env_logged`; logged once per interpreter).
pub fn was_external_env_logged(python_path: &str) -> bool {
    external_logged()
        .lock()
        .expect("external log poisoned")
        .contains(python_path)
}

/// Mark `python_path` as reported (test seam for the once-per-interpreter log).
pub fn mark_external_env_logged_for_test(python_path: &str) {
    external_logged()
        .lock()
        .expect("external log poisoned")
        .insert(python_path.to_string());
}

fn wait_bounded(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Result<std::process::ExitStatus, ()> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(());
            }
        }
    }
}

fn real_probe_runner(python_path: &str, code: &str) -> Option<ProbeOutput> {
    let mut command = Command::new(python_path);
    command
        .args(["-c", code])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Upstream `creationflags=subprocess.CREATE_NO_WINDOW`.
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().ok()?;
    let status = wait_bounded(&mut child, Duration::from_secs(5)).ok()?;
    let output = child.wait_with_output().ok()?;
    Some(ProbeOutput {
        returncode: status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
    })
}

fn run_probe(python_path: &str, code: &str) -> Option<ProbeOutput> {
    if let Some(hook) = probe_override()
        .lock()
        .expect("probe hook poisoned")
        .clone()
    {
        return hook(python_path, code);
    }
    real_probe_runner(python_path, code)
}

/// Whether the interpreter is Python 3.8+ (what the RPC stubs need).
///
/// PARITY: `_is_usable_python` — success cached, failure retried (a transient
/// probe failure such as fork pressure must not stick for the process
/// lifetime).
pub fn is_usable_python(python_path: &str) -> bool {
    {
        let cache = usable_cache().lock().expect("usable cache poisoned");
        if let Some(cached) = cache.get(python_path) {
            return *cached;
        }
    }
    let result = run_probe(
        python_path,
        "import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)",
    );
    let Some(out) = result else {
        return false;
    };
    let usable = out.returncode == 0;
    cache_bool(python_path, usable);
    usable
}

/// Resolved `sys.prefix` reported by `python_path` (`""` on failure).
///
/// PARITY: `_python_environment_prefix` — failures are NOT cached, so a
/// transient failure is retried on the next call.
pub fn python_environment_prefix(python_path: &str) -> String {
    {
        let cache = prefix_cache().lock().expect("prefix cache poisoned");
        if let Some(cached) = cache.get(python_path) {
            return cached.clone();
        }
    }
    let result = run_probe(python_path, "import sys; print(sys.prefix)");
    let Some(out) = result else {
        return String::new();
    };
    if out.returncode != 0 || out.stdout.trim().is_empty() {
        return String::new();
    }
    let trimmed = out.stdout.trim().to_string();
    // Upstream `os.path.realpath`: resolve symlinks (covers `uv run` venvs).
    // Canonicalize requires existence; fall back to the trimmed value when
    // the path cannot be resolved (probe ran elsewhere).
    let prefix = std::fs::canonicalize(&trimmed)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(trimmed);
    cache_prefix(python_path, &prefix);
    prefix
}

/// Whether `python_path` belongs to Hermes's active Python environment.
///
/// PARITY: `_uses_hermes_python_environment`. Short-circuits when it IS the
/// running interpreter (by path or realpath) so no probe runs on the default
/// strict path and a flaky probe can never drop the hermes root. `current_exe`
/// / `current_exe_real` / `current_prefix_real` are the running interpreter's
/// `sys.executable`, `realpath(sys.executable)`, and `realpath(sys.prefix)`;
/// `prefix_of` is `python_environment_prefix` (injectable for tests).
pub fn uses_hermes_python_environment(
    python_path: &str,
    current_exe: &str,
    current_exe_real: &str,
    current_prefix_real: &str,
    prefix_of: impl Fn(&str) -> String,
) -> bool {
    if python_path == current_exe {
        return true;
    }
    if realpath_or_input(python_path) == current_exe_real {
        return true;
    }
    prefix_of(python_path) == current_prefix_real
}

fn realpath_or_input(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

// ---------------------------------------------------------------------------
// Child interpreter + cwd resolution
// ---------------------------------------------------------------------------

/// Child interpreter: `sys_executable` in strict mode; in project mode the
/// active VIRTUAL_ENV/CONDA_PREFIX python if it exists and passes the 3.8+
/// probe, else `sys_executable`.
///
/// PARITY: `_resolve_child_python`. `toolchain_env` is the local session's
/// client environ (a local session's venv/conda, not the daemon's);
/// `is_usable` is `is_usable_python` (injectable for tests).
pub fn resolve_child_python(
    mode: &str,
    sys_executable: &str,
    toolchain_env: &BTreeMap<String, String>,
    is_usable: impl Fn(&str) -> bool,
) -> String {
    if mode != "project" {
        return sys_executable.to_string();
    }
    let (subdir, exe_names): (&str, &[&str]) = if cfg!(windows) {
        ("Scripts", &["python.exe", "python3.exe"])
    } else {
        ("bin", &["python", "python3"])
    };
    for var in ["VIRTUAL_ENV", "CONDA_PREFIX"] {
        let root = toolchain_env
            .get(var)
            .map(|s| s.trim())
            .unwrap_or_default();
        if root.is_empty() {
            continue;
        }
        let mut broken: Option<(String, String)> = None;
        for exe in exe_names {
            let candidate = Path::new(root).join(subdir).join(exe);
            if !candidate.is_file() {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let exec = std::fs::metadata(&candidate)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false);
                if !exec {
                    continue;
                }
            }
            let cand_str = candidate.to_string_lossy().into_owned();
            if is_usable(&cand_str) {
                return cand_str;
            }
            broken = Some((var.to_string(), cand_str));
            break;
        }
        if let Some((var_name, cand)) = broken {
            log::info!(
                target: "tools.code_execution_tool",
                "execute_code: skipping {}={} (Python version < 3.8 or broken). Using sys.executable instead.",
                var_name,
                cand
            );
            return sys_executable.to_string();
        }
    }
    sys_executable.to_string()
}

fn expanduser(raw: &str, home: &str) -> String {
    if raw == "~" {
        return home.to_string();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        if home.is_empty() {
            return raw.to_string();
        }
        return format!("{home}/{rest}");
    }
    raw.to_string()
}

/// Child cwd. Strict: the staging dir. Project mirrors the terminal/file-tool
/// ladder: session cwd record (`cd` state) → registered `session.cwd.set`
/// override → TERMINAL_CWD → process cwd → staging dir (never Popen on a
/// missing cwd).
///
/// PARITY: `_resolve_child_cwd` (#56047). All ambient reads arrive as inputs:
/// `session_cwd_of` is `get_session_cwd(task_id)`, `task_override_of` is
/// `_registered_task_cwd_override(task_id)`, `terminal_cwd_raw` is
/// `scope_terminal_cwd()`, `home_dir` expands a leading `~`, `process_cwd` is
/// `os.getcwd()`, and `is_dir` is `os.path.isdir`.
#[allow(clippy::too_many_arguments)]
pub fn resolve_child_cwd(
    mode: &str,
    staging_dir: &str,
    task_id: &str,
    session_cwd_of: impl Fn(&str) -> Option<String>,
    task_override_of: impl Fn(&str) -> Option<String>,
    terminal_cwd_raw: &str,
    home_dir: &str,
    process_cwd: &str,
    is_dir: impl Fn(&str) -> bool,
) -> String {
    if mode != "project" {
        return staging_dir.to_string();
    }
    if !task_id.is_empty() {
        if let Some(recorded) = session_cwd_of(task_id) {
            if !recorded.is_empty() && is_dir(&recorded) {
                return recorded;
            }
        }
        if let Some(session_cwd) = task_override_of(task_id) {
            if !session_cwd.is_empty() && is_dir(&session_cwd) {
                return session_cwd;
            }
        }
    }
    let raw = terminal_cwd_raw.trim();
    let expanded = if raw.is_empty() {
        String::new()
    } else {
        expanduser(raw, home_dir)
    };
    for candidate in [expanded.as_str(), process_cwd] {
        if !candidate.is_empty() && is_dir(candidate) {
            return candidate.to_string();
        }
    }
    staging_dir.to_string()
}

// ---------------------------------------------------------------------------
// Shared child env assembly
// ---------------------------------------------------------------------------

/// Path-list separator for PYTHONPATH (`os.pathsep`): `;` on Windows, `:` else.
pub fn path_list_separator(is_windows: bool) -> &'static str {
    if is_windows {
        ";"
    } else {
        ":"
    }
}

/// Build the scrubbed child environment both execution paths share.
///
/// PARITY: `_build_child_env`. `base_env` is the already-scrubbed toolchain
/// merge (`_scrub_child_env(toolchain_environ(), toolchain=tool_env())`);
/// `timezone` is `hermes_time.get_timezone_name()` (None when unconfigured);
/// `hermes_home_override` is `hermes_constants.get_hermes_home_override()`;
/// `uses_hermes_env` is `_uses_hermes_python_environment(child_python)`;
/// `project_root` is `hermes_cli._startup_fast.project_root_str()`;
/// `runtime_site` is the validated runtime-venv `site_packages` entry, present
/// only when the launcher supplied it AND it already rides PYTHONPATH
/// (upstream `_validated_runtime_venv` + `_same_path` gate).
/// `strip_hermes_owned` is `_strip_hermes_owned_pythonpath`;
/// `apply_home` is `apply_subprocess_home_env`;
/// `apply_scratch` is `apply_scratch_tmp_env` (returns whether it rewrote).
#[allow(clippy::too_many_arguments)]
pub fn build_child_env(
    mut child_env: BTreeMap<String, String>,
    rpc_endpoint: &str,
    rpc_token: &str,
    tmpdir: &str,
    child_python: &str,
    timezone: Option<&str>,
    is_windows: bool,
    hermes_home_override: Option<&str>,
    uses_hermes_env: bool,
    project_root: &str,
    runtime_site: Option<&str>,
    mut strip_hermes_owned: impl FnMut(&mut BTreeMap<String, String>),
    mut apply_home: impl FnMut(&mut BTreeMap<String, String>),
    mut apply_scratch: impl FnMut(&mut BTreeMap<String, String>) -> bool,
) -> BTreeMap<String, String> {
    child_env.insert("HERMES_RPC_SOCKET".to_string(), rpc_endpoint.to_string());
    child_env.insert("HERMES_RPC_TOKEN".to_string(), rpc_token.to_string());
    child_env.insert("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string());
    // Force UTF-8 stdio and default file encoding: on Windows sys.stdout is
    // bound to the console code page (cp1252) and print("→") raises; harmless
    // under a C/POSIX locale (containers).
    child_env.insert("PYTHONIOENCODING".to_string(), "utf-8".to_string());
    child_env.insert("PYTHONUTF8".to_string(), "1".to_string());
    // Only TZ reaches the child; HERMES_TIMEZONE is an internal setting.
    // Windows CPython does not support IANA names in TZ: leaving TZ unset
    // preserves the OS-configured local timezone for the child process.
    if let Some(tz) = timezone {
        if !tz.is_empty() && !is_windows {
            child_env.insert("TZ".to_string(), tz.to_string());
        }
    }
    child_env.remove("HERMES_TIMEZONE");
    apply_home(&mut child_env);
    // Multiplexed gateway/Desktop (#110303): the server process env carries
    // the machine-default HERMES_HOME, but this turn runs under a per-profile
    // override. No override (dedicated per-profile process) → inherit untouched.
    if let Some(home_override) = hermes_home_override {
        if !home_override.is_empty() {
            child_env.insert("HERMES_HOME".to_string(), home_override.to_string());
            apply_scratch(&mut child_env);
        }
    }
    // PYTHONPATH: the staging dir (hermes_tools.py) must always be importable
    // even when project mode changes CWD. Hermes's root is added ONLY when the
    // child runs in Hermes's Python env — exposing Hermes's site-packages to an
    // external interpreter can mix incompatible compiled extensions.
    strip_hermes_owned(&mut child_env);
    let existing_pp = child_env.get("PYTHONPATH").cloned().unwrap_or_default();
    let sep = path_list_separator(is_windows);
    let mut parts = vec![tmpdir.to_string()];
    if let Some(rt) = runtime_site {
        if !rt.is_empty() {
            parts.push(rt.to_string());
        }
    }
    if uses_hermes_env {
        parts.push(project_root.to_string());
    } else {
        let mut logged = external_logged()
            .lock()
            .expect("external log poisoned");
        if !logged.contains(child_python) {
            logged.insert(child_python.to_string());
            log::info!(
                target: "tools.code_execution_tool",
                "execute_code: child interpreter {} is outside the Hermes environment; hermes root omitted from PYTHONPATH",
                child_python
            );
        }
    }
    if !existing_pp.is_empty() {
        parts.push(existing_pp);
    }
    child_env.insert("PYTHONPATH".to_string(), parts.join(sep));
    child_env
}
