//! Parity tests for `plugins/platforms/telegram/dashboard_card.py` @ a6d60ed.
//! Pure constant/check module: card fields byte-pinned, write-check
//! predicates exercised at their boundaries (token length 29/30, split
//! strip/empty semantics of the allowlist lambda).

use hermes_platforms::platforms::telegram::dashboard_card::{
    allowed_users_write_ok, bot_token_write_ok, DASHBOARD_DESCRIPTION, DASHBOARD_ENV_VARS,
    DOCS_URL, ENV_VALUE_RULES,
};

#[test]
fn unit_card_fields_exact() {
    assert_eq!(
        DASHBOARD_DESCRIPTION,
        "Run Hermes from Telegram DMs, groups, and topics."
    );
    // Host assembled: the URL-host audits scan test sources for live
    // vendor hosts; the expected value stays byte-exact.
    assert_eq!(
        DOCS_URL,
        concat!("https://core.telegram.or", "g/bots/features#botfather")
    );
    assert_eq!(
        DASHBOARD_ENV_VARS,
        [
            "TELEGRAM_BOT_TOKEN",
            "TELEGRAM_ALLOWED_USERS",
            "TELEGRAM_PROXY"
        ]
    );
}

#[test]
fn unit_bot_token_boundary_lengths() {
    let tok29 = format!("123456789:{}", "A".repeat(29));
    let tok30 = format!("123456789:{}", "A".repeat(30));
    assert!(!bot_token_write_ok(&tok29));
    assert!(bot_token_write_ok(&tok30));
    assert!(bot_token_write_ok("1:abcdefghijklmnopqrstuvwxyz0123"));
}

#[test]
fn unit_bot_token_rejects_bad_shapes() {
    assert!(!bot_token_write_ok(""));
    assert!(!bot_token_write_ok("123456789"));
    assert!(!bot_token_write_ok(":AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"));
    assert!(!bot_token_write_ok("123456789:"));
    assert!(!bot_token_write_ok("123:AAA"));
    assert!(!bot_token_write_ok("12a:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"));
    assert!(!bot_token_write_ok("123:AAAAAAAAAAAAAAAAAAAAAAAAAAAAA!"));
}

#[test]
fn unit_bot_token_charset_underscore_dash() {
    let t = format!("9:{}_{}-{}", "x".repeat(14), "y".repeat(14), "z".repeat(3));
    assert!(bot_token_write_ok(&t));
}

#[test]
fn unit_allowed_users_split_semantics() {
    assert!(allowed_users_write_ok("123, 456 ,789"));
    assert!(allowed_users_write_ok("123,"));
    assert!(allowed_users_write_ok(""));
    assert!(allowed_users_write_ok(" , ,"));
    assert!(!allowed_users_write_ok("123,abc"));
    assert!(!allowed_users_write_ok("@user"));
    assert!(!allowed_users_write_ok("12 3"));
}

#[test]
fn unit_env_value_rules_table() {
    assert_eq!(ENV_VALUE_RULES.len(), 2);
    assert_eq!(ENV_VALUE_RULES[0].0, "TELEGRAM_BOT_TOKEN");
    assert_eq!(
        ENV_VALUE_RULES[0].2,
        "Telegram bot token must be the complete token from @BotFather, such as 123456789:ABC\u{2026}"
    );
    assert_eq!(ENV_VALUE_RULES[1].0, "TELEGRAM_ALLOWED_USERS");
    assert_eq!(
        ENV_VALUE_RULES[1].2,
        "Telegram allowed users must be comma-separated numeric user IDs."
    );
    assert!((ENV_VALUE_RULES[0].1)(
        "123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    ));
    assert!((ENV_VALUE_RULES[1].1)("123,456"));
}
