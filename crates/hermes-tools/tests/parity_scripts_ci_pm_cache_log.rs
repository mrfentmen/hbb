//! Parity oracles for `scripts/ci/pm_cache_log.py` @ a6d60ed (31 LOC).
//! Upstream ships no dedicated test file — the module code is the oracle —
//! so these tests mirror `log_caches` branch by branch: candidate selection,
//! outcome/hit defaults, the `save-{name}-cache` policy, the npm/pnpm output
//! key, and the exact `[setup-pm cache]` line shape.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_scripts_ci_pm_cache_log

use hermes_tools::scripts_ci_pm_cache_log::{
    format_cache_line, log_lines, node_cache_output, python_repr, save_policy, select_step,
    value_repr,
};
use serde_json::{json, Value};

fn inputs_npm() -> Value {
    json!({"node-package-manager": "npm"})
}

fn steps_full() -> Value {
    json!({
        "tools-cache": {"outcome": "success", "outputs": {"cache-hit": "true"}},
        "prepare": {"outputs": {"store": "/home/runner/.cache/tools"}},
        "python-cache": {"outcome": "skipped", "outputs": {"cache-hit": "false"}},
        "python-cache-restore": {"outcome": "success", "outputs": {"cache-hit": "false"}},
        "install": {"outputs": {"uv-cache-path": "/home/runner/.cache/uv", "npm-cache-path": "/home/runner/.npm"}},
    })
}

#[test]
fn logs_three_families_in_order_with_exact_line_shape() {
    let lines = log_lines(&inputs_npm(), &steps_full(), "refs/heads/main");
    assert_eq!(
        lines,
        vec![
            "[setup-pm cache] tools: restore=success, cache-hit='true', \
             save=on-success, path='/home/runner/.cache/tools', scope=refs/heads/main"
                .to_string(),
            "[setup-pm cache] uv: restore=success, cache-hit='false', \
             save=on-success, path='/home/runner/.cache/uv', scope=refs/heads/main"
                .to_string(),
            "[setup-pm cache] npm: restore=skipped, cache-hit='', \
             save=not-registered, path='/home/runner/.npm', scope=refs/heads/main"
                .to_string(),
        ]
    );
}

#[test]
fn skipped_cache_step_falls_through_to_restore_candidate() {
    // python-cache is skipped, so the uv receipt comes from python-cache-restore.
    let steps = steps_full();
    let selected = select_step(&steps, "python").expect("restore candidate");
    assert_eq!(
        selected.get("outputs").and_then(|o| o.get("cache-hit")),
        Some(&Value::String("false".to_string()))
    );
}

#[test]
fn missing_steps_mean_not_registered_with_skipped_outcome() {
    let lines = log_lines(&inputs_npm(), &json!({}), "refs/heads/main");
    assert_eq!(
        lines[0],
        "[setup-pm cache] tools: restore=skipped, cache-hit='', \
         save=not-registered, path='', scope=refs/heads/main"
    );
}

#[test]
fn save_false_disables_but_registered_wins_over_missing() {
    let inputs = json!({"node-package-manager": "npm", "save-tools-cache": "false"});
    assert_eq!(save_policy(&inputs, "tools", true), "disabled");
    assert_eq!(save_policy(&inputs, "tools", false), "not-registered");
    assert_eq!(save_policy(&inputs_npm(), "tools", true), "on-success");
}

#[test]
fn pnpm_uses_pnpm_store_path_key() {
    assert_eq!(node_cache_output("npm"), Some("npm-cache-path"));
    assert_eq!(node_cache_output("pnpm"), Some("pnpm-store-path"));
    assert_eq!(node_cache_output("yarn"), None);
    let inputs = json!({"node-package-manager": "pnpm"});
    let steps = json!({
        "node-cache": {"outcome": "success", "outputs": {"cache-hit": "true"}},
        "install": {"outputs": {"pnpm-store-path": "/home/runner/.pnpm-store"}},
    });
    let lines = log_lines(&inputs, &steps, "scope");
    assert_eq!(
        lines[2],
        "[setup-pm cache] pnpm: restore=success, cache-hit='true', \
         save=on-success, path='/home/runner/.pnpm-store', scope=scope"
    );
}

#[test]
fn unknown_node_pm_logs_empty_path_instead_of_key_error() {
    // Upstream raises KeyError here; the port logs an empty path (documented).
    let inputs = json!({"node-package-manager": "yarn"});
    let steps = json!({"install": {"outputs": {}}});
    let lines = log_lines(&inputs, &steps, "scope");
    assert!(lines[2].starts_with("[setup-pm cache] yarn: restore=skipped"));
    assert!(lines[2].contains("path=''"));
}

#[test]
fn python_repr_single_quotes_and_escapes() {
    assert_eq!(python_repr("true"), "'true'");
    assert_eq!(python_repr(""), "''");
    assert_eq!(python_repr("o'clock"), "'o\\'clock'");
    assert_eq!(python_repr("a\\b"), "'a\\\\b'");
    assert_eq!(value_repr(None), "''");
    assert_eq!(value_repr(Some(&Value::Bool(true))), "True");
    assert_eq!(value_repr(Some(&Value::Bool(false))), "False");
}

#[test]
fn format_cache_line_matches_upstream_shape() {
    assert_eq!(
        format_cache_line("tools", "success", "'true'", "on-success", "'/t'", "s"),
        "[setup-pm cache] tools: restore=success, cache-hit='true', \
         save=on-success, path='/t', scope=s"
    );
}
