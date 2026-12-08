//! Parity oracles for `tools/mcp/health.py` @ a6d60ed.
//! Upstream oracles: `tests/tools/mcp/test_mcp_dynamic_discovery.py`
//! (refresh/message dispatch), `test_mcp_server_log_notifications.py`
//! (level map, server tag, never-raise), `test_mcp_stdio_children_dead.py`
//! (aggregate liveness), `test_mcp_capability_gating.py` (keepalive
//! ping/list_tools fallback, recycle wake), `test_mcp_rapid_drop_budget.py`
//! (proven clears budget), `test_mcp_tool.py` (recycle deadlines).

use hermes_tools::mcp_health::{
    fail_inflight_flags_race, fail_inflight_message, inflight_victim_count,
    is_http_config, is_method_not_found_message, keepalive_after_list_tools_for_timeout,
    keepalive_after_ping, log_origin, mcp_log_level, mcp_toolset_name, message_action,
    next_stdio_recycle_deadline, owned_for_dereg, refresh_change_lines, stdio_children_dead,
    stdio_recycle_deadlines, stdio_recycle_reason, truncate_log_data, KeepaliveNext,
    LifecycleClocks, McpLogLevel, MessageAction, NotificationKind, PingOutcome, SessionHealth,
    SuspectState, KEEPALIVE_RPC_TIMEOUT_SECS, LOG_DATA_CAP, LOG_TRUNCATION_SUFFIX,
    STDIO_WATCH_POLL_SECS,
};
use std::collections::HashMap;

fn owned_map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn keepalive_timeout_matches_upstream() {
    assert_eq!(KEEPALIVE_RPC_TIMEOUT_SECS, 30.0);
    assert_eq!(STDIO_WATCH_POLL_SECS, 0.25);
    assert_eq!(LOG_DATA_CAP, 2000);
    assert_eq!(LOG_TRUNCATION_SUFFIX, "... [truncated]");
}

#[test]
fn http_detection_uses_url_key_presence() {
    assert!(is_http_config(true));
    assert!(!is_http_config(false));
}

#[test]
fn lifecycle_and_recycled_stdio() {
    let mut clocks = LifecycleClocks::new(100.0);
    assert!(!clocks.is_recycled_stdio(false));
    assert!(!clocks.is_recycled_stdio(true));
    clocks.mark_tool_call(120.0);
    assert_eq!(clocks.last_tool_call_at, 120.0);
    assert_eq!(clocks.lifecycle_started_at, 100.0);
    clocks.mark_lifecycle_started(200.0);
    assert_eq!(clocks.lifecycle_started_at, 200.0);
    assert_eq!(clocks.last_tool_call_at, 200.0);
    assert_eq!(clocks.recycled_reason, None);
    clocks.mark_stdio_recycled("idle_timeout_seconds");
    assert_eq!(
        clocks.recycled_reason.as_deref(),
        Some("idle_timeout_seconds")
    );
    assert!(clocks.is_recycled_stdio(false));
    assert!(!clocks.is_recycled_stdio(true));
    clocks.mark_lifecycle_started(300.0);
    assert_eq!(clocks.recycled_reason, None);
    assert!(!clocks.is_recycled_stdio(false));
}

#[test]
fn recycle_deadlines_empty_for_http_or_locked_rpc() {
    assert!(stdio_recycle_deadlines(0.0, 0.0, Some(60.0), Some(30.0), true, false).is_empty());
    assert!(stdio_recycle_deadlines(0.0, 0.0, Some(60.0), Some(30.0), false, true).is_empty());
    assert!(stdio_recycle_deadlines(0.0, 0.0, None, None, false, false).is_empty());
}

#[test]
fn recycle_deadlines_order_and_reason_lifetime_wins() {
    let deadlines = stdio_recycle_deadlines(100.0, 150.0, Some(60.0), Some(30.0), false, false);
    assert_eq!(
        deadlines,
        vec![
            (160.0, "max_lifetime_seconds"),
            (180.0, "idle_timeout_seconds")
        ]
    );
    assert_eq!(stdio_recycle_reason(&deadlines, 159.9), None);
    assert_eq!(
        stdio_recycle_reason(&deadlines, 160.0),
        Some("max_lifetime_seconds")
    );
    assert_eq!(
        stdio_recycle_reason(&deadlines, 200.0),
        Some("max_lifetime_seconds")
    );
    assert_eq!(next_stdio_recycle_deadline(&deadlines), Some(160.0));
}

#[test]
fn recycle_reason_idle_only_and_next_deadline() {
    let deadlines = stdio_recycle_deadlines(0.0, 50.0, None, Some(10.0), false, false);
    assert_eq!(deadlines, vec![(60.0, "idle_timeout_seconds")]);
    assert_eq!(stdio_recycle_reason(&deadlines, 59.9), None);
    assert_eq!(
        stdio_recycle_reason(&deadlines, 60.0),
        Some("idle_timeout_seconds")
    );
    assert_eq!(next_stdio_recycle_deadline(&deadlines), Some(60.0));
    let empty: Vec<(f64, &str)> = Vec::new();
    assert_eq!(stdio_recycle_reason(&empty, 999.0), None);
    assert_eq!(next_stdio_recycle_deadline(&empty), None);
}

#[test]
fn all_mcp_log_levels_mapped_with_info_default() {
    assert_eq!(mcp_log_level("debug"), McpLogLevel::Debug);
    assert_eq!(mcp_log_level("info"), McpLogLevel::Info);
    assert_eq!(mcp_log_level("notice"), McpLogLevel::Info);
    assert_eq!(mcp_log_level("warning"), McpLogLevel::Warning);
    assert_eq!(mcp_log_level("error"), McpLogLevel::Error);
    assert_eq!(mcp_log_level("critical"), McpLogLevel::Error);
    assert_eq!(mcp_log_level("alert"), McpLogLevel::Error);
    assert_eq!(mcp_log_level("emergency"), McpLogLevel::Error);
    assert_eq!(mcp_log_level("INFO"), McpLogLevel::Info);
    assert_eq!(mcp_log_level("bogus"), McpLogLevel::Info);
}

#[test]
fn log_data_truncation_caps_at_2000_chars() {
    assert_eq!(truncate_log_data("hello"), "hello");
    let exact = "x".repeat(2000);
    assert_eq!(truncate_log_data(&exact), exact);
    let over = "y".repeat(2001);
    let truncated = truncate_log_data(&over);
    assert_eq!(truncated, format!("{}{}", "y".repeat(2000), "... [truncated]"));
    let emoji_over: String = std::iter::repeat("😀").take(2001).collect();
    let truncated_emoji = truncate_log_data(&emoji_over);
    assert_eq!(truncated_emoji.chars().count(), 2000 + "... [truncated]".len());
}

#[test]
fn log_origin_tags_server_and_optional_logger() {
    assert_eq!(log_origin("srv", None), "srv");
    assert_eq!(log_origin("srv", Some("")), "srv");
    assert_eq!(log_origin("srv", Some("http")), "srv/http");
}

#[test]
fn message_dispatch_only_tools_list_changed_refreshes() {
    assert_eq!(
        message_action(true, true, true, Some(NotificationKind::ToolListChanged)),
        MessageAction::Ignore
    );
    assert_eq!(
        message_action(false, false, true, Some(NotificationKind::ToolListChanged)),
        MessageAction::Ignore
    );
    assert_eq!(
        message_action(false, true, false, Some(NotificationKind::ToolListChanged)),
        MessageAction::Ignore
    );
    assert_eq!(
        message_action(
            false,
            true,
            true,
            Some(NotificationKind::ToolListChanged)
        ),
        MessageAction::ScheduleRefresh
    );
    for kind in [
        Some(NotificationKind::PromptListChanged),
        Some(NotificationKind::ResourceListChanged),
        Some(NotificationKind::Other),
        None,
    ] {
        assert_eq!(
            message_action(false, true, true, kind),
            MessageAction::Ignore
        );
    }
}

#[test]
fn dereg_only_owned_toolset_names() {
    let map = owned_map(&[
        ("mcp__srv__a", "mcp-srv"),
        ("mcp__srv__b", "mcp-other"),
        ("plain", "mcp-srv"),
    ]);
    let names = vec![
        "mcp__srv__a".to_string(),
        "mcp__srv__b".to_string(),
        "plain".to_string(),
        "missing".to_string(),
    ];
    assert_eq!(mcp_toolset_name("srv"), "mcp-srv");
    assert_eq!(
        owned_for_dereg(&names, "srv", &|name| map.get(name).cloned()),
        vec!["mcp__srv__a".to_string()]
    );
}

#[test]
fn refresh_diff_sorted_and_change_lines() {
    let old = vec!["mcp__s__b".to_string(), "mcp__s__a".to_string()];
    let new = vec!["mcp__s__b".to_string(), "mcp__s__c".to_string()];
    let (added, removed) = hermes_tools::mcp_health::diff_tool_names(&old, &new);
    assert_eq!(added, vec!["mcp__s__c".to_string()]);
    assert_eq!(removed, vec!["mcp__s__a".to_string()]);
    assert_eq!(
        refresh_change_lines(&added, &removed),
        vec![
            "added: mcp__s__c".to_string(),
            "removed: mcp__s__a".to_string()
        ]
    );
    let (added, removed) =
        hermes_tools::mcp_health::diff_tool_names(&old, &old.clone());
    assert!(added.is_empty() && removed.is_empty());
    assert!(refresh_change_lines(&added, &removed).is_empty());
}

#[test]
fn keepalive_prefers_ping_then_falls_back_with_tools() {
    assert_eq!(
        keepalive_after_ping(PingOutcome::Ok, true),
        KeepaliveNext::Healthy
    );
    assert_eq!(
        keepalive_after_ping(PingOutcome::Ok, false),
        KeepaliveNext::Healthy
    );
    assert_eq!(
        keepalive_after_ping(PingOutcome::MethodNotFound, true),
        KeepaliveNext::UseListTools
    );
    assert_eq!(
        keepalive_after_ping(PingOutcome::MethodNotFound, false),
        KeepaliveNext::Propagate
    );
    assert_eq!(
        keepalive_after_ping(PingOutcome::Timeout, true),
        KeepaliveNext::UseListTools
    );
    assert_eq!(
        keepalive_after_ping(PingOutcome::Timeout, false),
        KeepaliveNext::Propagate
    );
    assert_eq!(
        keepalive_after_ping(PingOutcome::OtherFailure, true),
        KeepaliveNext::Propagate
    );
    assert_eq!(
        keepalive_after_list_tools_for_timeout(true),
        KeepaliveNext::Healthy
    );
    assert_eq!(
        keepalive_after_list_tools_for_timeout(false),
        KeepaliveNext::Propagate
    );
}

#[test]
fn method_not_found_matches_code_and_markers() {
    assert!(is_method_not_found_message(Some(-32601), "anything"));
    assert!(is_method_not_found_message(None, "Method not found"));
    assert!(is_method_not_found_message(None, "Unknown method: ping"));
    assert!(is_method_not_found_message(None, "not found: ping"));
    assert!(is_method_not_found_message(None, "code -32601 here"));
    assert!(!is_method_not_found_message(None, "session terminated"));
    assert!(!is_method_not_found_message(Some(-32000), "tool blew up"));
    assert!(!is_method_not_found_message(None, ""));
}

#[test]
fn proven_clears_budget_once() {
    let mut health = SessionHealth {
        session_proven: false,
        reconnect_retries: 4,
        park_reason: Some("flap".to_string()),
        parked_probe_failures: 2,
        was_parked: true,
        permanent_grace_used: true,
        teardown_race: true,
    };
    assert!(health.mark_proven());
    assert!(health.session_proven);
    assert_eq!(health.reconnect_retries, 0);
    assert_eq!(health.park_reason, None);
    assert_eq!(health.parked_probe_failures, 0);
    assert!(!health.was_parked);
    assert!(!health.permanent_grace_used);
    assert!(!health.teardown_race);
    assert!(!health.mark_proven());
}

#[test]
fn suspect_latches_once_and_empty_clears() {
    let mut suspect = SuspectState::default();
    assert!(suspect.mark_suspect("tore down 2 in-flight call(s)"));
    assert_eq!(
        suspect.reason.as_deref(),
        Some("tore down 2 in-flight call(s)")
    );
    assert!(!suspect.mark_suspect("another"));
    assert_eq!(
        suspect.reason.as_deref(),
        Some("tore down 2 in-flight call(s)")
    );
    suspect.mark_suspect("");
    assert_eq!(suspect.reason, None);
    assert!(suspect.mark_suspect("fresh"));
}

#[test]
fn inflight_counts_not_done_and_message() {
    assert_eq!(inflight_victim_count(&[]), 0);
    assert_eq!(inflight_victim_count(&[true, true]), 0);
    assert_eq!(inflight_victim_count(&[false, true, false]), 2);
    assert_eq!(
        fail_inflight_message("teardown", 2),
        "teardown tore down 2 in-flight call(s)"
    );
    assert!(!fail_inflight_flags_race(0));
    assert!(fail_inflight_flags_race(1));
}

#[test]
fn stdio_children_dead_fail_open_and_aggregate() {
    assert!(!stdio_children_dead(false, &[], |_| Some(false)));
    assert!(!stdio_children_dead(true, &[1], |_| Some(false)));
    assert!(stdio_children_dead(false, &[111, 222], |_| Some(false)));
    assert!(!stdio_children_dead(false, &[60634], |_| Some(true)));
    assert!(!stdio_children_dead(false, &[111, 222], |pid| Some(pid != 111)));
    assert!(!stdio_children_dead(false, &[1], |_| None));
}
