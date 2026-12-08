//! Rust parity tests for `plugins.platforms.telegram.dashboard_card` @ a6d60ed.
//!
//! PARITY: plugins/platforms/telegram/dashboard_card.py @ a6d60ed
//! PARITY: hermes_cli/web_routers/messaging.py::_validate_messaging_env_value @ a6d60ed
//! PARITY: tests/hermes_cli/test_web_server_messaging_posture.py @ a6d60ed
//!   (BotFather-shaped token used as the valid fixture).

use hermes_platforms::platforms::telegram::dashboard_card::{
    are_numeric_user_ids, is_bot_token, validate_env_value, DASHBOARD_CARD,
};

const BOT_TOKEN_DETAIL: &str =
    "Telegram bot token must be the complete token from @BotFather, such as 123456789:ABC…";
const USERS_DETAIL: &str = "Telegram allowed users must be comma-separated numeric user IDs.";
const VALID_TOKEN: &str = "123456789:ABCDEFGHIJKLMNOPQRSTUVWXYZ_1234";

// TIER: unit — the card is the single source of description, docs URL and field order.
// PARITY: dashboard_card.py::DASHBOARD_CARD @ a6d60ed
#[test]
fn unit_card_declares_upstream_metadata_and_rules() {
    assert_eq!(
        DASHBOARD_CARD.dashboard_description,
        "Run Hermes from Telegram DMs, groups, and topics."
    );
    assert_eq!(
        DASHBOARD_CARD.docs_url,
        "https://core.telegram.org/bots/features#botfather"
    );
    assert_eq!(
        DASHBOARD_CARD.dashboard_env_vars,
        [
            "TELEGRAM_BOT_TOKEN",
            "TELEGRAM_ALLOWED_USERS",
            "TELEGRAM_PROXY"
        ]
        .as_slice()
    );

    let rules = DASHBOARD_CARD.env_value_rules;
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].key, "TELEGRAM_BOT_TOKEN");
    assert_eq!(rules[0].detail, BOT_TOKEN_DETAIL);
    assert_eq!(rules[1].key, "TELEGRAM_ALLOWED_USERS");
    assert_eq!(rules[1].detail, USERS_DETAIL);
    assert!(!rules.iter().any(|rule| rule.key == "TELEGRAM_PROXY"));
}

// TIER: unit — `_BOT_TOKEN_RE.fullmatch` accepts the whole BotFather token.
// PARITY: dashboard_card.py::_BOT_TOKEN_RE @ a6d60ed
#[test]
fn unit_bot_token_accepts_fullmatch_and_length_boundary() {
    assert!(is_bot_token(VALID_TOKEN));
    assert!(is_bot_token("1:abcdefghijklmnopqrstuvwxyzABCD"));
    assert!(is_bot_token("000:----------__________ABCDEF1234"));
}

// TIER: unit — `_BOT_TOKEN_RE.fullmatch` rejects partials and wrong-field values.
// PARITY: dashboard_card.py::_ENV_VALUE_RULES["TELEGRAM_BOT_TOKEN"] @ a6d60ed
#[test]
fn unit_bot_token_rejects_malformed_and_wrong_field() {
    for bad in [
        "1:abcdefghijklmnopqrstuvwxyzabc", // 29 secret chars
        "123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_1234", // no colon
        ":abcdefghijklmnopqrstuvwxyzABCD", // empty id
        "abc:abcdefghijklmnopqrstuvwxyzABCD", // non-numeric id
        "1:abcdefghijklmnopqrstuvwxyzABCD:extra", // extra colon
        "1:abcdefghijklmnopqrstuvwxyzABC+", // char outside the allowlist
        " 123456789:ABCDEFGHIJKLMNOPQRSTUVWXYZ_1234", // leading whitespace
    ] {
        assert!(!is_bot_token(bad), "{bad}");
        assert_eq!(validate_env_value("TELEGRAM_BOT_TOKEN", bad), Err(BOT_TOKEN_DETAIL));
    }
    // The token in the allowlist field is the mis-paste these checks exist for.
    assert_eq!(validate_env_value("TELEGRAM_ALLOWED_USERS", VALID_TOKEN), Err(USERS_DETAIL));
}

// TIER: unit — allowlist split matches the adapter's comma/strip/drop-empties parser.
// PARITY: dashboard_card.py::_ENV_VALUE_RULES["TELEGRAM_ALLOWED_USERS"] @ a6d60ed
#[test]
fn unit_allowed_users_accepts_stripped_ids_empty_parts_and_trailing_comma() {
    for valid in ["123", "123, 456", "123,,456", "123,", ",  ", "\t123\n,456", ""] {
        assert!(are_numeric_user_ids(valid), "{valid}");
        assert_eq!(validate_env_value("TELEGRAM_ALLOWED_USERS", valid), Ok(()));
    }
}

// TIER: unit — non-numeric entries and embedded whitespace are rejected.
// PARITY: dashboard_card.py::_USER_ID_RE @ a6d60ed
#[test]
fn unit_allowed_users_rejects_non_numeric_entries() {
    for bad in ["abc", "123,abc", "-1", "1.2", "12 34", "12:34"] {
        assert!(!are_numeric_user_ids(bad), "{bad}");
        assert_eq!(validate_env_value("TELEGRAM_ALLOWED_USERS", bad), Err(USERS_DETAIL));
    }
    // An allowlist in the token field is equally mis-pasted.
    assert_eq!(validate_env_value("TELEGRAM_BOT_TOKEN", "123,456"), Err(BOT_TOKEN_DETAIL));
}

// TIER: unit — empty values and keys without rules are not validated.
// PARITY: messaging.py::_validate_messaging_env_value @ a6d60ed
#[test]
fn unit_validation_skips_empty_values_and_unruled_keys() {
    assert_eq!(validate_env_value("TELEGRAM_BOT_TOKEN", ""), Ok(()));
    assert_eq!(validate_env_value("TELEGRAM_ALLOWED_USERS", ""), Ok(()));
    assert_eq!(validate_env_value("UNKNOWN_KEY", "anything"), Ok(()));
    assert_eq!(
        validate_env_value("TELEGRAM_PROXY", "http://user:pass@proxy.example:8080"),
        Ok(())
    );
    assert_eq!(validate_env_value("TELEGRAM_BOT_TOKEN", VALID_TOKEN), Ok(()));
}
