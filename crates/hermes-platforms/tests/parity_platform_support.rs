//! Parity tests for the pure platform-support leaves @ a6d60ed.
//!
//! Oracles are the upstream Python modules. Values are independent literals;
//! no expected value is recomputed from the implementation.

use hermes_platforms::platform_support::{
    buzz_send_targets, dashboard_cards, discord_adapter_hint, discord_ffmpeg_utils,
    discord_send_targets, matrix_adapter_hint, matrix_adapter_sync, matrix_send_targets,
    matrix_session_proxy,
    slack_adapter_hint, slack_reactions_context, slack_slash_payload, telegram_adapter_hint,
    telegram_draft_budget, telegram_intake,
};
use std::collections::BTreeMap;

/// Oracle: Buzz UUID targets are explicit; non-UUIDs fall through.
#[test]
fn buzz_send_target_accepts_only_uuids() {
    let uuid = "123e4567-e89b-12d3-a456-426614174000";
    assert_eq!(
        buzz_send_targets::parse_send_target(&format!("  {uuid}  ")),
        Some((uuid.to_string(), None))
    );
    assert_eq!(
        buzz_send_targets::parse_send_target("123E4567-E89B-12D3-A456-426614174000"),
        Some(("123E4567-E89B-12D3-A456-426614174000".to_string(), None))
    );
    assert_eq!(buzz_send_targets::parse_send_target("home"), None);
    assert_eq!(
        buzz_send_targets::parse_send_target("123e4567-e89b-12d3-a456-42661417400"),
        None
    );
}

/// Oracle: Discord snowflakes, optional thread, and the standalone policy.
#[test]
fn discord_send_targets_and_policy_match_upstream() {
    assert_eq!(
        discord_send_targets::parse_send_target(" 123 "),
        Some(("123".to_string(), None))
    );
    assert_eq!(
        discord_send_targets::parse_send_target("-123:456"),
        Some(("-123".to_string(), Some("456".to_string())))
    );
    assert_eq!(discord_send_targets::parse_send_target("123:"), None);
    assert_eq!(discord_send_targets::parse_send_target("abc"), None);
    let policy = discord_send_targets::STANDALONE_SEND;
    assert_eq!(policy.label, "Discord");
    assert!(policy.media && policy.all_sends && policy.captionable);
    assert!(policy.empty_list_between_chunks);
    assert_eq!(policy.reply_file_over, 8);
}

/// Oracle: Matrix `room:$event` uses the last `:$`.
#[test]
fn matrix_send_target_splits_on_last_colon_dollar() {
    assert_eq!(
        matrix_send_targets::parse_send_target("!room:server:$event"),
        Some(("!room:server".to_string(), Some("$event".to_string())))
    );
    assert_eq!(
        matrix_send_targets::parse_send_target("!room"),
        None
    );
    assert_eq!(
        matrix_send_targets::parse_send_target(":$event"),
        None
    );
}

/// Oracle: platform hints carry the upstream platform-specific bytes.
#[test]
fn platform_hints_match_upstream_markers() {
    assert!(discord_adapter_hint::PLATFORM_HINT.contains("Discord renders standard markdown natively"));
    assert!(discord_adapter_hint::PLATFORM_HINT.ends_with("sent as attachments."));
    assert!(slack_adapter_hint::PLATFORM_HINT.contains("Slack workspace"));
    assert!(slack_adapter_hint::PLATFORM_HINT.ends_with("uploaded as attachments."));
    assert!(matrix_adapter_hint::PLATFORM_HINT.contains("Your markdown converts to HTML"));
    assert!(matrix_adapter_hint::PLATFORM_HINT.contains("||spoilers||"));
    assert!(telegram_adapter_hint::PLATFORM_HINT.contains("You are on Telegram."));
    assert!(telegram_adapter_hint::PLATFORM_HINT.ends_with("other formats as documents."));
    assert!(telegram_adapter_hint::CLARIFY_TOOL_NOTE.contains("tappable buttons"));
}

/// Oracle: Telegram card fields and write checks.
#[test]
fn telegram_dashboard_card_validates_upstream_values() {
    let card = dashboard_cards::TELEGRAM;
    assert_eq!(card.description, "Run Hermes from Telegram DMs, groups, and topics.");
    assert_eq!(card.docs_url, "https://core.telegram.org/bots/features#botfather");
    assert_eq!(
        card.env_vars,
        [
            "TELEGRAM_BOT_TOKEN",
            "TELEGRAM_ALLOWED_USERS",
            "TELEGRAM_PROXY"
        ]
        .as_slice()
    );
    assert!(dashboard_cards::validate(&card, "TELEGRAM_BOT_TOKEN", "123456789:ABCDEFGHIJKLMNOPQRSTUVWXYZabcd").is_ok());
    assert!(dashboard_cards::validate(&card, "TELEGRAM_BOT_TOKEN", "123:short").is_err());
    assert!(dashboard_cards::validate(&card, "TELEGRAM_ALLOWED_USERS", "1, 2,3").is_ok());
    assert!(dashboard_cards::validate(&card, "TELEGRAM_ALLOWED_USERS", "1, @user").is_err());
}

/// Oracle: Slack card fields and write checks.
#[test]
fn slack_dashboard_card_validates_upstream_values() {
    let card = dashboard_cards::SLACK;
    assert_eq!(
        card.description,
        "Use Hermes from Slack via Socket Mode. Add allowed Slack member IDs so connected bots can respond."
    );
    assert_eq!(card.docs_url, "https://api.slack.com/apps");
    assert_eq!(
        card.env_vars,
        ["SLACK_BOT_TOKEN", "SLACK_APP_TOKEN", "SLACK_ALLOWED_USERS"].as_slice()
    );
    assert!(dashboard_cards::validate(&card, "SLACK_BOT_TOKEN", "xoxb-123").is_ok());
    assert!(dashboard_cards::validate(&card, "SLACK_BOT_TOKEN", "xapp-123").is_err());
    assert!(dashboard_cards::validate(&card, "SLACK_APP_TOKEN", "xapp-123").is_ok());
    assert!(dashboard_cards::validate(&card, "SLACK_ALLOWED_USERS", "U01ABC2DEF3, *").is_ok());
    assert!(dashboard_cards::validate(&card, "SLACK_ALLOWED_USERS", "bob").is_err());
}

/// Oracle: ffmpeg precedence: explicit, shared lookup, winget, then PATH.
#[test]
fn discord_ffmpeg_discovery_matches_precedence() {
    assert_eq!(
        discord_ffmpeg_utils::resolve_ffmpeg_executable(
            Some(" /opt/ffmpeg "),
            Some("/usr/bin/ffmpeg".to_string()),
            &["/winget/ffmpeg.exe".to_string()]
        ),
        "/opt/ffmpeg"
    );
    assert_eq!(
        discord_ffmpeg_utils::resolve_ffmpeg_executable(
            Some("  "),
            Some("/usr/bin/ffmpeg".to_string()),
            &["/winget/ffmpeg.exe".to_string()]
        ),
        "/usr/bin/ffmpeg"
    );
    assert_eq!(
        discord_ffmpeg_utils::resolve_ffmpeg_executable(
            None,
            None,
            &["/winget/a/ffmpeg.exe".to_string(), "/winget/b/ffmpeg.exe".to_string()]
        ),
        "/winget/b/ffmpeg.exe"
    );
    assert_eq!(
        discord_ffmpeg_utils::resolve_ffmpeg_executable(None, None, &[]),
        "ffmpeg"
    );
}

/// Oracle: a SOCKS proxy without its connector is ignored for redaction.
#[test]
fn matrix_session_proxy_falls_back_when_socks_connector_missing() {
    assert_eq!(
        matrix_session_proxy::matrix_redaction_proxy(Some("http://proxy:8080"), false, None),
        Some("http://proxy:8080".to_string())
    );
    assert_eq!(
        matrix_session_proxy::matrix_redaction_proxy(
            Some("socks5://proxy:1080"),
            true,
            Some("http://env:3128".to_string())
        ),
        Some("http://env:3128".to_string())
    );
    assert_eq!(
        matrix_session_proxy::matrix_redaction_proxy(
            Some("socks5://proxy:1080"),
            false,
            Some("http://env:3128".to_string())
        ),
        Some("socks5://proxy:1080".to_string())
    );
}

/// Oracle: structured Matrix auth errors stop the loop; 5xx/timeout retry.
#[test]
fn matrix_permanent_auth_errors_use_only_structured_signals() {
    use matrix_adapter_sync::MatrixAuthError;
    for errcode in ["m_unknown_token", "m_missing_token", "m_forbidden", " M_FORBIDDEN "] {
        assert!(matrix_adapter_sync::is_permanent_matrix_auth_error(&MatrixAuthError {
            errcode: Some(errcode.to_string()),
            http_status: None,
        }));
    }
    assert!(matrix_adapter_sync::is_permanent_matrix_auth_error(&MatrixAuthError {
        errcode: None,
        http_status: Some(403),
    }));
    assert!(!matrix_adapter_sync::is_permanent_matrix_auth_error(&MatrixAuthError {
        errcode: Some("m_unknown".to_string()),
        http_status: Some(500),
    }));
    assert!(!matrix_adapter_sync::is_permanent_matrix_auth_error(&MatrixAuthError {
        errcode: None,
        http_status: None,
    }));
}

/// Oracle: channel posts count; business messages never do.
#[test]
fn telegram_intake_accepts_messages_but_drops_business() {
    use telegram_intake::TelegramUpdate;
    assert_eq!(
        telegram_intake::effective_update_message(&TelegramUpdate {
            effective_message: Some(7),
            message: None,
            business_message: None,
            edited_business_message: None,
        }),
        Some(7)
    );
    assert_eq!(
        telegram_intake::effective_update_message(&TelegramUpdate {
            effective_message: Some(7),
            message: Some(6),
            business_message: None,
            edited_business_message: None,
        }),
        Some(7)
    );
    assert_eq!(
        telegram_intake::effective_update_message(&TelegramUpdate {
            effective_message: Some(7),
            message: Some(6),
            business_message: Some(7),
            edited_business_message: None,
        }),
        None
    );
}

/// Oracle: Slack slash mapping and thread-anchor precedence.
#[test]
fn slack_slash_payload_matches_upstream() {
    use slack_slash_payload::{slash_command_text, slash_thread_id, SlashPayload};
    let mut subcommands = BTreeMap::new();
    subcommands.insert("status".to_string(), "/status".to_string());
    let native = SlashPayload {
        command: Some("/deploy".to_string()),
        text: Some("  now ".to_string()),
        ..Default::default()
    };
    assert_eq!(slash_command_text(&native, &subcommands), "/deploy   now ");
    let compact = SlashPayload {
        command: Some("/hermes".to_string()),
        text: Some("compact now".to_string()),
        ..Default::default()
    };
    assert_eq!(slash_command_text(&compact, &subcommands), "/compress now");
    let help = SlashPayload {
        command: Some("/hermes".to_string()),
        text: None,
        ..Default::default()
    };
    assert_eq!(slash_command_text(&help, &subcommands), "/help");
    let thread = SlashPayload {
        thread_ts: Some("top".to_string()),
        message: Some(slack_slash_payload::NestedTimestamps {
            thread_ts: Some("nested".to_string()),
            message_ts: Some("msg".to_string()),
        }),
        ..Default::default()
    };
    assert_eq!(slash_thread_id(&thread), Some("top".to_string()));
}

/// Oracle: Telegram draft/typing budget claims 20 per 5s, 40 per 30s.
#[test]
fn telegram_draft_budget_enforces_both_windows() {
    let mut budget = telegram_draft_budget::TelegramAiActionBudget::default();
    for _ in 0..20 {
        assert_eq!(budget.claim("chat", 0.0), 0.0);
    }
    assert_eq!(budget.claim("chat", 0.0), 5.0);
    assert_eq!(budget.claim("chat", 5.0), 0.0);
}

/// Oracle: BlueBubbles gateway env bridge declarations and application.
#[test]
fn bluebubbles_gateway_env_matches_upstream() {
    use hermes_platforms::platforms::bluebubbles;
    use serde_json::Value;

    assert_eq!(
        bluebubbles::ENV_ENABLE_CREDENTIALS,
        ["BLUEBUBBLES_SERVER_URL", "BLUEBUBBLES_PASSWORD"]
    );
    assert_eq!(bluebubbles::AUTHZ.allowed_users_env, "BLUEBUBBLES_ALLOWED_USERS");
    assert_eq!(bluebubbles::AUTHZ.allow_all_env, "BLUEBUBBLES_ALLOW_ALL_USERS");
    assert!(bluebubbles::AUTHZ.allowlist_suppresses_pairing);

    let env = |name: &str| -> Option<String> {
        match name {
            "BLUEBUBBLES_SERVER_URL" => Some("http://mac.local:1234/".to_string()),
            "BLUEBUBBLES_PASSWORD" => Some("secret".to_string()),
            "BLUEBUBBLES_WEBHOOK_PORT" => Some("9000".to_string()),
            "BLUEBUBBLES_MENTION_PATTERNS" => Some(r#"["@hermes"]"#.to_string()),
            "BLUEBUBBLES_HOME_CHANNEL" => Some("iMessage;-;+1555".to_string()),
            "BLUEBUBBLES_HOME_CHANNEL_THREAD_ID" => Some("t1".to_string()),
            _ => None,
        }
    };
    let mut config = bluebubbles::PlatformConfig::default();
    bluebubbles::apply_env_overrides_with(&env, &mut config);
    assert!(config.enabled);
    assert_eq!(config.extra.get("server_url"), Some(&Value::String("http://mac.local:1234".to_string())));
    assert_eq!(config.extra.get("password"), Some(&Value::String("secret".to_string())));
    assert_eq!(config.extra.get("webhook_host"), Some(&Value::String("127.0.0.1".to_string())));
    assert_eq!(config.extra.get("webhook_port"), Some(&Value::from(9000)));
    assert_eq!(config.extra.get("webhook_path"), Some(&Value::String("/bluebubbles-webhook".to_string())));
    assert_eq!(config.extra.get("require_mention"), Some(&Value::Bool(false)));
    assert_eq!(config.extra.get("mention_patterns"), Some(&serde_json::json!(["@hermes"])));
    let home = config.home_channel.expect("home channel");
    assert_eq!(home.platform, "bluebubbles");
    assert_eq!(home.chat_id, "iMessage;-;+1555");
    assert_eq!(home.thread_id.as_deref(), Some("t1"));
}

/// Oracle: Slack reaction markers cap at 8 and sanitize names.
#[test]
fn slack_reaction_markers_match_upstream() {
    let one = serde_json::json!({"reactions": [{"name": "white_check_mark", "count": 12}]});
    assert_eq!(
        slack_reactions_context::slack_reactions_marker(&one),
        "[reactions: :white_check_mark:×12]"
    );
    let unsafe_name = serde_json::json!({"reactions": [{"name": "bad name!!!", "count": 1}]});
    assert_eq!(
        slack_reactions_context::slack_reactions_marker(&unsafe_name),
        "[reactions: :badname:]"
    );
    let reactions: Vec<serde_json::Value> = (0..9)
        .map(|index| serde_json::json!({"name": format!("r{index}"), "count": 1}))
        .collect();
    let many = serde_json::json!({"reactions": reactions});
    assert_eq!(
        slack_reactions_context::slack_reactions_marker(&many),
        "[reactions: :r0: :r1: :r2: :r3: :r4: :r5: :r6: :r7: +1 more]"
    );
}
