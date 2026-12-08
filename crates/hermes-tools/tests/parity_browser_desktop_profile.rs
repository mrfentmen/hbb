//! Parity oracles for `browser/desktop_profile.py` @ a6d60ed, mirroring
//! upstream `tests/browser/test_bot_desktop_browser.py` (dock/agent shared
//! identity, pinned profiles, tilde/relative resolution, devtools port, disk
//! cache cap) plus the finder-order flip and headless-shell rejection from
//! the module docstring. No browser, no network: executables are temp files,
//! the hermes home is overridden, and global seams stay behind a serial lock.

use hermes_constants::set_hermes_home_override;
use hermes_tools::browser_desktop_profile::{
    apparmor_flag_is_restricted, dock_argv, dock_exec_line, dock_launch, executable,
    finder_order, is_executable_file, is_headless_shell, profile_dir, quote_desktop_arg,
    reset_desktop_profile_seams_for_tests, resolve_executable, resolve_profile_dir,
    select_searched, set_executable_path_override, set_managed_executable_override,
    set_user_data_dir_override, shared_profile_args, system_executable_in, usable_explicit,
    which_in_path, CHROMIUM_SANDBOX_BYPASS_ARGS, DISK_CACHE_BYTES, SYSTEM_BROWSERS,
};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static TEST_LOCK: Mutex<()> = Mutex::new(());
const HOME: &str = "/hermes-home-dp1";

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("hermes_dp_{}_{}", std::process::id(), name))
}

fn fake_browser(dir: &Path, name: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let exe = dir.join(name);
    std::fs::write(&exe, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    exe.to_string_lossy().into_owned()
}

// Oracle: test_dock_and_agent_share_browser_identity (explicit exe + default
// profile land in dock_launch together).
#[test]
fn explicit_executable_and_default_profile_share_identity() {
    let _guard = TEST_LOCK.lock().unwrap();
    let _home = set_hermes_home_override(Some(HOME));
    reset_desktop_profile_seams_for_tests();
    let exe = fake_browser(&tmp("share"), "chrome");
    set_executable_path_override(&exe);
    set_user_data_dir_override("");
    let (dock_exe, dock_profile) = dock_launch().expect("explicit exe must resolve");
    assert_eq!(dock_exe, exe);
    assert_eq!(
        Path::new(&dock_profile),
        Path::new(HOME).join("bot-desktop").join("browser-profile")
    );
    assert_eq!(executable().as_deref(), Some(exe.as_str()));
    reset_desktop_profile_seams_for_tests();
}

// Oracle: test_user_pinned_profile_wins.
#[test]
fn pinned_absolute_profile_wins() {
    let _guard = TEST_LOCK.lock().unwrap();
    let _home = set_hermes_home_override(Some(HOME));
    reset_desktop_profile_seams_for_tests();
    let pinned = tmp("mine");
    set_user_data_dir_override(pinned.to_string_lossy().into_owned());
    assert_eq!(profile_dir(), pinned);
    reset_desktop_profile_seams_for_tests();
}

// Oracle: test_pinned_profile_honours_tilde_and_resolves_relative_paths.
#[test]
fn tilde_and_relative_pins_resolve_against_hermes_home() {
    let _home = set_hermes_home_override(Some(HOME));
    let user = tmp("user");
    let old_home = std::env::var("HOME").ok();
    std::env::set_var("HOME", &user);
    let got_tilde = resolve_profile_dir("~/pin", Path::new(HOME));
    assert_eq!(got_tilde, user.join("pin"));
    match old_home {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
    assert_eq!(
        resolve_profile_dir("pin", Path::new(HOME)),
        Path::new(HOME).join("pin")
    );
    assert_eq!(
        resolve_profile_dir("", Path::new(HOME)),
        Path::new(HOME).join("bot-desktop").join("browser-profile")
    );
}

// Oracle: test_dock_browser_advertises_a_devtools_port.
#[test]
fn dock_argv_advertises_devtools_port() {
    let argv = dock_argv("/opt/chrome", "/p/dir", Some(false));
    assert_eq!(argv[2], "--remote-debugging-port=0");
    assert!(argv.contains(&"--no-first-run".to_string()));
    assert!(argv.contains(&"--no-default-browser-check".to_string()));
}

// Oracle: test_dock_browser_caps_its_disk_cache.
#[test]
fn dock_argv_caps_disk_cache() {
    assert_eq!(DISK_CACHE_BYTES, 256 * 1024 * 1024);
    let argv = dock_argv("/opt/chrome", "/p/dir", Some(false));
    let cap = argv
        .iter()
        .find(|a| a.starts_with("--disk-cache-size="))
        .expect("cache cap flag present");
    let bytes: u64 = cap.split('=').nth(1).unwrap().parse().unwrap();
    assert!(bytes > 0 && bytes <= 512 * 1024 * 1024);
    assert!(argv.contains(&"--test-type".to_string()));
    assert_eq!(
        shared_profile_args(),
        [
            "--test-type".to_string(),
            format!("--disk-cache-size={DISK_CACHE_BYTES}")
        ]
    );
}

#[test]
fn sandbox_bypass_args_follow_explicit_policy() {
    let on = dock_argv("/opt/chrome", "/p/dir", Some(true));
    assert!(on.contains(&CHROMIUM_SANDBOX_BYPASS_ARGS[0].to_string()));
    assert!(on.contains(&CHROMIUM_SANDBOX_BYPASS_ARGS[1].to_string()));
    let off = dock_argv("/opt/chrome", "/p/dir", Some(false));
    assert!(!off.iter().any(|a| a == "--no-sandbox"));
}

// Module docstring: headless-shell binaries never win, however they arrive.
#[test]
fn headless_shell_binaries_never_win() {
    assert!(is_headless_shell("/x/chrome-headless-shell"));
    assert!(is_headless_shell("/x/Headless_Shell/wrap"));
    assert!(is_headless_shell("/x/headless_chrome"));
    assert!(!is_headless_shell("/opt/google/chrome"));
    let dir = tmp("headless");
    let shell = fake_browser(&dir, "chrome-headless-shell");
    let real = fake_browser(&dir, "chrome");
    assert_eq!(usable_explicit(&shell), None);
    assert_eq!(usable_explicit(&real), Some(real.clone()));
    assert_eq!(
        resolve_executable(&shell, Some(&real), None, true, false),
        Some(real)
    );
}

// Module docstring: non-root under an AppArmor userns lockdown flips the
// finder order so the distro browser wins over the bundle.
#[test]
fn finder_order_flips_for_locked_down_non_root() {
    assert_eq!(finder_order(true, true), ["managed", "system"]);
    assert_eq!(finder_order(true, false), ["managed", "system"]);
    assert_eq!(finder_order(false, false), ["managed", "system"]);
    assert_eq!(finder_order(false, true), ["system", "managed"]);
    assert_eq!(
        select_searched(Some("m"), Some("s"), false, true),
        Some("s".to_string())
    );
    assert_eq!(
        select_searched(Some("m"), Some("s"), true, false),
        Some("m".to_string())
    );
    assert_eq!(select_searched(None, None, true, false), None);
}

#[test]
fn explicit_beats_search_and_missing_means_none() {
    let dir = tmp("order");
    let real = fake_browser(&dir, "chrome");
    assert_eq!(
        resolve_executable(&real, Some("/other"), Some("/sys"), false, true),
        Some(real)
    );
    assert_eq!(resolve_executable("", None, None, true, false), None);
    assert_eq!(resolve_executable("   ", None, None, true, false), None);
}

// Non-executable and missing explicit paths fall through to the search.
#[test]
fn non_executable_explicit_falls_through() {
    let dir = tmp("noexec");
    std::fs::create_dir_all(&dir).unwrap();
    let plain = dir.join("chrome");
    std::fs::write(&plain, "x").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!is_executable_file(&plain.to_string_lossy()));
    }
    assert_eq!(
        resolve_executable(
            &plain.to_string_lossy(),
            Some("/managed"),
            None,
            true,
            false
        ),
        Some("/managed".to_string())
    );
}

#[test]
fn system_lookup_follows_path_order() {
    let a = tmp("which-a");
    let b = tmp("which-b");
    let exe_b = fake_browser(&b, "chromium");
    let path_env = format!("{}:{}", a.to_string_lossy(), b.to_string_lossy());
    assert_eq!(
        which_in_path("chromium", &path_env),
        Some(exe_b.clone())
    );
    assert_eq!(which_in_path("google-chrome", &path_env), None);
    assert_eq!(system_executable_in(&path_env), Some(exe_b));
    assert_eq!(system_executable_in("/nonexistent-dir-xyz"), None);
    assert_eq!(SYSTEM_BROWSERS.len(), 4);
}

// The dock's `.desktop` Exec= line quotes every word (Desktop Entry spec)
// and escapes `"`, `` ` ``, `$`, `\` with a doubled backslash.
#[test]
fn dock_exec_line_quotes_every_word() {
    let line = dock_exec_line("/opt/Google Chrome/chrome", "/p/my dir", Some(false));
    assert!(line.starts_with("Exec="));
    assert!(line.contains("\"/opt/Google Chrome/chrome\""));
    assert!(line.contains("\"--user-data-dir=/p/my dir\""));
    assert_eq!(quote_desktop_arg("a\"b`c$d\\e"), "\"a\\\\\"b\\\\`c\\\\$d\\\\\\\\e\"");
    assert_eq!(quote_desktop_arg("--test-type"), "\"--test-type\"");
}

#[test]
fn apparmor_flag_parses_exact_one() {
    assert!(apparmor_flag_is_restricted("1\n"));
    assert!(!apparmor_flag_is_restricted("0\n"));
    assert!(!apparmor_flag_is_restricted(""));
}

#[test]
fn managed_seam_feeds_search_behind_explicit() {
    let _guard = TEST_LOCK.lock().unwrap();
    let _home = set_hermes_home_override(Some(HOME));
    reset_desktop_profile_seams_for_tests();
    // Empty PATH makes the real system lookup miss, so the managed seam is
    // the only candidate. Serialized by TEST_LOCK like every seam test here.
    let old_path = std::env::var("PATH").ok();
    std::env::set_var("PATH", "/nonexistent-dir-xyz-dp");
    let dir = tmp("managed");
    let shell = fake_browser(&dir, "chrome-headless-shell");
    set_managed_executable_override(Some(shell));
    set_executable_path_override("");
    assert_eq!(executable(), None);
    let real = fake_browser(&dir, "chromium");
    set_managed_executable_override(Some(real.clone()));
    assert_eq!(executable(), Some(real));
    set_managed_executable_override(None);
    assert_eq!(executable(), None);
    match old_path {
        Some(p) => std::env::set_var("PATH", p),
        None => std::env::remove_var("PATH"),
    }
    reset_desktop_profile_seams_for_tests();
}
