//! Parity oracles for `tools/bot_mode_dm_coordination.py` (shim) →
//! `bots/dm_coordination.py` @ a6d60ed, plus the co-located
//! `bots/dm_outcome.py` summary helpers.
//!
//! Upstream ground truth: `tests/tools/test_bot_mode_dm_coordination.py`
//! (fan-out spec shape, one typed outcome per teammate, text-that-looks-like
//! JSON staying the reply, accepted-but-unfinished staying pending, setup
//! failure isolating one target, comma-name resolving whole, peer/local
//! same-name staying two recipients).

use std::collections::HashMap;
use std::time::Duration;

use hermes_tools::bot_mode_dm_coordination::{
    cancel_detail_for_status, cancel_error, classify_destination, combined_summary, is_cancelable_delivery_id,
    outcome_for, outcome_line, parse_runner_argv, run_fan_out_with_timeout, runner_output_kind,
    split_command, split_targets, FAN_OUT_WAIT_SECONDS, RosterResolver, RunnerOutput,
};
use regex::Regex;
use serde_json::{json, Value};

fn peer_re() -> Regex {
    Regex::new(r"^([a-z0-9][a-z0-9_-]{0,63})/([a-zA-Z0-9][a-zA-Z0-9_-]{0,63})$").unwrap()
}

fn resolver() -> RosterResolver {
    RosterResolver::new(
        vec![
            "default".to_string(),
            "researcher".to_string(),
            "scribe".to_string(),
        ],
        HashMap::from([
            ("hermes".to_string(), vec!["default".to_string()]),
            ("qa, release".to_string(), vec!["scribe".to_string()]),
        ]),
    )
}

fn no_peers() -> Vec<String> {
    Vec::new()
}

#[test]
fn fan_out_wait_bound_is_thirty_two_minutes() {
    assert_eq!(FAN_OUT_WAIT_SECONDS, 32 * 60);
}

#[test]
fn one_name_sends_once_and_dedups_case_variants() {
    // test_one_name_for_one_bot_sends_once: "researcher, RESEARCHER" → one send.
    let got = split_targets("researcher, RESEARCHER", &no_peers(), &resolver());
    assert_eq!(got, vec!["researcher".to_string()]);
}

#[test]
fn comma_name_that_resolves_whole_stays_whole() {
    // "QA, Release" names the scribe bot whose friendly name holds a comma.
    let mut aliased = resolver();
    aliased.aliases.insert(
        "qa, release".to_string(),
        vec!["scribe".to_string()],
    );
    let got = split_targets("QA, Release", &no_peers(), &aliased);
    assert_eq!(got, vec!["QA, Release".to_string()]);
}

#[test]
fn empty_and_bare_at_targets_yield_nothing() {
    assert!(split_targets("", &no_peers(), &resolver()).is_empty());
    assert!(split_targets("   ", &no_peers(), &resolver()).is_empty());
    assert!(split_targets("@@@", &no_peers(), &resolver()).is_empty());
}

#[test]
fn peer_and_local_bot_sharing_a_name_are_two_recipients() {
    // Upstream: 'mini' goes to the peer; 'qa' is the local bot named Mini.
    let r = RosterResolver::new(
        vec!["qa".to_string()],
        HashMap::from([("mini".to_string(), vec!["qa".to_string()])]),
    );
    let peers = vec!["mini".to_string()];
    let got = split_targets("mini, qa", &peers, &r);
    assert_eq!(got, vec!["mini".to_string(), "qa".to_string()]);
    let got = split_targets("qa, Mini, mini/default", &peers, &r);
    assert_eq!(
        got,
        vec![
            "qa".to_string(),
            "Mini".to_string(),
            "mini/default".to_string()
        ]
    );
}

#[test]
fn destination_order_is_peer_then_relay_then_local() {
    let re = peer_re();
    let r = resolver();
    assert!(matches!(
        classify_destination("mini/default", &no_peers(), &r, &re),
        hermes_tools::bot_mode_dm_coordination::Destination::Peer(_)
    ));
    assert!(matches!(
        classify_destination("mini", &["mini".to_string()], &r, &re),
        hermes_tools::bot_mode_dm_coordination::Destination::Peer(_)
    ));
    assert!(matches!(
        classify_destination("peer@relay", &no_peers(), &r, &re),
        hermes_tools::bot_mode_dm_coordination::Destination::Relay(_)
    ));
    assert!(matches!(
        classify_destination("researcher", &no_peers(), &r, &re),
        hermes_tools::bot_mode_dm_coordination::Destination::Local(_)
    ));
    assert!(matches!(
        classify_destination("stranger", &no_peers(), &r, &re),
        hermes_tools::bot_mode_dm_coordination::Destination::Unresolved(_)
    ));
}

#[test]
fn ambiguous_friendly_name_resolves_to_none() {
    let r = RosterResolver::new(
        vec!["a".to_string(), "b".to_string()],
        HashMap::from([(
            "mini".to_string(),
            vec!["a".to_string(), "b".to_string()],
        )]),
    );
    assert_eq!(r.resolve_local_name("mini"), None);
    // Exact folder ids still win over aliases.
    assert_eq!(r.resolve_local_name("A"), Some("a".to_string()));
}

#[test]
fn runner_output_is_json_only_for_the_live_lane() {
    assert_eq!(
        runner_output_kind("python runner.py --run-delivery query-file /tmp/dm.json"),
        RunnerOutput::Json
    );
    assert_eq!(
        runner_output_kind("python runner.py --run-delivery stdin /tmp/dm.json"),
        RunnerOutput::Text
    );
    assert_eq!(runner_output_kind("hermes peer dm send"), RunnerOutput::Text);
}

#[test]
fn runner_argv_parses_author_mode_file_and_rest() {
    let argv: Vec<String> = vec![
        "--run-delivery".into(),
        "--author".into(),
        "{\"id\":\"bot:x\"}".into(),
        "query-file".into(),
        "/tmp/dm.json".into(),
        "extra".into(),
    ];
    let (author, mode, file, rest) = parse_runner_argv(&argv).expect("parses");
    assert_eq!(author.as_deref(), Some("{\"id\":\"bot:x\"}"));
    assert_eq!(mode, "query-file");
    assert_eq!(file, "/tmp/dm.json");
    assert_eq!(rest, vec!["extra".to_string()]);
    assert!(parse_runner_argv(&["--run-delivery".to_string()]).is_none());
    assert!(parse_runner_argv(&["--other".to_string()]).is_none());
}

#[test]
fn split_command_round_trips_quotes() {
    assert_eq!(
        split_command("a 'b c' \"d e\"").unwrap(),
        vec!["a".to_string(), "b c".to_string(), "d e".to_string()]
    );
    assert!(split_command("unclosed 'quote").is_err());
}

#[test]
fn json_runner_settles_and_drops_delivery_id() {
    let out = outcome_for(
        RunnerOutput::Json,
        0,
        "{\"status\": \"settled\", \"reply\": \"done\", \"target_state\": \"idle\", \"delivery_id\": \"abc\"}",
        "",
    );
    assert_eq!(
        out,
        json!({"status": "settled", "reply": "done", "target_state": "idle"})
    );
}

#[test]
fn failing_json_runner_reports_its_error() {
    let out = outcome_for(
        RunnerOutput::Json,
        1,
        "Delivery to @x failed [reason: runtime_offline]: gone",
        "",
    );
    // Not JSON: falls through to the failed branch with stdout as the error.
    assert_eq!(out.get("status"), Some(&Value::from("failed")));
    assert!(out
        .get("error")
        .and_then(Value::as_str)
        .unwrap()
        .contains("runtime_offline"));
}

#[test]
fn text_reply_that_looks_like_json_stays_the_reply() {
    // Upstream: a text runner's successful stdout is verbatim, even as JSON.
    let out = outcome_for(
        RunnerOutput::Text,
        0,
        "Reply from @peer:\n{\"status\": \"x\"}",
        "",
    );
    assert_eq!(out.get("status"), Some(&Value::from("settled")));
    assert!(out
        .get("reply")
        .and_then(Value::as_str)
        .unwrap()
        .ends_with('}'));
}

#[test]
fn empty_text_reply_reports_empty() {
    let out = outcome_for(RunnerOutput::Text, 0, "   \n", "");
    assert_eq!(out.get("reply"), Some(&Value::from("(empty reply)")));
}

#[test]
fn accepted_but_unfinished_request_is_pending() {
    let out = outcome_for(
        RunnerOutput::Text,
        1,
        "",
        "Peer 'p' accepted the message but its turn is still running. Do NOT resend.",
    );
    assert_eq!(out.get("status"), Some(&Value::from("pending")));
    assert!(out
        .get("detail")
        .and_then(Value::as_str)
        .unwrap()
        .contains("accepted the message"));
}

#[test]
fn failed_runner_without_output_names_its_exit() {
    let out = outcome_for(RunnerOutput::Text, 3, "", "");
    assert_eq!(
        out,
        json!({"status": "failed", "error": "delivery runner exited 3"})
    );
}

#[test]
fn outcome_summary_leads_with_answered_teammates() {
    let entries = vec![
        json!({"to": "@slow", "status": "pending", "detail": "still running"}),
        json!({"to": "@ok", "status": "settled", "reply": "done"}),
    ];
    let summary = combined_summary(&entries);
    assert!(summary.starts_with("@ok answered."));
    assert!(summary.contains("@slow never answered"));
    assert_eq!(
        outcome_line("@ok", &entries[1]),
        "@ok answered.".to_string()
    );
    assert!(outcome_line("@gone", &json!({"status": "cancelled"})).contains("cancelled"));
}

#[test]
fn cancel_gate_requires_lowercase_hex_id() {
    assert!(is_cancelable_delivery_id(&"a".repeat(32)));
    assert!(is_cancelable_delivery_id(&"f".repeat(64)));
    assert!(!is_cancelable_delivery_id("short"));
    assert!(!is_cancelable_delivery_id(&"A".repeat(32)));
    assert!(!is_cancelable_delivery_id(&"g".repeat(32)));
    assert!(!is_cancelable_delivery_id(""));
    assert!(cancel_detail_for_status("cancelled").contains("Withdrawn"));
    assert!(cancel_detail_for_status("stopping").contains("told to stop"));
    assert!(cancel_detail_for_status("settled").contains("already finished"));
    let err: Value =
        serde_json::from_str(&cancel_error("Only the agent that sent it can cancel.")).unwrap();
    assert!(err
        .get("error")
        .and_then(Value::as_str)
        .unwrap()
        .contains("Only the agent"));
}

#[test]
fn fan_out_join_reports_a_failed_start_without_spawning() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec = dir.path().join("fanout.json");
    std::fs::write(
        &spec,
        json!([{"command": "definitely-not-a-real-binary-xyz",
                "label": "@ghost", "delivery_id": "d1", "output": "text"}])
        .to_string(),
    )
    .expect("write spec");
    let rc = run_fan_out_with_timeout(&spec, Duration::from_secs(5));
    assert_eq!(rc, 1);
    assert!(!spec.exists(), "spec file is consumed");
}
