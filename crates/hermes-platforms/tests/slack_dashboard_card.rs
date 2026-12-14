//! Parity tests for `plugins/platforms/slack/dashboard_card.py` @ a6d60ed.
//!
//! Oracle: the pinned 27-line module plus its consumer
//! `tests/hermes_cli/test_messaging_catalog_plugin_metadata.py`
//! (`_env_value_rules` / `_validate_messaging_env_value`). No dedicated
//! upstream test file exists for this pure-data sibling; expected values
//! below are independent literals from the pinned source.

use hermes_platforms::platforms::slack_dashboard_card::{
    env_value_rules, validate_env_value, DASHBOARD_DESCRIPTION, DASHBOARD_ENV_VARS, DOCS_URL,
};

/// Upstream `DASHBOARD_CARD` metadata keys.
#[test]
fn dashboard_card_metadata_matches_upstream() {
    assert_eq!(
        DASHBOARD_DESCRIPTION,
        "Use Hermes from Slack via Socket Mode. Add allowed Slack member IDs so connected bots can respond."
    );
    assert_eq!(DOCS_URL, "https://api.slack.com/apps");
    assert_eq!(
        DASHBOARD_ENV_VARS,
        ["SLACK_BOT_TOKEN", "SLACK_APP_TOKEN", "SLACK_ALLOWED_USERS"]
    );
}

/// Upstream `env_value_rules` declares these keys, in this order, with these details.
#[test]
fn env_value_rules_match_upstream_keys_and_details() {
    let rules = env_value_rules();
    let keys: Vec<&str> = rules.iter().map(|rule| rule.key).collect();
    assert_eq!(
        keys,
        ["SLACK_BOT_TOKEN", "SLACK_APP_TOKEN", "SLACK_ALLOWED_USERS"]
    );
    assert_eq!(
        rules[0].detail,
        "Slack Bot Token must start with xoxb-. Paste the bot token from OAuth & Permissions."
    );
    assert_eq!(
        rules[1].detail,
        "Slack App Token must start with xapp-. Paste the app-level token from Basic Information > App-Level Tokens."
    );
    assert_eq!(
        rules[2].detail,
        "Slack allowed user IDs must be comma-separated member IDs like U01ABC2DEF3."
    );
}

/// Each credential field accepts only its own Slack prefix (`lambda v: v.startswith(...)`).
#[test]
fn token_rules_accept_only_their_own_prefix() {
    let cases = [
        ("SLACK_BOT_TOKEN", "xoxb-123", true),
        ("SLACK_BOT_TOKEN", "xapp-123", false),
        ("SLACK_BOT_TOKEN", "XOXB-123", false),
        ("SLACK_APP_TOKEN", "xapp-1-2-3", true),
        ("SLACK_APP_TOKEN", "xoxb-1-2-3", false),
        ("SLACK_APP_TOKEN", "xapp", false),
    ];
    for (key, value, accepted) in cases {
        let rule = env_value_rules()
            .into_iter()
            .find(|rule| rule.key == key)
            .expect("declared rule");
        assert_eq!(rule.accepts(value), accepted, "{key}: {value}");
    }
}

/// `_MEMBER_ID_RE = [UW][A-Z0-9]{2,}` matched with `fullmatch`, comma-split with
/// stripped parts and empty parts dropped; `*` is the allow-all wildcard.
#[test]
fn allowed_users_rule_matches_upstream_allowlist() {
    let cases = [
        ("*", true),
        ("U01ABC2DEF3", true),
        ("W123", true),
        ("UA1", true),
        (" *, U01ABC2DEF3 ", true),
        ("U01ABC2DEF3,,*", true),
        ("", true),
        ("u01abc2def3", false),
        ("C01ABC2DEF3", false),
        ("U1", false),
        ("U01ABC2DEF-3", false),
        ("U01ABC 2DEF3", false),
        ("U01ABC2DEF3, nope", false),
    ];
    for (value, accepted) in cases {
        let rule = env_value_rules()
            .into_iter()
            .find(|rule| rule.key == "SLACK_ALLOWED_USERS")
            .expect("declared rule");
        assert_eq!(rule.accepts(value), accepted, "{value}");
    }
}

/// The router skips empty values and keys without a rule; rejection carries
/// the rule's exact 400 detail.
#[test]
fn validate_env_value_follows_messaging_router_contract() {
    for key in [
        "SLACK_BOT_TOKEN",
        "SLACK_APP_TOKEN",
        "SLACK_ALLOWED_USERS",
        "OTHER_KEY",
    ] {
        assert_eq!(validate_env_value(key, ""), Ok(()), "{key}");
    }
    assert_eq!(validate_env_value("OTHER_KEY", "garbage"), Ok(()));
    assert_eq!(
        validate_env_value("SLACK_BOT_TOKEN", "xapp-123"),
        Err("Slack Bot Token must start with xoxb-. Paste the bot token from OAuth & Permissions.")
    );
    assert_eq!(
        validate_env_value("SLACK_APP_TOKEN", "xoxb-123"),
        Err("Slack App Token must start with xapp-. Paste the app-level token from Basic Information > App-Level Tokens.")
    );
    assert_eq!(
        validate_env_value("SLACK_ALLOWED_USERS", "U1, nope"),
        Err("Slack allowed user IDs must be comma-separated member IDs like U01ABC2DEF3.")
    );
}
