//! Cross-platform Computer Use readiness + macOS permission helpers.
//!
//! PARITY: tools/computer_use/permissions.py @ a6d60ed (140 LOC).
//!
//! "Ready to drive" differs per platform: macOS needs explicit TCC grants
//! (Accessibility + Screen Recording) via `cua-driver permissions status`;
//! Windows/Linux have no TCC toggles, so readiness == driver health. The
//! grants attach to cua-driver's own identity (`com.trycua.driver`), so the
//! grant flow launches CuaDriver for correct dialog attribution.
//! `cua-driver doctor --json` is the universal signal; [`computer_use_status`]
//! folds it with the macOS detail into one payload for the desktop card, the
//! `permissions` CLI and `/api/tools/computer-use/status`.
//!
//! Divergences (same names as upstream where they exist):
//! - Backend selection (`configured_backend_name`, `get_active_provider`,
//!   the non-default-backend branch) lives in the unported
//!   `plugins.computer_use` lane; this module serves the default cua-driver
//!   path only.
//! - Driver resolution implements upstream's explicit-override /
//!   `HERMES_CUA_DRIVER_CMD` / PATH half of `resolve_cua_driver_cmd`; the
//!   PM `installed_package` half is unported, so [`resolve_driver_cmd`]
//!   returns `None` there instead of consulting PM.
//! - [`child_env`] forces `CUA_DRIVER_RS_TELEMETRY_ENABLED=0` (upstream's
//!   default when config is unreadable); the `computer_use.cua_telemetry`
//!   opt-in, Bot Desktop DISPLAY injection, and Wayland bridge live in
//!   unported lanes. Secret stripping reuses this crate's
//!   `remote_common` blocklist (the static path upstream takes when its
//!   helper imports fail).
//! - `KeyboardInterrupt` during the grant maps to the process signal path,
//!   not exit 130; spawn failure returns 2 with a stderr note, as upstream.

use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The only identity TCC rows and the private daemon are keyed to.
pub const CUA_DRIVER_BUNDLE_ID: &str = "com.trycua.driver";

/// `TCC_FIELDS = tuple(_TCC_SERVICES)`: status fields with a `tccutil` row.
pub const TCC_FIELDS: [&str; 2] = ["accessibility", "screen_recording"];

/// Booleans folded from `permissions status --json` into the status payload.
pub const PERMISSION_BOOLS: [&str; 3] = [
    "accessibility",
    "screen_recording",
    "screen_recording_capturable",
];

/// Platforms with a driver health model (`_RUNTIME_PLATFORMS`).
pub const RUNTIME_PLATFORMS: [&str; 3] = ["darwin", "win32", "linux"];

const TELEMETRY_ENV_VAR: &str = "CUA_DRIVER_RS_TELEMETRY_ENABLED";
const DRIVER_CMD_ENV: &str = "HERMES_CUA_DRIVER_CMD";

/// Status field -> `tccutil reset` service (`_TCC_SERVICES`); `None` unknown.
pub fn tcc_service_for_field(field: &str) -> Option<&'static str> {
    match field {
        "accessibility" => Some("Accessibility"),
        "screen_recording" => Some("ScreenCapture"),
        _ => None,
    }
}

/// Recovery text for grants the daemon reports missing while System Settings
/// still shows the CuaDriver toggle ON (stale code-signature row): names the
/// exact `tccutil reset` rows for the *missing* fields. Empty when nothing
/// known is missing.
pub fn stale_tcc_grant_hint(missing: &[&str]) -> String {
    let resets: Vec<String> = missing
        .iter()
        .filter_map(|f| {
            tcc_service_for_field(f)
                .map(|service| format!("tccutil reset {service} {CUA_DRIVER_BUNDLE_ID}"))
        })
        .collect();
    if resets.is_empty() {
        return String::new();
    }
    format!(
        "If System Settings already shows CuaDriver ON, the stored grant is stale (it no longer matches the installed \
         driver's signature): run `{}`, then `hermes computer-use permissions grant`.",
        resets.join(" && ")
    )
}

/// This process's platform in `sys.platform` vocabulary.
pub fn current_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        "linux" => "linux",
        other => other,
    }
}

/// Env for spawning cua-driver: current env minus provider secrets plus the
/// telemetry gate. Never carries API keys (third-party binary).
pub fn child_env() -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = std::env::vars()
        .filter(|(k, _)| {
            !crate::remote_common::is_provider_env_blocklisted(k, None)
                && !crate::remote_common::is_hermes_internal_secret(k)
        })
        .collect();
    env.insert(TELEMETRY_ENV_VAR.to_string(), "0".to_string());
    env
}

/// Upstream's explicit-override / env / PATH half of `resolve_cua_driver_cmd`.
/// `Some(path)` for a configured or on-PATH binary, `None` when missing (the
/// PM lookup is an unported lane).
pub fn resolve_driver_cmd(override_cmd: Option<&str>) -> Option<String> {
    let configured = match override_cmd {
        Some(cmd) if !cmd.trim().is_empty() => cmd.trim().to_string(),
        _ => std::env::var(DRIVER_CMD_ENV).unwrap_or_default().trim().to_string(),
    };
    if configured.is_empty() {
        return search_path("cua-driver");
    }
    let expanded = expand_user(&configured);
    match search_path(&expanded) {
        Some(_) if has_path_separator(&expanded) => Some(expanded),
        found => found,
    }
}

fn expand_user(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return format!("{home}/{rest}");
        }
    }
    path.to_string()
}

fn has_path_separator(value: &str) -> bool {
    value.contains('/') || value.contains('\\')
}

fn search_path(name: &str) -> Option<String> {
    if has_path_separator(name) {
        return file_if_present(name).or_else(|| executable_if_present(name));
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if let Some(found) = file_if_present(candidate.to_string_lossy().as_ref())
            .or_else(|| executable_if_present(candidate.to_string_lossy().as_ref()))
        {
            return Some(found);
        }
    }
    None
}

/// A present regular file, as-is.
fn file_if_present(path: &str) -> Option<String> {
    std::fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|_| path.to_string())
}

/// `shutil.which` PATHEXT probing (`cua-driver` -> `cua-driver.exe`);
/// POSIX names never gain an extension.
#[cfg(windows)]
fn executable_if_present(path: &str) -> Option<String> {
    if std::path::Path::new(path).extension().is_some() {
        return None;
    }
    let pathext = std::env::var_os("PATHEXT")?;
    for ext in std::env::split_paths(&pathext) {
        let with_ext = format!("{path}{}", ext.to_string_lossy());
        if let Some(found) = file_if_present(&with_ext) {
            return Some(found);
        }
    }
    None
}

#[cfg(not(windows))]
fn executable_if_present(_path: &str) -> Option<String> {
    None
}

/// One captured probe run: stdout text (utf-8/replace).
pub struct ProbeOutput {
    pub stdout: String,
}

/// How a probe failed: the binary would not spawn, or it outran the timeout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeFailure {
    Spawn(String),
    Timeout,
}

/// `subprocess.run` for short probe verbs: argv directly (never a shell),
/// stdin closed, output captured, hard timeout. Failures return a
/// [`ProbeFailure`] so callers degrade to unknown instead of raising.
fn run_probe(
    binary: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<ProbeOutput, ProbeFailure> {
    let mut command = Command::new(binary);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear();
    for (k, v) in child_env() {
        command.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .spawn()
        .map_err(|e| ProbeFailure::Spawn(e.to_string()))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                let mut stdout = String::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_string(&mut stdout);
                }
                return Ok(ProbeOutput { stdout });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ProbeFailure::Timeout);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(ProbeFailure::Spawn(e.to_string())),
        }
    }
}

/// One `doctor --json` probe entry; missing keys become `""` (upstream
/// `str(p.get(k, ""))`, with explicit null rendering as `"None"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheck {
    pub label: String,
    pub status: String,
    pub message: String,
}

fn check_field(probe: &serde_json::Value, key: &str) -> String {
    match probe.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Null) => "None".to_string(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// Python truthiness for the `ok` field (`bool(data.get("ok"))`):
/// missing, null, false, zero, and empty containers are all not-ok.
fn json_truthy(value: Option<&serde_json::Value>) -> bool {
    match value {
        None | Some(serde_json::Value::Null) | Some(serde_json::Value::Bool(false)) => false,
        Some(serde_json::Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Array(items)) => !items.is_empty(),
        Some(serde_json::Value::Object(fields)) => !fields.is_empty(),
        Some(serde_json::Value::Bool(true)) => true,
    }
}

/// `cua-driver doctor --json` -> `(ok, checks)`; `None` on empty stdout,
/// malformed JSON, or a non-object document (any failure is unknown).
pub fn parse_doctor_output(stdout: &str) -> Option<(bool, Vec<DoctorCheck>)> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    if !data.is_object() {
        return None;
    }
    let checks = data
        .get("probes")
        .and_then(|p| p.as_array())
        .map(|probes| {
            probes
                .iter()
                .filter(|p| p.is_object())
                .map(|p| DoctorCheck {
                    label: check_field(p, "label"),
                    status: check_field(p, "status"),
                    message: check_field(p, "message"),
                })
                .collect()
        })
        .unwrap_or_default();
    let ok = json_truthy(data.get("ok"));
    Some((ok, checks))
}

/// Fold `cua-driver permissions status --json` booleans (+ `source`) into the
/// status payload. Non-bool fields and a non-object `source` are ignored.
pub fn fold_mac_permissions(
    out: &mut serde_json::Map<String, serde_json::Value>,
    data: &serde_json::Value,
) {
    for key in PERMISSION_BOOLS {
        if let Some(b) = data.get(key).and_then(|v| v.as_bool()) {
            out.insert(key.to_string(), serde_json::Value::Bool(b));
        }
    }
    if let Some(source) = data.get("source") {
        if source.is_object() {
            out.insert("source".to_string(), source.clone());
        }
    }
}

/// macOS `ready`: `Some(both grants true)` once the permissions probe ran
/// without error, else `None` (unknown). Mirrors
/// `out["ready"] = accessibility is True and screen_recording is True`.
pub fn darwin_ready(
    error: Option<&str>,
    accessibility: Option<bool>,
    screen_recording: Option<bool>,
) -> Option<bool> {
    if error.is_some() {
        return None;
    }
    Some(accessibility == Some(true) && screen_recording == Some(true))
}

/// Assembled `computer_use_status` payload inputs; key order of the built
/// object is an API contract (platform first, `_BOOLS` last).
pub struct StatusInputs<'a> {
    pub platform: &'a str,
    pub installed: bool,
    pub version: Option<&'a str>,
    pub ready: Option<bool>,
    pub checks: Vec<DoctorCheck>,
    pub source: Option<serde_json::Value>,
    pub error: Option<&'a str>,
    pub accessibility: Option<bool>,
    pub screen_recording: Option<bool>,
    pub screen_recording_capturable: Option<bool>,
}

/// Default payload: every probe unknown, booleans `None`, key order pinned.
pub fn default_status(platform: &str, installed: bool) -> serde_json::Value {
    assemble_status(StatusInputs {
        platform,
        installed,
        version: None,
        ready: None,
        checks: Vec::new(),
        source: None,
        error: None,
        accessibility: None,
        screen_recording: None,
        screen_recording_capturable: None,
    })
}

fn opt_str(value: Option<&str>) -> serde_json::Value {
    match value {
        Some(s) => serde_json::Value::String(s.to_string()),
        None => serde_json::Value::Null,
    }
}

fn opt_bool(value: Option<bool>) -> serde_json::Value {
    match value {
        Some(b) => serde_json::Value::Bool(b),
        None => serde_json::Value::Null,
    }
}

/// Build the status object with upstream's exact key order: `platform`,
/// `platform_supported`, `installed`, `version`, `ready`, `can_grant`,
/// `checks`, `source`, `error`, then the `_BOOLS` triple.
pub fn assemble_status(inputs: StatusInputs<'_>) -> serde_json::Value {
    let mut out = serde_json::Map::with_capacity(12);
    out.insert(
        "platform".to_string(),
        serde_json::Value::String(inputs.platform.to_string()),
    );
    out.insert(
        "platform_supported".to_string(),
        serde_json::Value::Bool(RUNTIME_PLATFORMS.contains(&inputs.platform)),
    );
    out.insert(
        "installed".to_string(),
        serde_json::Value::Bool(inputs.installed),
    );
    out.insert("version".to_string(), opt_str(inputs.version));
    out.insert("ready".to_string(), opt_bool(inputs.ready));
    out.insert(
        "can_grant".to_string(),
        serde_json::Value::Bool(inputs.platform == "darwin"),
    );
    out.insert(
        "checks".to_string(),
        serde_json::Value::Array(
            inputs
                .checks
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "label": c.label,
                        "status": c.status,
                        "message": c.message,
                    })
                })
                .collect(),
        ),
    );
    out.insert(
        "source".to_string(),
        inputs.source.unwrap_or(serde_json::Value::Null),
    );
    out.insert("error".to_string(), opt_str(inputs.error));
    out.insert(
        "accessibility".to_string(),
        opt_bool(inputs.accessibility),
    );
    out.insert(
        "screen_recording".to_string(),
        opt_bool(inputs.screen_recording),
    );
    out.insert(
        "screen_recording_capturable".to_string(),
        opt_bool(inputs.screen_recording_capturable),
    );
    serde_json::Value::Object(out)
}

/// OS-aware readiness for the desktop card. `ready` is the single signal the
/// UI keys off: macOS = both TCC grants, elsewhere = driver health (no TCC
/// model); `None` = unknown (binary missing / probe failed). `can_grant` is
/// macOS-only.
pub fn computer_use_status(driver_cmd: Option<&str>) -> serde_json::Value {
    let platform = current_platform();
    let binary = resolve_driver_cmd(driver_cmd);
    let mut out = default_status(platform, binary.is_some());
    let Some(binary) = binary else {
        return out;
    };
    if let Ok(probe) = run_probe(&binary, &["--version"], Duration::from_secs(5)) {
        let version = probe.stdout.trim().to_string();
        if !version.is_empty() {
            out["version"] = serde_json::Value::String(version);
        }
    }
    let doctor = run_probe(&binary, &["doctor", "--json"], Duration::from_secs(12))
        .ok()
        .and_then(|probe| parse_doctor_output(&probe.stdout));
    if let Some((ok, checks)) = doctor {
        out["checks"] = serde_json::Value::Array(
            checks
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "label": c.label,
                        "status": c.status,
                        "message": c.message,
                    })
                })
                .collect(),
        );
        if platform == "darwin" {
            match run_probe(
                &binary,
                &["permissions", "status", "--json"],
                Duration::from_secs(10),
            ) {
                Err(ProbeFailure::Timeout) => {
                    out["error"] = serde_json::Value::String(
                        "cua-driver permissions status timed out".to_string(),
                    );
                }
                Err(ProbeFailure::Spawn(exc)) => {
                    out["error"] = serde_json::Value::String(format!(
                        "cua-driver permissions status failed: {exc}"
                    ));
                }
                Ok(probe) => {
                    let trimmed = probe.stdout.trim();
                    // Empty stdout is no data, not an error: upstream's
                    // `_json_out` returns `None` there and the grants stay
                    // unknown while readiness reads false.
                    if !trimmed.is_empty() {
                        match serde_json::from_str::<serde_json::Value>(trimmed) {
                            Ok(data) if data.is_object() => {
                                if let Some(map) = out.as_object_mut() {
                                    fold_mac_permissions(map, &data);
                                }
                            }
                            // A well-formed but non-object payload leaves
                            // `error` unset and the grants unknown: readiness
                            // below reads like upstream's `is True`
                            // conjunction over missing fields.
                            Ok(_) => {}
                            Err(exc) => {
                                out["error"] = serde_json::Value::String(format!(
                                    "cua-driver permissions status failed: {exc}"
                                ));
                            }
                        }
                    }
                }
            }
            let error = out.get("error").and_then(|v| v.as_str());
            out["ready"] = opt_bool(darwin_ready(
                error,
                out.get("accessibility").and_then(|v| v.as_bool()),
                out.get("screen_recording").and_then(|v| v.as_bool()),
            ));
        } else {
            out["ready"] = serde_json::Value::Bool(ok);
        }
    }
    out
}

/// Pre-spawn routing for the grant flow: `Some(64)` off macOS (no TCC model
/// to grant), `Some(2)` when no binary resolves, `None` when the caller
/// should spawn `permissions grant`.
pub fn grant_exit_for_platform(platform: &str, binary: Option<&str>) -> Option<i32> {
    if platform != "darwin" {
        return Some(64);
    }
    if binary.is_none() {
        return Some(2);
    }
    None
}

/// Run `cua-driver permissions grant` (macOS), streaming its output.
/// Returns the driver's exit code, 2 when the binary is missing, 64 on a
/// non-macOS platform.
pub fn request_permissions_grant(driver_cmd: Option<&str>) -> i32 {
    let platform = current_platform();
    let binary = resolve_driver_cmd(driver_cmd);
    if let Some(code) = grant_exit_for_platform(platform, binary.as_deref()) {
        if platform != "darwin" {
            println!("Computer Use permissions are a macOS concept; nothing to grant here.");
        } else {
            println!("cua-driver: not installed. Run: hermes computer-use install");
        }
        return code;
    }
    // grant_exit_for_platform returned None, so a binary resolved.
    let binary = binary.unwrap_or_default();
    println!(
        "Requesting Accessibility + Screen Recording for CuaDriver.\n\
         macOS will show a dialog attributed to CuaDriver ({CUA_DRIVER_BUNDLE_ID}) \u{2014} approve it, then return here."
    );
    let mut command = Command::new(&binary);
    command
        .args(["permissions", "grant"])
        .stdin(Stdio::null())
        .env_clear();
    for (k, v) in child_env() {
        command.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match command.status() {
        Ok(status) => status.code().unwrap_or(-1),
        Err(exc) => {
            eprintln!("cua-driver permissions grant failed: {exc}");
            2
        }
    }
}
