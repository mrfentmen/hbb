//! Parity test for `agent/verify/__init__.py` @ a6d60ed.
//!
//! Upstream's module body is only its `__all__` re-export surface; this test
//! resolves every name through `hermes_agent::verify` at compile time.

use hermes_agent::verify::{
    detect_package_manager, detect_recipe, load_manifest, load_or_detect, manifest_path,
    run_verify, save_manifest, PhaseResult, ReadinessResult, Recipe, VerifyResult,
};

#[test]
fn all_upstream_exports_resolve_from_the_package_root() {
    assert!(std::mem::size_of::<Recipe>() > 0);
    assert!(std::mem::size_of::<PhaseResult>() > 0);
    assert!(std::mem::size_of::<ReadinessResult>() > 0);
    assert!(std::mem::size_of::<VerifyResult>() > 0);

    let _ = detect_package_manager;
    let _ = detect_recipe;
    let _ = load_manifest;
    let _ = load_or_detect;
    let _ = manifest_path;
    let _ = run_verify;
    let _ = save_manifest;
}
