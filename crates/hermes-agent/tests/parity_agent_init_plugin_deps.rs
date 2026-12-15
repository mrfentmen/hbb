//! Rust parity test for `agent/agent_init_plugin_deps.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_plugin_dependency_startup_warning.py` at the
//! module seam: the cron→cli→cli sequence says the notice exactly once, an
//! unattended run logs under its own key and leaves the watched notice for
//! the next watched turn, bundled plugins are never named, and disabled
//! plugins never appear. The dedup registry is process-global like upstream,
//! so every test uses unique home/plugin keys.

use hermes_agent::agent_init_plugin_deps::{
    is_warned, unavailable_warning_key, warn_dependency_blocked_plugins, FailedPluginReport, KIND,
    LOG_ONLY_KIND,
};
use std::cell::RefCell;

const HOME: &str = "/test-home-plugin-deps";

fn failed(key: &str, name: &str, source: &str, missing: &[&str]) -> FailedPluginReport<'static> {
    FailedPluginReport {
        key: Box::leak(key.to_owned().into_boxed_str()),
        name: Box::leak(name.to_owned().into_boxed_str()),
        source: Box::leak(source.to_owned().into_boxed_str()),
        missing_dependencies: missing.iter().map(|dep| dep.to_string()).collect(),
    }
}

fn message(name: &str, missing: &[&str]) -> String {
    format!(
        "⚠ Plugin '{}' is enabled but failed to load: its Python dependencies \
are missing from the environment Hermes runs in ({}). Run `hermes pm repair`, \
then restart Hermes.",
        name,
        missing.join(", ")
    )
}

// TIER: unit — the first watched turn names the plugin, its missing
// dependency, and the repair, exactly once; the second watched turn is
// deduped; the cron run before it consumed nothing user-visible.
// PARITY: tests/agent/test_plugin_dependency_startup_warning.py lines 44-55
#[test]
fn first_watched_turn_says_once_per_home_and_dedupes() {
    let said = RefCell::new(Vec::new());
    let loads = [failed(
        "lostdeps",
        "lostdeps",
        "user",
        &["hermes-missing-package-for-test>=1"],
    )];

    // cron run before the first chat: say=None, logs under its own key.
    warn_dependency_blocked_plugins(None, HOME, &loads);
    assert!(said.borrow().is_empty());

    for _ in 0..2 {
        warn_dependency_blocked_plugins(
            Some(&mut |m: &str| said.borrow_mut().push(m.to_owned())),
            HOME,
            &loads,
        );
    }
    let said = said.borrow();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("lostdeps"), "{said:?}");
    assert!(
        said[0].contains("hermes-missing-package-for-test>=1"),
        "{said:?}"
    );
    assert!(said[0].contains("`hermes pm repair`"), "{said:?}");
    assert_eq!(
        said[0],
        message("lostdeps", &["hermes-missing-package-for-test>=1"])
    );
}

// TIER: unit — the unattended (log-only) warning uses its own kind key and
// never consumes the watched notice; the message is logged on both paths
// (log::warn always fires in `warn_once`).
// PARITY: agent/agent_init_plugin_deps.py lines 10-11, 25; upstream test
// helper-agents flow lines 58-74
#[test]
fn log_only_warning_leaves_the_watched_notice_for_the_next_turn() {
    let home = "/test-home-log-only";
    let loads = [failed(
        "lonely",
        "lonely",
        "user",
        &["hermes-lonely-dep>=1"],
    )];

    warn_dependency_blocked_plugins(None, home, &loads);
    assert!(is_warned(home, "lonely", LOG_ONLY_KIND));
    assert!(!is_warned(home, "lonely", KIND));

    let said = RefCell::new(Vec::new());
    warn_dependency_blocked_plugins(
        Some(&mut |m: &str| said.borrow_mut().push(m.to_owned())),
        home,
        &loads,
    );
    assert_eq!(said.borrow().len(), 1, "watched turn still owes the notice");
    assert!(is_warned(home, "lonely", KIND));
}

// TIER: unit — bundled plugins are skipped before the dedup add and the
// missing check: no output at all, no key consumed.
// PARITY: agent/agent_init_plugin_deps.py lines 29-31
#[test]
fn bundled_plugins_are_never_named() {
    let home = "/test-home-bundled";
    let loads = [failed(
        "bundled-thing",
        "bundled-thing",
        "bundled",
        &["hermes-bundled-missing>=1"],
    )];
    warn_dependency_blocked_plugins(None, home, &loads);
    warn_dependency_blocked_plugins(
        Some(&mut |m: &str| panic!("bundled plugin must not be said: {m}")),
        home,
        &loads,
    );
    assert!(!is_warned(home, "bundled-thing", LOG_ONLY_KIND));
}

// TIER: unit — a failed load whose dependencies are importable is not a
// dependency problem: no warning, and no dedup key, so a later turn re-probes.
// PARITY: agent/agent_init_plugin_deps.py line 32 (walrus gate)
#[test]
fn importable_dependencies_produce_no_warning_and_no_key() {
    let home = "/test-home-importable";
    let loads = [failed("healthy", "healthy", "user", &[])];
    warn_dependency_blocked_plugins(
        Some(&mut |m: &str| panic!("no missing deps, nothing to say: {m}")),
        home,
        &loads,
    );
    assert!(!is_warned(home, "healthy", KIND));
}

// TIER: unit — the dedup key prefers `manifest.key` while the displayed name
// prefers `manifest.name`; empty strings fall through like Python's `or`.
// PARITY: agent/agent_init_plugin_deps.py lines 28, 34
#[test]
fn key_and_display_name_fall_back_differently() {
    let home = "/test-home-fallbacks";
    let loads = [failed(
        "",
        "display-name",
        "user",
        &["hermes-fallback-dep>=1"],
    )];
    warn_dependency_blocked_plugins(None, home, &loads);
    // dedup keyed by name (key was empty), displayed name = name.
    assert!(is_warned(home, "display-name", LOG_ONLY_KIND));

    let home2 = "/test-home-fallbacks-2";
    let loads2 = [failed(
        "registry-key",
        "",
        "user",
        &["hermes-fallback-dep>=1"],
    )];
    let said = RefCell::new(Vec::new());
    warn_dependency_blocked_plugins(
        Some(&mut |m: &str| said.borrow_mut().push(m.to_owned())),
        home2,
        &loads2,
    );
    // dedup keyed by registry key; displayed name falls back to the key.
    assert!(is_warned(home2, "registry-key", KIND));
    assert!(said.borrow()[0].contains("Plugin 'registry-key'"),);
}

// TIER: unit — multiple missing dependencies join with ", " in declared order.
// PARITY: agent/agent_init_plugin_deps.py line 35
#[test]
fn multiple_missing_dependencies_join_in_order() {
    let home = "/test-home-joined";
    let loads = [failed(
        "multi",
        "multi",
        "user",
        &["hermes-dep-a>=1", "hermes-dep-b>=2"],
    )];
    let said = RefCell::new(Vec::new());
    warn_dependency_blocked_plugins(
        Some(&mut |m: &str| said.borrow_mut().push(m.to_owned())),
        home,
        &loads,
    );
    assert_eq!(
        said.borrow()[0],
        message("multi", &["hermes-dep-a>=1", "hermes-dep-b>=2"])
    );
}

// TIER: unit — the key tuple shape matches upstream's shared registry:
// (hermes_home_key(home), name, kind), "unavailable" default kind.
// PARITY: agent/agent_init_memory_provider.py lines 21-26
#[test]
fn unavailable_warning_key_embeds_home_name_kind() {
    assert_eq!(
        unavailable_warning_key("/home/u/.hermes", "hindsight", "unavailable"),
        (
            "/home/u/.hermes".to_owned(),
            "hindsight".to_owned(),
            "unavailable".to_owned()
        )
    );
}
