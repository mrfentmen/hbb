//! Upstream-derived parity for `plugins.platforms.discord.send_targets` @
//! `a6d60ed`. Target cases come from
//! `tests/gateway/outbound/test_send_message_tool.py::TestParseTargetRef`
//! (`test_explicit_targets_round_trip_chat_and_thread` and
//! `test_prefixes_and_suffixes_are_platform_scoped`, Discord rows).

use hermes_platforms::platforms::discord::send_targets::{
    parse_send_target, StandaloneSendPolicy, STANDALONE_SEND,
};

#[test]
fn discord_explicit_targets_round_trip_chat_and_thread() {
    let cases = [
        ("-1001234567890:17585", "-1001234567890", Some("17585")),
        ("1003724596514", "1003724596514", None),
        ("  123456:789  ", "123456", Some("789")),
        ("\t123456:789\n", "123456", Some("789")),
    ];
    for (target, channel_id, thread_id) in cases {
        let parsed =
            parse_send_target(target).unwrap_or_else(|| panic!("{target:?} must be explicit"));
        assert_eq!(parsed.channel_id, channel_id, "target {target:?}");
        assert_eq!(parsed.thread_id, thread_id, "target {target:?}");
    }
}

#[test]
fn discord_non_snowflake_targets_are_not_explicit() {
    // Upstream's Discord rows that must fall through to directory resolution,
    // plus the malformed forms the regex rejects.
    for target in [
        "@someone",
        "+15551234567",
        "C0B0QV5434G",
        "user@example.com",
        "123:",
        "123:abc",
        "123:456:789",
        "-",
        "",
        "12 3",
        "-123:-456",
    ] {
        assert!(
            parse_send_target(target).is_none(),
            "{target:?} must not be claimed by the Discord parser"
        );
    }
}

#[test]
fn discord_standalone_send_policy_matches_upstream_kwargs() {
    assert_eq!(
        STANDALONE_SEND,
        StandaloneSendPolicy {
            label: "Discord",
            media: true,
            all_sends: true,
            sends_while_disabled: false,
            captionable: true,
            empty_list_between_chunks: true,
            forward_force_document: false,
            mentions: false,
            text_direct: false,
            reply_file_over: 8,
            media_via_adapter: false,
        }
    );
}
