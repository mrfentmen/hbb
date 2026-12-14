//! Parity oracles for `scripts/termux/validate_installed.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_termux_update_refusal.py` (run
//! decoding/strictness plus the installed-identity refusal gate) read
//! line-by-line against the 151-line source. Child execution, pty smoke,
//! and ffmpeg decode stay caller-owned; every pure gate below is pinned
//! with real temp dirs and files (agent execution disabled, checks
//! deferred to CI).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use hermes_tools::termux_validate_installed::{
    acp_path, app_dir, argv_line, build_wheels_argv, chat_help_argv, check_returncode,
    cli_check_argv, decode_strict, expected_update_message, ffmpeg_argv, is_commit_build,
    is_valid_silence_wav, launcher_path, ld_library_path, load_native_wheels, native_wheels_path,
    node_bin, npm_cli, parse_native_wheels, pm_check_argv, prefix_relative, refusal_marker,
    ripgrep_bin, silence_output, strip_ansi_escapes, tui_argv, tui_is_ready, tui_output_is_ready,
    update_argv, validate_update_refusal, validation_env, version_argv, APT_UPDATE_COMMAND,
    APT_UPDATE_REFUSAL_OK, CLI_IMPORT_CHECK, COMMIT_BUILD_UPDATE_MESSAGE,
    COMMIT_BUILD_UPDATE_REFUSAL_OK, INSTALLED_BUNDLE_VALIDATION_OK, PM_CHECK, RUN_TIMEOUT_SECS,
    TUI_COLS, TUI_ROWS, TUI_SETUP_SCREEN_OK, TUI_TIMEOUT_SECS, UPDATE_TIMEOUT_SECS,
    CompletedProcess, RunError,
};

fn completed(code: i32, stdout: &str, stderr: &str) -> CompletedProcess {
    CompletedProcess {
        argv: vec!["hermes".to_string(), "update".to_string()],
        returncode: code,
        stdout: stdout.to_string(),
        stderr: stderr.to_string(),
    }
}

fn write_stamp(dir: &Path, source: &str) {
    let root = dir.join("app");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("install-stamp.json"),
        format!(
            "{{\"source\":{:?},\"distribution\":\"apt-termux\",\"payload\":\"runtime\",\"updateMechanism\":\"external\",\"commit\":{:?},\"tag\":null}}",
            source,
            "a".repeat(40)
        ),
    )
    .unwrap();
}

#[test]
fn argv_line_uses_plus_join() {
    let argv = vec!["/bin/hermes".to_string(), "--version".to_string()];
    assert_eq!(argv_line(&argv), "+ /bin/hermes --version");
}

#[test]
fn decode_strict_preserves_utf8_and_rejects_lone_byte() {
    // Upstream forces encoding="utf-8" even under an ascii locale fallback.
    let message = "café 東京\n";
    assert_eq!(decode_strict(message.as_bytes()).unwrap(), message);
    assert!(matches!(
        decode_strict(&[0xFF]),
        Err(RunError::Utf8(_))
    ));
}

#[test]
fn check_returncode_preserves_stdout_on_failure() {
    // Mirrors test_validator_child_decodes_utf8...: exit 7 keeps stdout.
    let ok = completed(0, "café 東京\n", "");
    assert!(check_returncode(&ok).is_ok());
    let failed = completed(7, "café 東京\n", "");
    match check_returncode(&failed).expect_err("exit 7 fails") {
        RunError::Exit { code, stdout, .. } => {
            assert_eq!(code, 7);
            assert_eq!(stdout, "café 東京\n");
        }
        other => panic!("wrong error: {other}"),
    }
}

#[test]
fn strip_ansi_removes_csi_and_keeps_text() {
    let raw = b"\x1b[1;32mSetup Required\x1b[0m run /model now";
    let plain = strip_ansi_escapes(raw);
    assert_eq!(plain, b"Setup Required run /model now");
    // Incomplete sequence is left in place.
    let partial = b"\x1b[1";
    assert_eq!(strip_ansi_escapes(partial), partial);
}

#[test]
fn tui_ready_requires_both_markers() {
    assert!(tui_is_ready(b"Setup Required ... /model"));
    assert!(!tui_is_ready(b"Setup Required only"));
    assert!(!tui_is_ready(b"/model only"));
    assert!(!tui_is_ready(b"unrelated"));
    let colored = b"\x1b[36mSetup Required\x1b[0m \x1b[1m/model\x1b[0m";
    assert!(tui_output_is_ready(colored));
    assert!(!tui_output_is_ready(b"booting"));
    assert_eq!(TUI_ROWS, 40);
    assert_eq!(TUI_COLS, 120);
    assert_eq!(TUI_TIMEOUT_SECS, 90);
    assert_eq!(TUI_SETUP_SCREEN_OK, "TUI_SETUP_SCREEN_OK");
}

#[test]
fn validate_accepts_real_cli_refusal_for_both_identities() {
    // bundle identity: "pkg upgrade hermes-agent", exit 2.
    let bundle = completed(2, "✗ sealed\n  pkg upgrade hermes-agent\n", "");
    assert_eq!(
        validate_update_refusal(&bundle, false).unwrap(),
        APT_UPDATE_REFUSAL_OK
    );
    // commit-build identity: full COMMIT_BUILD_UPDATE_MESSAGE, exit 2.
    let commit = completed(2, COMMIT_BUILD_UPDATE_MESSAGE, "");
    assert_eq!(
        validate_update_refusal(&commit, true).unwrap(),
        COMMIT_BUILD_UPDATE_REFUSAL_OK
    );
    // stderr counts too (upstream checks stdout + stderr).
    let split = completed(2, "prefix ", "pkg upgrade hermes-agent suffix");
    assert_eq!(validate_update_refusal(&split, false).unwrap(), APT_UPDATE_REFUSAL_OK);
    assert_eq!(expected_update_message(false), APT_UPDATE_COMMAND);
    assert_eq!(
        expected_update_message(true),
        COMMIT_BUILD_UPDATE_MESSAGE
    );
    assert_eq!(refusal_marker(false), APT_UPDATE_REFUSAL_OK);
    assert_eq!(refusal_marker(true), COMMIT_BUILD_UPDATE_REFUSAL_OK);
}

#[test]
fn validate_rejects_wrong_refusal_or_exit_status() {
    // From test_validator_rejects_wrong_refusal_or_exit_status: each shape fails.
    let expected_bundle = "pkg upgrade hermes-agent";
    let expected_commit = COMMIT_BUILD_UPDATE_MESSAGE;
    let other_bundle = COMMIT_BUILD_UPDATE_MESSAGE;
    let other_commit = "pkg upgrade hermes-agent";
    for (status, message, is_commit) in [
        (0, expected_bundle, false),
        (1, expected_bundle, false),
        (2, other_bundle, false),
        (2, "unrelated startup failure", false),
        (0, expected_commit, true),
        (1, expected_commit, true),
        (2, other_commit, true),
        (2, "unrelated startup failure", true),
    ] {
        let result = completed(status, message, "");
        let err = validate_update_refusal(&result, is_commit).expect_err("must reject");
        assert!(
            err.to_string().starts_with("wrong updater refusal"),
            "got: {err}"
        );
        assert!(err.to_string().contains(&status.to_string()));
    }
}

#[test]
fn commit_build_reads_install_stamp_tolerantly() {
    let dir = tempfile::tempdir().unwrap();
    // bundle source is not a commit build.
    write_stamp(dir.path(), "bundle");
    assert!(!is_commit_build(&dir.path().join("app")));
    // commit-build source is.
    write_stamp(dir.path(), "commit-build");
    assert!(is_commit_build(&dir.path().join("app")));
    // Missing stamp is not a commit build.
    assert!(!is_commit_build(&dir.path().join("absent")));
    // Malformed stamp degrades to false, never panics.
    let bad = dir.path().join("bad");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join("install-stamp.json"), b"{not json").unwrap();
    assert!(!is_commit_build(&bad));
    // BOM-prefixed stamp still parses.
    let bom = dir.path().join("bom");
    fs::create_dir_all(&bom).unwrap();
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(br#"{"source":"commit-build"}"#);
    fs::write(bom.join("install-stamp.json"), bytes).unwrap();
    assert!(is_commit_build(&bom));
}

#[test]
fn native_wheels_parse_strips_bom_and_requires_strings() {
    assert_eq!(
        parse_native_wheels("\u{FEFF}[\"a\", \"b\"]").unwrap(),
        vec!["a".to_string(), "b".to_string()]
    );
    assert!(parse_native_wheels("[]").unwrap().is_empty());
    assert!(parse_native_wheels("{\"a\":1}").is_err());
    assert!(parse_native_wheels("[1]").is_err());
    assert!(parse_native_wheels("not json").is_err());
    // File read mirrors the utf-8-sig load.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native-wheels.json");
    fs::write(&path, "\u{FEFF}[\"n1\"]").unwrap();
    assert_eq!(
        load_native_wheels(&path).unwrap(),
        vec!["n1".to_string()]
    );
    let _ = native_wheels_path(Path::new("/root"));
}

#[test]
fn validation_env_matches_upstream_layout() {
    let prefix = Path::new("/data/data/com.termux/files/usr");
    let home = Path::new("/tmp/proof");
    let env = validation_env(prefix, home);
    assert_eq!(
        env.get("PREFIX").unwrap(),
        "/data/data/com.termux/files/usr"
    );
    assert_eq!(env.get("HOME").unwrap(), "/tmp/proof");
    assert_eq!(env.get("HERMES_HOME").unwrap(), "/tmp/proof/state");
    assert_eq!(
        env.get("PATH").unwrap(),
        "/data/data/com.termux/files/usr/bin"
    );
    assert_eq!(env.get("TERM").unwrap(), "xterm-256color");
    assert_eq!(env.get("LANG").unwrap(), "C.UTF-8");
    let ld = env.get("LD_LIBRARY_PATH").unwrap();
    let parts: Vec<&str> = ld.split(':').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts[0].ends_with("tools/node/data/data/com.termux/files/usr/lib"));
    assert!(parts[1].ends_with("tools/ffmpeg/data/data/com.termux/files/usr/lib"));
    assert!(parts[2].ends_with("runtime-libs/lib"));
    assert_eq!(
        env.get("HERMES_RUNTIME_DIR").unwrap(),
        "/data/data/com.termux/files/usr/lib/hermes-agent/tools"
    );
    assert_eq!(
        env.get("PYTHONPATH").unwrap(),
        "/data/data/com.termux/files/usr/lib/hermes-agent/app"
    );
    assert_eq!(
        env.get("PYTHONPYCACHEPREFIX").unwrap(),
        "/tmp/proof/pycache"
    );
    // Helper agrees with the env value.
    let root = Path::new("/data/data/com.termux/files/usr/lib/hermes-agent");
    let rel = prefix_relative(prefix);
    assert_eq!(rel, Path::new("data/data/com.termux/files/usr"));
    assert_eq!(ld_library_path(root, &rel), *ld);
    // Empty env map type-checks the runner seam.
    let empty: BTreeMap<String, String> = BTreeMap::new();
    assert!(empty.is_empty());
}

#[test]
fn path_helpers_join_without_canonicalization() {
    let prefix = Path::new("/prefix");
    let root = Path::new("/prefix/lib/hermes-agent");
    assert_eq!(
        hermes_tools::termux_validate_installed::install_root(prefix),
        root
    );
    assert_eq!(launcher_path(prefix), Path::new("/prefix/bin/hermes"));
    assert_eq!(acp_path(prefix), Path::new("/prefix/bin/hermes-acp"));
    assert_eq!(
        hermes_tools::termux_validate_installed::venv_python(root),
        Path::new("/prefix/lib/hermes-agent/venv/bin/python")
    );
    let rel = Path::new("data/data/com.termux/files/usr");
    assert_eq!(
        node_bin(root, rel),
        root.join("tools/node").join(rel).join("bin/node")
    );
    assert_eq!(
        npm_cli(root),
        root.join("tools/npm/lib/node_modules/npm/bin/npm-cli.js")
    );
    assert_eq!(
        ripgrep_bin(root),
        root.join("tools/ripgrep/rg")
    );
    assert_eq!(app_dir(root), root.join("app"));
    assert_eq!(silence_output(Path::new("/home")), Path::new("/home/silence.wav"));
}

#[test]
fn argv_builders_match_upstream_exactly() {
    let launcher = Path::new("/prefix/bin/hermes");
    let python = Path::new("/root/venv/bin/python");
    let root = Path::new("/root");
    assert_eq!(
        version_argv(launcher),
        vec!["/prefix/bin/hermes".to_string(), "--version".to_string()]
    );
    assert_eq!(
        chat_help_argv(launcher),
        vec![
            "/prefix/bin/hermes".to_string(),
            "chat".to_string(),
            "--help".to_string()
        ]
    );
    assert_eq!(
        tui_argv(launcher),
        vec!["/prefix/bin/hermes".to_string(), "--tui".to_string()]
    );
    assert_eq!(
        update_argv(launcher),
        vec!["/prefix/bin/hermes".to_string(), "update".to_string()]
    );
    assert_eq!(
        cli_check_argv(python),
        vec![
            "/root/venv/bin/python".to_string(),
            "-c".to_string(),
            CLI_IMPORT_CHECK.to_string()
        ]
    );
    assert!(CLI_IMPORT_CHECK.contains("assert detect_install_method() == 'apt'"));
    assert!(CLI_IMPORT_CHECK.contains("print('CLI_AND_STDLIB_IMPORTS_OK')"));
    assert_eq!(
        pm_check_argv(python),
        vec![
            "/root/venv/bin/python".to_string(),
            "-c".to_string(),
            PM_CHECK.to_string()
        ]
    );
    assert!(PM_CHECK.contains("print('PM_RUNTIME_TOOLS_OK')"));
    let script = root.join("app/scripts/termux/build_wheels.py");
    let natives = vec!["a".to_string(), "b".to_string()];
    assert_eq!(
        build_wheels_argv(python, &script, &natives),
        vec![
            "/root/venv/bin/python".to_string(),
            "/root/app/scripts/termux/build_wheels.py".to_string(),
            "--import-modules".to_string(),
            "a".to_string(),
            "b".to_string(),
        ]
    );
    let ffmpeg = Path::new("/root/tools/ffmpeg/bin/ffmpeg");
    let out = Path::new("/home/silence.wav");
    assert_eq!(
        ffmpeg_argv(ffmpeg, out),
        vec![
            "/root/tools/ffmpeg/bin/ffmpeg".to_string(),
            "-hide_banner".to_string(),
            "-f".to_string(),
            "lavfi".to_string(),
            "-i".to_string(),
            "anullsrc=r=16000:cl=mono".to_string(),
            "-t".to_string(),
            "0.1".to_string(),
            "/home/silence.wav".to_string(),
        ]
    );
    assert_eq!(RUN_TIMEOUT_SECS, 90);
    assert_eq!(UPDATE_TIMEOUT_SECS, 60);
    assert_eq!(INSTALLED_BUNDLE_VALIDATION_OK, "INSTALLED_BUNDLE_VALIDATION_OK");
}

#[test]
fn silence_wav_gate_needs_frames_at_16k() {
    assert!(is_valid_silence_wav(1600, 16000));
    assert!(!is_valid_silence_wav(0, 16000));
    assert!(!is_valid_silence_wav(1600, 44100));
    assert!(!is_valid_silence_wav(0, 0));
}
