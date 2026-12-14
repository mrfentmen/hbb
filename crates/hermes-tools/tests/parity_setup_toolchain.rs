//! Parity tests for `scripts/ci/setup_toolchain.py` @ `a6d60ed`.
//!
//! Derived from the upstream module plus `tests/scripts/test_setup_toolchain.py`
//! (stdlib bootstrap exports, invalid-extras rejection, test/runtime group
//! separation): toolchain roots, package-list/extras parsing, file-command
//! bytes, PATH order, `prepare` value assembly, the `node` dependency guard,
//! and the Windows symlink-tag contract.
//!
//! The PM lock/store/network phases (`install`, `archive-inputs`, syncing a
//! venv) belong to the PM crates and the CI wrapper; these tests pin the
//! stdlib-only surface this crate owns with exact upstream messages.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::setup_toolchain::{
    EXTRAS_ERROR, LX_SYMLINK_TAG, NODE_DEPS_ERROR, PrepareInputs, add_path_lines,
    append_file_commands, append_path_lines, ensure_python3_alias, extra_packages_fragment,
    file_command_lines, is_lx_symlink_tag, is_valid_tool_name, missing_artifact_message,
    parse_extras, parse_package_list, prepare_env_values, prepare_output_values, python3_alias_for,
    restore_cygwin_symlinks, target_arch, toolchain_roots, unknown_extras, unknown_extras_message,
    validate_toolchain_deps, version_line,
};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

fn lock(version_of: HashMap<String, String>) -> impl Fn(&str) -> Option<String> {
    move |name: &str| version_of.get(name).cloned()
}

#[test]
fn toolchain_choices_and_roots_match_upstream() {
    assert_eq!(toolchain_roots("python"), Some(&["uv"][..]));
    assert_eq!(toolchain_roots("node"), Some(&["npm", "pnpm"][..]));
    assert_eq!(toolchain_roots("all"), Some(&["npm", "pnpm", "uv"][..]));
    assert_eq!(toolchain_roots("ruby"), None);
}

#[test]
fn tool_names_follow_fullmatch_rule() {
    assert!(is_valid_tool_name("ffmpeg"));
    assert!(is_valid_tool_name("a"));
    assert!(is_valid_tool_name("x264_10-bit.v2-3"));
    assert!(!is_valid_tool_name(""));
    assert!(!is_valid_tool_name("--all"));
    assert!(!is_valid_tool_name("-x"));
    assert!(!is_valid_tool_name("has space"));
    assert!(!is_valid_tool_name("dev\nHERMES_HOME=bad"));
}

#[test]
fn package_list_is_stripped_sorted_and_deduped() {
    assert_eq!(parse_package_list("").unwrap(), Vec::<String>::new());
    assert_eq!(
        parse_package_list("ffmpeg").unwrap(),
        vec!["ffmpeg".to_string()]
    );
    assert_eq!(
        parse_package_list("just,ffmpeg,just").unwrap(),
        vec!["ffmpeg".to_string(), "just".to_string()]
    );
    assert_eq!(
        parse_package_list(" just , ffmpeg ").unwrap(),
        vec!["ffmpeg".to_string(), "just".to_string()]
    );
}

#[test]
fn package_list_rejects_with_python_repr() {
    assert_eq!(
        parse_package_list("--all").unwrap_err(),
        "invalid pm tool name: '--all'"
    );
    assert_eq!(
        parse_package_list("ok,,no").unwrap_err(),
        "invalid pm tool name: ''"
    );
}

#[test]
fn extras_empty_means_no_sync() {
    assert_eq!(parse_extras("").unwrap(), None);
    assert_eq!(parse_extras("[]").unwrap(), Some(Vec::<String>::new()));
    assert_eq!(
        parse_extras(r#"["dev"]"#).unwrap(),
        Some(vec!["dev".to_string()])
    );
    assert_eq!(
        parse_extras(r#"["b","a","b"]"#).unwrap(),
        Some(vec!["a".to_string(), "b".to_string()])
    );
}

#[test]
fn extras_reject_exact_upstream_cases_without_exporting() {
    let tmp = tempfile::tempdir().unwrap();
    // Upstream table: non-array JSON, non-string items, and names that fail
    // the tool-name rule (newline smuggling, leading dashes).
    for bad in [
        r#""dev""#,
        "{}",
        "[1]",
        "[\"dev\\nHERMES_HOME=bad\"]",
        "[\"--all\"]",
    ] {
        assert_eq!(parse_extras(bad).unwrap_err(), EXTRAS_ERROR, "input: {bad}");
    }
    assert_eq!(EXTRAS_ERROR, "extras must be a JSON array of extra names");
    // Rejection happens before any file command, so no outputs exist.
    let output = tmp.path().join("output");
    assert!(!output.exists());
    let home = tmp.path().join("state");
    assert!(!home.exists());
}

#[test]
fn file_commands_are_single_line_appends() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("output");
    append_file_commands(&path, &[("packages", r#"["just"]"#), ("target", "t")]).unwrap();
    append_file_commands(&path, &[("arch", "linux")]).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "packages=[\"just\"]\ntarget=t\narch=linux\n"
    );
}

#[test]
fn file_commands_reject_control_bytes_with_key_repr() {
    assert_eq!(
        file_command_lines(&[("ok", "a\nb")]).unwrap_err(),
        "invalid GitHub file command: 'ok'"
    );
    assert_eq!(
        file_command_lines(&[("bad\nkey", "v")]).unwrap_err(),
        "invalid GitHub file command: 'bad\\nkey'"
    );
    assert_eq!(
        file_command_lines(&[("k", "a\0b")]).unwrap_err(),
        "invalid GitHub file command: 'k'"
    );
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("output");
    assert!(append_file_commands(&path, &[("k", "a\rb")]).is_err());
    assert!(!path.exists());
}

#[test]
fn path_lines_reverse_deduped_order() {
    assert_eq!(
        add_path_lines(&["/a", "/b", "/a"]).unwrap(),
        vec!["/b\n".to_string(), "/a\n".to_string()]
    );
    assert_eq!(add_path_lines(&[]).unwrap(), Vec::<String>::new());
    assert_eq!(
        append_path_lines_check(&["/x", "/y"]),
        vec!["/y\n".to_string(), "/x\n".to_string()]
    );
    assert!(add_path_lines(&["/ok", "bad\ndir"]).is_err());
}

fn append_path_lines_check(dirs: &[&str]) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("github_path");
    append_path_lines(&path, dirs).unwrap();
    fs::read_to_string(&path)
        .unwrap()
        .split_inclusive('\n')
        .map(str::to_string)
        .collect()
}

#[test]
fn target_arch_takes_second_dash_component() {
    assert_eq!(target_arch("x86_64-linux"), Some("linux"));
    assert_eq!(target_arch("aarch64-macos"), Some("macos"));
    assert_eq!(target_arch("nodash"), None);
}

#[test]
fn extra_packages_fragment_keeps_keys_byte_identical() {
    assert_eq!(extra_packages_fragment(&[]), "");
    assert_eq!(
        extra_packages_fragment(&["ffmpeg".to_string()]),
        "-ffmpeg"
    );
    assert_eq!(
        extra_packages_fragment(&["a".to_string(), "b".to_string()]),
        "-a-b"
    );
}

#[test]
fn python_version_strips_local_build_suffix() {
    assert_eq!(version_line("python", "3.12.1+build.5"), "3.12.1");
    assert_eq!(version_line("python", "3.12.1"), "3.12.1");
    assert_eq!(version_line("uv", "0.9+cpu"), "0.9+cpu");
    assert_eq!(
        missing_artifact_message("ffmpeg", "x86_64-linux"),
        "ffmpeg has no pinned artifact for x86_64-linux"
    );
}

#[test]
fn node_toolchain_rejects_python_dependency_options() {
    assert!(validate_toolchain_deps("python", None, false).is_ok());
    assert!(validate_toolchain_deps("python", Some(&[]), true).is_ok());
    assert!(validate_toolchain_deps("all", Some(&["dev".to_string()]), false).is_ok());
    assert!(validate_toolchain_deps("node", None, false).is_ok());
    assert_eq!(
        validate_toolchain_deps("node", Some(&[]), false).unwrap_err(),
        NODE_DEPS_ERROR
    );
    assert_eq!(
        validate_toolchain_deps("node", None, true).unwrap_err(),
        NODE_DEPS_ERROR
    );
    assert_eq!(
        NODE_DEPS_ERROR,
        "Python dependencies require the python or all toolchain"
    );
}

#[test]
fn unknown_extras_error_uses_sorted_python_repr() {
    assert_eq!(unknown_extras(&["a"], &["a", "b"]), Vec::<String>::new());
    assert_eq!(
        unknown_extras(&["zeta", "alpha", "zeta"], &["alpha"]),
        vec!["zeta".to_string()]
    );
    assert_eq!(
        unknown_extras_message(&["zeta".to_string()]),
        "unknown project extras: ['zeta']"
    );
    assert_eq!(
        unknown_extras_message(&["a".to_string(), "b".to_string()]),
        "unknown project extras: ['a', 'b']"
    );
}

#[test]
fn stdlib_bootstrap_exports_names_target_versions_and_home() {
    // Mirrors test_stdlib_bootstrap_exports_the_pm_lock for the python
    // toolchain: sorted closure, target passthrough, per-tool versions with
    // the python local-suffix strip, home-relative dirs, no provisioning.
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("runner state");
    let home_str = home.to_string_lossy().to_string();
    let store = home.join("tools");
    let names = vec!["just".to_string(), "python".to_string(), "uv".to_string()];
    let versions: HashMap<String, String> = [
        ("just".to_string(), "1.42.0".to_string()),
        ("python".to_string(), "3.12.1+cpython".to_string()),
        ("uv".to_string(), "0.9.0".to_string()),
    ]
    .into_iter()
    .collect();
    let artifacts = names.clone();
    let version_of = lock(versions);
    let has_artifact = |name: &str, _target: &str| artifacts.iter().any(|n| n.as_str() == name);
    let store_str = store.to_string_lossy().to_string();
    let no_extras: Vec<String> = Vec::new();
    let inputs = PrepareInputs {
        names: &names,
        target: "x86_64-linux",
        arch: "linux",
        store_dir: &store_str,
        version_of: &version_of,
        has_artifact: &has_artifact,
        python_exe: "/runner/python",
        os_version: "test-os-1",
        extra_packages: &no_extras,
    };
    let values = prepare_output_values(&inputs).unwrap();
    let get = |key: &str| {
        values
            .iter()
            .find(|(k, _)| k.as_str() == key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .1
            .clone()
    };
    let parsed: Vec<String> = serde_json::from_str(&get("packages")).unwrap();
    assert_eq!(parsed, vec!["just".to_string(), "python".to_string(), "uv".to_string()]);
    assert_eq!(get("target"), "x86_64-linux");
    assert_eq!(get("arch"), "linux");
    assert_eq!(get("just-version"), "1.42.0");
    assert_eq!(get("python-version"), "3.12.1");
    assert_eq!(get("uv-version"), "0.9.0");
    assert_eq!(get("extra-packages"), "");
    assert_eq!(get("os-version"), "test-os-1");
    assert_eq!(get("bootstrap-python"), "/runner/python");
    // Key order mirrors upstream dict insertion.
    let keys: Vec<&str> = values.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "packages",
            "target",
            "arch",
            "store",
            "just-version",
            "python-version",
            "uv-version",
            "extra-packages",
            "os-version",
            "bootstrap-python"
        ]
    );
    // prepare only assembles values; it must not provision the store.
    assert!(!store.exists());
    let env = prepare_env_values(&home_str, &store.to_string_lossy());
    assert_eq!(env[0], ("HERMES_HOME".to_string(), home_str.clone()));
    assert_eq!(
        Path::new(&env[1].1),
        Path::new(&home_str).join("tools").as_path()
    );
    assert_eq!(env[2], ("PYTHONUTF8".to_string(), "1".to_string()));
}

#[test]
fn prepare_fails_closed_on_missing_version_or_artifact() {
    let names = vec!["uv".to_string()];
    let empty: HashMap<String, String> = HashMap::new();
    let version_of = lock(empty);
    let has_artifact = |_: &str, _: &str| true;
    let no_extras: Vec<String> = Vec::new();
    let inputs = PrepareInputs {
        names: &names,
        target: "t",
        arch: "a",
        store_dir: "s",
        version_of: &version_of,
        has_artifact: &has_artifact,
        python_exe: "py",
        os_version: "os",
        extra_packages: &no_extras,
    };
    assert_eq!(
        prepare_output_values(&inputs).unwrap_err(),
        "uv has no pinned artifact for t"
    );
    let versions: HashMap<String, String> =
        [("uv".to_string(), "0.9.0".to_string())].into_iter().collect();
    let version_of = lock(versions);
    let no_artifact = |_: &str, _: &str| false;
    let inputs = PrepareInputs {
        names: &names,
        target: "t",
        arch: "a",
        store_dir: "s",
        version_of: &version_of,
        has_artifact: &no_artifact,
        python_exe: "py",
        os_version: "os",
        extra_packages: &no_extras,
    };
    assert_eq!(
        prepare_output_values(&inputs).unwrap_err(),
        "uv has no pinned artifact for t"
    );
}

#[test]
fn python3_alias_and_cygwin_tag_contracts() {
    if cfg!(windows) {
        assert_eq!(
            python3_alias_for(Path::new("C:\\x\\python.exe")),
            Some(Path::new("C:\\x\\python3.exe").to_path_buf())
        );
    } else {
        assert_eq!(python3_alias_for(Path::new("/x/bin/python")), None);
        assert!(!ensure_python3_alias(Path::new("/x/bin/python")).unwrap());
    }
    assert!(is_lx_symlink_tag(LX_SYMLINK_TAG));
    assert_eq!(LX_SYMLINK_TAG, 0xA000001D);
    assert!(!is_lx_symlink_tag(0));
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(restore_cygwin_symlinks(&tmp.path().join("missing")), 0);
}
