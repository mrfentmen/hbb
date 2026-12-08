//! Parity oracles for `tools.lazy_deps` @ a6d60ed (20 LOC), mirroring
//! tests/tools/test_lazy_deps_runtime.py and the upstream module docstring.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_lazy_deps
//!
//! Upstream has no success path: `ensure` always raises ImportError, and
//! `install_specs` reaches a retired-updater gate that raises ImportError for
//! every live caller. These tests pin both messages. Rust has no Python frame
//! stack, so the historical-updater takeover branch is unreachable (documented
//! in the module); no updater seam is invented here.

use hermes_tools::lazy_deps::{ensure, install_specs, LazyDepsError};

// Upstream `ensure` ignores `feature` and `prompt` and always raises ImportError.
#[test]
fn ensure_refuses_every_feature_and_prompt() {
    for (feature, prompt) in [("image.fal", false), ("hindsight-all", true)] {
        let err = ensure(feature, prompt).unwrap_err();
        assert_eq!(err, LazyDepsError::Relaunch);
        assert_eq!(
            err.message(),
            hermes_tools::lazy_deps::ENSURE_IMPORT_ERROR
        );
        assert_eq!(
            err.to_string(),
            "Dependencies are unknown to this old updater. Please relaunch Hermes."
        );
        assert!(err.to_string().contains("relaunch"));
    }
}

// Upstream runtime-lookalike test: cmd_update/serve/_cmd_update_impl callers
// must get "retired" and must never start the update child. Rust has no Python
// frames or updater child, so the shim is caller-agnostic and error-only.
#[test]
fn install_specs_is_retired_for_runtime_lookalikes() {
    let specs = ["hindsight-all".to_string()];
    for (timeout, dry_run) in [(300, false), (1, true)] {
        let err = install_specs(&specs, timeout, None, dry_run).unwrap_err();
        assert_eq!(err, LazyDepsError::RetiredHook);
        assert_eq!(
            err.message(),
            hermes_tools::lazy_deps::RETIRED_INSTALL_SPECS
        );
        assert_eq!(
            err.to_string(),
            concat!(
                "tools.lazy_deps.install_specs is a retired updater hook; ",
                "it does nothing outside a running update."
            )
        );
        assert!(err.to_string().contains("retired"));
    }
}

// Historical callers passed constraints/dry_run; upstream accepts and ignores
// them, so they must not alter the refusal.
#[test]
fn install_specs_accepts_and_ignores_historical_kwargs() {
    let constraints = ["some-pin==1.0".to_string()];
    let err = install_specs(&[], 0, Some(&constraints), true).unwrap_err();
    assert_eq!(
        err.message(),
        hermes_tools::lazy_deps::RETIRED_INSTALL_SPECS
    );
}
