//! Parity tests for `gateway/run_turn_hygiene.py` @ a6d60ed, mirroring
//! `tests/gateway/test_session_hygiene.py`, `test_hygiene_no_commit_reason.py`,
//! `test_hygiene_wait_moved_deadline.py` and
//! `test_hygiene_compaction_trigger_label.py`.

use std::cell::RefCell;

use serde_json::{json, Value};

use hermes_gateway::run_turn_hygiene::{
    adopt_transcript, after_wait_timeout, apply_result_outcome, bound_model_input_without_hygiene,
    cancel_decision, codex_auto_mode, compression_made_progress, compression_messages,
    compression_task_id, compression_thresholds, cooldown_for_failure, effective_ceiling,
    hygiene_compaction_recovered, hygiene_wait_should_extend, make_plan, next_wait_action,
    no_commit_reason, parse_config, read_hygiene_config, recovery_after_adoption, resolve_settings,
    resolve_token_count, run_session_hygiene, timeout_outcome, turn_hold_budget, turn_hold_outcome,
    unwind_outcome, wait_for_summary, AdoptContext, AdoptSink, Adoption, AgentRuntime, Attempt,
    CompressionSignals, DetachContext, FenceState, HygieneError, HygieneFlow, HygienePlan,
    HygieneSettings, HygieneWorker, Notice, PollResult, SessionEntry, TokenSource, WaitAction,
    HYGIENE_COMPRESSION_TRIGGER, HYGIENE_TURNHOLD_RETRY_SECONDS,
};

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < 1e-9
}

fn messages(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| {
            json!({
                "role": if i % 2 == 0 { "user" } else { "assistant" },
                "content": format!("m{i}"),
            })
        })
        .collect()
}

#[test]
fn config_knobs_keep_defaults_when_invalid_and_clamp_the_ceiling() {
    let mut settings = HygieneSettings::default();
    let config = parse_config(
        "model:\n  default: m1\n  context_length: 128000\n  provider: custom\n  base_url: http://local\ncompression:\n  enabled: YES\n  hygiene_hard_message_limit: 10\n  hygiene_timeout_seconds: 90\n  hygiene_total_ceiling_seconds: 5\n  hygiene_max_turn_hold_seconds: 2.5\n  hygiene_failure_cooldown_seconds: 0\n",
    )
    .unwrap();
    read_hygiene_config(&mut settings, &config);

    assert_eq!(settings.model, "m1");
    assert_eq!(settings.provider.as_deref(), Some("custom"));
    assert_eq!(settings.base_url.as_deref(), Some("http://local"));
    assert_eq!(settings.config_context_length, Some(128_000));
    assert!(settings.compression_enabled);
    assert_eq!(settings.hard_msg_limit, 10);
    assert!(close(settings.timeout_seconds, 90.0));
    // The ceiling can never be tighter than the idle window.
    assert!(close(settings.total_ceiling_seconds, 90.0));
    assert!(close(settings.max_turn_hold_seconds, 2.5));
    assert!(close(settings.failure_cooldown_seconds, 0.0));

    // Invalid knobs keep the current value; a zero timeout is not a timeout.
    let mut kept = HygieneSettings::default();
    read_hygiene_config(
        &mut kept,
        &json!({
            "compression": {
                "enabled": "perhaps",
                "hygiene_hard_message_limit": -1,
                "hygiene_timeout_seconds": "fast",
                "hygiene_max_turn_hold_seconds": 0,
                "hygiene_failure_cooldown_seconds": 7
            }
        }),
    );
    assert!(!kept.compression_enabled);
    assert_eq!(kept.hard_msg_limit, 5000);
    assert!(close(kept.timeout_seconds, 30.0));
    assert!(close(kept.max_turn_hold_seconds, 10.0));
    assert!(close(kept.failure_cooldown_seconds, 7.0));
}

#[test]
fn turn_hold_budget_reads_only_its_own_knob() {
    let data = Some(json!({
        "model": {"default": "m", "context_length": 900},
        "compression": {"hygiene_max_turn_hold_seconds": 3.5}
    }));
    assert!(close(turn_hold_budget(data.as_ref()), 3.5));
    assert!(close(turn_hold_budget(None), 10.0));
}

#[test]
fn settings_resolution_applies_route_override_and_context_fallbacks() {
    let data = Some(json!({
        "model": {"default": "configured"},
        "compression": {}
    }));
    let runtime = AgentRuntime {
        model: "resolved".to_string(),
        provider: Some("custom".to_string()),
        base_url: Some("http://local".to_string()),
        api_key: Some("sk-secret".to_string()),
        api_mode: "chat_completions".to_string(),
    };
    let settings = resolve_settings(data.as_ref(), Some(runtime), false, Some(64_000));
    assert_eq!(settings.model, "resolved");
    assert_eq!(settings.provider.as_deref(), Some("custom"));
    assert_eq!(settings.api_key.as_deref(), Some("sk-secret"));
    // A custom-provider fallback fills the missing pin.
    assert_eq!(settings.config_context_length, Some(64_000));

    let pinned = Some(json!({
        "model": {"default": "configured", "context_length": 1000},
        "compression": {}
    }));
    let cleared = resolve_settings(pinned.as_ref(), None, true, Some(64_000));
    assert_eq!(cleared.config_context_length, None);
    assert_eq!(cleared.model, "configured");
}

#[test]
fn plan_uses_real_tokens_and_skips_on_cooldown_or_in_flight() {
    let settings = HygieneSettings {
        hard_msg_limit: 10,
        ..HygieneSettings::default()
    };
    let (compress, warn) = compression_thresholds(1000, 0.85);
    assert_eq!((compress, warn), (850, 950));

    // API-reported tokens win; persisted anchors come next; estimates are last.
    assert_eq!(
        resolve_token_count(900, Some(200), 10),
        (900, TokenSource::Actual)
    );
    assert_eq!(
        resolve_token_count(0, Some(200), 10),
        (200, TokenSource::Anchored)
    );
    assert_eq!(
        resolve_token_count(-1, None, 10),
        (10, TokenSource::Estimated)
    );

    let plan = make_plan(&settings, 1000, 4, (900, TokenSource::Actual), None, false);
    assert!(plan.needs_compress);
    assert_eq!(plan.approx_tokens, 900);
    assert_eq!(plan.warn_token_threshold, 950);

    let under = make_plan(
        &settings,
        1000,
        4,
        (849, TokenSource::Estimated),
        None,
        false,
    );
    assert!(!under.needs_compress);

    // Hard message count forces compression even with tiny token counts.
    let forced = make_plan(
        &settings,
        1_000_000,
        12,
        (5, TokenSource::Estimated),
        None,
        false,
    );
    assert!(forced.needs_compress);

    let cooling = make_plan(
        &settings,
        1000,
        4,
        (900, TokenSource::Actual),
        Some(120.0),
        false,
    );
    assert!(!cooling.needs_compress);
    let expired = make_plan(
        &settings,
        1000,
        4,
        (900, TokenSource::Actual),
        Some(-1.0),
        false,
    );
    assert!(expired.needs_compress);
    let in_flight = make_plan(&settings, 1000, 4, (900, TokenSource::Actual), None, true);
    assert!(!in_flight.needs_compress);
}

#[test]
fn wait_follows_a_moved_deadline_and_enforces_the_turn_hold() {
    let mut fence = FenceState {
        deadline_monotonic: Some(3.0),
        ..FenceState::default()
    };
    assert!(close(effective_ceiling(&fence, 2.0, 1.0), 2.0));
    fence.deadline_monotonic = Some(9.0);
    assert!(close(effective_ceiling(&fence, 2.0, 1.0), 8.0));

    let settings = HygieneSettings {
        timeout_seconds: 30.0,
        total_ceiling_seconds: 2.0,
        max_turn_hold_seconds: 30.0,
        ..HygieneSettings::default()
    };
    let fence = FenceState {
        seconds_since_progress: 30.0,
        deadline_monotonic: Some(42.0),
        ..FenceState::default()
    };
    match next_wait_action(1.0, 0.0, &fence, &settings) {
        WaitAction::Wait(slice) => assert!(close(slice, 0.005)),
        other => panic!("expected the minimum slice, got {other:?}"),
    }
    assert!(hygiene_wait_should_extend(1.0, 30.0, 1.0, 2.0, false));
    assert!(!hygiene_wait_should_extend(1.0, 30.0, 1.0, 2.0, true));
    assert!(!hygiene_wait_should_extend(31.0, 30.0, 1.0, 2.0, false));
    assert!(!hygiene_wait_should_extend(1.0, 30.0, 3.0, 2.0, false));

    match after_wait_timeout(11.0, 0.0, &fence, &settings, 0.25, 25.0) {
        WaitAction::TurnHoldExceeded(waited) => assert!(close(waited, 11.0)),
        other => panic!("expected turn-hold expiry, got {other:?}"),
    }
    let cancelled = FenceState {
        is_cancelled: true,
        ..fence
    };
    assert_eq!(
        after_wait_timeout(1.0, 0.0, &cancelled, &settings, 0.25, 25.0),
        WaitAction::TimedOut
    );
}

struct MovingWorker {
    now: f64,
    fence: FenceState,
    ready_at: f64,
    polls: usize,
}

impl HygieneWorker for MovingWorker {
    fn now(&self) -> f64 {
        self.now
    }

    fn fence(&self) -> FenceState {
        self.fence
    }

    fn poll_slice(&mut self, slice: f64) -> PollResult {
        self.polls += 1;
        self.now += slice;
        // A late progress chunk pushes the fence deadline back as the old one passes.
        if let Some(deadline) = self.fence.deadline_monotonic {
            if self.now >= deadline && deadline < 5.0 {
                self.fence.deadline_monotonic = Some(deadline + 5.0);
            }
        }
        if self.now >= self.ready_at {
            PollResult::Ready(messages(2))
        } else {
            PollResult::Pending
        }
    }
}

#[test]
fn wait_for_summary_reads_the_moved_deadline_after_each_slice() {
    let settings = HygieneSettings {
        timeout_seconds: 30.0,
        total_ceiling_seconds: 2.0,
        max_turn_hold_seconds: 30.0,
        ..HygieneSettings::default()
    };
    let mut worker = MovingWorker {
        now: 0.0,
        fence: FenceState {
            deadline_monotonic: Some(2.0),
            ..FenceState::default()
        },
        ready_at: 4.0,
        polls: 0,
    };
    let compressed = wait_for_summary(&mut worker, &settings, 0.0).unwrap();
    assert_eq!(compressed.len(), 2);
    assert!(worker.polls >= 2);
    assert!(worker.now >= 4.0);
}

#[test]
fn wait_for_summary_stops_at_the_turn_hold_and_at_a_cancelled_fence() {
    let settings = HygieneSettings {
        timeout_seconds: 60.0,
        total_ceiling_seconds: 600.0,
        max_turn_hold_seconds: 0.3,
        ..HygieneSettings::default()
    };
    let mut worker = MovingWorker {
        now: 0.0,
        fence: FenceState::default(),
        ready_at: 100.0,
        polls: 0,
    };
    match wait_for_summary(&mut worker, &settings, 0.0) {
        Err(HygieneError::TurnHoldExceeded(detail)) => {
            assert!(detail.contains("0.3s"));
        }
        other => panic!("expected turn-hold expiry, got {other:?}"),
    }

    let mut cancelled = MovingWorker {
        now: 0.0,
        fence: FenceState {
            is_cancelled: true,
            ..FenceState::default()
        },
        ready_at: 0.0,
        polls: 0,
    };
    assert_eq!(
        wait_for_summary(&mut cancelled, &HygieneSettings::default(), 0.0),
        Err(HygieneError::TimedOut)
    );
    assert_eq!(cancelled.polls, 0);
}

#[test]
fn cancel_fence_decisions_and_cooldown_ladder_match_upstream() {
    let fence = FenceState::default();
    assert_eq!(
        cancel_decision(&fence, None),
        hermes_gateway::run_turn_hygiene::CancelDecision::Retry
    );
    assert_eq!(
        cancel_decision(&fence, Some(true)),
        hermes_gateway::run_turn_hygiene::CancelDecision::Cancelled
    );
    assert_eq!(
        cancel_decision(&fence, Some(false)),
        hermes_gateway::run_turn_hygiene::CancelDecision::Adopt
    );
    let committing = FenceState {
        commit_in_flight: true,
        ..fence
    };
    assert_eq!(
        cancel_decision(&committing, Some(true)),
        hermes_gateway::run_turn_hygiene::CancelDecision::Adopt
    );

    assert!(close(cooldown_for_failure(0, 300.0), 300.0));
    assert!(close(cooldown_for_failure(1, 300.0), 300.0));
    assert!(close(cooldown_for_failure(2, 300.0), 900.0));
    assert!(close(cooldown_for_failure(3, 300.0), 2700.0));
    assert!(close(cooldown_for_failure(99, 300.0), 3600.0));
    assert!(close(HYGIENE_TURNHOLD_RETRY_SECONDS, 60.0));
}

#[test]
fn recovery_requires_a_real_rewrite_and_material_shrink() {
    assert!(compression_made_progress(8, 4, 1000, 1000));
    assert!(compression_made_progress(8, 8, 1000, 900));
    assert!(!compression_made_progress(8, 8, 1000, 990));
    assert!(!compression_made_progress(8, 8, 0, 0));

    assert!(hygiene_compaction_recovered(
        false, true, false, 8, 4, 1000, 1000
    ));
    assert!(hygiene_compaction_recovered(
        false, false, true, 8, 8, 1000, 900
    ));
    assert!(!hygiene_compaction_recovered(
        true, true, false, 8, 4, 1000, 1000
    ));
    // The no-op path reuses pre-compression counts: numbers alone are not recovery.
    assert!(!hygiene_compaction_recovered(
        false, false, false, 8, 8, 1000, 1000
    ));
}

#[test]
fn no_commit_reason_reads_per_attempt_signals_in_order() {
    let signals = CompressionSignals::default();
    assert_eq!(no_commit_reason(&signals), "compression did not run");

    let signals = CompressionSignals {
        attempt_recorded: true,
        skipped_due_to_lock: Some("held".to_string()),
        ..CompressionSignals::default()
    };
    assert_eq!(
        no_commit_reason(&signals),
        "attempt skipped: compression lease held by another process"
    );

    let signals = CompressionSignals {
        attempt_recorded: true,
        blocked_transient: Some("cooldown".to_string()),
        ..CompressionSignals::default()
    };
    assert_eq!(no_commit_reason(&signals), "attempt blocked: cooldown");

    let signals = CompressionSignals {
        attempt_recorded: true,
        ..CompressionSignals::default()
    };
    assert_eq!(no_commit_reason(&signals), "attempt aborted before commit");

    let signals = CompressionSignals {
        attempt_recorded: true,
        last_compression_timed_out: true,
        summary_warning: Some("slow model".to_string()),
        ..CompressionSignals::default()
    };
    assert_eq!(
        no_commit_reason(&signals),
        "attempt summary timed out: slow model"
    );

    let signals = CompressionSignals {
        attempt_recorded: true,
        last_attempt_in_place: Some(false),
        ..CompressionSignals::default()
    };
    assert_eq!(
        no_commit_reason(&signals),
        "no session_db on the hygiene agent"
    );

    let signals = CompressionSignals {
        has_session_db: true,
        ..signals
    };
    assert_eq!(
        no_commit_reason(&signals),
        "in-place commit did not complete"
    );
}

#[test]
fn bound_payload_keeps_setup_head_and_a_valid_tail_without_mutating_input() {
    let mut rows = vec![json!({
        "role": "session_meta",
        "tools": [],
        "model": "m",
        "platform": "telegram",
        "timestamp": "t0"
    })];
    while rows.len() < 40 {
        let i = rows.len();
        rows.push(json!({
            "role": if i % 2 == 0 { "assistant" } else { "user" },
            "content": format!("old-{i}")
        }));
    }
    rows.push(json!({
        "role": "assistant",
        "content": "",
        "tool_calls": [{"id": "c1", "function": {"name": "t"}}]
    }));
    rows.push(json!({"role": "tool", "tool_call_id": "c1", "content": "old tool output 1"}));
    rows.push(json!({"role": "tool", "tool_call_id": "c2", "content": "old tool output 2"}));
    rows.push(json!({"role": "user", "content": "newest ask"}));
    rows.push(json!({"role": "assistant", "content": "newest reply"}));
    while rows.len() < 60 {
        let i = rows.len();
        rows.push(json!({
            "role": if i % 2 == 0 { "assistant" } else { "user" },
            "content": format!("tail-{i}")
        }));
    }
    let snapshot = rows.clone();

    let bounded = bound_model_input_without_hygiene(&rows, 20);
    assert!(bounded.len() <= 20);
    assert!(bounded.len() < rows.len());
    assert_eq!(bounded[0], rows[0]);
    assert_eq!(bounded[bounded.len() - 1], rows[rows.len() - 1]);
    assert_ne!(bounded[1].get("role").and_then(Value::as_str), Some("tool"));
    assert_eq!(rows, snapshot);
    assert_eq!(bound_model_input_without_hygiene(&rows, 20), bounded);
    assert_eq!(bound_model_input_without_hygiene(&rows, 60), rows);
    assert_eq!(bound_model_input_without_hygiene(&rows, 65), rows);
}

struct TestSink {
    tokens_per_message: i64,
    persist_ok: bool,
    rotations: RefCell<Vec<(String, String)>>,
}

impl TestSink {
    fn new(tokens_per_message: i64, persist_ok: bool) -> Self {
        Self {
            tokens_per_message,
            persist_ok,
            rotations: RefCell::new(Vec::new()),
        }
    }
}

impl AdoptSink for TestSink {
    fn estimate_tokens(&self, messages: &[Value]) -> i64 {
        messages.len() as i64 * self.tokens_per_message
    }

    fn persist_rotated_child(&self, _old_id: &str, _new_id: &str, _compressed: &[Value]) -> bool {
        self.persist_ok
    }

    fn on_rotated(&self, old_id: &str, new_id: &str) {
        self.rotations
            .borrow_mut()
            .push((old_id.to_string(), new_id.to_string()));
    }
}

fn adopt_context(
    signals: CompressionSignals,
    history: Vec<Value>,
    compressed: Vec<Value>,
) -> AdoptContext {
    let plan = HygienePlan {
        needs_compress: true,
        approx_tokens: history.len() as i64 * 500,
        msg_count: history.len(),
        warn_token_threshold: i64::MAX,
    };
    AdoptContext {
        plan,
        signals,
        history,
        compressed,
    }
}

#[test]
fn adopt_keeps_the_transcript_without_a_commit_and_adopts_in_place() {
    let history = messages(8);
    let compressed = messages(2);
    let sink = TestSink::new(500, true);
    let signals = CompressionSignals {
        session_id: "sid-1".to_string(),
        attempt_recorded: true,
        ..CompressionSignals::default()
    };
    let mut attempt = Attempt {
        history: history.clone(),
        published: false,
    };
    let mut entry = SessionEntry {
        session_id: "sid-1".to_string(),
        last_prompt_tokens: 4000,
    };
    let adoption = adopt_transcript(
        &mut attempt,
        &mut entry,
        adopt_context(signals, history.clone(), compressed.clone()),
        &sink,
    );
    assert_eq!(
        adoption,
        Adoption {
            rotated: false,
            in_place: false,
            new_count: 8,
            new_tokens: 4000
        }
    );
    assert_eq!(attempt.history, history);
    assert!(!attempt.published);
    assert_eq!(entry.last_prompt_tokens, 4000);

    let signals = CompressionSignals {
        session_id: "sid-1".to_string(),
        last_compaction_in_place: true,
        ..CompressionSignals::default()
    };
    let mut attempt = Attempt {
        history: history.clone(),
        published: false,
    };
    let mut entry = SessionEntry {
        session_id: "sid-1".to_string(),
        last_prompt_tokens: 4000,
    };
    let adoption = adopt_transcript(
        &mut attempt,
        &mut entry,
        adopt_context(signals, history, compressed.clone()),
        &sink,
    );
    assert!(!adoption.rotated);
    assert!(adoption.in_place);
    assert_eq!(adoption.new_count, 2);
    assert_eq!(attempt.history, compressed);
    assert!(attempt.published);
    assert_eq!(entry.last_prompt_tokens, 0);
}

#[test]
fn adopt_refuses_growth_and_a_failed_child_write() {
    let history = messages(4);
    let compressed = messages(8);
    let sink = TestSink::new(100, true);
    let signals = CompressionSignals {
        session_id: "new-sid".to_string(),
        ..CompressionSignals::default()
    };
    let mut attempt = Attempt {
        history: history.clone(),
        published: false,
    };
    let mut entry = SessionEntry {
        session_id: "sid-1".to_string(),
        last_prompt_tokens: 10,
    };
    let adoption = adopt_transcript(
        &mut attempt,
        &mut entry,
        adopt_context(signals.clone(), history.clone(), compressed.clone()),
        &sink,
    );
    assert!(!adoption.rotated);
    assert_eq!(attempt.history, history);
    assert_eq!(sink.rotations.borrow().len(), 0);

    // A shrinking summary still stays on the live session when the durable
    // child write fails (write before repoint).
    let sink = TestSink::new(100, false);
    let mut attempt = Attempt {
        history: history.clone(),
        published: false,
    };
    let mut entry = SessionEntry {
        session_id: "sid-1".to_string(),
        last_prompt_tokens: 10,
    };
    let adoption = adopt_transcript(
        &mut attempt,
        &mut entry,
        adopt_context(signals, history.clone(), messages(2)),
        &sink,
    );
    assert!(!adoption.rotated);
    assert!(!adoption.in_place);
    assert_eq!(attempt.history, history);
    assert_eq!(entry.session_id, "sid-1");
}

#[test]
fn apply_result_sets_cooldown_on_abort_and_reset_on_recovery() {
    let plan = HygienePlan {
        needs_compress: true,
        approx_tokens: 4000,
        msg_count: 8,
        warn_token_threshold: i64::MAX,
    };
    let adoption = Adoption {
        rotated: true,
        in_place: false,
        new_count: 2,
        new_tokens: 500,
    };
    let signals = CompressionSignals {
        last_compress_aborted: true,
        last_summary_error: Some("aux model exploded".to_string()),
        ..CompressionSignals::default()
    };
    let outcome = apply_result_outcome(&signals, &plan, &adoption, false, 300.0);
    assert_eq!(outcome.stamp, Some("AGENT_COMPRESSION_COOLDOWN"));
    assert_eq!(outcome.notice, Some(Notice::Abort));
    assert_eq!(
        outcome.cooldown_reason.as_deref(),
        Some("aux model exploded")
    );
    assert!(!outcome.reset_streak);

    let healthy = CompressionSignals::default();
    assert!(recovery_after_adoption(&healthy, &plan, &adoption));
    let outcome = apply_result_outcome(&healthy, &plan, &adoption, false, 300.0);
    assert!(outcome.reset_streak);
    assert_eq!(outcome.notice, None);

    // A fence-cancelled no-op is an abort for cooldown purposes but must not
    // toast the user about a failed summary.
    let noop = Adoption {
        rotated: false,
        in_place: false,
        new_count: 8,
        new_tokens: 4000,
    };
    let outcome = apply_result_outcome(&healthy, &plan, &noop, true, 300.0);
    assert_eq!(outcome.notice, None);
    assert_eq!(
        outcome.cooldown_reason.as_deref(),
        Some("session hygiene compression cancelled at commit fence")
    );
}

#[test]
fn turn_hold_timeout_and_unwind_outcomes_stay_fail_closed() {
    let fenced = FenceState {
        commit_watermark_fenced: true,
        ..FenceState::default()
    };
    let outcome = turn_hold_outcome(&fenced, false, "sid-1");
    assert_eq!(outcome.cooldown_seconds, None);
    assert_eq!(outcome.notice, Some(Notice::TurnHoldDeferred));

    let outcome = turn_hold_outcome(&FenceState::default(), false, "sid-1");
    assert!(close(outcome.cooldown_seconds.unwrap(), 60.0));

    let committed = FenceState {
        commit_in_flight: true,
        ..FenceState::default()
    };
    let (outcome, retain) = timeout_outcome(&committed, true, 300.0, "sid-1");
    assert!(outcome.notice.is_none());
    assert!(!retain);

    let exhausted = FenceState {
        deadline_exceeded: true,
        progress_observed: true,
        ..FenceState::default()
    };
    let (outcome, retain) = timeout_outcome(&exhausted, false, 300.0, "sid-1");
    assert!(retain);
    assert_eq!(
        outcome.notice,
        Some(Notice::Timeout {
            total_exhausted: true
        })
    );
    assert!(outcome
        .cooldown_reason
        .unwrap()
        .contains("total ceiling exhausted"));

    let (outcome, _) = timeout_outcome(&FenceState::default(), false, -1.0, "sid-1");
    assert_eq!(outcome.cooldown_seconds, None);

    let outcome = unwind_outcome(300.0, "sid-1");
    assert!(close(outcome.cooldown_seconds.unwrap(), 300.0));
    assert!(outcome.notice.is_none());
}

#[derive(Default, Clone)]
struct FlowCalls {
    codex: usize,
    detach: usize,
    detached_messages: usize,
}

#[derive(Clone)]
struct TestFlow {
    settings: HygieneSettings,
    plan: HygienePlan,
    runtime: AgentRuntime,
    publish: bool,
    detach_error: Option<HygieneError>,
    calls: RefCell<FlowCalls>,
}

impl TestFlow {
    fn new(settings: HygieneSettings, plan: HygienePlan, runtime: AgentRuntime) -> Self {
        Self {
            settings,
            plan,
            runtime,
            publish: false,
            detach_error: None,
            calls: RefCell::new(FlowCalls::default()),
        }
    }
}

impl HygieneFlow for TestFlow {
    fn settings(&self, _source: &str, _session_key: &str) -> HygieneSettings {
        self.settings.clone()
    }

    fn plan(
        &self,
        _settings: &HygieneSettings,
        history: &[Value],
        _entry: &SessionEntry,
    ) -> HygienePlan {
        HygienePlan {
            msg_count: history.len(),
            ..self.plan
        }
    }

    fn runtime(
        &self,
        _source: &str,
        _session_key: &str,
        _settings: &HygieneSettings,
    ) -> AgentRuntime {
        self.runtime.clone()
    }

    fn codex_compaction(
        &self,
        _settings: &HygieneSettings,
        _plan: &HygienePlan,
        _history: &[Value],
        _runtime: &AgentRuntime,
    ) {
        self.calls.borrow_mut().codex += 1;
    }

    fn detached_attempt(
        &self,
        context: &DetachContext<'_>,
        attempt: &mut Attempt,
    ) -> Result<(), HygieneError> {
        let mut calls = self.calls.borrow_mut();
        calls.detach += 1;
        calls.detached_messages = context.messages.len();
        drop(calls);
        if let Some(error) = &self.detach_error {
            return Err(error.clone());
        }
        if self.publish {
            attempt.history = context
                .history
                .iter()
                .filter(|row| row.get("role").and_then(Value::as_str) == Some("user"))
                .cloned()
                .collect();
            attempt.published = true;
        }
        Ok(())
    }
}

fn needy_plan() -> HygienePlan {
    HygienePlan {
        needs_compress: true,
        approx_tokens: 10_000,
        msg_count: 4,
        warn_token_threshold: i64::MAX,
    }
}

fn runtime_with_api_key() -> AgentRuntime {
    AgentRuntime {
        model: "m".to_string(),
        api_key: Some("sk-secret".to_string()),
        ..AgentRuntime::default()
    }
}

#[test]
fn turn_flow_bounds_every_miss_and_keeps_a_landed_summary_byte_identical() {
    let history = messages(6);
    let entry = SessionEntry {
        session_id: "sid-1".to_string(),
        last_prompt_tokens: 10_000,
    };
    let settings = HygieneSettings {
        hard_msg_limit: 4,
        ..HygieneSettings::default()
    };

    // Four messages are the floor for hygiene at all.
    let short = TestFlow::new(settings.clone(), needy_plan(), runtime_with_api_key());
    assert_eq!(
        run_session_hygiene(&short, "telegram", "tg:1", &history[..3], &entry),
        history[..3]
    );
    assert_eq!(short.calls.borrow().detach, 0);

    // Disabled compression is an identity below the hard limit, a payload cut above it.
    let mut disabled = settings.clone();
    disabled.compression_enabled = false;
    disabled.hard_msg_limit = 3;
    let flow = TestFlow::new(disabled, needy_plan(), runtime_with_api_key());
    assert_eq!(
        run_session_hygiene(&flow, "telegram", "tg:1", &history, &entry).len(),
        3
    );
    assert_eq!(flow.calls.borrow().detach, 0);

    // No compression this turn still bounds the model payload.
    let mut plan = needy_plan();
    plan.needs_compress = false;
    let flow = TestFlow::new(settings.clone(), plan, runtime_with_api_key());
    assert_eq!(
        run_session_hygiene(&flow, "telegram", "tg:1", &history, &entry).len(),
        4
    );
    assert_eq!(flow.calls.borrow().detach, 0);

    // A landed compression is published unchanged, even above the hard limit.
    let mut flow = TestFlow::new(settings.clone(), needy_plan(), runtime_with_api_key());
    flow.publish = true;
    let adopted = run_session_hygiene(&flow, "telegram", "tg:1", &history, &entry);
    assert_eq!(adopted.len(), 3);
    assert_eq!(flow.calls.borrow().detach, 1);
    assert_eq!(flow.calls.borrow().detached_messages, 6);

    // Turn-hold expiry and timeouts leave the full transcript bound, not published.
    for error in [
        HygieneError::TimedOut,
        HygieneError::TurnHoldExceeded("elapsed".to_string()),
    ] {
        let mut flow = TestFlow::new(settings.clone(), needy_plan(), runtime_with_api_key());
        flow.detach_error = Some(error);
        flow.publish = true;
        assert_eq!(
            run_session_hygiene(&flow, "telegram", "tg:1", &history, &entry).len(),
            4
        );
        assert_eq!(flow.calls.borrow().detach, 1);
    }
}

#[test]
fn turn_flow_routes_codex_and_skips_without_credentials_or_messages() {
    let history = messages(6);
    let entry = SessionEntry {
        session_id: "sid-1".to_string(),
        last_prompt_tokens: 10_000,
    };
    let settings = HygieneSettings {
        hard_msg_limit: 4,
        ..HygieneSettings::default()
    };

    let mut runtime = runtime_with_api_key();
    runtime.api_mode = "codex_app_server".to_string();
    let flow = TestFlow::new(settings.clone(), needy_plan(), runtime);
    run_session_hygiene(&flow, "telegram", "tg:1", &history, &entry);
    assert_eq!(flow.calls.borrow().codex, 1);
    assert_eq!(flow.calls.borrow().detach, 0);

    let flow = TestFlow::new(settings.clone(), needy_plan(), AgentRuntime::default());
    run_session_hygiene(&flow, "telegram", "tg:1", &history, &entry);
    assert_eq!(flow.calls.borrow().detach, 0);

    // Only user/assistant/tool rows reach the compressor; fewer than four means no attempt.
    let sparse = vec![
        json!({"role": "system", "content": "s"}),
        json!({"role": "session_meta", "content": "m"}),
        json!({"role": "user", "content": "u"}),
        json!({"role": "assistant", "content": "a"}),
        json!({"role": "system", "content": "s2"}),
        json!({"role": "session_meta", "content": "m2"}),
    ];
    assert_eq!(compression_messages(&sparse).len(), 2);
    let flow = TestFlow::new(settings, needy_plan(), runtime_with_api_key());
    run_session_hygiene(&flow, "telegram", "tg:1", &sparse, &entry);
    assert_eq!(flow.calls.borrow().detach, 0);
}

#[test]
fn hygiene_submission_carries_the_trigger_and_live_session_task_id() {
    assert_eq!(HYGIENE_COMPRESSION_TRIGGER, "gateway_hygiene");
    assert_eq!(compression_task_id("sess-1"), "sess-1");
    assert_eq!(compression_task_id(""), "default");
    assert_eq!(codex_auto_mode(None), "native");
    assert_eq!(
        codex_auto_mode(Some(
            &json!({"compression": {"codex_app_server_auto": "hermes"}})
        )),
        "hermes"
    );
    assert_eq!(
        codex_auto_mode(Some(
            &json!({"compression": {"codex_app_server_auto": "bogus"}})
        )),
        "native"
    );
}
