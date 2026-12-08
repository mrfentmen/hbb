//! Bot-desktop browser profile: one executable, one persistent user-data-dir.
//!
//! PARITY: `browser/desktop_profile.py` @ a6d60ed (whole module, 108 LOC).
//!
//! The agent's Chromium and the dock's Browser icon must be the same browser
//! (same binary, same `--user-data-dir`), or the human logs in to a jar the
//! bot never sees. Chromium's singleton forwards a second launch on the same
//! user-data-dir into the running instance; when the human's dock instance is
//! already up, the launcher attaches to its debugging port instead.
//!
//! PORT SEAMS (upstream deps live outside this lane):
//! - `browser.session_cloud.user_data_dir` / `executable_path` (config.yaml)
//!   are process-global override seams (default `""`, the upstream default).
//!   The tilde/relative resolution in [`resolve_profile_dir`] is real logic,
//!   not a stub: `~` expands via the home directory and a relative path is
//!   anchored at the profile's `HERMES_HOME`.
//! - `hermes_cli.browser_runtime.chromium_executable` (pm's own build) is a
//!   seam defaulting to `None`; wire it when that crate lands.
//! - `bots.desktop.runtime.state_dir` is real: `get_hermes_home()/bot-desktop`.
//! - `runtime.is_root`, the AppArmor userns probe, and the Docker probe are
//!   real filesystem/process reads. `needs_chromium_sandbox_bypass` keeps the
//!   upstream truth table in pure [`needs_sandbox_bypass`].

use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use std::sync::Mutex;

/// HTTP cache cap for the persistent profile (upstream `DISK_CACHE_BYTES`).
pub const DISK_CACHE_BYTES: u64 = 256 * 1024 * 1024;

/// System browser names probed on `PATH`, in order.
pub const SYSTEM_BROWSERS: [&str; 4] = (
    ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"]
);

/// Sandbox flags shared by the agent launch and the dock icon when Chromium
/// needs its sandbox bypassed (root, Docker, AppArmor userns).
pub const CHROMIUM_SANDBOX_BYPASS_ARGS: [&str; 2] =
    ["--no-sandbox", "--disable-dev-shm-usage"];

/// `--test-type` hides the "Chrome for Testing" and unsupported-flag infobars
/// over the human's takeover view.
pub const SHARED_TEST_TYPE_ARG: &str = "--test-type";

/// `--disk-cache-size=<DISK_CACHE_BYTES>` for the persistent profile.
pub fn disk_cache_arg() -> String {
    format!("--disk-cache-size={DISK_CACHE_BYTES}")
}

/// Flags the agent launch and the dock icon share on the persistent profile.
pub fn shared_profile_args() -> [String; 2] {
    [SHARED_TEST_TYPE_ARG.to_string(), disk_cache_arg()]
}

// ── Config seams ─────────────────────────────────────────────────────────────

static USER_DATA_DIR_OVERRIDE: Lazy<Mutex<String>> =
    Lazy::new(|| Mutex::new(String::new()));
static EXECUTABLE_PATH_OVERRIDE: Lazy<Mutex<String>> =
    Lazy::new(|| Mutex::new(String::new()));
static MANAGED_EXECUTABLE_OVERRIDE: Lazy<Mutex<Option<String>>> =
    Lazy::new(|| Mutex::new(None));

/// Seed `browser.user_data_dir` (`""` = share the default profile).
pub fn set_user_data_dir_override(value: impl Into<String>) {
    *USER_DATA_DIR_OVERRIDE.lock().unwrap() = value.into();
}

/// Seed `browser.executable_path` (`""` = no explicit binary).
pub fn set_executable_path_override(value: impl Into<String>) {
    *EXECUTABLE_PATH_OVERRIDE.lock().unwrap() = value.into();
}

/// Seed pm's packaged Chromium (`None` = that provider has not landed).
pub fn set_managed_executable_override(value: Option<String>) {
    *MANAGED_EXECUTABLE_OVERRIDE.lock().unwrap() = value;
}

/// Clear every seam in this module. Tests only.
pub fn reset_desktop_profile_seams_for_tests() {
    *USER_DATA_DIR_OVERRIDE.lock().unwrap() = String::new();
    *EXECUTABLE_PATH_OVERRIDE.lock().unwrap() = String::new();
    *MANAGED_EXECUTABLE_OVERRIDE.lock().unwrap() = None;
}

// ── Host facts (real reads) ──────────────────────────────────────────────────

/// True when this process runs as root (upstream `runtime.is_root`).
#[cfg(unix)]
pub fn is_root() -> bool {
    // SAFETY: geteuid takes no arguments and has no side effects.
    unsafe { libc::geteuid() == 0 }
}

/// Non-Posix hosts have no `geteuid`; upstream's `hasattr` guard is `False`.
#[cfg(not(unix))]
pub fn is_root() -> bool {
    false
}

fn read_flag_file(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Contents check behind [`apparmor_restricts_unprivileged_userns`].
pub fn apparmor_flag_is_restricted(contents: &str) -> bool {
    contents.trim() == "1"
}

/// Ubuntu 23.10+ default: unprivileged user namespaces are denied, so a
/// Chromium whose `chrome_sandbox` helper is not setuid dies with
/// "No usable sandbox".
pub fn apparmor_restricts_unprivileged_userns() -> bool {
    read_flag_file(Path::new(
        "/proc/sys/kernel/apparmor_restrict_unprivileged_userns",
    ))
    .is_some_and(|c| apparmor_flag_is_restricted(&c))
}

/// Best-effort container detection over injectable paths.
pub fn running_in_docker_at(dockerenv: &Path, cgroup: &Path) -> bool {
    if dockerenv.exists() {
        return true;
    }
    read_flag_file(cgroup).is_some_and(|c| c.contains("docker"))
}

/// Best-effort detection of whether we run inside a Docker container.
pub fn running_in_docker() -> bool {
    running_in_docker_at(Path::new("/.dockerenv"), Path::new("/proc/1/cgroup"))
}

/// Pure truth table for [`needs_chromium_sandbox_bypass`]: root, Docker, or
/// an AppArmor userns lockdown each force the bypass.
pub fn needs_sandbox_bypass(is_root: bool, in_docker: bool, userns_restricted: bool) -> bool {
    is_root || in_docker || userns_restricted
}

/// True when Chromium needs `--no-sandbox` to start reliably here.
pub fn needs_chromium_sandbox_bypass() -> bool {
    needs_sandbox_bypass(
        is_root(),
        running_in_docker(),
        apparmor_restricts_unprivileged_userns(),
    )
}

// ── Executable resolution ────────────────────────────────────────────────────

/// Playwright's `chrome-headless-shell` drives pages but cannot open a
/// window; trusting it would pin a windowless binary to the dock icon.
pub fn is_headless_shell(exe: &str) -> bool {
    let base = Path::new(exe)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    base.contains("headless") || exe.contains("headless_shell")
}

/// `os.access(exe, os.X_OK)` on the real filesystem.
pub fn is_executable_file(path: &str) -> bool {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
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

/// An explicit `browser.executable_path` wins only when it is a runnable,
/// windowed browser.
pub fn usable_explicit(explicit: &str) -> Option<String> {
    let trimmed = explicit.trim();
    if trimmed.is_empty()
        || is_headless_shell(trimmed)
        || !is_executable_file(trimmed)
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Finder order for the implicit search. Non-root under an AppArmor userns
/// lockdown probes the distro browser first: Playwright's bundle has no
/// setuid `chrome_sandbox` and dies there, while a distro chromium ships
/// the helper.
pub fn finder_order(is_root: bool, userns_restricted: bool) -> [&'static str; 2] {
    if !is_root && userns_restricted {
        ["system", "managed"]
    } else {
        ["managed", "system"]
    }
}

/// First hit in [`finder_order`]; inputs are pre-filtered finder results.
pub fn select_searched(
    managed: Option<&str>,
    system: Option<&str>,
    is_root: bool,
    userns_restricted: bool,
) -> Option<String> {
    for finder in finder_order(is_root, userns_restricted) {
        let hit = if finder == "managed" { managed } else { system };
        if let Some(exe) = hit {
            return Some(exe.to_string());
        }
    }
    None
}

/// Full decision: an explicit path beats the implicit search; `None` when no
/// Chromium exists.
pub fn resolve_executable(
    explicit: &str,
    managed: Option<&str>,
    system: Option<&str>,
    is_root: bool,
    userns_restricted: bool,
) -> Option<String> {
    if let Some(exe) = usable_explicit(explicit) {
        return Some(exe);
    }
    select_searched(managed, system, is_root, userns_restricted)
}

/// First `name` found on `PATH` (upstream `shutil.which`).
pub fn which_in_path(name: &str, path_env: &str) -> Option<String> {
    for dir in path_env.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(dir).join(name);
        let s = candidate.to_string_lossy().into_owned();
        if is_executable_file(&s) {
            return Some(s);
        }
    }
    None
}

/// First system Chrome/Chromium on this machine's `PATH`, in
/// [`SYSTEM_BROWSERS`] order.
pub fn system_executable_in(path_env: &str) -> Option<String> {
    SYSTEM_BROWSERS
        .iter()
        .find_map(|name| which_in_path(name, path_env))
}

/// First system Chrome/Chromium on this machine's real `PATH`.
pub fn system_executable() -> Option<String> {
    system_executable_in(&std::env::var("PATH").unwrap_or_default())
}

/// Managed (pm-bundled) Chromium finder: the seam until `browser_runtime`
/// lands, filtered exactly like the explicit path.
fn managed_executable() -> Option<String> {
    let held = MANAGED_EXECUTABLE_OVERRIDE.lock().unwrap().clone()?;
    usable_explicit(&held)
}

/// The Chromium the bot runs: explicit `browser.executable_path`, else the
/// packaged Chromium, else a system Chrome/Chromium. `None` when none.
pub fn executable() -> Option<String> {
    let explicit = EXECUTABLE_PATH_OVERRIDE.lock().unwrap().clone();
    resolve_executable(
        &explicit,
        managed_executable().as_deref(),
        system_executable().as_deref(),
        is_root(),
        apparmor_restricts_unprivileged_userns(),
    )
}

// ── Profile dir ──────────────────────────────────────────────────────────────

/// `bots.desktop.runtime.state_dir`: where this profile's screen state lives.
pub fn state_dir(hermes_home: &Path) -> PathBuf {
    hermes_home.join("bot-desktop")
}

/// Resolve the bot browser's user-data-dir. `~` expands and a relative path
/// is anchored at this profile's `HERMES_HOME`, so `pin` means
/// `<HERMES_HOME>/pin` and two profiles never share one jar by accident.
pub fn resolve_profile_dir(override_dir: &str, hermes_home: &Path) -> PathBuf {
    let raw = override_dir.trim();
    if raw.is_empty() {
        return state_dir(hermes_home).join("browser-profile");
    }
    let expanded = shellexpand::tilde(raw).into_owned();
    let path = Path::new(&expanded);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    hermes_home.join(path)
}

/// User-data-dir the bot's browser uses on this profile's screen.
pub fn profile_dir() -> PathBuf {
    let override_dir = USER_DATA_DIR_OVERRIDE.lock().unwrap().clone();
    resolve_profile_dir(&override_dir, &hermes_constants::get_hermes_home())
}

/// `(executable, user_data_dir)` for the dock's Browser icon, or `None`
/// when no Chromium exists.
pub fn dock_launch() -> Option<(String, String)> {
    let exe = executable()?;
    Some((exe, profile_dir().to_string_lossy().into_owned()))
}

// ── Dock launch line ─────────────────────────────────────────────────────────

/// Command the dock's Browser icon runs. `--remote-debugging-port=0` makes a
/// human-started instance attachable (Chromium writes the chosen port to
/// `<user-data-dir>/DevToolsActivePort`); first-run / default-browser
/// dialogs would sit between the human and the bot's tabs. `None` resolves
/// the sandbox policy from this host; `Some` pins it (tests).
pub fn dock_argv(
    exe: &str,
    user_data_dir: &str,
    sandbox_bypass: Option<bool>,
) -> Vec<String> {
    let bypass = sandbox_bypass.unwrap_or_else(needs_chromium_sandbox_bypass);
    let mut argv = vec![
        exe.to_string(),
        format!("--user-data-dir={user_data_dir}"),
        "--remote-debugging-port=0".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
    ];
    argv.extend(shared_profile_args());
    if bypass {
        argv.extend(CHROMIUM_SANDBOX_BYPASS_ARGS.iter().map(|s| s.to_string()));
    }
    argv
}

/// Quote one argv word for the dock's `.desktop` `Exec=` line. Every
/// argument is double-quoted per the Desktop Entry spec (a browser under
/// `/opt/Google Chrome/` or a profile under a spaced `HERMES_HOME`
/// otherwise splits into garbage): inside the quotes `"`, `` ` ``, `$`
/// and `\` are backslash-escaped, and because the value is itself a string
/// field, each of those backslashes is escaped once more.
pub fn quote_desktop_arg(arg: &str) -> String {
    let mut quoted = String::with_capacity(arg.len() + 2);
    for ch in arg.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    format!("\"{}\"", quoted.replace('\\', "\\\\"))
}

/// The `Exec=` line of the dock's `.desktop` entry.
pub fn dock_exec_line(
    exe: &str,
    user_data_dir: &str,
    sandbox_bypass: Option<bool>,
) -> String {
    "Exec=".to_string()
        + &dock_argv(exe, user_data_dir, sandbox_bypass)
            .iter()
            .map(|a| quote_desktop_arg(a))
            .collect::<Vec<_>>()
            .join(" ")
}
