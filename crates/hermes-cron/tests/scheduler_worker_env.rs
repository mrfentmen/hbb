//! Parity tests for `cron/scheduler_worker_env.py` @ a6d60ed and the
//! `test_restart_safe_worker.py` pin cases.
//!
//! The worker is spawned as `-m cron.scheduler`, so the checkout must be on the
//! child's PYTHONPATH explicitly. These tests pin the order (checkout,
//! committed generation, sanitizer-kept entries), the wheel/pipx skip, the
//! no-generation case, dedup, and the rule that only the passed env is touched.

use std::collections::BTreeMap;
use std::path::Path;

use hermes_cron::scheduler_worker_env::pin_hermes_tree_on_pythonpath;

fn env_with(pythonpath: &str) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("PYTHONPATH".to_owned(), pythonpath.to_owned());
    env.insert("PATH".to_owned(), "/usr/bin:/bin".to_owned());
    env
}

fn entries(env: &BTreeMap<String, String>) -> Vec<&str> {
    env.get("PYTHONPATH")
        .map(|value| value.split(':').filter(|entry| !entry.is_empty()).collect())
        .unwrap_or_default()
}

#[test]
fn pin_prepends_the_checkout_and_keeps_the_sanitized_entries() {
    let repo = Path::new("/srv/hermes-agent");
    let mut env = env_with("/tmp/kept-by-sanitizer");

    pin_hermes_tree_on_pythonpath(&mut env, repo, None, None);

    assert_eq!(
        entries(&env),
        ["/srv/hermes-agent", "/tmp/kept-by-sanitizer"]
    );
    assert_eq!(env["PATH"], "/usr/bin:/bin");
}

#[test]
fn pin_restores_the_committed_generation_between_checkout_and_kept_entries() {
    let repo = Path::new("/srv/hermes-agent");
    let generation = Path::new("/srv/pm/environments/gen1/venv/lib/python3.13/site-packages");
    let mut env = env_with("/tmp/kept");

    pin_hermes_tree_on_pythonpath(&mut env, repo, None, Some(generation));

    assert_eq!(
        entries(&env),
        [
            "/srv/hermes-agent",
            "/srv/pm/environments/gen1/venv/lib/python3.13/site-packages",
            "/tmp/kept"
        ]
    );
}

#[test]
fn wheel_layout_skips_the_pin_entirely() {
    let repo = Path::new("/opt/venv/lib/python3.13/site-packages");
    let mut env = env_with("/tmp/kept");
    let before = env.clone();

    pin_hermes_tree_on_pythonpath(&mut env, repo, Some(repo), Some(Path::new("/other/site")));

    assert_eq!(env, before);

    let mut empty = BTreeMap::new();
    pin_hermes_tree_on_pythonpath(&mut empty, repo, Some(repo), None);
    assert!(!empty.contains_key("PYTHONPATH"));
}

#[test]
fn no_committed_generation_means_pin_only_the_tree() {
    let repo = Path::new("/srv/hermes-agent");
    let mut env = BTreeMap::new();

    pin_hermes_tree_on_pythonpath(&mut env, repo, None, None);

    assert_eq!(env["PYTHONPATH"], "/srv/hermes-agent");
}

#[test]
fn pin_deduplicates_entries_keeping_the_first_position() {
    let repo = Path::new("/srv/hermes-agent");
    let generation = Path::new("/srv/pm/site-packages");
    let mut env = env_with(":/tmp/kept:/srv/hermes-agent:/tmp/kept:/srv/pm/site-packages:");

    pin_hermes_tree_on_pythonpath(&mut env, repo, None, Some(generation));

    assert_eq!(
        entries(&env),
        [
            "/srv/hermes-agent",
            "/srv/pm/site-packages",
            "/tmp/kept"
        ]
    );
}

#[test]
fn pin_does_not_rebuild_from_the_process_environment() {
    let repo = Path::new("/srv/hermes-agent");
    std::env::set_var("HERMES_WORKER_ENV_PIN_TEST", "/raw-environ-only");
    let mut env = env_with("/tmp/kept-by-sanitizer");

    pin_hermes_tree_on_pythonpath(&mut env, repo, None, None);

    assert_eq!(
        entries(&env),
        ["/srv/hermes-agent", "/tmp/kept-by-sanitizer"]
    );
    assert!(!entries(&env).contains(&"/raw-environ-only"));
    assert_eq!(
        std::env::var("HERMES_WORKER_ENV_PIN_TEST").unwrap(),
        "/raw-environ-only"
    );
    std::env::remove_var("HERMES_WORKER_ENV_PIN_TEST");
}
