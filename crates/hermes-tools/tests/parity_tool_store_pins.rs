//! Parity oracles for `scripts/tool_store_pins.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_tool_store_pins.py` — a complete
//! store at this checkout's pins shares (exit 0 + printed python
//! major.minor); each breakage (setup uv missing / non-executable,
//! ripgrep or just binary non-executable, stale node env) refuses (exit 1);
//! the check stays read-only (no heal, no re-record, no `.corrupt`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hermes_tools::tool_store_pins::{
    binary_usable, installed_at_pin, is_valid_entry_name, load_facts_strict, pinned_python_minor,
    resolve_env, selected_row, setup_uv_path, setup_uv_usable, tool_pin_shareable, FactRow,
    ToolPinCheck,
};

fn fact(entry: &str, version: &str, env: serde_json::Value) -> FactRow {
    FactRow {
        entry: entry.to_string(),
        version: version.to_string(),
        env,
        target: Some("linux-x64".to_string()),
        artifacts: Some(vec!["a".repeat(64)]),
    }
}

fn write_executable(path: &Path) -> PathBuf {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, b"#!/bin/sh\n").expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    path.to_path_buf()
}

#[test]
fn setup_uv_path_uses_os_arch_and_exe_on_windows() {
    let store = Path::new("/store");
    assert_eq!(
        setup_uv_path(store, "linux-x64", "0.13.5"),
        PathBuf::from("/store/uv-0.13.5-linux-x64/uv")
    );
    assert_eq!(
        setup_uv_path(store, "darwin-arm64", "0.13.5"),
        PathBuf::from("/store/uv-0.13.5-darwin-arm64/uv")
    );
    // musl/bionic suffixes collapse to os-arch, matching "-".join(target.split("-")[:2]).
    assert_eq!(
        setup_uv_path(store, "linux-x64-musl", "0.13.5"),
        PathBuf::from("/store/uv-0.13.5-linux-x64/uv")
    );
    assert_eq!(
        setup_uv_path(store, "win32-x64", "0.13.5"),
        PathBuf::from("/store/uv-0.13.5-win32-x64/uv.exe")
    );
}

#[test]
fn python_minor_strips_build_suffix() {
    // Lock pins `3.14.9+20261021`; the script prints `3.14`.
    assert_eq!(pinned_python_minor(Some("3.14.9+20261021")), Some("3.14".to_string()));
    assert_eq!(pinned_python_minor(Some("3.12.1")), Some("3.12".to_string()));
    assert_eq!(pinned_python_minor(None), None);
    assert_eq!(pinned_python_minor(Some("")), None);
}

#[test]
fn entry_names_must_be_single_components() {
    assert!(is_valid_entry_name("pm-ripgrep-1.2-linux-x64"));
    for bad in ["", ".", "..", "a/b", "a\\b", "a:b", "fetch-abc/def"] {
        assert!(!is_valid_entry_name(bad), "must reject {bad:?}");
    }
}

#[test]
fn resolve_env_substitutes_store_token() {
    let env = serde_json::json!({"PATH": ["{{store}}/bin"], "FLAG": "x"});
    let resolved = resolve_env(&env, "/store");
    assert_eq!(resolved, serde_json::json!({"PATH": ["/store/bin"], "FLAG": "x"}));
}

#[test]
fn strict_facts_missing_file_is_empty_but_corrupt_is_unreadable() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Missing file: upstream `_read` returns empty even in strict mode.
    let missing = dir.path().join("facts.json");
    assert!(load_facts_strict(&missing).expect("missing").is_empty());
    // Corrupt content: strict mode raises — the gate treats it as "do not share".
    let corrupt = dir.path().join("corrupt.json");
    std::fs::write(&corrupt, b"{not json").expect("write");
    assert!(load_facts_strict(&corrupt).is_err());
    // Wrong schema or missing packages table also refuse.
    let bad_schema = dir.path().join("schema.json");
    std::fs::write(&bad_schema, br#"{"schema": 2, "packages": {}}"#).expect("write");
    assert!(load_facts_strict(&bad_schema).is_err());
}

#[test]
fn complete_store_shares_and_stale_env_does_not() {
    // Mirrors `_matching_store` + `node_env_stale`: every walked tool at
    // the lock's pin with PM's env, each entry holding an executable.
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path();
    let entry = store.join("pm-node-1.0-linux-x64");
    std::fs::create_dir_all(&entry).expect("mkdir");
    let binary = write_executable(&entry.join("bin").join("node"));
    let facts_path = store.join("facts.json");
    std::fs::write(
        &facts_path,
        serde_json::json!({"schema": 1, "packages": {
            "node": {"entry": "pm-node-1.0-linux-x64", "version": "1.0",
                     "env": {"PATH": ["{{store}}/pm-node-1.0-linux-x64/bin"]},
                     "target": "linux-x64", "artifacts": ["a".repeat(64)]},
        }})
        .to_string(),
    )
    .expect("write");
    let facts = load_facts_strict(&facts_path).expect("facts");
    let shas = vec!["a".repeat(64)];
    let expected_env =
        serde_json::json!({"PATH": [format!("{}/pm-node-1.0-linux-x64/bin", store.display())]});
    let check = ToolPinCheck {
        name: "node",
        lock_version: "1.0",
        lock_identity: Some(("linux-x64", &shas)),
        fact: selected_row(&facts, "node"),
        expected_env: expected_env.clone(),
        binary: Some(binary.clone()),
    };
    assert!(tool_pin_shareable(store, "linux-x64", "linux-x64", &check));

    // Stale env (upstream `_stale_env` blanks node's env): installed but re-records, so refuse.
    let stale = ToolPinCheck { expected_env: serde_json::json!({}), ..check };
    assert!(!tool_pin_shareable(store, "linux-x64", "linux-x64", &stale));
}

#[test]
fn version_identity_and_entry_presence_gate_sharing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path();
    let entry = store.join("pm-just-2.0-linux-x64");
    std::fs::create_dir_all(&entry).expect("mkdir");
    let row = fact("pm-just-2.0-linux-x64", "2.0", serde_json::json!({}));
    let shas = vec!["a".repeat(64)];
    assert!(installed_at_pin(&row, store, "2.0", Some(("linux-x64", &shas))));
    // Same-version re-pin with different bytes, different target, legacy
    // fact without identity, or a version drift: all count as not installed.
    assert!(!installed_at_pin(&row, store, "2.1", Some(("linux-x64", &shas))));
    assert!(!installed_at_pin(&row, store, "2.0", Some(("linux-x64", &[String::from("b".repeat(64))]))));
    assert!(!installed_at_pin(&row, store, "2.0", Some(("darwin-arm64", &shas))));
    let legacy = FactRow { target: None, artifacts: None, ..row.clone() };
    assert!(!installed_at_pin(&legacy, store, "2.0", Some(("linux-x64", &shas))));
    // No digest-bound identity in the lock: version + path is enough.
    assert!(installed_at_pin(&row, store, "2.0", None));
    // Entry directory missing: not installed.
    let ghost = FactRow { entry: "pm-gone".to_string(), ..row };
    assert!(!installed_at_pin(&ghost, store, "2.0", None));
}

#[test]
fn non_executable_or_missing_binary_refuses_without_healing() {
    // Upstream `heal=False`: a 0644 binary is "not installed", never chmodded.
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("nope");
    assert!(!binary_usable(Some(&missing), "linux-x64", "linux-x64"));
    // Chromium-style packages have no binary: nothing to check.
    assert!(binary_usable(None, "linux-x64", "linux-x64"));
    let file = dir.path().join("tool");
    std::fs::write(&file, b"x").expect("write");
    #[cfg(unix)]
    {
        use hermes_tools::tool_store_pins::is_executable;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let mode = std::fs::metadata(&file).expect("meta").permissions().mode();
        assert!(!is_executable(&file));
        assert!(!binary_usable(Some(&file), "linux-x64", "linux-x64"));
        assert_eq!(std::fs::metadata(&file).expect("meta").permissions().mode(), mode);
    }
}

#[test]
fn setup_uv_missing_or_not_executable_refuses() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uv = setup_uv_path(dir.path(), "linux-x64", "0.13.5");
    assert!(!setup_uv_usable(&uv));
    let uv = write_executable(&uv);
    assert!(setup_uv_usable(&uv));
}

#[test]
fn check_stays_read_only_and_unknown_tool_refuses() {
    // Mirrors the upstream read-only assertion: no heal, no re-record, no `.corrupt`.
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path();
    let entry = store.join("pm-ripgrep-1.0-linux-x64");
    std::fs::create_dir_all(&entry).expect("mkdir");
    let binary = write_executable(&entry.join("rg"));
    let facts_path = store.join("facts.json");
    std::fs::write(
        &facts_path,
        serde_json::json!({"schema": 1, "packages": {
            "ripgrep": {"entry": "pm-ripgrep-1.0-linux-x64", "version": "1.0",
                        "env": {}, "target": "linux-x64", "artifacts": ["a".repeat(64)]},
        }})
        .to_string(),
    )
    .expect("write");
    fn snapshot(store: &Path) -> Vec<(PathBuf, bool, Vec<u8>, u32)> {
        let mut out = Vec::new();
        for entry in walkdir_snapshot(store) {
            let meta = std::fs::symlink_metadata(&entry).expect("meta");
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode()
            };
            #[cfg(not(unix))]
            let mode = 0u32;
            let bytes = if meta.is_file() { std::fs::read(&entry).unwrap_or_default() } else { vec![] };
            out.push((entry, meta.is_file(), bytes, mode));
        }
        out.sort();
        out
    }
    fn walkdir_snapshot(root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
                .expect("read_dir")
                .map(|e| e.expect("entry").path())
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() && !path.is_symlink() {
                    stack.push(path.clone());
                }
                out.push(path);
            }
        }
        out
    }
    let before = snapshot(store);
    let facts: BTreeMap<String, FactRow> = load_facts_strict(&facts_path).expect("facts");
    let shas = vec!["a".repeat(64)];
    let check = ToolPinCheck {
        name: "ripgrep",
        lock_version: "1.0",
        lock_identity: Some(("linux-x64", &shas)),
        fact: selected_row(&facts, "ripgrep"),
        expected_env: serde_json::json!({}),
        binary: Some(binary),
    };
    assert!(tool_pin_shareable(store, "linux-x64", "linux-x64", &check));
    // Unknown tool (no fact row) refuses.
    let unknown_check = ToolPinCheck {
        name: "other",
        lock_version: "1.0",
        lock_identity: Some(("linux-x64", &shas)),
        fact: selected_row(&facts, "other"),
        expected_env: serde_json::json!({}),
        binary: None,
    };
    assert!(!tool_pin_shareable(store, "linux-x64", "linux-x64", &unknown_check));
    assert_eq!(snapshot(store), before);
    assert!(!store.join("facts.json.corrupt").exists());
}
