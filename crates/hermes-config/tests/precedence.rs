//! Precedence matrix: HERMES_HOME vs HOME, explicit vs sticky vs
//! default profile, file values vs documented fallbacks.
//!
//! Uses temp directories only; no process environment is touched.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use hermes_config::home::resolve_home_from;
use hermes_config::{load, Config};

fn tmp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hermes-config-it-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

#[test]
fn explicit_profile_beats_sticky_selector() {
    let root = tmp_root("precedence");
    write(
        &root,
        "profiles/work/config.yaml",
        "agent:\n  max_turns: 7\n",
    );
    write(
        &root,
        "profiles/home/config.yaml",
        "agent:\n  max_turns: 9\n",
    );
    write(&root, "active_profile", "home\n");
    let home = resolve_home_from(
        Some(root.to_string_lossy().into_owned()),
        None,
        Some("work"),
    )
    .unwrap();
    assert_eq!(home.profile.name, "work");
    assert_eq!(load(&home).unwrap().max_turns(), 7);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sticky_selector_beats_default() {
    let root = tmp_root("sticky");
    write(
        &root,
        "profiles/work/config.yaml",
        "agent:\n  max_turns: 7\n",
    );
    write(&root, "active_profile", "work\n");
    let home = resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
    assert_eq!(home.profile.name, "work");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn file_values_beat_observed_fallbacks() {
    let root = tmp_root("fallback");
    write(
        &root,
        "config.yaml",
        "agent:\n  max_turns: 42\nterminal:\n  backend: docker\n",
    );
    let home = resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
    let cfg = load(&home).unwrap();
    assert_eq!(cfg.max_turns(), 42);
    assert_eq!(cfg.terminal_backend(), "docker");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_config_falls_back_to_observed_values() {
    let root = tmp_root("empty");
    let home = resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
    let cfg = Config::load(&home).unwrap();
    assert_eq!(cfg.max_turns(), 150);
    assert_eq!(cfg.terminal_backend(), "local");
    assert_eq!(cfg.model_default(), None);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn named_profile_reads_its_own_config() {
    let root = tmp_root("named");
    write(&root, "config.yaml", "model:\n  default: root-model\n");
    write(
        &root,
        "profiles/work/config.yaml",
        "model:\n  default: work-model\n",
    );
    let home = resolve_home_from(
        Some(root.to_string_lossy().into_owned()),
        None,
        Some("work"),
    )
    .unwrap();
    assert_eq!(load(&home).unwrap().model_default(), Some("work-model"));
    let _ = fs::remove_dir_all(&root);
}
