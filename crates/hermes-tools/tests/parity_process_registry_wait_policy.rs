//! Parity tests for `tools/process_registry_wait_policy.py` @ a6d60ed.
//!
//! Oracle: no dedicated upstream test file; cases are derived from the module
//! body (190 lines). Each test names the upstream behavior it pins: running
//! classification, interrupted-wait retention, baseline counting, the
//! `is not False` / `off` config rules, delivery gates, the fail-closed
//! ownership arm, the lost-race re-read, and the wait/poll note shapes.

use std::collections::HashMap;

use hermes_tools::process_registry_wait_policy::{
    apply_wait_poll_policy, background_env_is_off, background_mode_is_off,
    background_notifications_off, caller_receives_completion, can_deliver_completion,
    claim_notify, completion_event, completion_watcher_payload, is_running_result,
    needs_completion_watcher, promoted_wait_timeout_note, should_forget_on_settled,
    stamped_watcher_platform, stop_note, wait_auto_notify_enabled, DeliveryGate, SessionView,
    WaitPolicyContext, WaitRegistry, WaitTracker, MAX_TRACKED, PROMOTE_AFTER,
};
use serde_json::{json, Value};

fn gate() -> DeliveryGate {
    DeliveryGate {
        finite_turn: Some(false),
        single_query_session: false,
        async_delivery_supported: true,
        delegated_child: false,
    }
}

fn ctx() -> WaitPolicyContext {
    WaitPolicyContext {
        wait_auto_notify_raw: None,
        gate: gate(),
        background_env_mode: None,
        background_config_mode: None,
        background_unreadable: false,
        caller_session_key: "caller-key".to_string(),
        session_platform: "telegram".to_string(),
    }
}

#[derive(Default)]
struct FakeRegistry {
    sessions: HashMap<String, SessionView>,
    owns: bool,
    surface: bool,
    claims: usize,
    claim_result: bool,
    promotes: Vec<(String, String)>,
    fresh: Value,
    fresh_calls: Vec<String>,
}

impl FakeRegistry {
    fn with_session(session: SessionView) -> Self {
        let mut sessions = HashMap::new();
        sessions.insert(session.id.clone(), session);
        Self {
            sessions,
            owns: true,
            surface: true,
            claim_result: true,
            fresh: json!({"status": "exited", "exit_code": 0}),
            ..Self::default()
        }
    }
}

impl WaitRegistry for FakeRegistry {
    fn session(&self, session_id: &str) -> Option<SessionView> {
        self.sessions.get(session_id).cloned()
    }

    fn owns_completion(&self, _event: &Value) -> bool {
        self.owns
    }

    fn should_surface(&self, _event: &Value) -> bool {
        self.surface
    }

    fn claim_notify_if_running(&mut self, session_id: &str) -> bool {
        self.claims += 1;
        if !self.claim_result {
            return false;
        }
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.notify_on_complete = true;
        }
        true
    }

    fn promote(&mut self, session_id: &str, session_platform: &str) {
        self.promotes
            .push((session_id.to_string(), session_platform.to_string()));
        if let Some(session) = self.sessions.get_mut(session_id) {
            if session.watcher_platform.is_empty() {
                session.watcher_platform = session_platform.to_string();
            }
            if session.watcher_platform.is_empty() {
                return;
            }
            if session.watcher_interval == 0 {
                session.watcher_interval = 5;
            }
            session.notify_on_complete = true;
        }
    }

    fn fresh_poll(&mut self, session_id: &str) -> Value {
        self.fresh_calls.push(format!("poll:{session_id}"));
        self.fresh.clone()
    }

    fn fresh_wait(&mut self, session_id: &str) -> Value {
        self.fresh_calls.push(format!("wait:{session_id}"));
        self.fresh.clone()
    }
}

fn running_session(id: &str) -> SessionView {
    SessionView::with_id_total(id, 0)
}

fn apply(
    tracker: &mut WaitTracker,
    registry: &mut FakeRegistry,
    action: &str,
    session_id: &str,
    result: Value,
) -> Value {
    apply_with(&ctx(), tracker, registry, action, session_id, result)
}

fn apply_with(
    context: &WaitPolicyContext,
    tracker: &mut WaitTracker,
    registry: &mut FakeRegistry,
    action: &str,
    session_id: &str,
    result: Value,
) -> Value {
    apply_wait_poll_policy(tracker, context, registry, action, session_id, result)
}

#[test]
fn stop_note_names_the_session_and_forbids_further_waits() {
    let note = stop_note("proc_1");
    assert!(note.contains("proc_1"), "{note}");
    assert!(note.contains("notify_on_complete"), "{note}");
    assert!(note.contains("Do NOT call process_manage wait or poll"), "{note}");
    assert_eq!(PROMOTE_AFTER, 2);
    assert_eq!(MAX_TRACKED, 512);
}

#[test]
fn running_classification_matches_wait_timeout_and_poll_running() {
    assert!(is_running_result("wait", Some("timeout")));
    assert!(is_running_result("poll", Some("running")));
    assert!(!is_running_result("wait", Some("exited")));
    assert!(!is_running_result("wait", Some("running")));
    assert!(!is_running_result("poll", Some("timeout")));
    assert!(!is_running_result("log", Some("running")));
    assert!(!is_running_result("wait", None));
}

#[test]
fn settled_forget_keeps_only_interrupted_wait_poll() {
    assert!(!should_forget_on_settled("wait", Some("interrupted")));
    assert!(!should_forget_on_settled("poll", Some("interrupted")));
    assert!(should_forget_on_settled("wait", Some("exited")));
    assert!(should_forget_on_settled("poll", Some("exited")));
    assert!(should_forget_on_settled("wait", Some("timeout")));
    assert!(should_forget_on_settled("kill", Some("interrupted")));
    assert!(should_forget_on_settled("log", None));
}

#[test]
fn tracker_baseline_counts_first_silent_check() {
    let mut tracker = WaitTracker::new();
    assert_eq!(tracker.record_unchanged("proc_1", 0), 1);
    assert_eq!(tracker.record_unchanged("proc_1", 0), 2);
    assert_eq!(tracker.get("proc_1"), Some((0, 2)));
}

#[test]
fn tracker_resets_when_new_output_arrives() {
    let mut tracker = WaitTracker::new();
    assert_eq!(tracker.record_unchanged("proc_1", 0), 1);
    assert_eq!(tracker.record_unchanged("proc_1", 41), 0);
    assert_eq!(tracker.record_unchanged("proc_1", 41), 1);
}

#[test]
fn tracker_tracks_sessions_independently_and_forgets() {
    let mut tracker = WaitTracker::new();
    assert_eq!(tracker.record_unchanged("a", 0), 1);
    assert_eq!(tracker.record_unchanged("b", 0), 1);
    assert_eq!(tracker.len(), 2);
    tracker.forget("a");
    assert_eq!(tracker.get("a"), None);
    assert_eq!(tracker.record_unchanged("a", 0), 1);
    assert!(!tracker.is_empty());
}

#[test]
fn tracker_caps_at_max_tracked_and_keeps_current() {
    let mut tracker = WaitTracker::new();
    for index in 0..MAX_TRACKED {
        tracker.record_unchanged(&format!("proc_{index}"), 0);
    }
    assert_eq!(tracker.len(), MAX_TRACKED);
    tracker.record_unchanged("proc_new", 0);
    assert_eq!(tracker.len(), MAX_TRACKED);
    assert_eq!(tracker.get("proc_new"), Some((0, 1)));
}

#[test]
fn wait_auto_notify_only_explicit_false_disables() {
    assert!(wait_auto_notify_enabled(None));
    assert!(wait_auto_notify_enabled(Some(&json!(true))));
    assert!(wait_auto_notify_enabled(Some(&json!(null))));
    assert!(wait_auto_notify_enabled(Some(&json!(0))));
    assert!(wait_auto_notify_enabled(Some(&json!("false"))));
    assert!(!wait_auto_notify_enabled(Some(&json!(false))));
}

#[test]
fn background_off_matches_false_and_off_string() {
    assert!(background_mode_is_off(Some(&json!(false))));
    assert!(background_mode_is_off(Some(&json!("off"))));
    assert!(background_mode_is_off(Some(&json!(" Off "))));
    assert!(background_mode_is_off(Some(&json!("OFF"))));
    assert!(!background_mode_is_off(None));
    assert!(!background_mode_is_off(Some(&json!(null))));
    assert!(!background_mode_is_off(Some(&json!(true))));
    assert!(!background_mode_is_off(Some(&json!("concise"))));
    assert!(background_env_is_off(Some("off")));
    assert!(background_env_is_off(Some(" Off ")));
    assert!(!background_env_is_off(None));
    assert!(!background_env_is_off(Some("concise")));
    assert!(background_notifications_off(Some("off"), None, false));
    assert!(background_notifications_off(None, Some(&json!(false)), false));
    assert!(!background_notifications_off(None, None, false));
    assert!(!background_notifications_off(Some("off"), None, true));
}

#[test]
fn delivery_gates_match_upstream_order() {
    let deliverable = gate();
    assert!(can_deliver_completion(&deliverable, false));
    assert!(!can_deliver_completion(&deliverable, true));
    assert!(!can_deliver_completion(
        &DeliveryGate {
            finite_turn: Some(true),
            ..deliverable
        },
        false
    ));
    assert!(!can_deliver_completion(
        &DeliveryGate {
            finite_turn: None,
            single_query_session: true,
            ..deliverable
        },
        false
    ));
    assert!(can_deliver_completion(
        &DeliveryGate {
            finite_turn: None,
            ..deliverable
        },
        false
    ));
    assert!(!can_deliver_completion(
        &DeliveryGate {
            async_delivery_supported: false,
            ..deliverable
        },
        false
    ));
    assert!(!can_deliver_completion(
        &DeliveryGate {
            delegated_child: true,
            ..deliverable
        },
        false
    ));
}

#[test]
fn caller_check_fails_closed_for_keyed_session_without_caller() {
    let mut session = running_session("proc_1");
    session.session_key = "owner-key".to_string();
    assert!(!caller_receives_completion(&session, "", true, true));
    assert!(caller_receives_completion(&session, "owner-key", true, true));
    assert!(!caller_receives_completion(&session, "owner-key", false, true));
    assert!(!caller_receives_completion(&session, "owner-key", true, false));
    let unkeyed = running_session("proc_2");
    assert!(caller_receives_completion(&unkeyed, "", true, true));
}

#[test]
fn completion_event_carries_sandbox_key_only_when_hosted() {
    let mut hosted = running_session("proc_1");
    hosted.sandbox_key = "sandbox:tenant/agent".to_string();
    hosted.task_id = "t1".to_string();
    hosted.owner_task_id = "t1".to_string();
    let event = completion_event(&hosted);
    assert_eq!(event["type"], json!("completion"));
    assert_eq!(event["sandbox_key"], json!("sandbox:tenant/agent"));
    let local = running_session("proc_2");
    assert!(completion_event(&local).get("sandbox_key").is_none());
}

#[test]
fn claim_sets_notify_unless_exit_already_won() {
    let mut notify = false;
    assert!(claim_notify(false, true, &mut notify));
    assert!(notify);
    let mut notify = false;
    assert!(!claim_notify(true, true, &mut notify));
    assert!(!notify);
    let mut notify = false;
    assert!(!claim_notify(false, false, &mut notify));
    assert!(!notify);
}

#[test]
fn watcher_helpers_mirror_stamp_and_arm_rules() {
    assert_eq!(stamped_watcher_platform("", "telegram"), "telegram");
    assert_eq!(stamped_watcher_platform("slack", "telegram"), "slack");
    assert!(needs_completion_watcher("telegram", 0));
    assert!(!needs_completion_watcher("", 0));
    assert!(!needs_completion_watcher("telegram", 5));
    let mut session = running_session("proc_1");
    session.session_key = "key-1".to_string();
    session.watcher_platform = "telegram".to_string();
    session.parent_session_id = "parent-1".to_string();
    let payload = completion_watcher_payload(&session);
    assert_eq!(payload["session_id"], json!("proc_1"));
    assert_eq!(payload["check_interval"], json!(5));
    assert_eq!(payload["notify_on_complete"], json!(true));
    assert_eq!(payload["platform"], json!("telegram"));
}

#[test]
fn promoted_wait_note_clamps_requested_wait_prefix() {
    let existing = "Requested wait 30s. Wait window 60s. extra";
    let clamped = promoted_wait_timeout_note(Some(existing), "proc_1");
    assert!(clamped.starts_with("Requested wait 30s. "), "{clamped}");
    assert!(!clamped.contains("Wait window"), "{clamped}");
    assert!(clamped.contains("proc_1"), "{clamped}");
    let plain = promoted_wait_timeout_note(Some("done"), "proc_1");
    assert_eq!(plain, stop_note("proc_1"));
    let missing = promoted_wait_timeout_note(None, "proc_1");
    assert_eq!(missing, stop_note("proc_1"));
}

#[test]
fn non_dict_disabled_or_unknown_results_pass_through() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(running_session("proc_1"));
    let array = json!([1, 2]);
    assert_eq!(apply(&mut tracker, &mut registry, "wait", "proc_1", array.clone()), array);
    let disabled = WaitPolicyContext {
        wait_auto_notify_raw: Some(json!(false)),
        ..ctx()
    };
    let result = json!({"status": "timeout"});
    assert_eq!(
        apply_with(&disabled, &mut tracker, &mut registry, "wait", "proc_1", result.clone()),
        result
    );
    assert_eq!(
        apply(&mut tracker, &mut registry, "wait", "missing", result.clone()),
        result
    );
    assert!(tracker.is_empty());
}

#[test]
fn settled_exit_forgets_and_returns_unchanged() {
    let mut tracker = WaitTracker::new();
    tracker.record_unchanged("proc_1", 0);
    let mut registry = FakeRegistry::with_session(running_session("proc_1"));
    let result = json!({"status": "exited", "exit_code": 0});
    assert_eq!(
        apply(&mut tracker, &mut registry, "wait", "proc_1", result.clone()),
        result
    );
    assert_eq!(tracker.get("proc_1"), None);
}

#[test]
fn interrupted_wait_keeps_its_count() {
    let mut tracker = WaitTracker::new();
    tracker.record_unchanged("proc_1", 0);
    let mut registry = FakeRegistry::with_session(running_session("proc_1"));
    let result = json!({"status": "interrupted"});
    assert_eq!(
        apply(&mut tracker, &mut registry, "wait", "proc_1", result.clone()),
        result
    );
    assert_eq!(tracker.get("proc_1"), Some((0, 1)));
}

#[test]
fn first_silent_wait_returns_unchanged_second_promotes() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(running_session("proc_1"));
    let waiting = json!({"status": "timeout", "timeout_note": "Requested wait 5s. Wait window 60s."});
    let first = apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    assert_eq!(first, waiting);
    assert!(registry.promotes.is_empty());
    let second = apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    assert_eq!(second["notify_on_complete"], json!(true));
    let note = second["timeout_note"].as_str().unwrap();
    assert!(note.starts_with("Requested wait 5s. "), "{note}");
    assert!(note.contains("proc_1"), "{note}");
    assert_eq!(registry.claims, 1);
    assert_eq!(
        registry.promotes,
        vec![("proc_1".to_string(), "telegram".to_string())]
    );
}

#[test]
fn poll_promotion_sets_note_not_timeout_note() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(running_session("proc_9"));
    let polling = json!({"status": "running"});
    apply(&mut tracker, &mut registry, "poll", "proc_9", polling.clone());
    let promoted = apply(&mut tracker, &mut registry, "poll", "proc_9", polling.clone());
    assert_eq!(promoted["notify_on_complete"], json!(true));
    assert_eq!(promoted["note"], json!(stop_note("proc_9")));
    assert!(promoted.get("timeout_note").is_none());
}

#[test]
fn new_output_exited_or_undeliverable_never_promotes() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(SessionView {
        total_output_chars: 10,
        ..running_session("proc_1")
    });
    tracker.record_unchanged("proc_1", 0);
    let waiting = json!({"status": "timeout"});
    let reset = apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    assert_eq!(reset, waiting);
    assert!(registry.promotes.is_empty());

    let mut exited_registry = FakeRegistry::with_session(SessionView {
        exited: true,
        ..running_session("proc_2")
    });
    let mut exited_tracker = WaitTracker::new();
    exited_tracker.record_unchanged("proc_2", 0);
    exited_tracker.record_unchanged("proc_2", 0);
    let out = apply_with(&ctx(), &mut exited_tracker, &mut exited_registry, "wait", "proc_2", waiting.clone());
    assert_eq!(out, waiting);
    assert!(exited_registry.promotes.is_empty());

    let mut finite_registry = FakeRegistry::with_session(running_session("proc_3"));
    let mut finite_tracker = WaitTracker::new();
    let finite = WaitPolicyContext {
        gate: DeliveryGate {
            finite_turn: Some(true),
            ..gate()
        },
        ..ctx()
    };
    apply_with(&finite, &mut finite_tracker, &mut finite_registry, "wait", "proc_3", waiting.clone());
    let out = apply_with(&finite, &mut finite_tracker, &mut finite_registry, "wait", "proc_3", waiting.clone());
    assert_eq!(out, waiting);
    assert!(finite_registry.promotes.is_empty());
}

#[test]
fn unowned_completion_keeps_plain_polling() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(running_session("proc_1"));
    registry.owns = false;
    let waiting = json!({"status": "timeout"});
    apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    let out = apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    assert_eq!(out, waiting);
    assert!(registry.promotes.is_empty());

    let mut keyed = running_session("proc_2");
    keyed.session_key = "owner-key".to_string();
    let mut keyed_registry = FakeRegistry::with_session(keyed);
    let mut keyed_tracker = WaitTracker::new();
    let unbound = WaitPolicyContext {
        caller_session_key: String::new(),
        ..ctx()
    };
    apply_with(&unbound, &mut keyed_tracker, &mut keyed_registry, "wait", "proc_2", waiting.clone());
    let out = apply_with(&unbound, &mut keyed_tracker, &mut keyed_registry, "wait", "proc_2", waiting.clone());
    assert_eq!(out, waiting);
    assert!(keyed_registry.promotes.is_empty());
}

#[test]
fn lost_race_forgets_and_hands_back_fresh_exit() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(running_session("proc_1"));
    registry.claim_result = false;
    registry.fresh = json!({"status": "exited", "exit_code": 3});
    let waiting = json!({"status": "timeout"});
    apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    let out = apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    assert_eq!(out, json!({"status": "exited", "exit_code": 3}));
    assert_eq!(tracker.get("proc_1"), None);
    assert_eq!(registry.fresh_calls, vec!["wait:proc_1".to_string()]);
    assert!(registry.promotes.is_empty());
}

#[test]
fn already_notified_session_attaches_note_without_claim() {
    let mut tracker = WaitTracker::new();
    let mut registry = FakeRegistry::with_session(SessionView {
        notify_on_complete: true,
        ..running_session("proc_1")
    });
    let waiting = json!({"status": "timeout"});
    apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    let out = apply(&mut tracker, &mut registry, "wait", "proc_1", waiting.clone());
    assert_eq!(out["notify_on_complete"], json!(true));
    assert!(out["timeout_note"].as_str().unwrap().contains("proc_1"));
    assert_eq!(registry.claims, 0);
}
