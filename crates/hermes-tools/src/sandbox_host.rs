//! Bot Desktop sandbox host — pure observable contract.
//!
//! PARITY: `tools/bot_desktop/sandbox_host.py` @ a6d60ed is a 34-line shim
//! forwarding to `bots.desktop.sandbox_host` (363 LOC). This ports the pure,
//! execution-free contract of the target: published-env read-back, backend
//! advice, and sandbox path helpers.
//!
//! Execution seams (`streams.run_in`, `subprocess`, launcher spawn, RFB
//! relay process, JPEG grab) stay with the runtime and are not ported here.
//! The one-time dropped-key warning (`_REPORTED_DROPS`, max 64) is a
//! Python-logging side effect; [`parse_published`] keeps the exact filter and
//! drops silently so callers stay deterministic.

use std::collections::BTreeMap;

/// User the desktop processes run as inside the sandbox image.
pub const DESKTOP_USER: &str = "pn";

/// Image hint offered when the sandbox lacks the desktop stack.
pub const SANDBOX_IMAGE_HINT: &str = "nousresearch/hermes-sandbox:desktop";

/// Binaries the sandbox image must provide (`_REQUIRED`, upstream line 37).
pub const REQUIRED_BINARIES: &[&str] = &[
    "Xvnc",
    "xfwm4",
    "xfce4-panel",
    "xfdesktop",
    "xfsettingsd",
    "dbus-run-session",
    "xauth",
    "xdpyinfo",
    "xprop",
];

/// Only these keys are read back from the launcher env file (upstream 221).
pub const PUBLISHED_KEYS: &[&str] = &[
    "DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
];

/// In-sandbox RFB relay (`_RELAY`, upstream lines 40-54). Stdin/stdout of the
/// exec stream carry the RFB bytes; python3 relays to the unix socket.
pub const RELAY_SCRIPT: &str = "import os,socket,sys,threading\n\
s=socket.socket(socket.AF_UNIX);s.connect(sys.argv[1])\n\
def up():\n\
  while True:\n\
    d=os.read(0,65536)\n\
    if not d: break\n\
    s.sendall(d)\n\
  s.shutdown(socket.SHUT_WR)\n\
threading.Thread(target=up,daemon=True).start()\n\
while True:\n\
  d=s.recv(65536)\n\
  if not d: break\n\
  os.write(1,d)\n";

/// Playwright Chromium probe (`_CHROMIUM_PROBE`, upstream lines 142-147).
/// Covers x64, arm64, and older layouts across every browsers dir.
pub const CHROMIUM_PROBE: &str = "for d in \"${PLAYWRIGHT_BROWSERS_PATH:-}\" /opt/playwright \"$HOME/.cache/ms-playwright\"; do\
 [ -n \"$d\" ] || continue;\
 for c in \"$d\"/chromium-*/chrome-linux*/chrome; do\
 [ -x \"$c\" ] && { printf %s \"$c\"; exit 0; }; done; done; exit 1";

/// `terminal_backends.config._BUILTIN_BACKENDS` @ a6d60ed:
/// container backends plus local/ssh/managed_modal.
pub fn is_builtin_backend(backend: &str) -> bool {
    matches!(
        backend,
        "docker" | "modal" | "daytona" | "vercel_sandbox" | "local" | "ssh" | "managed_modal"
    )
}

/// How to get the desktop stack into a plugin backend's sandbox, or None for
/// a built-in backend (`plugin_image_advice`, upstream lines 57-64).
pub fn plugin_image_advice(backend: Option<&str>) -> Option<String> {
    match backend {
        None => None,
        Some(b) if b.is_empty() || is_builtin_backend(b) => None,
        Some(b) => Some(format!(
            "give the {b} plugin's sandbox the desktop stack through the plugin's own image setting ({SANDBOX_IMAGE_HINT} has it)"
        )),
    }
}

fn is_display_value(value: &str) -> bool {
    let rest = match value.strip_prefix(':') {
        Some(r) => r,
        None => return false,
    };
    let (major, minor) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    if major.is_empty() || !major.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match minor {
        None => true,
        Some(m) => !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit()),
    }
}

fn is_printable_value(value: &str) -> bool {
    value.chars().all(|c| !c.is_control())
}

/// Single-key filter (`_valid_published`, upstream lines 228-231).
pub fn valid_published(key: &str, value: &str) -> bool {
    if !PUBLISHED_KEYS.contains(&key) || value.is_empty() || !is_printable_value(value) {
        return false;
    }
    if key == "DISPLAY" {
        return is_display_value(value);
    }
    true
}

/// The launcher env file read back (`parse_published`, upstream 234-252).
/// Keeps only [`PUBLISHED_KEYS`] with non-empty printable values; DISPLAY
/// must be a plain X display (`:20`, `:20.0`). Without a valid DISPLAY the
/// screen counts as not published: `{}`.
pub fn parse_published(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.split('\n') {
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let value = raw_value.trim();
        if valid_published(key, value) {
            out.insert(key.to_string(), value.to_string());
        }
    }
    if !out.contains_key("DISPLAY") {
        out.clear();
    }
    out
}

/// Sandbox-side desktop dir (`_remote_dir`, upstream lines 114-115).
pub fn remote_dir(sandbox_temp_dir: &str, profile: &str) -> String {
    format!(
        "{}/hermes-bot-desktop/{profile}",
        sandbox_temp_dir.trim_end_matches('/')
    )
}

/// The one `--user-data-dir` shared by the agent browser and the dock icon
/// (`browser_profile_dir`, upstream lines 134-137).
pub fn browser_profile_dir(desktop_home: &str) -> String {
    format!(
        "{}/.hermes/bot-desktop/browser-profile",
        desktop_home.trim_end_matches('/')
    )
}

/// `$HOME` fallback when the probe gives no absolute path (`desktop_home`,
/// upstream lines 118-131). `probe_ok` is `returncode == 0`; `user` is the
/// `_user_for` result (`Some("pn")` when the image has that user).
pub fn resolve_desktop_home(probe_stdout: &str, probe_ok: bool, user: Option<&str>) -> String {
    if probe_ok {
        let home = probe_stdout.trim();
        if !home.is_empty() && home.starts_with('/') {
            return home.to_string();
        }
    }
    if user == Some(DESKTOP_USER) {
        format!("/home/{DESKTOP_USER}")
    } else {
        "/root".to_string()
    }
}

/// Pure `docker inspect` verdict (`marker_sandbox_alive`, upstream 105-107):
/// alive only when inspect exits 0 and prints `true`.
pub fn docker_inspect_alive(returncode: i32, stdout: &str) -> bool {
    returncode == 0 && stdout.trim() == "true"
}

/// The 5-second `docker inspect` cache window (upstream lines 100-103).
pub fn alive_cache_is_fresh(now_secs: f64, cached_at_secs: f64) -> bool {
    now_secs - cached_at_secs < 5.0
}
