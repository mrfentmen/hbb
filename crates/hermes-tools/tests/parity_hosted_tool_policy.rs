//! Parity oracles for `tools/hosted_tool_policy.py` @ a6d60ed (shim) with
//! real behavior from `tools/context.py` @ a6d60ed, hosted-scope section.
//!
//! Upstream oracles: `tests/tools/test_hosted_deny_by_default.py` (allowlist
//! exactness, deny-by-default, local never consults the allowlist, every
//! host feature off hosted / on local, unknown feature `KeyError`) and
//! `tests/tools/test_hosted_tool_refusals.py` (refusal shape) plus
//! `tests/hermes_cli/test_marked_home_host_commands.py` (run-elsewhere
//! branch, `RUNS_PROFILE_COMMANDS <= HOST_FEATURES`).
//! No dedicated upstream test file exists for the shim itself.
//!
//! Checks deferred to CI (agent execution disabled): `cargo test`.

use std::collections::HashSet;

use hermes_tools::hosted_tool_policy::{
    host_feature_enabled, host_feature_refusal, hosted_tool_refusal, require_host_feature,
    reset_hosted, reset_run_elsewhere_message, set_hosted, set_run_elsewhere_message,
    HostPolicyError, HOSTED_TOOLS_CSV, HOSTED_TOOL_ALLOWLIST, HOST_FEATURES,
    RUNS_PROFILE_COMMANDS,
};

fn reset_all() {
    reset_hosted();
    reset_run_elsewhere_message();
}

// test_hosted_deny_by_default.py:51-57 — the allowlist is exactly the sandbox-only tools.
#[test]
fn allowlist_is_exactly_the_sandbox_only_tools() {
    let actual: HashSet<&str> = HOSTED_TOOL_ALLOWLIST.iter().copied().collect();
    let expected: HashSet<&str> = [
        "terminal",
        "process_manage",
        "execute_code",
        "read_file",
        "write_file",
        "patch",
        "search_files",
    ]
    .into_iter()
    .collect();
    assert_eq!(actual, expected);
    assert_eq!(
        HOSTED_TOOLS_CSV,
        "execute_code, patch, process_manage, read_file, search_files, terminal, write_file"
    );
}

// test_hosted_deny_by_default.py:54-57 + test_marked_home_host_commands.py:160 —
// the profile-command set is a strict subset of the host features.
#[test]
fn runs_profile_commands_subset_of_host_features() {
    let features: HashSet<&str> = HOST_FEATURES.iter().copied().collect();
    assert_eq!(HOST_FEATURES.len(), 21);
    for feature in RUNS_PROFILE_COMMANDS.iter().copied() {
        assert!(features.contains(feature), "{feature} must be a host feature");
    }
    assert_eq!(RUNS_PROFILE_COMMANDS.len(), 4);
}

// Allowlisted tools pass hosted; anything else is refused with the exact shape.
#[test]
fn hosted_refusal_shape_and_local_passthrough() {
    reset_all();
    set_hosted(true);
    for tool in HOSTED_TOOL_ALLOWLIST.iter().copied() {
        assert_eq!(hosted_tool_refusal(tool), None, "{tool} must pass hosted");
    }
    let refusal = hosted_tool_refusal("brand_new_probe_tool").expect("must refuse");
    assert!(
        refusal.contains("not available to a hosted agent"),
        "{refusal}"
    );
    assert!(
        refusal.contains(HOSTED_TOOLS_CSV),
        "refusal names the sorted allowlist: {refusal}"
    );
    assert!(
        refusal.contains("all run in its own sandbox"),
        "{refusal}"
    );
    reset_all();
    // Local install: allowlist never consulted, every tool passes.
    assert_eq!(hosted_tool_refusal("brand_new_probe_tool"), None);
    for tool in HOSTED_TOOL_ALLOWLIST.iter().copied() {
        assert_eq!(hosted_tool_refusal(tool), None);
    }
    reset_all();
}

// test_hosted_deny_by_default.py:75-103 — local answers "allowed" without
// consulting the allowlist (early return above); hosted refuses unknown tools.
#[test]
fn local_allowlist_never_consulted() {
    reset_all();
    assert!(!hermes_tools::hosted_tool_policy::is_hosted());
    for feature in HOST_FEATURES.iter().copied() {
        assert_eq!(host_feature_enabled(feature), Ok(true), "{feature}");
    }
    reset_all();
}

// test_hosted_deny_by_default.py:426-433 — every host feature off hosted,
// on locally, unknown raises (here: Err).
#[test]
fn every_host_feature_off_hosted_on_locally() {
    reset_all();
    set_hosted(true);
    for feature in HOST_FEATURES.iter().copied() {
        assert_eq!(host_feature_enabled(feature), Ok(false), "{feature}");
    }
    reset_all();
    for feature in HOST_FEATURES.iter().copied() {
        assert_eq!(host_feature_enabled(feature), Ok(true), "{feature}");
    }
    assert!(matches!(
        host_feature_enabled("not_a_feature"),
        Err(HostPolicyError::UnknownFeature(_))
    ));
    reset_all();
}

// host_feature_refusal: hosted message names the feature with spaces;
// require_host_feature fails closed.
#[test]
fn feature_refusal_message_and_require() {
    reset_all();
    set_hosted(true);
    let refusal = host_feature_refusal("session_recall", "recall")
        .expect("known feature")
        .expect("must refuse hosted");
    assert!(refusal.contains("not available to a hosted agent"), "{refusal}");
    assert!(refusal.contains("session recall"), "{refusal}");
    assert!(require_host_feature("session_recall", "recall").is_err());
    reset_all();
    assert_eq!(
        host_feature_refusal("session_recall", "recall").expect("known"),
        None
    );
    assert!(require_host_feature("session_recall", "recall").is_ok());
    reset_all();
}

// test_marked_home_host_commands.py:147-185 — a RUNS_PROFILE_COMMANDS feature
// is off with its run-elsewhere message while a plugin runs the profile
// elsewhere; other features stay on.
#[test]
fn run_elsewhere_blocks_only_profile_commands_with_its_message() {
    reset_all();
    set_run_elsewhere_message(Some("Profile 'x' runs elsewhere.".to_string()));
    for feature in RUNS_PROFILE_COMMANDS.iter().copied() {
        assert_eq!(host_feature_enabled(feature), Ok(false), "{feature}");
        let refusal = host_feature_refusal(feature, "It")
            .expect("known")
            .expect("must refuse");
        assert_eq!(refusal, "Profile 'x' runs elsewhere.");
        assert!(require_host_feature(feature, "It").is_err());
    }
    assert_eq!(host_feature_enabled("session_recall"), Ok(true));
    assert_eq!(
        host_feature_refusal("session_recall", "It").expect("known"),
        None
    );
    reset_all();
}
