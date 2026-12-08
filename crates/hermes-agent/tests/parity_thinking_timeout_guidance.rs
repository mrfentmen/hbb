//! Rust parity test for `agent/thinking_timeout_guidance.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_thinking_timeout_guidance.py` Part 2 (detection
//! + guidance). Part 1 (the classifier override) is
//! `agent/error_classifier.py`'s row and stays there. The allowlist lookup is
//! a stand-in for `agent.reasoning_timeouts.get_reasoning_stale_timeout_floor`.

use hermes_agent::thinking_timeout_guidance::{
    build_thinking_timeout_guidance, is_thinking_timeout,
};

/// Stand-in for `get_reasoning_stale_timeout_floor(model) is not None`: the
/// known reasoning models from the upstream test's allowlist rows.
fn has_floor(model: &str) -> bool {
    [
        "nvidia/nemotron-3-ultra-550b-a55b",
        "openai/o3-mini",
        "anthropic/claude-opus-4-6",
        "deepseek/deepseek-r1",
        "x-ai/grok-4-fast-reasoning",
    ]
    .contains(&model)
}

// TIER: unit — mirrors test_known_reasoning_models_match: every known
// reasoning model + its transport-kill signature matches.
// PARITY: tests/agent/test_thinking_timeout_guidance.py lines 91-102
#[test]
fn known_reasoning_models_match() {
    for (model, msg) in [
        (
            "nvidia/nemotron-3-ultra-550b-a55b",
            "connection reset by peer",
        ),
        ("openai/o3-mini", "remote protocol error"),
        ("anthropic/claude-opus-4-6", "peer closed connection"),
        ("deepseek/deepseek-r1", "connection lost"),
        ("x-ai/grok-4-fast-reasoning", "server disconnected"),
    ] {
        assert!(
            is_thinking_timeout(Some("timeout"), model, Some(msg), has_floor),
            "{model} / {msg}"
        );
    }
}

// TIER: unit — mirrors test_empty_error_msg_returns_false and
// test_none_error_msg_returns_false: no message, no transport signature.
// PARITY: tests/agent/test_thinking_timeout_guidance.py lines 104-117
#[test]
fn empty_or_missing_error_message_is_false() {
    assert!(!is_thinking_timeout(
        Some("timeout"),
        "nvidia/nemotron-3-ultra-550b-a55b",
        Some(""),
        has_floor
    ));
    assert!(!is_thinking_timeout(
        Some("timeout"),
        "nvidia/nemotron-3-ultra-550b-a55b",
        None,
        has_floor
    ));
}

// TIER: unit — every gate must hold: a non-timeout reason, or a model outside
// the allowlist, is false even with a transport-kill signature.
// PARITY: agent/thinking_timeout_guidance.py lines 32-37
#[test]
fn every_gate_must_hold() {
    assert!(!is_thinking_timeout(
        Some("context_overflow"),
        "nvidia/nemotron-3-ultra-550b-a55b",
        Some("server disconnected"),
        has_floor
    ));
    assert!(!is_thinking_timeout(
        None,
        "nvidia/nemotron-3-ultra-550b-a55b",
        Some("server disconnected"),
        has_floor
    ));
    assert!(!is_thinking_timeout(
        Some("timeout"),
        "gpt-4o",
        Some("server disconnected"),
        has_floor
    ));
}

// TIER: unit — the match is case-insensitive on the error message (the
// source lowercases it). PARITY: agent/thinking_timeout_guidance.py line 39
#[test]
fn match_is_case_insensitive() {
    assert!(is_thinking_timeout(
        Some("timeout"),
        "deepseek/deepseek-r1",
        Some("Connection RESET by peer"),
        has_floor
    ));
}

// TIER: unit — mirrors test_guidance_mentions_config_path: the config path is
// copy-pasteable (model verbatim), the label prefers the prose name.
// PARITY: tests/agent/test_thinking_timeout_guidance.py lines 121-133
#[test]
fn guidance_mentions_config_path_and_prefers_the_label() {
    let text = build_thinking_timeout_guidance(
        "nvidia",
        "nvidia/nemotron-3-ultra-550b-a55b",
        None,
        "~/.hermes",
    );
    assert!(text.contains(
        "providers.nvidia.models.nvidia/nemotron-3-ultra-550b-a55b.stale_timeout_seconds"
    ));
    assert!(text.contains("~/.hermes/config.yaml"));
    assert!(text.contains("nvidia/nemotron-3-ultra-550b-a55b was thinking"));

    let labeled = build_thinking_timeout_guidance(
        "nvidia",
        "nvidia/nemotron-3-ultra-550b-a55b",
        Some("Nemotron Ultra"),
        "~/.hermes",
    );
    assert!(labeled.starts_with("Nemotron Ultra was thinking"));
}
