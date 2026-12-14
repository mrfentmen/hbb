//! Parity oracles for `scripts/ci/desktop_commands.py` @ a6d60ed.
//! Upstream has no direct unit test (covered only by the
//! `desktop-bundled-release.yml` invocations); every assertion below pins
//! the observable contract of `export_commands`, `file_commands`, and
//! `add_path` line for line.

use std::fs;
use std::path::Path;

use hermes_tools::desktop_commands::{
    append_file_commands, append_path_directories, commands_dir, ensure_commands_alias, env_entries,
    export_commands, path_directories, tool_dir, DesktopCommandsError,
};

#[test]
fn env_entries_match_upstream_keys_values_and_order() {
    let entries = env_entries(
        Path::new("/w/cache/tools/bin/python"),
        Path::new("/w/cache/tools/bin/node"),
        Path::new("/w/job"),
        Path::new("/w/pcache"),
    );
    let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "HERMES_PYTHON",
            "HERMES_NODE",
            "HERMES_HOME",
            "HERMES_RUNTIME_DIR",
            "PYTHONUTF8",
            "PYTHONDONTWRITEBYTECODE"
        ]
    );
    let get = |k: &str| entries.iter().find(|(key, _)| key == k).unwrap().1.clone();
    assert_eq!(get("HERMES_PYTHON"), "/w/cache/tools/bin/python");
    assert_eq!(get("HERMES_NODE"), "/w/cache/tools/bin/node");
    assert_eq!(get("HERMES_HOME"), "/w/job/hermes-home");
    assert_eq!(get("HERMES_RUNTIME_DIR"), "/w/pcache/tools");
    assert_eq!(get("PYTHONUTF8"), "1");
    assert_eq!(get("PYTHONDONTWRITEBYTECODE"), "1");
}

#[test]
fn tool_dir_matches_pathlib_parent_semantics() {
    assert_eq!(tool_dir(Path::new("/a/b/python")), "/a/b");
    assert_eq!(tool_dir(Path::new("python")), ".");
}

#[test]
fn posix_directories_lead_with_commands_windows_does_not() {
    let posix = path_directories(
        Path::new("/t/bin/python"),
        Path::new("/t/bin/node"),
        Path::new("/job"),
        false,
    );
    assert_eq!(posix, vec!["/job/commands", "/t/bin", "/t/bin"]);
    let win = path_directories(
        Path::new("C:/t/python.exe"),
        Path::new("C:/t/node.exe"),
        Path::new("C:/job"),
        true,
    );
    assert_eq!(win.len(), 2);
    assert!(!win.iter().any(|d| d.ends_with("commands")));
}

#[test]
fn file_commands_appends_key_equals_value_lines() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("env");
    append_file_commands(
        &file,
        &[("A".to_string(), "1".to_string()), ("B".to_string(), "x=y".to_string())],
    )
    .unwrap();
    append_file_commands(&file, &[("C".to_string(), "3".to_string())]).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "A=1\nB=x=y\nC=3\n");
}

#[test]
fn file_commands_reject_newline_and_nul() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("env");
    let bad = append_file_commands(&file, &[("K".to_string(), "a\nB=c".to_string())]);
    assert!(matches!(bad, Err(DesktopCommandsError::InvalidFileCommand(_))));
    let bad_key = append_file_commands(&file, &[("K\nX".to_string(), "v".to_string())]);
    assert!(matches!(bad_key, Err(DesktopCommandsError::InvalidFileCommand(_))));
    let bad_nul = append_file_commands(&file, &[("K".to_string(), "a\0b".to_string())]);
    assert!(matches!(bad_nul, Err(DesktopCommandsError::InvalidFileCommand(_))));
    assert!(!file.exists());
}

#[test]
fn path_file_dedupes_then_reverses_for_runner_prepend() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("path");
    append_path_directories(&file, &["a".to_string(), "b".to_string(), "a".to_string()]).unwrap();
    // Upstream writes reversed unique order; the runner prepends each line,
    // restoring a,b.
    assert_eq!(fs::read_to_string(&file).unwrap(), "b\na\n");
}

#[test]
fn path_file_rejects_line_break_characters() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("path");
    assert!(matches!(
        append_path_directories(&file, &["a\nb".to_string()]),
        Err(DesktopCommandsError::InvalidPathDirectory)
    ));
    assert!(!file.exists());
}

#[test]
fn posix_alias_points_at_verified_python_and_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("job");
    let python = dir.path().join("python-bin");
    fs::write(&python, b"x").unwrap();
    let first = ensure_commands_alias(&work, &python, false).unwrap().unwrap();
    assert_eq!(first, commands_dir(&work));
    let alias = first.join("python");
    assert_eq!(fs::read_link(&alias).unwrap(), python);
    // Second export replaces the alias instead of failing.
    let python2 = dir.path().join("python2");
    fs::write(&python2, b"y").unwrap();
    ensure_commands_alias(&work, &python2, false).unwrap();
    assert_eq!(fs::read_link(&alias).unwrap(), python2);
}

#[test]
fn symlinked_commands_dir_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("job");
    fs::create_dir_all(&work).unwrap();
    let target = dir.path().join("real");
    fs::create_dir_all(&target).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, work.join("commands")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&target, work.join("commands")).unwrap();
    let err = ensure_commands_alias(&work, &target.join("python"), false).unwrap_err();
    assert!(matches!(err, DesktopCommandsError::CommandsSymlink));
}

#[test]
fn windows_mode_skips_commands_dir() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("job");
    assert_eq!(ensure_commands_alias(&work, Path::new("C:/t/python.exe"), true).unwrap(), None);
    assert!(!work.join("commands").exists());
}

#[test]
fn export_commands_writes_env_then_path_with_alias_first() {
    let dir = tempfile::tempdir().unwrap();
    let tools = dir.path().join("tools-bin");
    fs::create_dir_all(&tools).unwrap();
    let python = tools.join("python");
    let node = tools.join("node");
    fs::write(&python, b"p").unwrap();
    fs::write(&node, b"n").unwrap();
    let work = dir.path().join("job");
    let cache = dir.path().join("pcache");
    fs::create_dir_all(&work).unwrap();
    let env = dir.path().join("GITHUB_ENV");
    let path = dir.path().join("GITHUB_PATH");
    let exported = export_commands(&python, &node, &work, &cache, false, &env, &path).unwrap();
    let env_text = fs::read_to_string(&env).unwrap();
    assert!(env_text.contains(&format!("HERMES_PYTHON={}\n", python.display())));
    assert!(env_text.contains("PYTHONUTF8=1\nPYTHONDONTWRITEBYTECODE=1\n"));
    assert_eq!(exported.path_directories[0], work.join("commands").to_string_lossy());
    assert_eq!(fs::read_to_string(&path).unwrap().lines().next().unwrap(), tools.to_string_lossy());
    assert_eq!(fs::read_link(work.join("commands").join("python")).unwrap(), python);
}
