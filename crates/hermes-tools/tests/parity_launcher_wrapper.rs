//! Parity oracles for `scripts/build/launcher_wrapper.py` @ a6d60ed.
//! Upstream coverage: `tests/scripts/test_desktop_cli_wrapper.py` (path
//! resolution, `sys.path` order, `.pth` ordering, env hygiene, pycache
//! defaults) plus the render/dispatch arms. The live-subprocess dispatch
//! arm is interpreter execution and stays deferred to CI; the path plan it
//! dispatches through is covered here via `plan_main`.

use std::collections::HashMap;
use std::path::Path;

use hermes_tools::launcher_wrapper::{
    configure, default_pycache_dir, join_rel, launcher_dir_from_cwd, order_sys_path,
    payload_sys_paths, plan_main, scrub_python_env, BOOTSTRAP_MODULE,
    HERMES_ENTRY_FUNC_PLACEHOLDER, HERMES_ENTRY_MODULE_PLACEHOLDER, HERMES_REPO_REL_PLACEHOLDER,
    HERMES_SITE_REL_PLACEHOLDER,
};

const REPO_REL: &str = "../repo";
const SITE_REL: &str = "../venv/Lib/site-packages";

fn here() -> String {
    if cfg!(windows) {
        "C:\\tmp\\pkg\\bin".to_string()
    } else {
        "/tmp/pkg/bin".to_string()
    }
}

#[test]
fn placeholder_sentinels_match_the_checked_in_template() {
    assert_eq!(HERMES_ENTRY_MODULE_PLACEHOLDER, "__HERMES_ENTRY_MODULE__");
    assert_eq!(HERMES_ENTRY_FUNC_PLACEHOLDER, "__HERMES_ENTRY_FUNC__");
    assert_eq!(HERMES_REPO_REL_PLACEHOLDER, "__HERMES_REPO_REL__");
    assert_eq!(HERMES_SITE_REL_PLACEHOLDER, "__HERMES_SITE_REL__");
    assert_eq!(BOOTSTRAP_MODULE, "hermes_bootstrap");
}

#[test]
fn launcher_dir_resolves_from_argv0() {
    let base = here();
    let argv0 = Path::new(&base).join("hermes.exe");
    assert_eq!(
        launcher_dir_from_cwd(&argv0.to_string_lossy(), "/irrelevant"),
        base
    );
}

#[test]
fn launcher_dir_resolves_relative_argv0_against_cwd() {
    let resolved = launcher_dir_from_cwd("bin/hermes.exe", "/tmp/pkg");
    assert_eq!(resolved, Path::new("/tmp/pkg/bin").to_string_lossy());
}

#[test]
fn payload_sys_paths_order_repo_first() {
    let base = here();
    let entries = payload_sys_paths(&base, REPO_REL, SITE_REL);
    assert_eq!(entries, [join_rel(&base, REPO_REL), join_rel(&base, SITE_REL)]);
    assert!(entries[0].ends_with("repo"));
    assert!(entries[1].ends_with("site-packages"));
}

#[test]
fn payload_sys_paths_accepts_forward_slash_rels_on_any_platform() {
    let base = here();
    for entry in payload_sys_paths(&base, REPO_REL, SITE_REL) {
        assert!(Path::new(&entry).is_absolute());
    }
    let nested = join_rel(&base, "venv/Lib/site-packages");
    assert!(nested.ends_with("site-packages"));
    assert!(nested.contains("Lib"));
}

#[test]
fn configure_prepends_repo_then_site_packages() {
    let base = here();
    let mut env = HashMap::new();
    let mut sys_path = vec!["/old/a".to_string(), "/old/b".to_string()];
    let mut prefix: Option<String> = None;
    let entries = configure(
        &base,
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        true,
        false,
    );
    assert_eq!(sys_path[..2], entries);
    assert_eq!(sys_path[0], join_rel(&base, REPO_REL));
    assert_eq!(sys_path[1], join_rel(&base, SITE_REL));
    assert_eq!(sys_path[2..], ["/old/a".to_string(), "/old/b".to_string()]);
}

#[test]
fn configure_keeps_pth_added_dirs_after_repo_and_site() {
    let base = here();
    let mut env = HashMap::new();
    let mut sys_path = vec![];
    let mut prefix: Option<String> = None;
    configure(
        &base,
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        true,
        false,
    );
    let pth_added = "/tmp/pth-added".to_string();
    sys_path.push(pth_added.clone());
    let repo = join_rel(&base, REPO_REL);
    let site = join_rel(&base, SITE_REL);
    assert_eq!(sys_path[..2], [repo, site]);
    assert!(sys_path.iter().position(|entry| entry == &pth_added).unwrap() > 1);
}

#[test]
fn order_sys_path_dedupes_a_preexisting_site_entry() {
    let base = here();
    let repo = join_rel(&base, REPO_REL);
    let site = join_rel(&base, SITE_REL);
    let mut sys_path = vec![site.clone(), "/old".to_string()];
    order_sys_path(&mut sys_path, &repo, &site);
    assert_eq!(sys_path[..2], [repo.clone(), site.clone()]);
    assert_eq!(sys_path.iter().filter(|entry| *entry == &site).count(), 1);
}

#[test]
fn configure_drops_inherited_pythonpath_and_pythonhome() {
    let base = here();
    let mut env = HashMap::from([
        ("PYTHONPATH".to_string(), "/foreign/install".to_string()),
        ("PYTHONHOME".to_string(), "/foreign/python".to_string()),
    ]);
    let mut sys_path = vec![];
    let mut prefix: Option<String> = None;
    configure(
        &base,
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        true,
        false,
    );
    assert!(!env.contains_key("PYTHONPATH"));
    assert!(!env.contains_key("PYTHONHOME"));
    scrub_python_env(&mut env);
    assert!(env.is_empty());
}

#[test]
fn configure_defaults_pycache_prefix_to_localappdata_on_windows() {
    let lad = if cfg!(windows) {
        "C:\\Users\\u\\AppData\\Local".to_string()
    } else {
        "/tmp/lad".to_string()
    };
    let mut env = HashMap::from([("LOCALAPPDATA".to_string(), lad.clone())]);
    let expected = Path::new(&lad)
        .join("hermes")
        .join("pycache")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        default_pycache_dir(&env, true).as_deref(),
        Some(expected.as_str())
    );
    let base = here();
    let mut sys_path = vec![];
    let mut prefix: Option<String> = None;
    configure(
        &base,
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        false,
        true,
    );
    assert_eq!(env.get("PYTHONPYCACHEPREFIX").map(String::as_str), Some(expected.as_str()));
    assert_eq!(prefix.as_deref(), Some(expected.as_str()));
}

#[test]
fn configure_defaults_pycache_prefix_to_home_cache_on_posix() {
    let home = "/tmp/home".to_string();
    let env = HashMap::from([("HOME".to_string(), home.clone())]);
    let expected = Path::new(&home)
        .join(".cache")
        .join("hermes-pycache")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        default_pycache_dir(&env, false).as_deref(),
        Some(expected.as_str())
    );
    let base = here();
    let mut env = env;
    let mut sys_path = vec![];
    let mut prefix: Option<String> = None;
    configure(
        &base,
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        false,
        false,
    );
    assert_eq!(env.get("PYTHONPYCACHEPREFIX").map(String::as_str), Some(expected.as_str()));
    assert_eq!(prefix.as_deref(), Some(expected.as_str()));
}

#[test]
fn configure_keeps_a_user_set_pycache_prefix() {
    let mut env = HashMap::from([(
        "PYTHONPYCACHEPREFIX".to_string(),
        "/tmp/mine".to_string(),
    )]);
    let mut sys_path = vec![];
    let mut prefix: Option<String> = Some("/live/prefix".to_string());
    configure(
        &here(),
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        false,
        false,
    );
    assert_eq!(env.get("PYTHONPYCACHEPREFIX").map(String::as_str), Some("/tmp/mine"));
    assert_eq!(prefix.as_deref(), Some("/live/prefix"));
}

#[test]
fn configure_without_a_base_leaves_pycache_alone() {
    let mut env: HashMap<String, String> = HashMap::new();
    assert_eq!(default_pycache_dir(&env, true), None);
    assert_eq!(default_pycache_dir(&env, false), None);
    let mut sys_path = vec![];
    let mut prefix: Option<String> = None;
    configure(
        &here(),
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        false,
        false,
    );
    assert!(!env.contains_key("PYTHONPYCACHEPREFIX"));
    assert_eq!(prefix, None);
}

#[test]
fn configure_skips_pycache_default_when_baked_bytecode_exists() {
    let mut env = HashMap::from([("HOME".to_string(), "/tmp/home".to_string())]);
    let mut sys_path = vec![];
    let mut prefix: Option<String> = None;
    configure(
        &here(),
        REPO_REL,
        SITE_REL,
        &mut env,
        &mut sys_path,
        &mut prefix,
        true,
        false,
    );
    assert!(!env.contains_key("PYTHONPYCACHEPREFIX"));
    assert_eq!(prefix, None);
}

#[test]
fn plan_main_resolves_here_and_entries_for_dispatch() {
    let argv0 = Path::new(&here()).join("hermes.exe").to_string_lossy().into_owned();
    let plan = plan_main(&argv0, "/irrelevant", REPO_REL, SITE_REL, "hermes_cli.main", "main");
    assert_eq!(plan.here, here());
    assert_eq!(plan.repo_entry, join_rel(&here(), REPO_REL));
    assert_eq!(plan.site_entry, join_rel(&here(), SITE_REL));
    assert_eq!(plan.entry_module, "hermes_cli.main");
    assert_eq!(plan.entry_func, "main");
    assert_eq!(BOOTSTRAP_MODULE, "hermes_bootstrap");
}
