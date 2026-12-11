//! Parity oracles for `tools/computer_use/cua_backend_driver.py` @ a6d60ed.
//!
//! Upstream oracles: `tests/computer_use/test_cua_no_overlay.py` (overlay
//! flag, support probe, manifest-command probe), `test_cua_wsl_manifest_path.py`
//! (DrvFS translation), `test_cua_pm_selection.py` (passive PM lookup, no
//! install), `test_cua_spawn_env_sanitization.py` (manifest discovery shape).
//! Process spawn and config policy are seams here (hooks); tests drive them
//! with explicit hooks behind one lock — globals are process-wide.

use hermes_tools::computer_use_cua_backend_driver::{
    auto_detect_no_overlay_with, clear_supports_no_overlay_cache, cua_driver_binary_available,
    cua_driver_install_hint, cua_driver_runtime_contract_status, cua_driver_supports_no_overlay,
    cua_driver_update_check, driver_json, has_path_separator, json_object, mcp_args_with_overlay_flag,
    manifest_contract_reason, resolve_cua_driver_cmd, resolve_mcp_invocation,
    set_driver_run_hook, set_no_overlay_hook, set_pm_cua_driver_hook, valid_mcp_args,
    wsl_windows_path_to_posix_with, DriverOutput,
};
use serde_json::json;
use std::sync::{Arc, Mutex};

static LOCK: Mutex<()> = Mutex::new(());

fn driver_output(returncode: i32, stdout: &str) -> DriverOutput {
    DriverOutput {
        returncode,
        stdout: stdout.to_string(),
        stderr: String::new(),
    }
}

fn reset_hooks() {
    set_driver_run_hook(None);
    set_no_overlay_hook(None);
    set_pm_cua_driver_hook(None);
    clear_supports_no_overlay_cache();
}

#[test]
fn json_object_accepts_only_objects() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        json_object(r#"{"a": 1}"#),
        Some(json!({"a": 1})),
        "object stdout parses"
    );
    assert_eq!(json_object("[1, 2]"), None, "array stdout is not an object");
    assert_eq!(json_object("\"x\""), None, "string stdout is not an object");
    assert_eq!(json_object("not json"), None, "unparseable stdout is None");
    assert_eq!(json_object(""), None, "empty stdout is None");
}

#[test]
fn valid_mcp_args_shape() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        valid_mcp_args(&json!({"args": ["mcp"]})),
        Some(vec!["mcp".to_string()]),
        "string list passes"
    );
    assert_eq!(
        valid_mcp_args(&json!({"args": []})),
        Some(vec![]),
        "empty list passes (possibly-empty)"
    );
    assert_eq!(valid_mcp_args(&json!({})), None, "missing args is None");
    assert_eq!(
        valid_mcp_args(&json!({"args": "mcp"})),
        None,
        "non-list args is None"
    );
    assert_eq!(
        valid_mcp_args(&json!({"args": ["mcp", 1]})),
        None,
        "mixed list is None"
    );
    assert_eq!(valid_mcp_args(&json!([])), None, "non-dict invocation is None");
}

#[test]
fn path_separator_is_host_shaped() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!has_path_separator("cua-driver"), "bare name has no separator");
    assert!(has_path_separator("a/b"), "forward slash separates");
    #[cfg(windows)]
    assert!(has_path_separator(r"a\b"), "backslash separates on Windows");
    #[cfg(not(windows))]
    assert!(
        !has_path_separator(r"a\b"),
        "backslash is not a separator on POSIX (upstream os.sep)"
    );
}

#[test]
fn wsl_windows_path_translates_only_in_wsl() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        wsl_windows_path_to_posix_with(
            r"C:\Users\Fernando\AppData\Local\cua-driver\cua-driver.exe",
            true
        ),
        "/mnt/c/Users/Fernando/AppData/Local/cua-driver/cua-driver.exe",
        "Windows manifest command maps to DrvFS in WSL"
    );
    assert_eq!(
        wsl_windows_path_to_posix_with(
            r"C:\Users\Fernando\AppData\Local\cua-driver\cua-driver.exe",
            false
        ),
        r"C:\Users\Fernando\AppData\Local\cua-driver\cua-driver.exe",
        "non-WSL hosts keep the Windows path"
    );
    assert_eq!(
        wsl_windows_path_to_posix_with("/opt/cua-driver", true),
        "/opt/cua-driver",
        "POSIX paths pass through in WSL"
    );
    assert_eq!(
        wsl_windows_path_to_posix_with("relative/path", true),
        "relative/path",
        "non-absolute passes through"
    );
}

#[test]
fn auto_detect_no_overlay_matrix() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // WSL always suppresses the overlay (headless/WSL2 branch).
    assert!(auto_detect_no_overlay_with(true));
    #[cfg(not(target_os = "linux"))]
    {
        assert_eq!(
            auto_detect_no_overlay_with(false),
            cfg!(target_os = "macos"),
            "off Linux: macOS on, Windows off (upstream sys.platform branch)"
        );
    }
}

#[test]
fn resolve_override_prefers_explicit_path() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    let dir = std::env::temp_dir().join(format!("hermes-cua-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let bin = dir.join("cua-driver");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").expect("fake driver");
        let mut perms = std::fs::metadata(&bin).expect("meta").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&bin, perms).expect("chmod");
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&bin, "fake").expect("fake driver");
    }
    let old_path = std::env::var_os("PATH");
    let mut paths = vec![dir.clone()];
    if let Some(previous) = old_path.clone() {
        paths.extend(std::env::split_paths(&previous));
    }
    let joined = std::env::join_paths(paths).expect("join PATH");
    std::env::set_var("PATH", &joined);
    std::env::remove_var("HERMES_CUA_DRIVER_CMD");

    assert_eq!(
        resolve_cua_driver_cmd(Some(bin.to_string_lossy().as_ref())),
        Some(bin.to_string_lossy().into_owned()),
        "explicit path-bearing override wins without PATH lookup loss"
    );
    assert_eq!(
        resolve_cua_driver_cmd(Some("/nonexistent/cua-driver-xyz")),
        None,
        "missing explicit binary resolves to None"
    );

    if let Some(previous) = old_path {
        std::env::set_var("PATH", previous);
    } else {
        std::env::remove_var("PATH");
    }
    std::fs::remove_dir_all(&dir).ok();
    reset_hooks();
}

#[test]
fn resolve_falls_back_to_pm_hook_and_stays_passive() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    std::env::remove_var("HERMES_CUA_DRIVER_CMD");
    assert_eq!(
        resolve_cua_driver_cmd(None),
        None,
        "no override and no PM hook selects nothing (never installs)"
    );
    set_pm_cua_driver_hook(Some(Arc::new(|| Some("/opt/pm/cua-driver".to_string()))));
    assert_eq!(
        resolve_cua_driver_cmd(None),
        Some("/opt/pm/cua-driver".to_string()),
        "PM pin supplies the binary"
    );
    assert!(cua_driver_binary_available(), "PM hook makes a driver available");
    reset_hooks();
}

#[test]
fn install_hint_text() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        cua_driver_install_hint(),
        "cua-driver is not installed. Install the pinned driver with:\n  hermes computer-use install\nOr run `hermes tools` and enable the Computer Use toolset to install it automatically.",
        "hint text is byte-identical to upstream"
    );
}

#[test]
fn overlay_flag_needs_policy_and_probe() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    let args = vec!["mcp".to_string()];
    set_no_overlay_hook(Some(Arc::new(|| true)));
    set_driver_run_hook(Some(Arc::new(|_, _, _| {
        Some(driver_output(0, "--no-overlay in help"))
    })));
    assert_eq!(
        mcp_args_with_overlay_flag(&args, "cua-driver"),
        vec!["mcp".to_string(), "--no-overlay".to_string()],
        "appended when enabled and supported"
    );
    assert_eq!(args, vec!["mcp".to_string()], "input list is not mutated");

    set_no_overlay_hook(Some(Arc::new(|| false)));
    clear_supports_no_overlay_cache();
    assert_eq!(
        mcp_args_with_overlay_flag(&args, "cua-driver"),
        vec!["mcp".to_string()],
        "disabled policy keeps args bare"
    );

    set_no_overlay_hook(Some(Arc::new(|| true)));
    set_driver_run_hook(Some(Arc::new(|_, _, _| Some(driver_output(0, "no flags here")))));
    clear_supports_no_overlay_cache();
    assert_eq!(
        mcp_args_with_overlay_flag(&args, "cua-driver"),
        vec!["mcp".to_string()],
        "unsupported driver keeps args bare (older drivers reject the flag)"
    );
    reset_hooks();
}

#[test]
fn support_probe_reads_help_text() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    set_driver_run_hook(Some(Arc::new(|_, _, _| {
        Some(driver_output(0, "Usage: cua-driver\n  --no-overlay  Disable cursor overlay\n"))
    })));
    assert!(cua_driver_supports_no_overlay("cua-driver"), "help mentions flag");
    reset_hooks();
}

#[test]
fn manifest_command_drives_invocation() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    let manifest =
        json!({"mcp_invocation": {"command": "/opt/relocated/cua-driver", "args": ["mcp"]}})
            .to_string();
    set_driver_run_hook(Some(Arc::new(move |_, args, _| {
        if args.len() == 1 && args[0] == "manifest" {
            Some(driver_output(0, &manifest))
        } else {
            Some(driver_output(0, "--no-overlay"))
        }
    })));
    set_no_overlay_hook(Some(Arc::new(|| true)));
    let (command, args) = resolve_mcp_invocation("/usr/bin/cua-driver");
    assert_eq!(command, "/opt/relocated/cua-driver", "relocated manifest command wins");
    assert!(args.contains(&"--no-overlay".to_string()), "overlay flag probed on the relocated binary");
    reset_hooks();
}

#[test]
fn invocation_falls_back_without_manifest() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    set_driver_run_hook(Some(Arc::new(|_, _, _| None)));
    set_no_overlay_hook(Some(Arc::new(|| false)));
    let (command, args) = resolve_mcp_invocation("cua-driver");
    assert_eq!(command, "cua-driver", "failed discovery keeps the input command");
    assert_eq!(args, vec!["mcp".to_string()], "failed discovery keeps [mcp]");
    reset_hooks();
}

#[test]
fn driver_json_gate() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    set_driver_run_hook(Some(Arc::new(|_, _, _| Some(driver_output(0, r#"{"ok": true}"#)))));
    assert_eq!(driver_json("cua-driver", &["manifest"], 6.0), Some(json!({"ok": true})));
    set_driver_run_hook(Some(Arc::new(|_, _, _| Some(driver_output(1, r#"{"ok": true}"#)))));
    assert_eq!(driver_json("cua-driver", &["manifest"], 6.0), None, "non-zero exit is None");
    set_driver_run_hook(Some(Arc::new(|_, _, _| Some(driver_output(0, "[1]")))));
    assert_eq!(driver_json("cua-driver", &["manifest"], 6.0), None, "non-object is None");
    set_driver_run_hook(Some(Arc::new(|_, _, _| Some(driver_output(0, "  ")))));
    assert_eq!(driver_json("cua-driver", &["manifest"], 6.0), None, "empty stdout is None");
    reset_hooks();
}

fn passing_manifest() -> serde_json::Value {
    json!({
        "binary_version": "0.20.1",
        "mcp_invocation": {"command": "/opt/cua-driver", "args": ["mcp"]},
        "subcommands": [
            {"name": "mcp", "args": [{"name": "--socket"}, {"name": "--grant"}]},
            {"name": "serve", "args": [
                {"name": "--socket"}, {"name": "--permission-mode"},
                {"name": "--capability-manifest"}, {"name": "--approve-capability-manifest"},
                {"name": "--embedded"}
            ]},
            {"name": "stop", "args": [{"name": "--socket"}]}
        ]
    })
}

#[test]
fn contract_reason_gates() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        manifest_contract_reason(None),
        "driver manifest is missing or invalid",
        "missing manifest"
    );
    assert_eq!(
        manifest_contract_reason(Some(&json!({}))),
        "driver manifest does not report a semantic version",
        "missing version"
    );
    assert_eq!(
        manifest_contract_reason(Some(&json!({"binary_version": "0.19.9",
            "mcp_invocation": {"command": "c", "args": ["mcp"]}}))),
        "Hermes computer use requires cua-driver 0.20.0 or newer",
        "version floor 0.20.0"
    );
    assert_eq!(
        manifest_contract_reason(Some(&json!({"binary_version": "v0.20.0",
            "mcp_invocation": {"command": "c", "args": "mcp"}}))),
        "driver manifest does not provide an MCP launch command",
        "MCP launch command required"
    );
    let missing_grant = json!({
        "binary_version": "0.20.0",
        "mcp_invocation": {"command": "c", "args": ["mcp"]},
        "subcommands": [{"name": "mcp", "args": [{"name": "--socket"}]}]
    });
    assert_eq!(
        manifest_contract_reason(Some(&missing_grant)),
        "driver manifest is missing: mcp --grant, serve --approve-capability-manifest, serve --capability-manifest, serve --embedded, serve --permission-mode, serve --socket, stop --socket",
        "missing flags list in verb order with sorted flags"
    );
    assert_eq!(
        manifest_contract_reason(Some(&passing_manifest())),
        "",
        "passing manifest reports no reason"
    );
}

#[test]
fn runtime_contract_status_paths() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hooks();
    std::env::remove_var("HERMES_CUA_DRIVER_CMD");
    let old_path = std::env::var_os("PATH");
    std::env::set_var("PATH", "/nonexistent-path-xyz");
    let missing = cua_driver_runtime_contract_status(None);
    assert!(!missing.ready, "no driver is not ready");
    assert_eq!(missing.reason, "cua-driver is not installed");
    assert_eq!(missing.binary, None);
    assert_eq!(missing.version, None);
    if let Some(previous) = old_path {
        std::env::set_var("PATH", previous);
    } else {
        std::env::remove_var("PATH");
    }

    let manifest = passing_manifest().to_string();
    set_driver_run_hook(Some(Arc::new(move |_, _, _| Some(driver_output(0, &manifest)))));
    let ready = cua_driver_runtime_contract_status(Some("/opt/cua-driver"));
    assert!(ready.ready, "valid 0.20 manifest is ready: {}", ready.reason);
    assert_eq!(ready.binary, Some("/opt/cua-driver".to_string()));
    assert_eq!(ready.version, Some("0.20.1".to_string()));
    assert_eq!(ready.reason, "");

    set_driver_run_hook(Some(Arc::new(|_, _, _| {
        Some(DriverOutput { returncode: 1, stdout: String::new(), stderr: "boom failed".to_string() })
    })));
    let failed = cua_driver_runtime_contract_status(Some("/opt/cua-driver"));
    assert!(!failed.ready, "non-zero manifest is not ready");
    assert_eq!(failed.reason, "boom failed", "last stderr line surfaces (200-char cap)");
    reset_hooks();
}

#[test]
fn update_check_is_retired() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(cua_driver_update_check(), None, "release polling is retired; PM owns the pin");
}
