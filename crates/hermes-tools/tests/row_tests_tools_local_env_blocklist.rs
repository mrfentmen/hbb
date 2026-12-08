//! Parity oracles for inventory key `tests.tools.test_local_env_blocklist`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_local_env_blocklist.py —
//! the local secret-bearing environment file guards (`BLOCKED_PROJECT_ENV_BASENAMES`,
//! read denial, case-insensitive matching, `.env.example` carve-out) and the
//! output redaction contract. The adapter/plugin manifest resolver that feeds
//! the child environment is not exported from hermes-tools on this branch;
//! those profile-discovery cases stay with the port lane.

use hermes_tools::file_safety::{get_read_block_error, BLOCKED_PROJECT_ENV_BASENAMES};
use hermes_tools::guard::redact_secrets;

#[test]
fn blocked_env_basenames_match_upstream_set() {
    for basename in [
        ".env",
        ".env.local",
        ".env.development",
        ".env.production",
        ".env.test",
        ".env.staging",
        ".envrc",
    ] {
        assert!(
            BLOCKED_PROJECT_ENV_BASENAMES.contains(basename),
            "missing blocked basename: {basename}"
        );
        let error = get_read_block_error(&format!("/tmp/project/{basename}"))
            .unwrap_or_else(|| panic!("not blocked: {basename}"));
        assert!(error.contains("Access denied"), "{error}");
        assert!(error.contains("environment file"), "{error}");
    }
}

#[test]
fn blocked_env_basenames_are_case_insensitive() {
    for basename in [".ENV", ".Env.Local", ".ENV.PRODUCTION", ".ENVRC"] {
        let error = get_read_block_error(&format!("/tmp/project/{basename}"))
            .unwrap_or_else(|| panic!("not blocked: {basename}"))
            .to_lowercase();
        assert!(error.contains("environment file"), "message: {error}");
    }
}

#[test]
fn env_example_is_documentation_not_a_secret() {
    assert!(get_read_block_error("/tmp/project/.env.example").is_none());
}

#[test]
fn provider_secrets_are_redacted_before_child_visible_output() {
    // Upstream: adapter/provider secrets must never reach children; the
    // exported redaction chokepoint is the guard applied to tool output.
    let redacted = redact_secrets("OPENAI_API_KEY=private-value\nplain text\n");
    assert!(redacted.contains("[REDACTED]"), "{redacted}");
    assert!(!redacted.contains("private-value"), "{redacted}");
    assert!(redacted.contains("plain text"));
    assert_eq!(redact_secrets("no credentials here"), "no credentials here");
}
