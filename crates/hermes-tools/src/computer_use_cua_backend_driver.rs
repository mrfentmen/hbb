//! PM-backed cua-driver selection, MCP discovery and the runtime contract gate.
//!
//! PARITY: tools/computer_use/cua_backend_driver.py @ a6d60ed (whole module, 180 LOC).
//!
//! Process spawn and config policy are owned by the unported `cua_backend`
//! lane (sanitized env, hidden window, `computer_use.no_overlay` config):
//! - [`set_driver_run_hook`] reproduces `_cb()._run_driver` for callers that
//!   have one. With no hook probes fail closed (None / fallback / not-ready);
//!   no subprocess is spawned and no parent secrets are inherited.
//! - [`set_no_overlay_hook`] reproduces `_cb()._cua_no_overlay`. Without a
//!   hook [`cua_no_overlay`] falls back to the upstream auto-detect
//!   (macOS on; headless/WSL2/X11 Linux on; Windows and Wayland off).
//! - [`set_pm_cua_driver_hook`] reproduces `pm.installed_package`. Without a
//!   hook the PM branch is absent (passive lookup only, never installs).
//! `wsl_windows_path_to_posix_with` / `auto_detect_no_overlay_with` take the
//! WSL verdict as data so tests stay host-independent (same seam shape as
//! `hermes-constants::is_wsl_with`); the unsuffixed wrappers read the real
//! probe.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

/// `HERMES_CUA_DRIVER_CMD` override (explicit path or PATH name).
pub const CUA_DRIVER_CMD_ENV: &str = "HERMES_CUA_DRIVER_CMD";
/// Default driver command when nothing else selects one.
pub const CUA_DRIVER_DEFAULT_CMD: &str = "cua-driver";
/// Fallback MCP args when the driver has no `manifest` verb.
pub const CUA_DRIVER_ARGS: &[&str] = &["mcp"];
/// Minimum driver version Hermes 0.20 integration hosts.
pub const CUA_DRIVER_RUNTIME_CONTRACT_MIN: (u64, u64, u64) = (0, 20, 0);

/// `"verb" -> required flags` in upstream dict order; the missing-flags text
/// joins in this order with each flag set sorted.
fn contract_requirements() -> [(&'static str, &'static [&'static str]); 3] {
    [
        ("mcp", &["--grant", "--socket"]),
        (
            "serve",
            &[
                "--approve-capability-manifest",
                "--capability-manifest",
                "--embedded",
                "--permission-mode",
                "--socket",
            ],
        ),
        ("stop", &["--socket"]),
    ]
}

/// Short driver-verb result (`_run_driver` return shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverOutput {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// `_cb()._run_driver` seam (sanitized env + hidden window live there).
pub type DriverRunHook = dyn Fn(&str, &[String], f64) -> Option<DriverOutput> + Send + Sync;

static DRIVER_RUN_HOOK: OnceLock<Mutex<Option<Arc<DriverRunHook>>>> = OnceLock::new();

/// Install or clear the driver-run hook (production wiring / tests).
pub fn set_driver_run_hook(hook: Option<Arc<DriverRunHook>>) {
    let cell = DRIVER_RUN_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("driver run hook poisoned") = hook;
}

fn run_driver(driver_cmd: &str, args: &[&str], timeout_secs: f64) -> Option<DriverOutput> {
    let hook = DRIVER_RUN_HOOK
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|guard| guard.clone());
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    hook.and_then(|run| run(driver_cmd, &owned, timeout_secs))
}

/// `pm.installed_package("cua-driver")` binary seam (PM owns the pin).
pub type PmCuaDriverHook = dyn Fn() -> Option<String> + Send + Sync;

static PM_CUA_DRIVER_HOOK: OnceLock<Mutex<Option<Arc<PmCuaDriverHook>>>> = OnceLock::new();

/// Install or clear the PM lookup hook.
pub fn set_pm_cua_driver_hook(hook: Option<Arc<PmCuaDriverHook>>) {
    let cell = PM_CUA_DRIVER_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("pm cua hook poisoned") = hook;
}

fn pm_cua_driver_binary() -> Option<String> {
    PM_CUA_DRIVER_HOOK
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|guard| guard.clone())
        .and_then(|hook| hook())
}

/// `_cb()._cua_no_overlay` seam (config policy lives in `cua_backend`).
pub type NoOverlayHook = dyn Fn() -> bool + Send + Sync;

static NO_OVERLAY_HOOK: OnceLock<Mutex<Option<Arc<NoOverlayHook>>>> = OnceLock::new();

/// Install or clear the no-overlay policy hook.
pub fn set_no_overlay_hook(hook: Option<Arc<NoOverlayHook>>) {
    let cell = NO_OVERLAY_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("no-overlay hook poisoned") = hook;
}

/// Pass `--no-overlay`? Hook value when set, else the upstream auto-detect.
pub fn cua_no_overlay() -> bool {
    if let Some(hook) = NO_OVERLAY_HOOK
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|guard| guard.clone())
    {
        return hook();
    }
    auto_detect_no_overlay()
}

/// Upstream auto-detect used when config is unreadable: macOS on; Windows off;
// Linux on when WSL, headless, or X11 (not Wayland).
pub fn auto_detect_no_overlay() -> bool {
    auto_detect_no_overlay_with(hermes_constants::is_wsl())
}

/// [`auto_detect_no_overlay`] with the WSL verdict as data (test seam).
pub fn auto_detect_no_overlay_with(is_wsl: bool) -> bool {
    if !cfg!(target_os = "linux") {
        return cfg!(target_os = "macos");
    }
    if is_wsl {
        return true;
    }
    let display = std::env::var("DISPLAY").unwrap_or_default();
    if display.is_empty() {
        return true;
    }
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    session != "wayland" && wayland.is_empty()
}

/// `json.loads` that yields an object or None (unparseable / non-object).
pub fn json_object(text: &str) -> Option<serde_json::Value> {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) if value.is_object() => Some(value),
        _ => None,
    }
}

/// `mcp_invocation.args` when it is a list of strings (possibly empty).
pub fn valid_mcp_args(invocation: &serde_json::Value) -> Option<Vec<String>> {
    let args = invocation.get("args")?;
    let list = args.as_array()?;
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        out.push(item.as_str()?.to_string());
    }
    Some(out)
}

/// True when `value` carries the host path separator.
pub fn has_path_separator(value: &str) -> bool {
    #[cfg(windows)]
    {
        value.contains('\\') || value.contains('/')
    }
    #[cfg(not(windows))]
    {
        value.contains('/')
    }
}

/// Translate a Windows absolute manifest command to DrvFS `/mnt/<drive>/...`
/// when Hermes runs in WSL; other paths and non-WSL hosts unchanged.
pub fn wsl_windows_path_to_posix(path: &str) -> String {
    wsl_windows_path_to_posix_with(path, hermes_constants::is_wsl())
}

/// [`wsl_windows_path_to_posix`] with the WSL verdict as data (test seam).
pub fn wsl_windows_path_to_posix_with(path: &str, is_wsl: bool) -> String {
    let bytes = path.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || (bytes[2] != b'\\' && bytes[2] != b'/')
    {
        return path.to_string();
    }
    if !is_wsl {
        return path.to_string();
    }
    let drive = (bytes[0] as char).to_ascii_lowercase();
    let tail = path[3..].replace('\\', "/");
    let parts: Vec<&str> = tail.split('/').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        format!("/mnt/{drive}")
    } else {
        format!("/mnt/{drive}/{}", parts.join("/"))
    }
}

fn executable_file(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|meta| meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// `shutil.which` for the driver: path-bearing values are checked directly,
/// bare names are searched on PATH (executable bit enforced on Unix).
fn which_driver(binary: &str) -> Option<String> {
    if has_path_separator(binary) {
        let path = std::path::Path::new(binary);
        return if executable_file(path) {
            Some(binary.to_string())
        } else {
            None
        };
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(binary);
        if executable_file(&cand) {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

/// Read PM's selected binary without installing; never replace an explicit override.
pub fn resolve_cua_driver_cmd(override_cmd: Option<&str>) -> Option<String> {
    let from_env = || {
        std::env::var(CUA_DRIVER_CMD_ENV)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let configured = override_cmd.unwrap_or("").trim().to_string();
    let configured = if override_cmd.is_some() {
        configured
    } else {
        from_env()
    };
    if !configured.is_empty() {
        let expanded = shellexpand::tilde(&configured).into_owned();
        let resolved = which_driver(&expanded);
        return if resolved.is_some() && has_path_separator(&expanded) {
            Some(expanded)
        } else {
            resolved
        };
    }
    pm_cua_driver_binary()
}

/// True if PM or an explicit override selects a local driver.
pub fn cua_driver_binary_available() -> bool {
    resolve_cua_driver_cmd(None).is_some()
}

/// Install hint shown when no driver is selected.
pub fn cua_driver_install_hint() -> String {
    "cua-driver is not installed. Install the pinned driver with:\n  hermes computer-use install\nOr run `hermes tools` and enable the Computer Use toolset to install it automatically."
        .to_string()
}

/// Run a driver verb and parse stdout as a JSON object; None on spawn
/// failure, empty stdout, unparseable/non-object output, or non-zero exit.
pub fn driver_json(
    driver_cmd: &str,
    args: &[&str],
    timeout_secs: f64,
) -> Option<serde_json::Value> {
    let proc = run_driver(driver_cmd, args, timeout_secs)?;
    let out = proc.stdout.trim();
    if out.is_empty() || proc.returncode != 0 {
        return None;
    }
    json_object(out)
}

static NO_OVERLAY_CACHE: OnceLock<Mutex<Option<(String, bool)>>> = OnceLock::new();

/// Clear the `--no-overlay` probe cache (mirrors `cache_clear` in tests).
pub fn clear_supports_no_overlay_cache() {
    let cell = NO_OVERLAY_CACHE.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("no-overlay cache poisoned") = None;
}

/// True if `<driver> --help` mentions `--no-overlay` (probed once per the
/// single-entry upstream `lru_cache(maxsize=1)`); older drivers reject
/// unknown flags, which would crash the MCP spawn.
pub fn cua_driver_supports_no_overlay(driver_cmd: &str) -> bool {
    {
        let cell = NO_OVERLAY_CACHE.get_or_init(|| Mutex::new(None));
        if let Some((cached_cmd, cached)) = cell.lock().expect("no-overlay cache poisoned").clone()
        {
            if cached_cmd == driver_cmd {
                return cached;
            }
        }
    }
    let supported = run_driver(driver_cmd, &["--help"], 3.0)
        .map(|proc| format!("{}{}", proc.stdout, proc.stderr).contains("--no-overlay"))
        .unwrap_or(false);
    let cell = NO_OVERLAY_CACHE.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("no-overlay cache poisoned") = Some((driver_cmd.to_string(), supported));
    supported
}

/// `args` with `--no-overlay` appended when configured and supported.
pub fn mcp_args_with_overlay_flag(args: &[String], driver_cmd: &str) -> Vec<String> {
    let on = cua_no_overlay() && cua_driver_supports_no_overlay(driver_cmd);
    if on {
        let mut out = args.to_vec();
        out.push("--no-overlay".to_string());
        out
    } else {
        args.to_vec()
    }
}

/// `(command, args)` spawning the driver's stdio MCP server, asked of the
/// driver via `manifest` (`mcp_invocation`) with fallback to
/// `(driver_cmd, ["mcp"])`; `--no-overlay` appended when allowed.
pub fn resolve_mcp_invocation(driver_cmd: &str) -> (String, Vec<String>) {
    resolve_mcp_invocation_with_timeout(driver_cmd, 6.0)
}

/// [`resolve_mcp_invocation`] with an explicit manifest timeout (test seam).
pub fn resolve_mcp_invocation_with_timeout(
    driver_cmd: &str,
    timeout_secs: f64,
) -> (String, Vec<String>) {
    let manifest = driver_json(driver_cmd, &["manifest"], timeout_secs)
        .unwrap_or(serde_json::Value::Object(Default::default()));
    let invocation = manifest.get("mcp_invocation");
    let args = invocation.and_then(valid_mcp_args);
    let command = match (&args, invocation) {
        (Some(_), Some(value)) if value.is_object() => value
            .get("command")
            .and_then(|command| command.as_str())
            .map(str::to_string),
        _ => None,
    };
    let args = args.unwrap_or_else(|| CUA_DRIVER_ARGS.iter().map(|s| s.to_string()).collect());
    let command = command.filter(|command| !command.is_empty()).unwrap_or_default();
    let command = wsl_windows_path_to_posix(&command);
    let command = if !command.is_empty() && has_path_separator(&command) {
        command
    } else {
        driver_cmd.to_string()
    };
    let args = mcp_args_with_overlay_flag(&args, &command);
    (command, args)
}

/// Why a parsed manifest fails the 0.20 contract, or `""` when it passes.
pub fn manifest_contract_reason(manifest: Option<&serde_json::Value>) -> String {
    let manifest = match manifest {
        Some(value) => value,
        None => return "driver manifest is missing or invalid".to_string(),
    };
    let version_raw = manifest
        .get("binary_version")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let version_raw = if version_raw.is_empty() {
        manifest
            .get("binary_version")
            .map(|value| value.to_string())
            .unwrap_or_default()
            .trim()
            .trim_matches('"')
            .to_string()
    } else {
        version_raw
    };
    static SEMVER: OnceLock<regex::Regex> = OnceLock::new();
    let semver = SEMVER.get_or_init(|| {
        regex::Regex::new(r"^v?(\d+)\.(\d+)\.(\d+)(?:[-+].*)?$").expect("semver regex")
    });
    let captures = semver.captures(&version_raw);
    let (major, minor, patch) = match captures {
        Some(captures) => (
            captures[1].parse::<u64>().unwrap_or(u64::MAX),
            captures[2].parse::<u64>().unwrap_or(u64::MAX),
            captures[3].parse::<u64>().unwrap_or(u64::MAX),
        ),
        None => return "driver manifest does not report a semantic version".to_string(),
    };
    if (major, minor, patch) < CUA_DRIVER_RUNTIME_CONTRACT_MIN {
        return "Hermes computer use requires cua-driver 0.20.0 or newer".to_string();
    }
    if manifest.get("mcp_invocation").and_then(valid_mcp_args).is_none() {
        return "driver manifest does not provide an MCP launch command".to_string();
    }
    let mut advertised: HashMap<&str, HashSet<&str>> = HashMap::new();
    if let Some(commands) = manifest.get("subcommands").and_then(|value| value.as_array()) {
        for command in commands {
            let name = command.get("name").and_then(|value| value.as_str());
            let name = match name {
                Some(name) => name,
                None => continue,
            };
            let mut flags = HashSet::new();
            if let Some(args) = command.get("args").and_then(|value| value.as_array()) {
                for arg in args {
                    if let Some(flag) = arg.get("name").and_then(|value| value.as_str()) {
                        flags.insert(flag);
                    }
                }
            }
            advertised.insert(name, flags);
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for (command, required) in contract_requirements() {
        let have = advertised.get(command);
        let mut absent: Vec<&&str> = required
            .iter()
            .filter(|flag| !have.is_some_and(|set| set.contains(**flag)))
            .collect();
        absent.sort();
        for flag in absent {
            missing.push(format!("{command} {flag}"));
        }
    }
    if missing.is_empty() {
        String::new()
    } else {
        format!("driver manifest is missing: {}", missing.join(", "))
    }
}

/// Whether a local driver can host the 0.20 integration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeContractStatus {
    pub ready: bool,
    pub binary: Option<String>,
    pub version: Option<String>,
    pub reason: String,
}

/// Report whether a local driver can host Hermes' 0.20 integration.
pub fn cua_driver_runtime_contract_status(binary: Option<&str>) -> RuntimeContractStatus {
    let resolved = binary
        .map(str::to_string)
        .or_else(|| resolve_cua_driver_cmd(None));
    let mut version: Option<String> = None;
    let mut reason = "cua-driver is not installed".to_string();
    if let Some(resolved) = resolved.clone() {
        let timeout_secs = if cfg!(windows) { 15.0 } else { 5.0 };
        match run_driver(&resolved, &["manifest"], timeout_secs) {
            None => {
                reason = "manifest check failed".to_string();
            }
            Some(result) => {
                if result.returncode != 0 {
                    let combined = if !result.stderr.is_empty() {
                        result.stderr
                    } else if !result.stdout.is_empty() {
                        result.stdout
                    } else {
                        "manifest command failed".to_string()
                    };
                    let last = combined
                        .trim()
                        .split('\n')
                        .next_back()
                        .unwrap_or("manifest command failed");
                    reason = last.chars().take(200).collect();
                } else {
                    let manifest = json_object(&result.stdout);
                    reason = manifest_contract_reason(manifest.as_ref());
                    version = manifest
                        .as_ref()
                        .and_then(|manifest| manifest.get("binary_version"))
                        .and_then(|value| value.as_str().map(str::to_string))
                        .map(|value| value.trim().to_string())
                        .filter(|value| !value.is_empty());
                }
            }
        }
    }
    let ready = reason.is_empty();
    RuntimeContractStatus {
        ready,
        binary: resolved,
        version,
        reason,
    }
}

/// Historical import: upstream release polling is retired; PM owns the pin.
pub fn cua_driver_update_check() -> Option<serde_json::Value> {
    None
}
