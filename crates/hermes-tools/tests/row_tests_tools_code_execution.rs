//! Parity oracles for inventory key `tests.tools.test_code_execution`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_code_execution.py —
//! `test_shell_quote_helper`, `test_api_keys_excluded`, `test_tokens_excluded`,
//! `test_timezone_injected_when_set`, and `test_execute_remote_uses_backend_temp_dir_for_sandbox`
//! (the argument-quoting/denylist seams). The generated RPC code and its
//! embedded tool stubs are not part of hermes-tools.

use hermes_tools::remote_common::{
    is_hermes_internal_secret, is_provider_env_blocklisted, prepend_unset, shlex_quote,
};

#[test]
fn dangerous_text_is_single_quoted() {
    // Upstream: test_shell_quote_helper.
    let dangerous = "`rm -rf /` && $(whoami) \"hello\"";
    let escaped = shlex_quote(dangerous);
    assert!(escaped.contains("rm -rf"));
    assert!(escaped.starts_with('\''));
    assert!(escaped.ends_with('\''));
    assert_eq!(shlex_quote(""), "''");
    assert_eq!(shlex_quote("/tmp/plain_path-1"), "/tmp/plain_path-1");
}

#[test]
fn api_keys_and_tokens_are_excluded_from_remote_env() {
    // Upstream: test_api_keys_excluded / test_tokens_excluded.
    for name in [
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "GOOGLE_API_KEY",
        "FIRECRAWL_API_KEY",
    ] {
        assert!(is_provider_env_blocklisted(name, None), "{name}");
    }
    for name in [
        "GATEWAY_RELAY_TOKEN",
        "HERMES_MODEL_API_KEY",
        "AUXILIARY_X_API_KEY",
    ] {
        assert!(is_hermes_internal_secret(name), "{name}");
    }
    assert!(!is_provider_env_blocklisted("TZ", None));
    assert!(!is_hermes_internal_secret("TZ"));
}

#[test]
fn timezone_env_is_prefixed_with_quoted_unset() {
    // Upstream: test_timezone_injected_when_set — a remote shell must receive
    // the scoped names as quoted `unset` words, never as shell values.
    let command = prepend_unset("echo ready", ["TZ", "PATH WITH SPACE"]);
    assert_eq!(
        command,
        "unset 'PATH WITH SPACE' TZ 2>/dev/null || true\necho ready"
    );
    assert_eq!(prepend_unset("echo ready", []), "echo ready");
}
