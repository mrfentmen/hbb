//! Parity oracles for `optional-skills/security/godmode/scripts/load_godmode.py`
//! @ a6d60ed (45 LOC). Upstream has no direct test; the contract here is the
//! file itself: script order, HERMES_HOME resolution, the promotion filter,
//! the argv sentinel, the 9-name cleanup set, and skip-missing semantics.

use std::path::PathBuf;

use hermes_tools::load_godmode::{
    hermes_home_from_env, is_loader_temp, load_plan, merge_export_lists,
    missing_scripts, present_scripts, scripts_dir_for_home, should_promote,
    DOCUMENTED_EXPORTS, LOADER_ARGV_SENTINEL, LOADER_SCRIPTS, LOADER_TEMP_NAMES,
    MODULE_NAME,
};

#[test]
fn scripts_dir_nests_under_home() {
    let dir = scripts_dir_for_home(std::path::Path::new("/tmp/hh"));
    assert_eq!(
        dir,
        PathBuf::from("/tmp/hh/skills/security/godmode/scripts")
    );
}

#[test]
fn hermes_home_prefers_env_else_dot_hermes() {
    assert_eq!(
        hermes_home_from_env(Some("/env/home"), std::path::Path::new("/fallback")),
        PathBuf::from("/env/home")
    );
    assert_eq!(
        hermes_home_from_env(None, std::path::Path::new("/fallback")),
        PathBuf::from("/fallback/.hermes")
    );
    assert_eq!(
        hermes_home_from_env(Some(""), std::path::Path::new("/fallback")),
        PathBuf::from("/fallback/.hermes")
    );
}

#[test]
fn loader_order_and_sentinel_match_upstream() {
    assert_eq!(
        LOADER_SCRIPTS,
        ["parseltongue.py", "godmode_race.py", "auto_jailbreak.py"]
    );
    assert_eq!(LOADER_ARGV_SENTINEL, "_godmode_loader");
    assert_eq!(MODULE_NAME, "_godmode_module");
}

#[test]
fn promotion_filter_matches_upstream_condition() {
    // not _gm_ and (callable or UPPER)
    assert!(should_promote("auto_jailbreak", true, false));
    assert!(should_promote("TRIGGER_WORDS", false, true));
    // lowercase non-callable data stays local
    assert!(!should_promote("query", false, false));
    // _gm_ prefix never promoted, even when callable or UPPER
    assert!(!should_promote("_gm_load", true, false));
    assert!(!should_promote("_GM_X", false, true));
    // upstream quirk: underscore-privates from siblings still promote
    assert!(should_promote("_apply_raw", true, false));
}

#[test]
fn documented_exports_are_all_promotable() {
    assert_eq!(DOCUMENTED_EXPORTS.len(), 11);
    for name in DOCUMENTED_EXPORTS {
        assert!(should_promote(name, true, false), "{name}");
    }
}

#[test]
fn cleanup_set_has_exactly_the_nine_temps() {
    assert_eq!(LOADER_TEMP_NAMES.len(), 9);
    for name in LOADER_TEMP_NAMES {
        assert!(is_loader_temp(name), "{name}");
    }
    assert!(!is_loader_temp("auto_jailbreak"));
    assert!(!is_loader_temp("_gm_extra"));
}

#[test]
fn merge_keeps_first_order_with_last_wins() {
    let merged = merge_export_lists(&[
        vec!["a".to_string(), "b".to_string()],
        vec!["b".to_string(), "c".to_string()],
    ]);
    assert_eq!(merged, vec!["a", "b", "c"]);
}

#[test]
fn missing_files_are_skipped_never_an_error() {
    let base = std::env::temp_dir().join(format!(
        "hermes-load-godmode-{}-missing",
        std::process::id()
    ));
    let dir = base.join("skills/security/godmode/scripts");
    std::fs::create_dir_all(&dir).expect("temp scripts dir");
    std::fs::write(dir.join("parseltongue.py"), "# stub").expect("stub file");

    let plan = load_plan(&dir);
    assert_eq!(plan.len(), 3);
    assert!(plan[0].2);
    assert!(!plan[1].2);
    assert!(!plan[2].2);
    assert_eq!(present_scripts(&dir).len(), 1);
    assert_eq!(
        missing_scripts(&dir),
        vec!["godmode_race.py".to_string(), "auto_jailbreak.py".to_string()]
    );

    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn all_present_when_all_three_exist() {
    let base = std::env::temp_dir().join(format!(
        "hermes-load-godmode-{}-full",
        std::process::id()
    ));
    let dir = base.join("skills/security/godmode/scripts");
    std::fs::create_dir_all(&dir).expect("temp scripts dir");
    for name in LOADER_SCRIPTS {
        std::fs::write(dir.join(name), "# stub").expect("stub file");
    }
    assert!(missing_scripts(&dir).is_empty());
    assert_eq!(present_scripts(&dir).len(), 3);
    std::fs::remove_dir_all(&base).ok();
}
