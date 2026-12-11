//! Parity oracles for `scripts/ci/python_packages.py` @ a6d60ed (41 LOC).
//! Upstream ships no dedicated test for this script; the oracle is the
//! source itself. These tests mirror it branch by branch: argv split at the
//! first `--`, the two `argparse` failures, the filtered child env, the
//! `GITHUB_ENV`/`GITHUB_PATH` line validation, and the Windows-only alias.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_scripts_ci_python_packages

use hermes_tools::scripts_ci_python_packages::{
    DANGLING_SEPARATOR_MESSAGE, MISSING_REQUIREMENTS_MESSAGE, SplitError, bin_dir, command_env,
    export_values, file_command_line, path_sep, python3_alias_path, ready_message, split_argv,
    validate_path_entry, venv_dir,
};
use std::collections::HashMap;
use std::path::Path;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[test]
fn splits_requirements_and_command_at_first_separator() {
    let (requirements, command) = split_argv(&args(&["ruff==0.4.0", "mypy", "--", "--version"]))
        .expect("split");
    assert_eq!(requirements, args(&["ruff==0.4.0", "mypy"]));
    assert_eq!(command, Some(args(&["--version"])));
}

#[test]
fn no_separator_means_export_path_with_all_requirements() {
    let (requirements, command) = split_argv(&args(&["ruff==0.4.0"])).expect("split");
    assert_eq!(requirements, args(&["ruff==0.4.0"]));
    assert_eq!(command, None);
}

#[test]
fn empty_argv_fails_like_nargs_plus() {
    let err = split_argv(&[]).expect_err("requirements required");
    assert_eq!(err, SplitError::MissingRequirements);
    assert_eq!(err.message(), MISSING_REQUIREMENTS_MESSAGE);
    assert_eq!(err.to_string(), MISSING_REQUIREMENTS_MESSAGE);
}

#[test]
fn separator_alone_has_no_requirements() {
    let err = split_argv(&args(&["--"])).expect_err("requirements required");
    assert_eq!(err, SplitError::MissingRequirements);
}

#[test]
fn dangling_separator_fails_with_upstream_text() {
    let err = split_argv(&args(&["ruff==0.4.0", "--"])).expect_err("command required");
    assert_eq!(err, SplitError::DanglingSeparator);
    assert_eq!(err.message(), DANGLING_SEPARATOR_MESSAGE);
    assert_eq!(err.to_string(), "-- requires a Python command");
}

#[test]
fn first_separator_wins() {
    let (requirements, command) =
        split_argv(&args(&["ruff", "--", "prog", "--", "--version"])).expect("split");
    assert_eq!(requirements, args(&["ruff"]));
    assert_eq!(command, Some(args(&["prog", "--", "--version"])));
}

#[test]
fn command_env_filters_sets_and_prepends() {
    let python = Path::new("/tmp/ci-tools/venv/bin/python");
    let mut current = HashMap::new();
    current.insert("PYTHONHOME".to_string(), "/stale".to_string());
    current.insert("VIRTUAL_ENV".to_string(), "/stale-venv".to_string());
    current.insert("PATH".to_string(), "/usr/bin".to_string());
    current.insert("CI".to_string(), "true".to_string());
    let env = command_env(python, &current).expect("env");
    assert_eq!(env.get("PYTHONHOME"), None);
    assert_eq!(
        env.get("HERMES_PYTHON").map(String::as_str),
        Some("/tmp/ci-tools/venv/bin/python")
    );
    assert_eq!(
        env.get("VIRTUAL_ENV").map(String::as_str),
        Some("/tmp/ci-tools/venv")
    );
    let sep = path_sep().to_string();
    assert_eq!(
        env.get("PATH").map(String::as_str),
        Some(format!("/tmp/ci-tools/venv/bin{sep}/usr/bin").as_str())
    );
    assert_eq!(env.get("CI").map(String::as_str), Some("true"));
}

#[test]
fn command_env_without_path_keeps_upstream_trailing_sep() {
    let python = Path::new("/tmp/ci-tools/venv/bin/python");
    let env = command_env(python, &HashMap::new()).expect("env");
    let sep = path_sep().to_string();
    assert_eq!(
        env.get("PATH").map(String::as_str),
        Some(format!("/tmp/ci-tools/venv/bin{sep}").as_str())
    );
}

#[test]
fn bin_venv_export_and_ready_message_agree() {
    let python = Path::new("/tmp/ci-tools/venv/bin/python");
    assert_eq!(bin_dir(python), Some(Path::new("/tmp/ci-tools/venv/bin")));
    assert_eq!(venv_dir(python), Some(Path::new("/tmp/ci-tools/venv")));
    let (key, venv) = export_values(python).expect("exports");
    assert_eq!(key, "/tmp/ci-tools/venv/bin/python");
    assert_eq!(venv, "/tmp/ci-tools/venv");
    assert_eq!(
        ready_message(python),
        "CI tools ready: /tmp/ci-tools/venv/bin/python"
    );
}

#[test]
fn venv_dir_without_two_parents_is_none() {
    assert_eq!(venv_dir(Path::new("python")), None);
    assert_eq!(command_env(Path::new("python"), &HashMap::new()), None);
}

#[test]
fn file_command_line_accepts_plain_and_rejects_controls() {
    assert_eq!(
        file_command_line("HERMES_PYTHON", "/tmp/x/bin/python").expect("line"),
        "HERMES_PYTHON=/tmp/x/bin/python\n"
    );
    for bad in ["a\rb", "a\nb", "a\0b"] {
        let err = file_command_line(bad, "v").expect_err("bad key");
        assert_eq!(err.to_string(), format!("invalid GitHub file command: '{bad}'"));
        let err = file_command_line("K", bad).expect_err("bad value");
        assert_eq!(err.to_string(), "invalid GitHub file command: 'K'");
    }
}

#[test]
fn path_entry_rejects_controls() {
    validate_path_entry("/tmp/x/bin").expect("plain dir");
    for bad in ["/tmp/a\rb", "/tmp/a\nb", "/tmp/a\0b"] {
        let err = validate_path_entry(bad).expect_err("bad dir");
        assert_eq!(err.to_string(), "invalid PATH directory");
    }
}

#[test]
fn alias_path_matches_platform() {
    let alias = python3_alias_path(Path::new("/tmp/venv/bin/python"));
    if cfg!(windows) {
        assert_eq!(alias, Some(Path::new("/tmp/venv/bin/python3.exe").to_path_buf()));
    } else {
        assert_eq!(alias, None);
    }
}
