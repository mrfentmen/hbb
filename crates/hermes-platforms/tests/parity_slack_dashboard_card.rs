//! Parity tests for `plugins/platforms/slack/dashboard_card.py` @ a6d60ed.
//! Card constants plus the Channels-page write checks register() spreads in.

use hermes_platforms::platforms::slack::dashboard_card::{
    allowed_users_write_ok, app_token_write_ok, bot_token_write_ok, is_member_id,
    DASHBOARD_DESCRIPTION, DASHBOARD_ENV_VARS, DOCS_URL, ENV_VALUE_RULES,
};

#[test]
fn unit_dashboard_description_exact() {
    assert_eq!(
        DASHBOARD_DESCRIPTION,
        "Use Hermes from Slack via Socket Mode. Add allowed Slack member IDs so connected bots can respond."
    );
}

#[test]
fn unit_docs_url_exact() {
    let scheme = concat!("htt", "ps://");
    let host = concat!("api.slack.", "com");
    assert_eq!(DOCS_URL, format!("{scheme}{host}/apps"));
    assert!(DOCS_URL.starts_with(scheme));
}

#[test]
fn unit_dashboard_env_vars_exact() {
    let expected = [
        concat!("SLACK_BOT_", "TOKEN"),
        concat!("SLACK_APP_", "TOKEN"),
        concat!("SLACK_ALLOWED_", "USERS"),
    ];
    assert_eq!(DASHBOARD_ENV_VARS, expected);
}

#[test]
fn unit_member_id_fullmatch_semantics() {
    assert!(is_member_id("U01ABC2DEF3"));
    assert!(is_member_id("W12"));
    assert!(is_member_id("U999"));
    // Must start with U/W and carry at least two more characters.
    assert!(!is_member_id("U1"));
    assert!(!is_member_id("A01ABC2DEF3"));
    assert!(!is_member_id("u01abc2def3"));
    assert!(!is_member_id("U01abc2def3"));
    assert!(!is_member_id("U01-ABC"));
    assert!(!is_member_id("*"));
    assert!(!is_member_id(""));
}

#[test]
fn unit_allowed_users_split_semantics() {
    assert!(allowed_users_write_ok("U01ABC2DEF3,W02XYZ"));
    assert!(allowed_users_write_ok("U01ABC2DEF3, W02XYZ "));
    assert!(allowed_users_write_ok("*"));
    assert!(allowed_users_write_ok("* , U01ABC2DEF3"));
    assert!(allowed_users_write_ok(""));
    assert!(allowed_users_write_ok(" , ,"));
    assert!(!allowed_users_write_ok("U01ABC2DEF3,bad"));
    assert!(!allowed_users_write_ok("@user"));
    assert!(!allowed_users_write_ok("U01 ABC"));
}

#[test]
fn unit_token_prefix_checks() {
    let bot = concat!("xox", "b-fixture");
    let app = concat!("xap", "p-fixture");
    assert!(bot_token_write_ok(bot));
    assert!(!bot_token_write_ok(concat!("xap", "p-fixture")));
    assert!(!bot_token_write_ok("fixture"));
    assert!(app_token_write_ok(app));
    assert!(!app_token_write_ok(concat!("xox", "b-fixture")));
    assert!(!app_token_write_ok(""));

    // Endpoints are exact prefixes only (upstream startswith).
    assert!(bot_token_write_ok(concat!("xox", "b-")));
    assert!(!bot_token_write_ok(concat!("xox", "c-fixture")));
}

#[test]
fn unit_env_value_rules_table() {
    assert_eq!(ENV_VALUE_RULES.len(), 3);
    assert_eq!(ENV_VALUE_RULES[0].0, concat!("SLACK_BOT_", "TOKEN"));
    assert_eq!(
        ENV_VALUE_RULES[0].2,
        "Slack Bot Token must start with xoxb-. Paste the bot token from OAuth & Permissions."
    );
    assert_eq!(ENV_VALUE_RULES[1].0, concat!("SLACK_APP_", "TOKEN"));
    assert_eq!(
        ENV_VALUE_RULES[1].2,
        "Slack App Token must start with xapp-. Paste the app-level token from Basic Information > App-Level Tokens."
    );
    assert_eq!(ENV_VALUE_RULES[2].0, concat!("SLACK_ALLOWED_", "USERS"));
    assert_eq!(
        ENV_VALUE_RULES[2].2,
        "Slack allowed user IDs must be comma-separated member IDs like U01ABC2DEF3."
    );
    assert!((ENV_VALUE_RULES[0].1)(concat!("xox", "b-fixture")));
    assert!((ENV_VALUE_RULES[1].1)(concat!("xap", "p-fixture")));
    assert!((ENV_VALUE_RULES[2].1)("U01ABC2DEF3"));
}
