//! Rust parity tests for `hermes_cli.toolset_scope` @ a6d60ed.
//!
//! // PARITY: hermes_cli/toolset_scope.py @ a6d60ed
//! // PARITY: tests/hermes_cli/test_tools_config.py (caller of the same rule) @ a6d60ed

use hermes_cli::toolset_allowed_for_platform;

// TIER: unit — the two restricted toolsets are available on discord only.
#[test]
fn unit_restricted_toolsets() {
    for key in ["discord", "discord_admin"] {
        assert!(toolset_allowed_for_platform(key, "discord"));
        assert!(!toolset_allowed_for_platform(key, "cli"));
        assert!(!toolset_allowed_for_platform(key, "telegram"));
    }
}

// TIER: unit — unrestricted and unknown toolsets are available everywhere.
#[test]
fn unit_unrestricted_toolsets() {
    for key in ["hermes-cli", "web", "unknown-toolset", ""] {
        for platform in ["cli", "discord", "telegram", ""] {
            assert!(
                toolset_allowed_for_platform(key, platform),
                "{key} / {platform}"
            );
        }
    }
}

// TIER: unit — platform names compare literally, not by substring or case fold.
#[test]
fn unit_platform_match_is_literal() {
    assert!(!toolset_allowed_for_platform("discord", "Discord"));
    assert!(!toolset_allowed_for_platform("discord", "discord-classic"));
    assert!(toolset_allowed_for_platform("discord", "discord"));
}
