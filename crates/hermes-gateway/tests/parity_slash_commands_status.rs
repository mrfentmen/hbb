//! Rust parity test for `gateway/slash_commands_status.py` @ a6d60ed.
//!
//! Upstream drives these helpers through a live gateway runner and SQLite
//! stores here replaced by facts and renderer closures; the strings and
//! precedence rules are the observable contract.

use hermes_gateway::slash_commands_status::{
    capped_rows, clean_str, clip, fallback_suffix, fmt, history_unreadable, int_value,
    lookup_failure_reply, parse_insights_args, pct, routes_for_default, status_model_route,
    transcript_estimate, BillingFailure, BillingReply, InsightsParse, RouteCandidate,
    HISTORY_UNREADABLE, LIST_CAP,
};
use serde_json::json;

fn route(model: &str, provider: &str) -> RouteCandidate {
    RouteCandidate {
        model: model.to_owned(),
        provider: provider.to_owned(),
        ..RouteCandidate::default()
    }
}

// TIER: behavior — a route recorded under an older default is history; the
// chat's current default (config or channel override) wins. A route that
// still agrees with the default is kept.
// PARITY: test_status_reports_config_model_not_stale_usage_route (31-43),
// test_status_keeps_persisted_route_when_it_is_the_config_model (46-54),
// test_status_reports_channel_override_over_stale_usage_route (90-101).
#[test]
fn status_uses_the_config_or_channel_default_not_stale_usage() {
    let config_model = "thinkingmachines/inkling-small:free";
    let stale = route("dots-studio/dots-3-note-preview:free", "openrouter");
    let (persisted, row) = routes_for_default((config_model, "openrouter"), stale.clone(), stale);
    assert_eq!(persisted, RouteCandidate::default());
    assert_eq!(row.model, config_model);

    let resolved = status_model_route(
        None,
        &RouteCandidate::default(),
        &persisted,
        &row,
        0,
        0,
        0,
        config_model,
        "openrouter",
    );
    assert_eq!(resolved.model, config_model);
    assert_eq!(resolved.provider, "openrouter");

    let agreed = routes_for_default(
        ("dots-studio/dots-3-note-preview:free", "openrouter"),
        route("dots-studio/dots-3-note-preview:free", "openrouter"),
        RouteCandidate::default(),
    );
    assert_eq!(agreed.0.model, "dots-studio/dots-3-note-preview:free");

    let channel = routes_for_default(
        ("channel/model-b", "openrouter"),
        route("dots-studio/dots-3-note-preview:free", "openrouter"),
        route("dots-studio/dots-3-note-preview:free", "openrouter"),
    );
    assert_eq!(channel.1.model, "channel/model-b");
}

// TIER: behavior — only an active provider fallback is labelled, and the
// suffix names the primary model /model reports (with its provider when the
// model name is the same).
// PARITY: test_status_and_usage_label_a_fallback_route_with_the_primary (69-86)
// and test_status_does_not_label_a_planned_route_change_as_fallback (106-118).
#[test]
fn fallback_label_requires_an_active_provider_fallback() {
    let shown = "minimax/minimax-m3:free";
    let primary = "dots-studio/dots-3-note-preview:free";
    let suffix = fallback_suffix(true, shown, shown, Some((primary, "openrouter")));
    assert_eq!(suffix, format!(" — fallback for `{primary}`"));
    assert!(fallback_suffix(false, shown, shown, Some((primary, "openrouter"))).is_empty());
    assert!(fallback_suffix(true, primary, shown, Some((primary, "openrouter"))).is_empty());
    let same = fallback_suffix(true, shown, shown, Some((shown, "openrouter")));
    assert_eq!(same, format!(" — fallback for `{shown} (openrouter)`"));
    assert!(fallback_suffix(true, shown, shown, None).is_empty());
}

// TIER: error contract — an outage or a missing lookup result asks for a
// retry; a refused credential asks for sign-in; a signed-in result renders.
// PARITY: `_lookup_failure_reply` (lines 63-70).
#[test]
fn billing_lookup_verdicts_are_exactly_one_reply() {
    assert_eq!(
        lookup_failure_reply(BillingFailure::None, true),
        BillingReply::Retry
    );
    assert_eq!(
        lookup_failure_reply(BillingFailure::Retryable, true),
        BillingReply::Retry
    );
    assert_eq!(
        lookup_failure_reply(BillingFailure::Other, false),
        BillingReply::SignIn
    );
    assert_eq!(
        lookup_failure_reply(BillingFailure::Other, true),
        BillingReply::Render
    );
}

// TIER: unit — the shared formatting helpers keep upstream shapes: comma
// grouping, clamped occupancy and ellipsis clipping.
// PARITY: `_clean_str`, `_int_value`, `_fmt`, `_pct`, `_clip` (lines 27-53).
#[test]
fn status_formatting_helpers_match_upstream() {
    assert_eq!(clean_str(Some(" model ")), "model");
    assert_eq!(clean_str(Some("   ")), "");
    assert_eq!(clean_str(None), "");
    assert_eq!(int_value(Some("42")), 42);
    assert_eq!(int_value(Some("not an int")), 0);
    assert_eq!(int_value(None), 0);
    assert_eq!(fmt(1_234_567), "1,234,567");
    assert_eq!(pct(50, 200), 25.0);
    assert_eq!(pct(300, 100), 100.0);
    assert_eq!(pct(10, 0), 0.0);
    assert_eq!(clip("short", 10), "short");
    assert_eq!(clip("abcdefghij", 6), "abc...");
}

// TIER: behavior — only user/assistant messages with content reach the token
// estimator; the message count follows the same filter.
// PARITY: `_transcript_estimate` (lines 56-60).
#[test]
fn transcript_estimate_counts_only_real_turns() {
    let history = [
        json!({"role": "user", "content": "hi"}),
        json!({"role": "assistant", "content": "hello"}),
        json!({"role": "system", "content": "ignored"}),
        json!({"role": "user", "content": ""}),
    ];
    let (tokens, count) = transcript_estimate(&history, |messages| messages.len() as i64 * 4);
    assert_eq!(count, 2);
    assert_eq!(tokens, 8);
}

// TIER: behavior — /agents caps each section at 12 rows and names the
// remainder instead of flooding the chat.
// PARITY: `_capped_rows` (lines 284-291) and `_LIST_CAP` (line 24).
#[test]
fn capped_rows_adds_one_overflow_line() {
    let items: Vec<usize> = (0..15).collect();
    let lines = capped_rows(
        &items,
        |index| vec![format!("row {index}")],
        |count| format!("... and {count} more"),
    );
    assert_eq!(lines.len(), LIST_CAP + 1);
    assert_eq!(lines[0], "row 0");
    assert_eq!(lines[LIST_CAP - 1], format!("row {}", LIST_CAP - 1));
    assert_eq!(lines[LIST_CAP], "... and 3 more");
}

// TIER: behavior — /insights accepts --days/--source, a bare count and the
// em/en dashes messaging apps substitute for --; a bad day count is the one
// error reply.
// PARITY: `_handle_insights_command` (lines 793-812) and
// `gateway.insights.invalid_days`.
#[test]
fn insights_args_normalize_dashes_and_validate_days() {
    use hermes_gateway::slash_commands_status::INSIGHTS_INVALID_DAYS;
    assert_eq!(
        parse_insights_args("--days 7 --source telegram"),
        InsightsParse::Ok(hermes_gateway::slash_commands_status::InsightsArgs {
            days: 7,
            source: Some("telegram".to_owned()),
        })
    );
    assert_eq!(
        parse_insights_args("14"),
        InsightsParse::Ok(hermes_gateway::slash_commands_status::InsightsArgs {
            days: 14,
            source: None,
        })
    );
    assert_eq!(
        parse_insights_args("\u{2013}days 5 \u{2014}source discord"),
        InsightsParse::Ok(hermes_gateway::slash_commands_status::InsightsArgs {
            days: 5,
            source: Some("discord".to_owned()),
        })
    );
    assert_eq!(
        parse_insights_args("--days abc"),
        InsightsParse::InvalidDays("abc".to_owned())
    );
    assert_eq!(
        INSIGHTS_INVALID_DAYS.replace("{value}", "abc"),
        "Invalid --days value: abc"
    );
}

// TIER: error contract — an unreadable transcript is never rendered as an
// empty history.
// PARITY: test_btw_replies_history_unreadable_on_read_failure (85-102).
#[test]
fn unreadable_transcript_reply_is_not_empty() {
    assert_eq!(history_unreadable(), HISTORY_UNREADABLE);
    assert!(history_unreadable().contains("hermes doctor --fix"));
}
