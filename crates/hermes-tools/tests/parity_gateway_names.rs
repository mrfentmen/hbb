//! Parity oracles for `tools/connectors/gateway/names.py` @ a6d60ed.
//! Covers `tests/tools/test_connector_names.py` (encode cases, candidate
//! order, wire recovery) plus the name-codec section of
//! `tests/tools/test_connectors_gateway_merge.py` (round trip, malformed
//! rejection, case preservation).

use hermes_tools::gateway_names::{
    format_connector_name, is_connector_name, parse_connector_name, vendor_slug_candidates,
    CONNECTOR_BATCH_SENTINEL, CONNECTOR_NAME_PREFIX,
};

const ENCODE_CASES: &[(&str, &str, &str, bool)] = &[
    ("gmail", "GMAIL_GET_PROFILE", "connectors__gmail__GET_PROFILE", true),
    (
        "better_stack_mcp",
        "BETTER_STACK_MCP_ACKNOWLEDGE_INCIDENT",
        "connectors__better_stack_mcp__ACKNOWLEDGE_INCIDENT",
        true,
    ),
    ("gmail", "FETCH_PROFILE", "connectors__gmail__FETCH_PROFILE", false),
    ("gmail", "GMAIL", "connectors__gmail__GMAIL", false),
    (
        "granola",
        "GRANOLA_MCP_GET_MEETINGS",
        "connectors__granola__MCP_GET_MEETINGS",
        true,
    ),
];

#[test]
fn constants_match_upstream() {
    assert_eq!(CONNECTOR_NAME_PREFIX, "connectors__");
    assert_eq!(CONNECTOR_BATCH_SENTINEL, "connectors__execute");
}

#[test]
fn format_strips_only_the_exact_toolkit_prefix() {
    for (connector, vendor_slug, composed, _) in ENCODE_CASES {
        assert_eq!(format_connector_name(connector, vendor_slug), *composed);
    }
}

#[test]
fn vendor_slug_candidates_are_prefixed_then_literal() {
    assert_eq!(
        vendor_slug_candidates("gmail", "GET_PROFILE"),
        (
            "GMAIL_GET_PROFILE".to_string(),
            "GET_PROFILE".to_string()
        )
    );
}

#[test]
fn every_encoded_vendor_slug_has_a_wire_recovery_candidate() {
    for (connector, vendor_slug, composed, stripped) in ENCODE_CASES {
        let parsed = parse_connector_name(composed).expect("encoded name parses");
        let candidates = vendor_slug_candidates(&parsed.connector, &parsed.tool);
        assert!(candidates.0 == *vendor_slug || candidates.1 == *vendor_slug);
        if *stripped {
            assert_eq!(candidates.0, *vendor_slug);
        }
    }
}

#[test]
fn parse_round_trips_and_keeps_tool_slug_underscores() {
    let name = format_connector_name("gmail", "GMAIL_SEND_EMAIL");
    let parsed = parse_connector_name(&name).expect("round trip parses");
    assert_eq!(parsed.connector, "gmail");
    assert_eq!(parsed.tool, "SEND_EMAIL");
    assert_eq!(parsed.raw, name);
}

#[test]
fn parse_rejects_malformed_names_without_raising() {
    for bad in [
        "",
        "tool_search",
        "connectors__",
        "connectors____",
        "connectors__gmail",
        "connectors__gmail__",
        "connectors____GMAIL_SEND_EMAIL",
        CONNECTOR_BATCH_SENTINEL,
    ] {
        assert_eq!(parse_connector_name(bad), None, "rejects {bad:?}");
    }
}

#[test]
fn parse_preserves_case_both_directions() {
    let parsed =
        parse_connector_name("connectors__GitHub__Create_Issue").expect("case preserved");
    assert_eq!(parsed.connector, "GitHub");
    assert_eq!(parsed.tool, "Create_Issue");
}

#[test]
fn is_connector_name_is_prefix_match_only() {
    assert!(is_connector_name("connectors__gmail__SEND_EMAIL"));
    assert!(is_connector_name("connectors__broken"));
    assert!(!is_connector_name("tool_search"));
    assert!(!is_connector_name(""));
}
