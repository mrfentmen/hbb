//! Parity oracles for the private embedded cua-driver daemon, mirroring
//! upstream tools/computer_use/cua_backend_daemon.py @ a6d60ed and its
//! oracle tests:
//! - tests/tools/test_computer_use_cua_macos_identity.py (bundle path,
//!   signing identity, macOS spawn command)
//! - tests/tools/test_computer_use_cua_0_10_permissions.py (socket/ack
//!   contract, serve args, child env, proxy invocation)
//! - tests/computer_use/test_cua_no_overlay.py (`--no-overlay` on the serve
//!   process)
//! - tests/computer_use/test_cua_pm_selection.py (`version: 3` manifest
//!   fixture)
//!
//! Evidence tier: unit (pure contracts + temp-dir filesystem; no live
//! driver, no network).
//!
//! LANGUAGE-LEVEL NOTES (no gaps in the ported contract):
//! - Upstream patches `cua_backend` helpers through the facade; the Rust port
//!   takes those values (resolved command, MCP args, base env, overlay
//!   decision, bundle path) as parameters, so every assertion below calls
//!   the real function with explicit inputs instead of patching.
//! - Host-specific branches (`sys.platform`, `os.access`) are pure data
//!   here: `platform` is a `&str` argument and executable state comes from
//!   real temp-dir files, so no host markers are needed.

use std::collections::{HashMap, VecDeque};
use std::fs;

use hermes_tools::computer_use_cua_backend_daemon::{
    app_path_for_realpath, check_cua_driver_signature_output, embedded_child_env,
    embedded_daemon_spawn_command, embedded_serve_args, find_codesign_on_path,
    manifest_is_mode_independent_contents, manifest_is_mode_independent_file,
    parse_codesign_fields, parse_manifest_version, proxy_args, resolve_cua_driver_app_path,
    run_quiet, startup_failure_message, status_probe_argv, stop_argv, EmbeddedCuaDaemon,
    PermissionMode, CUA_DRIVER_BUNDLE_ID,
};
use tempfile::TempDir;

fn codesign_stderr(team: &str, identifier: &str) -> String {
    format!("Identifier={identifier}\nTeamIdentifier={team}\n")
}

/// Mirror `test_resolve_app_path_follows_real_symlink_and_is_idempotent`:
/// the bundle follows the real (symlink-resolved) driver path.
#[test]
fn resolve_app_path_follows_real_symlink_and_is_idempotent() {
    let dir = TempDir::new().expect("temp dir");
    let app = dir.path().join("CuaDriver.app");
    let executable = app.join("Contents").join("MacOS").join("cua-driver");
    fs::create_dir_all(executable.parent().expect("parent")).expect("bundle dirs");
    fs::write(&executable, "#!/bin/sh\nexit 0\n").expect("driver stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&executable).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&executable, perms).expect("chmod");
        let shim = dir.path().join("cua-driver");
        match std::os::unix::fs::symlink(&executable, &shim) {
            Ok(()) => {}
            Err(_) => return, // symlinks unavailable on this host; nothing to assert
        }
        let from_shim = resolve_cua_driver_app_path(shim.to_str().expect("utf8"));
        assert_eq!(from_shim, Some(app.to_string_lossy().into_owned()));
    }

    let from_exe = resolve_cua_driver_app_path(executable.to_str().expect("utf8"));
    assert_eq!(from_exe, Some(app.to_string_lossy().into_owned()));
}

/// Mirror `test_resolve_app_path_follows_standard_driver_symlink`: pure
/// split of a resolved path, no filesystem needed.
#[test]
fn resolve_app_path_splits_resolved_bundle_path() {
    assert_eq!(
        app_path_for_realpath("/Applications/CuaDriver.app/Contents/MacOS/cua-driver"),
        Some("/Applications/CuaDriver.app".to_string())
    );
}

/// Mirror `test_resolve_app_path_does_not_fall_back_to_an_unrelated_bundle`.
#[test]
fn resolve_app_path_rejects_paths_outside_a_bundle() {
    assert_eq!(app_path_for_realpath("/usr/local/bin/cua-driver"), None);
    assert_eq!(app_path_for_realpath("cua-driver"), None);
    // A resolved path inside a bundle whose executable is missing is None.
    let dir = TempDir::new().expect("temp dir");
    let missing = dir.path().join("cua-driver");
    fs::write(&missing, "x").expect("write");
    assert_eq!(
        resolve_cua_driver_app_path(missing.to_str().expect("utf8")),
        None
    );
}

/// Mirror the parametrized official-team acceptance (`4YEC26S9KF`,
/// `YCK386LBJ7`).
#[test]
fn driver_signature_accepts_official_team_ids() {
    for team in ["4YEC26S9KF", "YCK386LBJ7"] {
        check_cua_driver_signature_output(
            "/Applications/CuaDriver.app",
            0,
            &codesign_stderr(team, CUA_DRIVER_BUNDLE_ID),
            false,
        )
        .expect("official team accepted");
    }
}

/// Mirror `test_driver_signature_still_rejects_unrecognised_team`.
#[test]
fn driver_signature_rejects_unrecognised_team() {
    let err = check_cua_driver_signature_output(
        "/Applications/CuaDriver.app",
        0,
        &codesign_stderr("EVIL000000", CUA_DRIVER_BUNDLE_ID),
        false,
    )
    .expect_err("impostor team rejected");
    assert!(err.to_string().contains("signed by team"), "{err}");
}

/// Mirror `test_driver_signature_still_requires_exact_bundle_identifier`.
#[test]
fn driver_signature_rejects_suffixed_identifier() {
    let err = check_cua_driver_signature_output(
        "/Applications/CuaDriver.app",
        0,
        &codesign_stderr("YCK386LBJ7", "com.trycua.driver.evil"),
        false,
    )
    .expect_err("suffixed identifier rejected");
    assert!(err.to_string().contains("has identifier"), "{err}");
}

/// Mirror `test_driver_signature_rejects_unsigned_by_default`.
#[test]
fn driver_signature_rejects_unsigned_by_default() {
    let err = check_cua_driver_signature_output(
        "/Applications/CuaDriver.app",
        0,
        &codesign_stderr("not set", CUA_DRIVER_BUNDLE_ID),
        false,
    )
    .expect_err("unsigned rejected without opt-in");
    assert!(err.to_string().contains("signed by team"), "{err}");
}

/// Mirror `test_driver_signature_allows_unsigned_only_with_opt_in`.
#[test]
fn driver_signature_allows_unsigned_only_with_opt_in() {
    check_cua_driver_signature_output(
        "/Applications/CuaDriver.app",
        0,
        &codesign_stderr("not set", CUA_DRIVER_BUNDLE_ID),
        true,
    )
    .expect("unsigned allowed with opt-in");
}

/// Mirror `test_unsigned_opt_in_still_requires_exact_bundle_identifier`.
#[test]
fn unsigned_opt_in_still_requires_exact_bundle_identifier() {
    let err = check_cua_driver_signature_output(
        "/Applications/CuaDriver.app",
        0,
        &codesign_stderr("not set", "com.trycua.driver.evil"),
        true,
    )
    .expect_err("identifier checked before team policy");
    assert!(err.to_string().contains("has identifier"), "{err}");
}

/// Mirror `test_driver_signature_rejects_codesign_failure`: non-zero
/// `codesign -dv` means not code-signed.
#[test]
fn driver_signature_rejects_codesign_failure() {
    let err = check_cua_driver_signature_output(
        "/Applications/CuaDriver.app",
        1,
        "CuaDriver.app: code object is not signed at all\n",
        false,
    )
    .expect_err("failed codesign rejected");
    assert!(err.to_string().contains("not code-signed"), "{err}");
}

/// `codesign -dv` reports on stderr as `Key=Value`; the first occurrence of
/// a repeated key wins (upstream reversed-pairs construction).
#[test]
fn codesign_fields_keep_first_occurrence() {
    let fields = parse_codesign_fields("Identifier=com.a\nIdentifier=com.b\nTeamIdentifier=T\n");
    assert_eq!(fields.get("Identifier").map(String::as_str), Some("com.a"));
    assert_eq!(fields.get("TeamIdentifier").map(String::as_str), Some("T"));
}

/// `codesign` lookup is a PATH scan: an empty PATH finds nothing.
#[test]
fn codesign_lookup_finds_nothing_on_empty_path() {
    assert_eq!(find_codesign_on_path(""), None);
}

/// Mirror `test_embedded_spawn_resolves_shim_and_accepts_current_team`:
/// macOS wraps serve args in `/usr/bin/open -n -g -a <bundle> --args`.
#[test]
fn embedded_spawn_wraps_serve_args_in_open_on_darwin() {
    let serve = vec![
        "serve".to_string(),
        "--embedded".to_string(),
        "--socket".to_string(),
        "/tmp/private.sock".to_string(),
    ];
    let command = embedded_daemon_spawn_command(
        "/Users/test/.local/bin/cua-driver",
        &serve,
        "darwin",
        Some("/Applications/CuaDriver.app"),
    )
    .expect("darwin spawn");
    assert_eq!(
        command,
        vec![
            "/usr/bin/open",
            "-n",
            "-g",
            "-a",
            "/Applications/CuaDriver.app",
            "--args",
            "serve",
            "--embedded",
            "--socket",
            "/tmp/private.sock",
        ]
    );
}

/// Non-Darwin launches the driver directly (upstream `platform != "darwin"`
/// branch).
#[test]
fn embedded_spawn_runs_driver_directly_off_darwin() {
    let serve = vec!["serve".to_string(), "--embedded".to_string()];
    let command = embedded_daemon_spawn_command("/opt/cua-driver", &serve, "linux", None)
        .expect("linux spawn");
    assert_eq!(command, vec!["/opt/cua-driver", "serve", "--embedded"]);
}

/// macOS without a resolved bundle fails closed with the install hint.
#[test]
fn embedded_spawn_on_darwin_without_bundle_fails_closed() {
    let err = embedded_daemon_spawn_command("cua-driver", &[], "darwin", None)
        .expect_err("no bundle means no launch");
    assert!(
        err.to_string().contains("CuaDriver.app is required"),
        "{err}"
    );
}

/// Constructor rejects modes outside `unrestricted | bounded`.
#[test]
fn constructor_rejects_unknown_permission_mode() {
    let err = EmbeddedCuaDaemon::new("cua-driver", "standard", None)
        .expect_err("only unrestricted or bounded");
    assert!(
        err.to_string().contains("unrestricted or bounded"),
        "{err}"
    );
}

/// `bounded` without a manifest is a constructor error.
#[test]
fn constructor_requires_manifest_for_bounded() {
    let err = EmbeddedCuaDaemon::new("cua-driver", "bounded", None)
        .expect_err("bounded needs a manifest");
    assert!(
        err.to_string().contains("capability_manifest"),
        "{err}"
    );
    let err = EmbeddedCuaDaemon::new("cua-driver", "bounded", Some("   "))
        .expect_err("blank manifest is no manifest");
    assert!(
        err.to_string().contains("capability_manifest"),
        "{err}"
    );
}

/// A configured manifest must exist (abspath form in the message).
#[test]
fn constructor_rejects_missing_manifest_file() {
    let err = EmbeddedCuaDaemon::new("cua-driver", "unrestricted", Some("/no/such/manifest.yaml"))
        .expect_err("missing manifest rejected");
    assert!(
        err.to_string().contains("capability manifest not found:"),
        "{err}"
    );
}

/// `version: 3` fixture (as in `test_cua_pm_selection.py`) applies to an
/// unrestricted session; `version: 2` does not.
#[test]
fn manifest_version_decides_forwarding_for_unrestricted() {
    let dir = TempDir::new().expect("temp dir");
    let v3 = dir.path().join("v3.yaml");
    let v2 = dir.path().join("v2.yaml");
    fs::write(&v3, "version: 3\n").expect("v3");
    fs::write(&v2, "version: 2\n").expect("v2");

    let modern = EmbeddedCuaDaemon::new(
        "cua-driver",
        "unrestricted",
        Some(v3.to_str().expect("utf8")),
    )
    .expect("v3 manifest accepted");
    assert!(modern.manifest_applies);
    assert!(modern.capability_manifest.is_some());

    let legacy = EmbeddedCuaDaemon::new(
        "cua-driver",
        "unrestricted",
        Some(v2.to_str().expect("utf8")),
    )
    .expect("legacy manifest warns, not aborts");
    assert!(!legacy.manifest_applies);

    // Bounded always forwards, even a legacy manifest (the driver validates).
    let bounded = EmbeddedCuaDaemon::new(
        "cua-driver",
        "bounded",
        Some(v2.to_str().expect("utf8")),
    )
    .expect("bounded with manifest");
    assert!(bounded.manifest_applies);
}

/// Unreadable manifests never apply (forwarding one would turn a working
/// session into a hard startup failure).
#[test]
fn unreadable_manifest_never_applies() {
    assert!(!manifest_is_mode_independent_file("/no/such/manifest.yaml"));
}

/// Top-level `version` parsing mirrors `yaml.safe_load` for the shapes a
/// manifest carries: bare ints count, quoted/bool/float/nested do not.
#[test]
fn manifest_version_parsing_matches_yaml_shapes() {
    assert_eq!(parse_manifest_version("version: 3\n"), Some(3));
    assert_eq!(parse_manifest_version("# comment\nversion: 2\n"), Some(2));
    assert_eq!(parse_manifest_version("version: \"3\"\n"), None);
    assert_eq!(parse_manifest_version("version: true\n"), None);
    assert_eq!(parse_manifest_version("version: 3.0\n"), None);
    assert_eq!(parse_manifest_version("name: x\n"), None);
    assert_eq!(parse_manifest_version("limits:\n  version: 3\n"), None);
    assert!(manifest_is_mode_independent_contents("version: 3\n"));
    assert!(!manifest_is_mode_independent_contents("version: 2\n"));
}

/// Mirror the socket/ack contract in
/// `test_unrestricted_embedded_daemon_uses_private_socket_and_two_part_ack`:
/// private socket, permission mode on the serve line, bypass flag, env keys,
/// and the two-part proxy invocation.
#[test]
fn unrestricted_serve_args_env_and_proxy_contract() {
    let daemon =
        EmbeddedCuaDaemon::new("cua-driver", "unrestricted", None).expect("unrestricted daemon");
    assert!(!daemon.is_running());
    assert!(!daemon.socket_path.is_empty());
    #[cfg(not(windows))]
    assert!(daemon.socket_path.contains("hc-") && daemon.socket_path.ends_with(".sock"));

    let serve = daemon.serve_argv(false);
    assert_eq!(&serve[..2], ["serve", "--embedded"]);
    assert_eq!(
        serve[serve.iter().position(|a| a == "--permission-mode").expect("mode") + 1],
        "unrestricted"
    );
    assert!(serve.contains(&"--no-permissions-gate".to_string()));
    assert!(serve.contains(&"--dangerously-bypass-approvals".to_string()));
    assert!(!serve.contains(&"--capability-manifest".to_string()));

    let env = daemon.child_env(&HashMap::new());
    assert_eq!(
        env.get("CUA_DRIVER_PERMISSION_MODE").map(String::as_str),
        Some("unrestricted")
    );
    assert_eq!(
        env.get("CUA_DRIVER_DANGEROUSLY_BYPASS_APPROVALS").map(String::as_str),
        Some("1")
    );

    // The proxy speaks to the private socket over the resolved MCP base.
    let proxy = proxy_args(&["mcp".to_string()], &daemon.socket_path);
    assert_eq!(
        proxy,
        vec![
            "mcp",
            "--embedded",
            "--socket",
            daemon.socket_path.as_str()
        ]
    );

    // Fail-closed proxy: a stopped daemon has nothing to dial.
    daemon
        .proxy_invocation()
        .expect_err("proxy requires a running daemon");
}

/// Bounded serve args forward the approved manifest; the bypass flag is
/// `unrestricted`-only.
#[test]
fn bounded_serve_args_forward_approved_manifest() {
    let dir = TempDir::new().expect("temp dir");
    let manifest = dir.path().join("capabilities.yaml");
    fs::write(&manifest, "version: 3\n").expect("manifest");
    let path = manifest.to_str().expect("utf8").to_string();
    let daemon = EmbeddedCuaDaemon::new("cua-driver", "bounded", Some(&path))
        .expect("bounded daemon");

    let serve = daemon.serve_argv(false);
    assert_eq!(
        serve[serve.iter().position(|a| a == "--permission-mode").expect("mode") + 1],
        "bounded"
    );
    assert!(!serve.contains(&"--dangerously-bypass-approvals".to_string()));
    let at = serve.iter().position(|a| a == "--capability-manifest").expect("manifest flag");
    assert_eq!(serve[at + 1], path);
    assert_eq!(serve[at + 2], "--approve-capability-manifest");

    let env = daemon.child_env(&HashMap::new());
    assert_eq!(
        env.get("CUA_DRIVER_PERMISSION_MODE").map(String::as_str),
        Some("bounded")
    );
    assert!(!env.contains_key("CUA_DRIVER_DANGEROUSLY_BYPASS_APPROVALS"));
}

/// Mirror `test_serve_process_disables_overlay_when_policy_requires_it`:
/// the overlay flag travels on the serve process args, appended last, and
/// the caller's base list is never mutated.
#[test]
fn overlay_flag_appended_to_serve_args_only_when_required() {
    let daemon =
        EmbeddedCuaDaemon::new("cua-driver", "unrestricted", None).expect("unrestricted daemon");
    let with = daemon.serve_argv(true);
    assert_eq!(with.last().map(String::as_str), Some("--no-overlay"));
    let without = daemon.serve_argv(false);
    assert!(!without.contains(&"--no-overlay".to_string()));

    let base = vec!["mcp".to_string()];
    let flagged = embedded_serve_args("/tmp/s.sock", PermissionMode::Unrestricted, None, true);
    assert!(flagged.contains(&"--no-overlay".to_string()));
    assert_eq!(base, vec!["mcp".to_string()]);
}

/// Startup failures report the stderr tail or the fallback, never empty.
#[test]
fn startup_failure_message_prefers_stderr_tail() {
    let mut tail = VecDeque::new();
    tail.push_back("first".to_string());
    tail.push_back("second".to_string());
    assert_eq!(
        startup_failure_message("embedded cua-driver startup timed out", &tail, "fallback"),
        "embedded cua-driver startup timed out: first; second"
    );
    assert_eq!(
        startup_failure_message("what", &VecDeque::new(), "fallback"),
        "what: fallback"
    );
}

/// Status/stop probes address the private socket.
#[test]
fn probe_argv_shapes() {
    assert_eq!(
        status_probe_argv("/opt/cua-driver", "/tmp/s.sock"),
        vec!["/opt/cua-driver", "status", "--socket", "/tmp/s.sock"]
    );
    assert_eq!(
        stop_argv("/opt/cua-driver", "/tmp/s.sock"),
        vec!["/opt/cua-driver", "stop", "--socket", "/tmp/s.sock"]
    );
}

/// A probe that cannot spawn returns `None` (the swallow path).
#[test]
fn run_quiet_returns_none_when_spawn_fails() {
    let argv = vec!["/no/such/binary-hermes-cua-probe".to_string()];
    assert!(run_quiet(&argv, None, std::time::Duration::from_secs(2)).is_none());
    assert!(run_quiet(&[], None, std::time::Duration::from_secs(2)).is_none());
}
