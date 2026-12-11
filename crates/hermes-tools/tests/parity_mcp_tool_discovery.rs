//! Parity oracles for `tools/mcp/discovery.py` @ a6d60ed, via its shim
//! `tools/mcp_tool_discovery.py` (34 LOC).
//!
//! Upstream oracles: `tests/tools/mcp/test_mcp_dynamic_discovery.py` (lazy
//! vs eager registration), `test_mcp_auth_park_discovery_nudge.py` (parked
//! servers ignore discovery until credentials change), and the status ladder
//! asserted by the banner/TUI surfaces through `get_mcp_status`.

use hermes_tools::mcp_tool_discovery::{
    ServerStatus, classify_server_status, connect_backoff_secs, discovery_pass_timeout_secs,
    infer_transport, is_connect_candidate, is_parallel_safe_tool, mcp_server_enabled,
    parse_boolish, resolve_discovery_concurrency, resolve_parallel_opt_in, resolve_server_lazy,
    status_entry, ConnectCooldown, DISCOVERY_CONNECT_CONCURRENCY_DEFAULT,
};
use std::collections::HashSet;

fn val(json: serde_json::Value) -> Option<serde_json::Value> {
    Some(json)
}

#[test]
fn concurrency_default_and_unlimited() {
    assert_eq!(resolve_discovery_concurrency(None), DISCOVERY_CONNECT_CONCURRENCY_DEFAULT);
    assert_eq!(resolve_discovery_concurrency(val(serde_json::json!(0))), 0);
    assert_eq!(resolve_discovery_concurrency(val(serde_json::json!(2))), 2);
}

#[test]
fn concurrency_rejects_bool_negative_and_non_integer() {
    // Upstream warns and keeps the default for bool / negative / non-int.
    assert_eq!(
        resolve_discovery_concurrency(val(serde_json::json!(true))),
        DISCOVERY_CONNECT_CONCURRENCY_DEFAULT
    );
    assert_eq!(
        resolve_discovery_concurrency(val(serde_json::json!(-1))),
        DISCOVERY_CONNECT_CONCURRENCY_DEFAULT
    );
    assert_eq!(
        resolve_discovery_concurrency(val(serde_json::json!(2.5))),
        DISCOVERY_CONNECT_CONCURRENCY_DEFAULT
    );
    assert_eq!(
        resolve_discovery_concurrency(val(serde_json::json!("4"))),
        DISCOVERY_CONNECT_CONCURRENCY_DEFAULT
    );
}

#[test]
fn backoff_is_geometric_and_capped() {
    assert_eq!(connect_backoff_secs(0), 0.0);
    assert_eq!(connect_backoff_secs(1), 30.0);
    assert_eq!(connect_backoff_secs(2), 60.0);
    assert_eq!(connect_backoff_secs(3), 120.0);
    assert_eq!(connect_backoff_secs(100), 600.0);
}

#[test]
fn cooldown_tracks_failure_and_success() {
    let mut cooldown = ConnectCooldown::default();
    assert!(!cooldown.is_active(100.0));
    cooldown.record_failure(100.0);
    assert!(cooldown.is_active(100.0 + 29.0));
    assert!(!cooldown.is_active(100.0 + 30.0 + 1.0));
    cooldown.clear();
    assert!(!cooldown.is_active(100.0 + 1.0));
}

#[test]
fn boolish_words_numbers_and_fallback() {
    assert!(parse_boolish(val(serde_json::json!("yes")), false));
    assert!(!parse_boolish(val(serde_json::json!("off")), true));
    assert!(parse_boolish(val(serde_json::json!(1)), false));
    assert!(!parse_boolish(val(serde_json::json!(0)), true));
    assert!(parse_boolish(None, true));
    assert!(!parse_boolish(val(serde_json::json!("maybe")), false));
    assert!(resolve_server_lazy(val(serde_json::json!("on"))));
    assert!(!resolve_server_lazy(None));
    assert!(resolve_parallel_opt_in(val(serde_json::json!(true))));
    assert!(!resolve_parallel_opt_in(None));
}

#[test]
fn enabled_reader_matches_all_surfaces() {
    // Absent/null/unparseable enabled reads on; legacy disabled wins off.
    assert!(mcp_server_enabled(None, None));
    assert!(!mcp_server_enabled(None, val(serde_json::json!(true))));
    assert!(!mcp_server_enabled(val(serde_json::json!(false)), None));
    assert!(mcp_server_enabled(val(serde_json::json!("bogus")), None));
}

#[test]
fn status_ladder_priority_matches_get_mcp_status() {
    assert_eq!(
        classify_server_status(true, true, true, true, true),
        ServerStatus::Connected
    );
    assert_eq!(
        classify_server_status(false, false, false, false, false),
        ServerStatus::Disabled
    );
    assert_eq!(
        classify_server_status(false, true, true, true, true),
        ServerStatus::Connecting
    );
    // In-flight or failed first-use connect outranks lazy.
    assert_eq!(
        classify_server_status(false, true, false, true, true),
        ServerStatus::Failed
    );
    assert_eq!(
        classify_server_status(false, true, false, false, true),
        ServerStatus::Lazy
    );
    assert_eq!(
        classify_server_status(false, true, false, false, false),
        ServerStatus::Configured
    );
}

#[test]
fn status_entry_carries_tools_error_and_transport() {
    let live = status_entry("srv", true, 3, 0, true, true, false, false, false, None, false);
    assert_eq!(live.status.as_str(), "connected");
    assert_eq!((live.tools, live.connected, live.transport), (3, true, "http"));
    assert!(!live.disabled);

    let failed = status_entry(
        "srv",
        false,
        0,
        0,
        false,
        true,
        false,
        true,
        false,
        Some("boom".to_string()),
        true,
    );
    assert_eq!(failed.status.as_str(), "failed");
    assert_eq!(failed.error.as_deref(), Some("boom"));
    assert_eq!(failed.transport, "stdio");
    assert!(failed.needs_auth);

    let lazy = status_entry("srv", false, 0, 5, false, true, false, false, true, None, false);
    assert_eq!((lazy.status.as_str(), lazy.tools), ("lazy", 5));

    let disabled = status_entry("srv", false, 0, 0, false, false, false, false, false, None, false);
    assert!(disabled.disabled);
    assert_eq!(infer_transport(false), "stdio");
}

#[test]
fn parallel_safe_needs_prefix_and_opt_in() {
    let mut set = HashSet::new();
    set.insert("srv".to_string());
    assert!(is_parallel_safe_tool("mcp__srv__tool", Some("srv"), &set));
    assert!(!is_parallel_safe_tool("mcp__srv__tool", Some("other"), &set));
    assert!(!is_parallel_safe_tool("mcp__srv__tool", None, &set));
    assert!(!is_parallel_safe_tool("read", Some("srv"), &set));
}

#[test]
fn candidate_predicate_skips_known_disabled_and_cooling() {
    assert!(is_connect_candidate(false, true, false));
    assert!(!is_connect_candidate(true, true, false));
    assert!(!is_connect_candidate(false, false, false));
    assert!(!is_connect_candidate(false, true, true));
}

#[test]
fn pass_timeout_scales_waves_and_caps() {
    assert_eq!(discovery_pass_timeout_secs(0, 4), 0);
    assert_eq!(discovery_pass_timeout_secs(4, 4), 120);
    assert_eq!(discovery_pass_timeout_secs(5, 4), 240);
    assert_eq!(discovery_pass_timeout_secs(40, 4), 300);
    assert_eq!(discovery_pass_timeout_secs(40, 0), 120);
}
