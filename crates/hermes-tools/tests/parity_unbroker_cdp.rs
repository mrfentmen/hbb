//! Parity oracles for `optional-skills/security/unbroker/scripts/cdp.py` @ a6d60ed.
//!
//! Upstream has no dedicated test file; cases below mirror the module's own
//! contracts: browser search order, exact launch argv, `/json/version`
//! dict-or-None, and detached launch returning a PID.
//! Tier: `unit` (local TCP doubles only; no real browser spawned except
//! `/bin/true` on Unix).

// `src/lib.rs` is owned by OpenCode-2 (module declarations route through that
// lane), so this test includes the source directly instead of editing it.
#[path = "../src/unbroker_cdp.rs"]
mod unbroker_cdp;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tempfile::TempDir;

use unbroker_cdp::{
    default_profile, endpoint_status, find_browser, launch, launch_command, mac_candidates,
    search_path, windows_candidates, CDP_USER_AGENT, DEFAULT_PORT, PATH_NAMES,
};

fn env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn serve_once(body: Vec<u8>, content_type: &str) -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();
    let ct = content_type.to_string();
    let handle = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(&header.as_bytes().to_vec().into_iter().chain(body).collect::<Vec<u8>>());
    });
    (port, handle)
}

#[test]
fn path_names_keep_upstream_order() {
    assert_eq!(
        PATH_NAMES,
        &[
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "brave-browser",
            "microsoft-edge",
            "microsoft-edge-stable",
            "chrome",
        ]
    );
    assert_eq!(DEFAULT_PORT, 9222);
}

#[test]
fn default_profile_is_chrome_debug_under_hermes_home() {
    let tmp = TempDir::new().expect("tmp");
    let token = hermes_constants::home::set_hermes_home_override(Some(tmp.path()));
    let profile = default_profile();
    hermes_constants::home::reset_hermes_home_override(token);
    assert_eq!(profile, tmp.path().join("chrome-debug"));
}

#[test]
fn mac_candidates_match_upstream() {
    let got: Vec<String> = mac_candidates()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        got,
        vec![
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
        ]
    );
}

#[test]
fn windows_candidates_expand_three_bases_times_four_rels() {
    let _guard = env_lock().lock().expect("env lock");
    let tmp = TempDir::new().expect("tmp");
    let pf = tmp.path().join("PF");
    let pfx86 = tmp.path().join("PFx86");
    let lad = tmp.path().join("LAD");
    for d in [&pf, &pfx86, &lad] {
        std::fs::create_dir_all(d).expect("mkdir base");
    }
    let old = (
        std::env::var_os("ProgramFiles"),
        std::env::var_os("ProgramFiles(x86)"),
        std::env::var_os("LOCALAPPDATA"),
    );
    unsafe {
        std::env::set_var("ProgramFiles", &pf);
        std::env::set_var("ProgramFiles(x86)", &pfx86);
        std::env::set_var("LOCALAPPDATA", &lad);
    }
    let got = windows_candidates();
    unsafe {
        match &old.0 {
            Some(v) => std::env::set_var("ProgramFiles", v),
            None => std::env::remove_var("ProgramFiles"),
        }
        match &old.1 {
            Some(v) => std::env::set_var("ProgramFiles(x86)", v),
            None => std::env::remove_var("ProgramFiles(x86)"),
        }
        match &old.2 {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }
    assert_eq!(got.len(), 12);
    assert!(got.contains(&pf.join("Google/Chrome/Application/chrome.exe")));
    assert!(got.contains(&pfx86.join("BraveSoftware/Brave-Browser/Application/brave.exe")));
    assert!(got.contains(&lad.join("Microsoft/Edge/Application/msedge.exe")));
}

#[test]
fn windows_candidates_skip_empty_bases() {
    let _guard = env_lock().lock().expect("env lock");
    let old = (
        std::env::var_os("ProgramFiles"),
        std::env::var_os("ProgramFiles(x86)"),
        std::env::var_os("LOCALAPPDATA"),
    );
    unsafe {
        std::env::set_var("ProgramFiles", "");
        std::env::set_var("ProgramFiles(x86)", "");
        std::env::set_var("LOCALAPPDATA", "");
    }
    let got = windows_candidates();
    unsafe {
        match &old.0 {
            Some(v) => std::env::set_var("ProgramFiles", v),
            None => std::env::remove_var("ProgramFiles"),
        }
        match &old.1 {
            Some(v) => std::env::set_var("ProgramFiles(x86)", v),
            None => std::env::remove_var("ProgramFiles(x86)"),
        }
        match &old.2 {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }
    assert!(got.is_empty());
}

#[test]
fn find_browser_override_path_wins_when_it_exists() {
    let tmp = TempDir::new().expect("tmp");
    let fake = tmp.path().join("my-chrome");
    std::fs::write(&fake, "#!/bin/sh\nexit 0\n").expect("write fake");
    assert_eq!(
        find_browser(Some(fake.to_str().unwrap())),
        Some(fake.to_string_lossy().into_owned())
    );
}

#[test]
fn find_browser_override_command_resolves_on_path() {
    let _guard = env_lock().lock().expect("env lock");
    let tmp = TempDir::new().expect("tmp");
    let fake = tmp.path().join("fake-chrome-xyz");
    std::fs::write(&fake, "#!/bin/sh\nexit 0\n").expect("write fake");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&fake).expect("meta").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&fake, perms).expect("chmod");
    }
    let old_path = std::env::var_os("PATH");
    let mut new_path = tmp.path().as_os_str().to_owned();
    if let Some(old) = &old_path {
        #[cfg(unix)]
        new_path.push(":");
        #[cfg(windows)]
        new_path.push(";");
        new_path.push(old);
    }
    unsafe {
        std::env::set_var("PATH", &new_path);
    }
    let got = find_browser(Some("fake-chrome-xyz"));
    unsafe {
        match &old_path {
            Some(v) => std::env::set_var("PATH", v),
            None => std::env::remove_var("PATH"),
        }
    }
    assert_eq!(
        got,
        Some(fake.to_string_lossy().into_owned()),
        "override command on PATH must resolve"
    );
}

#[test]
fn find_browser_missing_override_is_none() {
    assert_eq!(find_browser(Some("definitely-not-a-browser-xyz-123")), None);
}

#[test]
fn find_browser_empty_override_falls_through_without_panic() {
    let _ = find_browser(Some(""));
    let _ = find_browser(None);
}

#[test]
fn search_path_missing_is_none() {
    assert_eq!(search_path("definitely-not-a-binary-xyz-123"), None);
    assert_eq!(search_path(""), None);
}

#[test]
fn launch_command_is_exact_argv() {
    let profile = PathBuf::from("/tmp/hermes-test/chrome-debug");
    let argv = launch_command("/usr/bin/google-chrome", 9222, Some(&profile));
    assert_eq!(
        argv,
        vec![
            "/usr/bin/google-chrome",
            "--remote-debugging-port=9222",
            "--user-data-dir=/tmp/hermes-test/chrome-debug",
            "--no-first-run",
            "--no-default-browser-check",
        ]
    );
    let argv2 = launch_command("/usr/bin/google-chrome", 9333, Some(&profile));
    assert!(argv2[1] == "--remote-debugging-port=9333");
}

#[test]
fn launch_command_defaults_profile_to_chrome_debug() {
    let tmp = TempDir::new().expect("tmp");
    let token = hermes_constants::home::set_hermes_home_override(Some(tmp.path()));
    let argv = launch_command("chrome", DEFAULT_PORT, None);
    hermes_constants::home::reset_hermes_home_override(token);
    let expected = format!("--user-data-dir={}", tmp.path().join("chrome-debug").to_string_lossy());
    assert_eq!(argv[2], expected);
}

#[test]
fn endpoint_status_none_when_nothing_listening() {
    let got = endpoint_status(1, "127.0.0.1", Duration::from_millis(200));
    assert_eq!(got, None);
}

#[test]
fn endpoint_status_returns_dict_from_live_endpoint() {
    let body = br#"{"Browser":"Chrome/120","webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/abc"}"#.to_vec();
    let (port, handle) = serve_once(body, "application/json");
    let got = endpoint_status(port, "127.0.0.1", Duration::from_secs(2)).expect("live dict");
    assert_eq!(got.get("Browser").and_then(|v| v.as_str()), Some("Chrome/120"));
    handle.join().expect("server thread");
}

#[test]
fn endpoint_status_rejects_non_dict_and_bad_json() {
    let (array_port, h1) = serve_once(b"[1,2,3]".to_vec(), "application/json");
    assert_eq!(endpoint_status(array_port, "127.0.0.1", Duration::from_secs(2)), None);
    h1.join().expect("server thread");
    let (bad_port, h2) = serve_once(b"not json".to_vec(), "application/json");
    assert_eq!(endpoint_status(bad_port, "127.0.0.1", Duration::from_secs(2)), None);
    h2.join().expect("server thread");
}

#[test]
fn endpoint_sends_unbroker_user_agent() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return Vec::new();
        };
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]).into_owned();
        let body = b"{}";
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(&header.as_bytes().to_vec().into_iter().chain(body.iter().copied()).collect::<Vec<u8>>());
        req
    });
    let _ = endpoint_status(port, "127.0.0.1", Duration::from_secs(2));
    let req = handle.join().expect("server thread");
    assert!(req.contains(CDP_USER_AGENT), "request: {req}");
}

#[test]
fn launch_missing_browser_errors_but_creates_profile() {
    let tmp = TempDir::new().expect("tmp");
    let profile = tmp.path().join("chrome-debug");
    let res = launch("/definitely/not/a/browser-xyz", 9222, Some(&profile));
    assert!(res.is_err(), "missing binary must fail");
    assert!(profile.is_dir(), "profile dir is created before spawn");
}

#[cfg(unix)]
#[test]
fn launch_true_returns_pid_and_keeps_profile() {
    let tmp = TempDir::new().expect("tmp");
    let profile = tmp.path().join("chrome-debug");
    let pid = launch("/bin/true", 9222, Some(&profile)).expect("spawn true");
    assert!(pid > 0);
    assert!(profile.is_dir());
}
