//! Operator Chrome/Chromium launcher over the DevTools Protocol (CDP).
//!
//! PARITY: `optional-skills/security/unbroker/scripts/cdp.py` @ a6d60ed
//! (whole module, 159 LOC).
//!
//! Phase-2 unbroker work (opt-out/CCPA email through the operator's logged-in
//! webmail, session-bound multi-step opt-out gates) must run in the operator's
//! OWN browser, so this module launches real Chrome with remote debugging on a
//! dedicated profile for `/browser connect` at `127.0.0.1:<port>`.
//! Stdlib only upstream; nothing here touches a password or PII.
//!
//! DOCUMENTED DIVERGENCES:
//! - `paths.hermes_home()` resolves via `hermes-constants` `get_hermes_home()`
//!   (same `HERMES_HOME` env override, same `~/.hermes` default).
//! - `shutil.which` is a small `PATH` search here (plus `PATHEXT` on Windows);
//!   no new dependency.
//! - `_http_get`/`endpoint_status` use the workspace `reqwest` blocking client
//!   (already a dependency), same URL, same `User-Agent`, same
//!   dict-or-None contract.
//! - `launch` detaches via `pre_exec(setsid)` on POSIX (same as upstream
//!   `start_new_session`) and `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` on
//!   Windows; returns the child PID.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Default remote-debugging port.
pub const DEFAULT_PORT: u16 = 9222;

/// User-Agent sent to the CDP `/json/version` endpoint.
pub const CDP_USER_AGENT: &str = "unbroker-cdp/1.0";

/// Chromium-family binaries in preference order (upstream `_PATH_NAMES`).
pub const PATH_NAMES: &[&str] = &[
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "brave-browser",
    "microsoft-edge",
    "microsoft-edge-stable",
    "chrome",
];

/// Dedicated debug profile dir, NOT the operator's Default Chrome profile.
///
/// Chrome refuses remote-debugging on a profile already open in another
/// instance, so the debug session is isolated under `HERMES_HOME`.
pub fn default_profile() -> PathBuf {
    hermes_constants::home::get_hermes_home().join("chrome-debug")
}

/// macOS absolute-path fallbacks (upstream `_mac_candidates`).
pub fn mac_candidates() -> Vec<PathBuf> {
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

/// Windows absolute-path fallbacks (upstream `_windows_candidates`).
///
/// `ProgramFiles`, `ProgramFiles(x86)`, `LOCALAPPDATA` come from the
/// environment; empty bases are skipped, matching upstream.
pub fn windows_candidates() -> Vec<PathBuf> {
    let bases = [
        std::env::var("ProgramFiles").ok(),
        std::env::var("ProgramFiles(x86)").ok(),
        std::env::var("LOCALAPPDATA").ok(),
    ];
    let rels: &[&[&str]] = &[
        &["Google", "Chrome", "Application", "chrome.exe"],
        &["Chromium", "Application", "chrome.exe"],
        &["BraveSoftware", "Brave-Browser", "Application", "brave.exe"],
        &["Microsoft", "Edge", "Application", "msedge.exe"],
    ];
    let mut out = Vec::new();
    for base in bases.into_iter().flatten() {
        if base.is_empty() {
            continue;
        }
        for rel in rels {
            let mut p = PathBuf::from(&base);
            for part in *rel {
                p.push(part);
            }
            out.push(p);
        }
    }
    out
}

/// Minimal `shutil.which` equivalent: first executable `name` found on `PATH`.
///
/// A value containing a path separator is only an existence probe (upstream
/// `shutil.which` returns `None` for a missing path); on Windows the `PATHEXT`
/// suffixes are tried as well.
pub fn search_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') || name.contains('\\') {
        let p = PathBuf::from(name);
        return if p.exists() { Some(p) } else { None };
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if candidate.exists() && is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "bat", "cmd", "com"] {
                let with_ext = dir.join(format!("{name}.{ext}"));
                if with_ext.exists() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

/// True when `path` is executable (POSIX exec-bit check; on Windows any
/// existing file counts, matching `shutil.which`'s `PATHEXT` walk above).
#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && path
            .metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

/// True when `path` is executable (POSIX exec-bit check; on Windows any
/// existing file counts, matching `shutil.which`'s `PATHEXT` walk above).
#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.exists()
}

/// First usable Chromium-family browser path/command, or `None`.
///
/// `override_browser` (explicit path or command on `PATH`) wins when it
/// resolves; otherwise `PATH` names first, then per-OS absolute fallbacks.
pub fn find_browser(override_browser: Option<&str>) -> Option<String> {
    if let Some(name) = override_browser {
        if name.is_empty() {
            // Fall through to the default search (upstream falsy override).
        } else if Path::new(name).exists() {
            return Some(name.to_string());
        } else {
            return search_path(name).map(|p| p.to_string_lossy().into_owned());
        }
    }
    for name in PATH_NAMES {
        if let Some(found) = search_path(name) {
            return Some(found.to_string_lossy().into_owned());
        }
    }
    #[cfg(target_os = "macos")]
    let candidates = mac_candidates();
    #[cfg(target_os = "windows")]
    let candidates = windows_candidates();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let candidates: Vec<PathBuf> = Vec::new();
    for cand in candidates {
        if cand.exists() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

/// Exact argv used to start the debug browser (also handy for `--print`).
pub fn launch_command(browser: &str, port: u16, profile: Option<&Path>) -> Vec<String> {
    let profile_str = match profile {
        Some(p) => p.to_string_lossy().into_owned(),
        None => default_profile().to_string_lossy().into_owned(),
    };
    vec![
        browser.to_string(),
        format!("--remote-debugging-port={}", port),
        format!("--user-data-dir={profile_str}"),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
    ]
}

/// CDP `/json/version` dict when a debuggable browser is live, else `None`.
///
/// Chrome restricts this endpoint to localhost, so callers always hit
/// `127.0.0.1`. Any transport error, invalid UTF-8/JSON, or non-object body
/// maps to `None`, matching upstream.
pub fn endpoint_status(
    port: u16,
    host: &str,
    timeout: Duration,
) -> Option<serde_json::Value> {
    let url = format!("http://{host}:{port}/json/version");
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()
        .ok()?;
    let resp = client
        .get(&url)
        .header("User-Agent", CDP_USER_AGENT)
        .send()
        .ok()?;
    let bytes = resp.bytes().ok()?;
    let text = String::from_utf8_lossy(&bytes);
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Object(map)) => {
            Some(serde_json::Value::Object(map))
        }
        _ => None,
    }
}

/// Start the browser detached with remote debugging; return the child PID.
///
/// Detach so the browser outlives this short-lived call: POSIX uses a new
/// session (`setsid`, same as upstream `start_new_session`); Windows uses
/// `DETACHED_PROCESS` + a new process group.
pub fn launch(
    browser: &str,
    port: u16,
    profile: Option<&Path>,
) -> std::io::Result<u32> {
    let owned;
    let profile_path = match profile {
        Some(p) => p,
        None => {
            owned = default_profile();
            &owned
        }
    };
    std::fs::create_dir_all(profile_path)?;
    let argv = launch_command(browser, port, Some(profile_path));
    let mut cmd = std::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // New session so the browser outlives this call (upstream
        // `start_new_session=True`; avoids referencing `os.setsid` by name).
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Upstream: DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP.
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let child = cmd.spawn()?;
    Ok(child.id())
}
