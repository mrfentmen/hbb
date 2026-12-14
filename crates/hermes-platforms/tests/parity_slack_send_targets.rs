//! Parity tests for `plugins/platforms/slack/send_targets.py` @ a6d60ed.
//!
//! Oracle: upstream `tests/gateway/outbound/test_send_message_tool.py`
//! (`_parse_target_ref` Slack cases). Slack-only forms (mention, thread,
//! handle boundaries) follow the upstream regex forms directly — source as
//! oracle, gap noted.

use hermes_platforms::platforms::slack::send_targets::parse_send_target;

fn expected(chat: &str, thread: Option<&str>) -> Option<(String, Option<String>)> {
    Some((chat.to_string(), thread.map(str::to_string)))
}

#[test]
fn conversation_ids_and_thread_targets_are_explicit() {
    // PARITY: tests/gateway/outbound/test_send_message_tool.py:919-925 @ a6d60ed
    for (input, chat, thread) in [
        ("C0B0QV5434G:171.000001", "C0B0QV5434G", Some("171.000001")),
        ("C0B0QV5434G", "C0B0QV5434G", None),
        ("G123ABCDEF", "G123ABCDEF", None),
        ("D123ABCDEF", "D123ABCDEF", None),
        ("  C0B0QV5434G  ", "C0B0QV5434G", None),
        ("\u{001c}C0B0QV5434G\u{001f}", "C0B0QV5434G", None),
    ] {
        assert_eq!(parse_send_target(input), expected(chat, thread), "{input}");
    }
}

#[test]
fn user_ids_mentions_and_handles_become_internal_targets() {
    // PARITY: _SEND_USER_ID_RE / _SEND_MENTION_RE / _SEND_USER_NAME_RE @ a6d60ed
    for (input, chat) in [
        ("U123ABCDEF", "user:U123ABCDEF"),
        ("  U123ABCDEF ", "user:U123ABCDEF"),
        ("<@U123ABCDEF>", "user:U123ABCDEF"),
        ("<@U123ABCDEF|alice>", "user:U123ABCDEF"),
        ("@alice", "user_name:alice"),
        ("@a.b_c-9", "user_name:a.b_c-9"),
    ] {
        assert_eq!(parse_send_target(input), expected(chat, None), "{input}");
    }
}

#[test]
fn boundary_lengths_match_the_regex_forms() {
    // PARITY: [A-Z0-9]{8,} and [A-Za-z0-9._-]{1,80} @ a6d60ed
    let min_id = format!("C{}", "A".repeat(8));
    let short_id = format!("C{}", "A".repeat(7));
    let max_handle = format!("@{}", "a".repeat(80));
    let long_handle = format!("@{}", "a".repeat(81));

    assert_eq!(parse_send_target(&min_id), expected(min_id.as_str(), None));
    assert_eq!(parse_send_target(&short_id), None);
    assert_eq!(
        parse_send_target(&max_handle),
        expected(max_handle.trim_start_matches('@'), None)
    );
    assert_eq!(parse_send_target(&long_handle), None);
}

#[test]
fn non_explicit_and_malformed_refs_return_none() {
    // PARITY: tests/gateway/outbound/test_send_message_tool.py:948-978 @ a6d60ed
    for input in [
        "W123ABCDEF",
        "c0b0qv5434g",
        "C123",
        "X0B0QV5434G",
        "user@example.com",
        "<@U123ABCDEF|>",
        "C0B0QV5434G:171.000001:extra",
        "@al ice",
        "",
    ] {
        assert_eq!(parse_send_target(input), None, "{input}");
    }
}
