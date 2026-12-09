//! Parity oracles for the tool-call context module, mirroring
//! `tools/context.py` @ a6d60ed and its upstream tests:
//! `tests/tools/test_interrupt.py` (TestInterruptModule cases),
//! `tests/tools/test_hosted_deny_by_default.py` (allowlist exactness, every
//! host feature off hosted / on locally, unknown feature KeyError),
//! `tests/tools/mcp/test_mcp_tool_progress.py` (throttle pacing), and
//! `tools/calls.py`-covered `CallIds.hook_kwargs`.
//!
//! Excluded upstream cases (deferred subsystems — noted, not skipped):
//! * TestPreToolCheck / TestRunToolCleanupOnBaseException — need
//!   `run_agent.AIAgent._execute_tool_calls_*` (agent crate not ported).
//! * TestSIGKILLEscalation — needs `terminal_backends/local.py`
//!   LocalEnvironment (real signals; environment crate not ported).
//! * Message-combining — pure queue-string joining, no module surface.
//! * `run_async` loop lifecycle / timeout-cancel / vision dispatch — needs an
//!   async runtime (this crate is sync; async tools adapt before
//!   registration). The owned constant (`RUN_ASYNC_TIMEOUT_SECS`) is pinned
//!   here instead.
//! * Hosted dispatch-route and host-effect tests (agent loop, inline table,
//!   connectors, checkpoints, skill shell, `@` refs, workspace probe, cron,
//!   MCP stdio, media, transcription, delegation, spill paths) — need the
//!   agent/terminal/mcp/speech lanes; the policy surface they consult
//!   (`hosted_tool_refusal`, `host_feature_enabled`, `require_host_feature`)
//!   is pinned here.
//! * Thread whitelist / vault-callback propagation — needs
//!   `hermes_cli.plugins` and `agent.vault_backends` (re-exported
//!   `propagate_context_to_thread` covers approval/sudo slots only).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_context
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use hermes_tools::context::{
    bound_tool_progress, consume_yield, current_tool_progress, get_interrupt_reason,
    host_feature_enabled, host_feature_refusal, hosted_tool_refusal, is_interrupted,
    is_thread_interrupted, require_host_feature, request_yield, run_if_not_interrupted,
    scoped_acting_for_tid, set_acting_for_tid, set_home_elsewhere_probe, set_hosted_probe,
    set_interrupt, set_progress_clock, set_run_elsewhere_message, tool_progress_payload,
    CallIds, ProgressEvent, HOSTED_TOOL_ALLOWLIST, HOST_FEATURES, RUNS_PROFILE_COMMANDS,
    RUN_ASYNC_TIMEOUT_SECS,
};
use hermes_tools::interrupt::INTERRUPTED_THREADS;

// Process-global interrupt / hosted-probe / clock state: serialize the tests
// that touch it (cargo runs tests in the same binary concurrently).
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn clear_interrupt_state() {
    INTERRUPTED_THREADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    set_interrupt(false, None, None);
    set_acting_for_tid(None);
}

fn clear_hosted_hooks() {
    set_hosted_probe(None);
    set_home_elsewhere_probe(None);
    set_run_elsewhere_message(None);
}

fn hosted_yes() -> bool {
    true
}

fn elsewhere_yes() -> bool {
    true
}

fn elsewhere_message() -> Option<String> {
    Some("profile runs elsewhere: test-home".to_string())
}

#[test]
fn set_and_check() {
    let _guard = lock();
    clear_interrupt_state();
    assert!(!is_interrupted());
    set_interrupt(true, None, None);
    assert!(is_interrupted());
    set_interrupt(false, None, None);
    assert!(!is_interrupted());
}

#[test]
fn is_thread_interrupted_checks_target_tid_not_caller() {
    let _guard = lock();
    clear_interrupt_state();
    let other_tid: ThreadId = std::thread::spawn(|| std::thread::current().id()).join().unwrap();
    assert_ne!(other_tid, std::thread::current().id());
    set_interrupt(true, Some(other_tid.clone()), None);
    assert!(!is_interrupted());
    assert!(is_thread_interrupted(Some(other_tid.clone())));
    assert!(!is_thread_interrupted(None));
    set_interrupt(false, Some(other_tid.clone()), None);
    assert!(!is_thread_interrupted(Some(other_tid)));
}

#[test]
fn clear_current_thread_interrupt_leaves_other_threads() {
    let _guard = lock();
    clear_interrupt_state();
    let other_tid: ThreadId = std::thread::spawn(|| std::thread::current().id()).join().unwrap();
    set_interrupt(true, Some(other_tid.clone()), None);
    set_interrupt(true, None, None);
    assert!(is_interrupted());
    hermes_tools::context::clear_current_thread_interrupt();
    assert!(!is_interrupted());
    assert!(INTERRUPTED_THREADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&other_tid));
    set_interrupt(false, Some(other_tid), None);
}

#[test]
fn run_if_not_interrupted_skips_callback_when_already_interrupted() {
    let _guard = lock();
    clear_interrupt_state();
    let mut calls = 0;
    set_interrupt(true, None, None);
    assert!(!run_if_not_interrupted(|| calls += 1));
    set_interrupt(false, None, None);
    assert_eq!(calls, 0);
    assert!(run_if_not_interrupted(|| calls += 1));
    assert_eq!(calls, 1);
    // Callback ran under the lock, so a concurrent setter lands after it:
    // final state is exactly what the setter left (clean here).
    assert!(!is_interrupted());
}

#[test]
fn interrupt_reason_roundtrip_and_cleared() {
    let _guard = lock();
    clear_interrupt_state();
    set_interrupt(true, None, Some("stop asked"));
    assert_eq!(get_interrupt_reason().as_deref(), Some("stop asked"));
    set_interrupt(false, None, None);
    assert_eq!(get_interrupt_reason(), None);
    // No reason without one given.
    set_interrupt(true, None, None);
    assert_eq!(get_interrupt_reason(), None);
    set_interrupt(false, None, None);
}

#[test]
fn yield_request_consume_and_cleared_on_uninterrupt() {
    let _guard = lock();
    clear_interrupt_state();
    let me = std::thread::current().id();
    assert!(!consume_yield(None));
    assert!(!consume_yield(Some(me.clone())));
    request_yield(me.clone());
    assert!(consume_yield(Some(me.clone())));
    assert!(!consume_yield(Some(me.clone())));
    // Clearing the interrupt drops a pending yield request.
    request_yield(me.clone());
    set_interrupt(false, None, None);
    assert!(!consume_yield(Some(me)));
}

#[test]
fn acting_for_tid_extends_interruption_to_deadline_worker() {
    let _guard = lock();
    clear_interrupt_state();
    let other_tid: ThreadId = std::thread::spawn(|| std::thread::current().id()).join().unwrap();
    set_interrupt(true, Some(other_tid.clone()), None);
    assert!(!is_interrupted());
    {
        let _scope = scoped_acting_for_tid(Some(other_tid.clone()));
        assert!(is_interrupted());
    }
    assert!(!is_interrupted());
    set_interrupt(false, Some(other_tid), None);
}

#[test]
fn allowlist_is_exactly_the_sandbox_only_tools() {
    let mut tools: Vec<&str> = HOSTED_TOOL_ALLOWLIST.to_vec();
    tools.sort_unstable();
    assert_eq!(
        tools,
        vec![
            "execute_code",
            "patch",
            "process_manage",
            "read_file",
            "search_files",
            "terminal",
            "write_file"
        ]
    );
}

#[test]
fn hosted_refusal_never_fires_outside_a_hosted_scope() {
    let _guard = lock();
    clear_hosted_hooks();
    assert_eq!(hosted_tool_refusal("brand_new_probe_tool"), None);
    for tool in HOSTED_TOOL_ALLOWLIST {
        assert_eq!(hosted_tool_refusal(tool), None);
    }
    for feature in HOST_FEATURES {
        assert_eq!(host_feature_enabled(feature), Ok(true));
    }
}

#[test]
fn hosted_scope_refuses_non_allowlisted_tools_before_any_handler() {
    let _guard = lock();
    clear_hosted_hooks();
    set_hosted_probe(Some(hosted_yes));
    for tool in HOSTED_TOOL_ALLOWLIST {
        assert_eq!(hosted_tool_refusal(tool), None);
    }
    let refusal = hosted_tool_refusal("brand_new_probe_tool").expect("must refuse");
    assert!(refusal.contains("not available to a hosted agent"), "{refusal}");
    assert!(refusal.contains("brand_new_probe_tool"), "{refusal}");
    clear_hosted_hooks();
}

#[test]
fn every_host_feature_is_off_in_a_hosted_scope_and_on_locally() {
    let _guard = lock();
    clear_hosted_hooks();
    set_hosted_probe(Some(hosted_yes));
    assert!(!HOST_FEATURES.is_empty());
    for feature in HOST_FEATURES {
        assert_eq!(host_feature_enabled(feature), Ok(false), "{feature}");
        let refusal = host_feature_refusal(feature, "probe")
            .expect("known feature")
            .expect("must refuse");
        assert!(refusal.contains("not available to a hosted agent"), "{refusal}");
    }
    clear_hosted_hooks();
    for feature in HOST_FEATURES {
        assert_eq!(host_feature_enabled(feature), Ok(true), "{feature}");
        assert_eq!(host_feature_refusal(feature, "probe").unwrap(), None);
    }
    assert!(host_feature_enabled("not_a_feature").is_err());
}

#[test]
fn profile_commands_pause_while_profile_runs_elsewhere() {
    let _guard = lock();
    clear_hosted_hooks();
    set_home_elsewhere_probe(Some(elsewhere_yes));
    set_run_elsewhere_message(Some(elsewhere_message));
    for feature in RUNS_PROFILE_COMMANDS {
        assert_eq!(host_feature_enabled(feature), Ok(false), "{feature}");
        let refusal = host_feature_refusal(feature, "probe")
            .unwrap()
            .expect("must refuse");
        assert!(refusal.contains("runs elsewhere"), "{refusal}");
    }
    // Non-command features are untouched by run-elsewhere.
    assert_eq!(host_feature_enabled("context_files"), Ok(true));
    assert_eq!(
        host_feature_refusal("context_files", "probe").unwrap(),
        None
    );
    assert!(require_host_feature("context_files", "probe").is_ok());
    assert!(require_host_feature("cron_scripts", "cron").is_err());
    clear_hosted_hooks();
}

#[test]
fn require_host_feature_fails_closed_with_typed_error() {
    let _guard = lock();
    clear_hosted_hooks();
    set_hosted_probe(Some(hosted_yes));
    let err = require_host_feature("checkpoints", "checkpoint").expect_err("must refuse");
    assert!(err.0.contains("not available to a hosted agent"), "{}", err.0);
    clear_hosted_hooks();
    assert!(require_host_feature("checkpoints", "checkpoint").is_ok());
}

fn fake_now() -> f64 {
    *FAKE_NOW.lock().unwrap_or_else(|e| e.into_inner())
}

static FAKE_NOW: Mutex<f64> = Mutex::new(0.0);

fn set_now(now: f64) {
    *FAKE_NOW.lock().unwrap_or_else(|e| e.into_inner()) = now;
}

#[test]
fn progress_throttle_is_per_call_and_always_passes_first_and_final() {
    let _guard = lock();
    set_progress_clock(Some(fake_now));
    let events: Arc<Mutex<Vec<f64>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    let callback: hermes_tools::context::ProgressCallback =
        Arc::new(move |event: ProgressEvent| {
            sink_events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(event.progress);
        });
    {
        let _bound = bound_tool_progress(Some(callback), "t", "call-1");
        let report = current_tool_progress().expect("bound reporter");
        for step in 1..=10 {
            // One update every 1/8 s (exact in binary floats), total 100.
            set_now(100.0 + (step - 1) as f64 / 8.0);
            report.report(step as f64 * 10.0, Some(100.0), None);
        }
        // Outside the binding there is no reporter.
        assert!(current_tool_progress().is_some());
    }
    assert!(current_tool_progress().is_none());
    set_progress_clock(None);
    let got = events.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // First (10), then one per 500 ms (50: 4/8 s later), and the final 100
    // regardless of the interval.
    assert_eq!(got, vec![10.0, 50.0, 90.0, 100.0]);
}

#[test]
fn progress_report_survives_a_failing_sink_and_restores_nesting() {
    let _guard = lock();
    set_progress_clock(Some(fake_now));
    set_now(200.0);
    let panicking: hermes_tools::context::ProgressCallback =
        Arc::new(|_: ProgressEvent| panic!("sink blew up"));
    {
        let _outer = bound_tool_progress(None, "outer", "c-0");
        assert!(current_tool_progress().is_none());
        {
            let _inner = bound_tool_progress(Some(panicking), "t", "c-1");
            // Must not propagate the sink failure to the tool call.
            current_tool_progress().unwrap().report(5.0, Some(100.0), None);
        }
        assert!(current_tool_progress().is_none());
    }
    set_progress_clock(None);
}

#[test]
fn progress_payload_has_the_wire_shape() {
    let payload = tool_progress_payload(
        Some("t"),
        Some("stage 20"),
        "call-1",
        100.0,
        Some(100.0),
        Some(100.0),
    );
    assert_eq!(payload["tool_id"], "call-1");
    assert_eq!(payload["name"], "t");
    assert_eq!(payload["progress"].as_f64(), Some(100.0));
    assert_eq!(payload["total"].as_f64(), Some(100.0));
    assert_eq!(payload["percent"].as_f64(), Some(100.0));
    assert_eq!(payload["message"], "stage 20");
    // Empty name/message collapse to ""/null like upstream `str(...) or None`.
    let payload = tool_progress_payload(None, None, "", 0.0, None, None);
    assert_eq!(payload["name"], "");
    assert!(payload["message"].is_null());
    assert!(payload["total"].is_null());
    assert!(payload["percent"].is_null());
}

#[test]
fn call_ids_hook_kwargs_map_none_to_empty() {
    let ids = CallIds {
        task_id: Some("t".to_string()),
        session_id: None,
        tool_call_id: Some("c".to_string()),
        turn_id: None,
        api_request_id: None,
        conversation_id: Some("v".to_string()),
    };
    let kwargs = ids.hook_kwargs();
    assert_eq!(kwargs["task_id"], "t");
    assert_eq!(kwargs["session_id"], "");
    assert_eq!(kwargs["tool_call_id"], "c");
    assert_eq!(kwargs["turn_id"], "");
    assert_eq!(kwargs["api_request_id"], "");
    assert_eq!(kwargs["conversation_id"], "v");
}

#[test]
fn run_async_timeout_is_pinned() {
    assert_eq!(RUN_ASYNC_TIMEOUT_SECS, 300);
}
