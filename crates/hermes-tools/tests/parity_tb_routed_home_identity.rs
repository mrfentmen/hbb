//! Rust parity for `tests.terminal_backends.test_routed_home_identity` @ a6d60ed:
//! routed-home identity uses the shared normalized-home seam, not a fresh
//! filesystem resolve per comparison.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_constants::{is_profile_home, norm_home_path};

#[test]
fn warm_routed_home_comparison_pays_no_syscalls() {
    // These paths do not exist. Equality here can only come from lexical
    // normalization: a resolve() call could not make them the same.
    let home = "/nonexistent/hermes-routed-home";
    let spelled = "/nonexistent/./work/../hermes-routed-home/";

    assert_eq!(norm_home_path(Some(spelled)), norm_home_path(Some(home)));
    assert!(is_profile_home(Some(spelled), Some(home)));
    assert!(is_profile_home(Some(home), Some(spelled)));
    assert!(!is_profile_home(
        Some("/nonexistent/other-home"),
        Some(home)
    ));
    assert!(!is_profile_home(Some("   "), Some(home)));
    assert!(!is_profile_home(Some(home), None));
}
