//! Parity oracles for `optional-skills/security/unbroker/scripts/paths.py`
//! @ a6d60ed (79 LOC).
//!
//! Upstream hermetic oracle: `.upstream-pin/a6d60ed/tests/skills/`
//! `test_unbroker_skill.py` (exercises `paths` via `temp_env()` with an
//! isolated `PDD_DATA_DIR`, plus `storage.write_json(paths.config_path())`).
//! No live network; all fixtures are temp dirs. Env vars are process-global,
//! so the env-mutating tests in this binary are serialized with `ENV_LOCK`
//! (a bare `cargo test -p hermes-tools` must not flake).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_tools::unbroker_paths;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    key: &'static str,
    old: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &Path) -> Self {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, old }
    }

    fn set_str(key: &'static str, value: &str) -> Self {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, old }
    }

    fn remove(key: &'static str) -> Self {
        let old = std::env::var(key).ok();
        std::env::remove_var(key);
        Self { key, old }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.old {
            Some(v) => std::env::set_var(self.key, v),
            None => std::env::remove_var(self.key),
        }
    }
}

fn tmp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "unbroker_paths_{label}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn hermes_home_uses_env_and_empty_falls_back() {
    let _lock = ENV_LOCK.lock().unwrap();
    let dir = tmp_dir("home");
    let _env = EnvGuard::set("HERMES_HOME", &dir);
    assert_eq!(unbroker_paths::hermes_home(), dir);

    // Empty counts as unset (Python `or` semantics).
    let _empty = EnvGuard::set_str("HERMES_HOME", "");
    let home = unbroker_paths::hermes_home();
    assert!(home.ends_with(".hermes"), "fallback: {home:?}");
    assert_ne!(home, PathBuf::from(""));

    drop(_empty);
    drop(_env);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hermes_home_default_is_dot_hermes_under_home() {
    let _lock = ENV_LOCK.lock().unwrap();
    let fake_home = tmp_dir("fakehome");
    let _hh = EnvGuard::remove("HERMES_HOME");
    let _home = EnvGuard::set("HOME", &fake_home);
    // USERPROFILE must not win when HOME is set.
    let _userprofile = EnvGuard::set_str("USERPROFILE", "");
    assert_eq!(
        unbroker_paths::hermes_home(),
        fake_home.join(".hermes")
    );
    let _ = std::fs::remove_dir_all(&fake_home);
}

#[test]
fn data_dir_override_and_default() {
    let _lock = ENV_LOCK.lock().unwrap();
    let home = tmp_dir("hhome");
    let data = tmp_dir("pdd");
    let _hh = EnvGuard::set("HERMES_HOME", &home);
    let _pd = EnvGuard::set("PDD_DATA_DIR", &data);
    assert_eq!(unbroker_paths::data_dir(), data);

    // Empty PDD_DATA_DIR falls back to $HERMES_HOME/unbroker.
    let _empty = EnvGuard::set_str("PDD_DATA_DIR", "");
    assert_eq!(unbroker_paths::data_dir(), home.join("unbroker"));

    drop(_empty);
    drop(_pd);
    drop(_hh);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn config_and_subject_layout_nest_under_data_dir() {
    let _lock = ENV_LOCK.lock().unwrap();
    let data = tmp_dir("layout");
    let home = tmp_dir("layout_home");
    let _hh = EnvGuard::set("HERMES_HOME", &home);
    let _pd = EnvGuard::set("PDD_DATA_DIR", &data);

    assert_eq!(unbroker_paths::config_path(), data.join("config.json"));
    assert_eq!(unbroker_paths::subjects_dir(), data.join("subjects"));
    assert_eq!(
        unbroker_paths::subject_dir("sub_test01"),
        data.join("subjects").join("sub_test01")
    );
    assert_eq!(
        unbroker_paths::dossier_path("sub_test01"),
        data.join("subjects").join("sub_test01").join("dossier.json")
    );
    assert_eq!(
        unbroker_paths::ledger_path("sub_test01"),
        data.join("subjects").join("sub_test01").join("ledger.json")
    );
    assert_eq!(
        unbroker_paths::audit_path("sub_test01"),
        data.join("subjects")
            .join("sub_test01")
            .join("audit.jsonl")
    );
    assert_eq!(
        unbroker_paths::evidence_dir("sub_test01"),
        data.join("subjects").join("sub_test01").join("evidence")
    );

    drop(_pd);
    drop(_hh);
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn broker_caches_live_under_data_dir() {
    let _lock = ENV_LOCK.lock().unwrap();
    let data = tmp_dir("cache");
    let home = tmp_dir("cache_home");
    let _hh = EnvGuard::set("HERMES_HOME", &home);
    let _pd = EnvGuard::set("PDD_DATA_DIR", &data);

    assert_eq!(
        unbroker_paths::brokers_cache_path(),
        data.join("brokers-cache").join("badbool.json")
    );
    assert_eq!(
        unbroker_paths::registry_cache_path(),
        data.join("brokers-cache").join("ca-registry.json")
    );

    drop(_pd);
    drop(_hh);
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn age_identity_override_and_default() {
    let _lock = ENV_LOCK.lock().unwrap();
    let data = tmp_dir("age");
    let home = tmp_dir("age_home");
    let ident = tmp_dir("ident");
    let ident_file = ident.join("id.txt");
    let _hh = EnvGuard::set("HERMES_HOME", &home);
    let _pd = EnvGuard::set("PDD_DATA_DIR", &data);
    let _ai = EnvGuard::set("PDD_AGE_IDENTITY", &ident_file);
    assert_eq!(unbroker_paths::age_identity_path(), ident_file);

    // Empty override falls back to data_dir()/age-identity.txt.
    let _empty = EnvGuard::set_str("PDD_AGE_IDENTITY", "");
    assert_eq!(
        unbroker_paths::age_identity_path(),
        data.join("age-identity.txt")
    );

    drop(_empty);
    drop(_ai);
    drop(_pd);
    drop(_hh);
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&ident);
}

#[test]
fn skill_root_override_and_default_suffix() {
    let _lock = ENV_LOCK.lock().unwrap();
    let root = tmp_dir("skillroot");
    let _ov = EnvGuard::set("UNBROKER_SKILL_ROOT", &root);
    assert_eq!(unbroker_paths::skill_root(), root);
    assert_eq!(
        unbroker_paths::brokers_dir(),
        root.join("references").join("brokers")
    );
    assert_eq!(unbroker_paths::templates_dir(), root.join("templates"));
    drop(_ov);

    // Default anchors at the checkout layout (no I/O, suffix only).
    let _absent = EnvGuard::remove("UNBROKER_SKILL_ROOT");
    let def = unbroker_paths::skill_root();
    assert!(
        def.ends_with(Path::new("optional-skills/security/unbroker")),
        "default skill root suffix: {def:?}"
    );
    assert!(
        unbroker_paths::brokers_dir()
            .ends_with(Path::new("optional-skills/security/unbroker/references/brokers")),
        "brokers dir suffix: {:?}",
        unbroker_paths::brokers_dir()
    );
    assert!(
        unbroker_paths::templates_dir()
            .ends_with(Path::new("optional-skills/security/unbroker/templates")),
        "templates dir suffix: {:?}",
        unbroker_paths::templates_dir()
    );

    let _ = std::fs::remove_dir_all(&root);
}
