//! Upstream-derived parity for `plugins/platforms/matrix/send_targets.py`.
//! Contract source: `tests/gateway/outbound/test_send_message_tool.py` —
//! `TestParseTargetRef` (room:thread-event, bare ids, fall-through cases).

use hermes_platforms::platforms::matrix_send_targets::parse_send_target;

#[test]
fn thread_ref_splits_on_last_colon_dollar() {
    // Room ids contain ':', so the split must be the LAST ":$" (upstream rfind).
    assert_eq!(
        parse_send_target("!HLOQwxYGgFPMPJUSNR:matrix.org:$thread123:matrix.org"),
        Some((
            "!HLOQwxYGgFPMPJUSNR:matrix.org".into(),
            "$thread123:matrix.org".into()
        ))
    );
    assert_eq!(
        parse_send_target("!room:server.org:$one:$two"),
        Some(("!room:server.org:$one".into(), "$two".into()))
    );
}

#[test]
fn trims_surrounding_whitespace() {
    assert_eq!(
        parse_send_target("  !room:matrix.org:$thr  "),
        Some(("!room:matrix.org".into(), "$thr".into()))
    );
}

#[test]
fn bare_room_user_alias_and_numeric_ids_are_not_claimed() {
    // Bare !room / @user go via the generic rule (numeric check keeps precedence);
    // #alias needs directory resolution.
    for ref_str in [
        "!HLOQwxYGgFPMPJUSNR:matrix.org",
        "@hermes:matrix.org",
        "#general:matrix.org",
        "1234567890",
        "   ",
    ] {
        assert_eq!(parse_send_target(ref_str), None, "{ref_str}");
    }
}

#[test]
fn leading_separator_is_not_claimed() {
    // Upstream requires split_idx > 0: ":$thread" has no room id to address.
    assert_eq!(parse_send_target(":$thread"), None);
}

#[test]
fn empty_thread_id_is_still_claimed() {
    // Upstream returns the empty event id verbatim; validation is a later stage.
    assert_eq!(
        parse_send_target("!room:$"),
        Some(("!room".into(), String::new()))
    );
}
