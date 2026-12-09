//! Parity tests for `lazy_deps` (`tools/lazy_deps.py` @ a6d60ed).
//!
//! Oracle: `tools/lazy_deps.py` (20 LOC) + `tests/tools/test_lazy_deps_runtime.py`
//! (live lookalikes never start updates) + the `tools.lazy_deps/install_specs`
//! rows of `tests/hermes_cli/test_old_updater_shims.py` (historical frame hands
//! off) and `tests/hermes_cli/test_retired_shims_runtime.py` /
//! `tests/fixtures/retired_updater_shims.json` (live vs historical split).
//! Exclusions (documented, not weakened):
//! - `tests/pm/test_no_lazy_deps.py` drives the `check_lazy_deps_imports.py`
//!   repo-guard CLI against fixture git repos. That guard is a Python CI
//!   script with no Rust analog; its contract ("production code must not
//!   import the stub") lives in this module's docs ("New code must not use
//!   these"), and no `hermes-tools` module depends on `lazy_deps`.
//! - The Python stack-frame walk and `_hermes_current_updater_frame` sentinel
//!   cannot exist in Rust; the historical/live split is the explicit
//!   `in_historical_update` flag (see module docs).
//! - The takeover child spawn (`_run_child`, `SystemExit`) belongs to the
//!   future `hermes_cli._old_updater` port; here handoff is the typed
//!   `StopForRelaunch` error, asserted below to never be a success or a
//!   retired-hook error.
//!
//! Deferred to CI (agent execution disabled): `cargo test`.

use hermes_tools::lazy_deps::{
    ensure, install_specs, retired_hook_message, LazyDepsError, DEFAULT_INSTALL_TIMEOUT_SECS,
    INSTALL_SPECS_HOOK,
};

fn assert_std_error<E: std::error::Error>(_: &E) {}

fn ensure_err(feature: &str, prompt: bool) -> LazyDepsError {
    match ensure(feature, prompt) {
        Err(e) => e,
        Ok(never) => match never {},
    }
}

fn install_specs_err(
    specs: &[String],
    timeout_secs: u64,
    constraints: Option<&[String]>,
    dry_run: bool,
    in_historical_update: bool,
) -> LazyDepsError {
    match install_specs(specs, timeout_secs, constraints, dry_run, in_historical_update) {
        Err(e) => e,
        Ok(never) => match never {},
    }
}

// ── ensure ───────────────────────────────────────────────────────────────────

#[test]
fn ensure_always_fails_with_exact_message() {
    // tools/lazy_deps.py:8-11. `prompt` accepted either way, outcome identical.
    for prompt in [true, false] {
        let err = ensure_err("image.fal", prompt);
        assert_eq!(
            err,
            LazyDepsError::DependencyUnknown,
            "ensure must never succeed"
        );
        assert_eq!(
            err.to_string(),
            "Dependencies are unknown to this old updater. Please relaunch Hermes."
        );
    }
}

#[test]
fn ensure_ignores_feature_name() {
    // `feature` is accepted and ignored: no readiness claim for any feature.
    let a = ensure_err("image.fal", false);
    let b = ensure_err("anything-else", true);
    assert_eq!(a, b);
    assert_std_error(&a);
}

// ── install_specs, live callers ──────────────────────────────────────────────

#[test]
fn install_specs_live_is_retired_exact_message() {
    // test_lazy_deps_runtime.py: live lookalikes get ImportError matching
    // "retired", and no child starts (no spawn exists on this path).
    let specs = ["hindsight-all".to_string()];
    let err = install_specs_err(&specs, DEFAULT_INSTALL_TIMEOUT_SECS, None, false, false);
    assert_eq!(
        err.to_string(),
        "tools.lazy_deps.install_specs is a retired updater hook; \
         it does nothing outside a running update."
    );
    assert!(
        err.to_string().contains("retired"),
        "mirrors pytest match=\"retired\": {err}"
    );
    assert_eq!(
        err,
        LazyDepsError::RetiredHook {
            hook: INSTALL_SPECS_HOOK.to_string(),
        }
    );
    assert_std_error(&err);
}

#[test]
fn install_specs_accepts_and_ignores_all_arguments() {
    // Upstream accepts timeout/constraints/dry_run and ignores them; every
    // combination lands on the same retired error.
    let specs = ["hindsight-all".to_string()];
    let constraints = vec!["pinned".to_string()];
    let baseline = install_specs_err(&specs, DEFAULT_INSTALL_TIMEOUT_SECS, None, false, false);
    let variants = [
        install_specs_err(&specs, 120, None, false, false),
        install_specs_err(&specs, 0, Some(constraints.as_slice()), true, false),
        install_specs_err(&[], 120, None, true, false),
    ];
    for err in variants {
        assert_eq!(err, baseline);
    }
}

#[test]
fn install_specs_accepts_borrowed_and_owned_spec_slices() {
    // `list[str] | tuple[str, ...]` both land on a string slice.
    let borrowed = ["hindsight-all"];
    let owned = vec!["hindsight-all".to_string()];
    let from_borrowed = match install_specs(&borrowed, 120, None, false, false) {
        Err(e) => e,
        Ok(never) => match never {},
    };
    let from_owned = match install_specs(&owned, 120, None, false, false) {
        Err(e) => e,
        Ok(never) => match never {},
    };
    assert_eq!(from_borrowed, from_owned);
}

#[test]
fn install_specs_never_returns_success() {
    // Upstream is `NoReturn`. Exhaust the `Ok` arm: the uninhabited value
    // proves no success path exists on either branch.
    match install_specs::<String>(&[], DEFAULT_INSTALL_TIMEOUT_SECS, None, false, false) {
        Err(LazyDepsError::RetiredHook { hook }) => assert_eq!(hook, INSTALL_SPECS_HOOK),
        Err(other) => panic!("live install_specs must be RetiredHook, got: {other}"),
        Ok(never) => match never {},
    }
    match install_specs::<String>(&[], DEFAULT_INSTALL_TIMEOUT_SECS, None, false, true) {
        Err(LazyDepsError::StopForRelaunch) => {}
        Err(other) => panic!("historical install_specs must hand off, got: {other}"),
        Ok(never) => match never {},
    }
}

// ── install_specs, historical updater ────────────────────────────────────────

#[test]
fn install_specs_historical_frame_hands_off() {
    // test_old_updater_shims.py::test_lazy_installer_inside_historical_update_hands_off:
    // below a historical `_cmd_update_impl` frame the shim hands off (upstream
    // `SystemExit`) instead of raising the retired error. Here that is the
    // handoff variant, never the retired error and never success.
    let specs = ["hindsight-all".to_string()];
    let err = install_specs_err(&specs, 120, None, false, true);
    assert_eq!(err, LazyDepsError::StopForRelaunch);
    assert_ne!(
        err,
        LazyDepsError::RetiredHook {
            hook: INSTALL_SPECS_HOOK.to_string(),
        }
    );
}

// ── shared surface ───────────────────────────────────────────────────────────

#[test]
fn hook_and_default_constants_match_upstream() {
    assert_eq!(INSTALL_SPECS_HOOK, "tools.lazy_deps.install_specs");
    assert_eq!(DEFAULT_INSTALL_TIMEOUT_SECS, 300);
    assert_eq!(
        retired_hook_message(INSTALL_SPECS_HOOK),
        "tools.lazy_deps.install_specs is a retired updater hook; \
         it does nothing outside a running update."
    );
    assert_eq!(
        retired_hook_message("other.hook"),
        "other.hook is a retired updater hook; it does nothing outside a running update."
    );
}
