//! Rust parity test for `gateway/run_bootstrap.py` @ a6d60ed.
//!
//! The upstream tests boot a real gateway process; those live in the gateway
//! runtime lane. Here the startup decisions are driven by the same facts as
//! data: profile name and flags, import results, cron profiles, env values
//! and signal markers. No runtime operation is stubbed.

use hermes_gateway::run_bootstrap::{
    classify_shutdown_signal, cron_registry_profile_count, launch_home_may_multiplex,
    refuse_profile_run_elsewhere, resolve_terminal_cwd_decision, runner_start_verdict,
    stop_path_preload_failures, MultiplexVerdict, RunnerVerdict, ShutdownSignal,
    TerminalCwdDecision, BROWSE_RECONCILE_BUDGET_S, BROWSE_RECONCILE_RESERVE_WAIT_S,
    GATEWAY_FATAL_CONFIG_EXIT_CODE, STOP_PATH_MODULES,
};

// TIER: behavior — a module the stop path needs but cannot import is reported
// at boot; the rest of the preload still runs.
// PARITY: test_a_stop_path_module_that_no_longer_imports_is_reported_at_boot
// (upstream lines 125-131) and the preload-before-runner ordering case (91-122).
#[test]
fn stop_path_preload_reports_a_failed_module_and_keeps_going() {
    let modules = [
        "gateway.status",
        "gateway.no_such_stop_path_module",
        "cron.jobs",
    ];
    let failures = stop_path_preload_failures(&modules, |name| {
        if name == "gateway.no_such_stop_path_module" {
            Err("No module named".to_owned())
        } else {
            Ok(())
        }
    });
    assert_eq!(failures, ["gateway.no_such_stop_path_module"]);
    assert!(stop_path_preload_failures(&modules, |_name| Ok(())).is_empty());

    // The modules the stop itself imports lazily must be in the boot preload.
    for needed in [
        "gateway.drain_control",
        "gateway.shutdown_flush",
        "gateway.status",
        "terminal_backends.process_registry",
        "agent.subagents.background",
    ] {
        assert!(STOP_PATH_MODULES.contains(&needed), "{needed}");
    }
}

// TIER: config verdict — only the default profile may multiplex; an implicit
// flag on a named launch is downgraded in place, an explicit one is fatal and
// stamped before any running gateway is replaced.
// PARITY: test_named_profile_launch_with_multiplex_is_a_config_verdict (16-28),
// test_default_profile_launch_may_multiplex (31-38), verdict-precedes-replace (41-68).
#[test]
fn multiplex_verdict_is_config_decided_before_takeover() {
    assert_eq!(
        launch_home_may_multiplex(None, true, true),
        MultiplexVerdict::Allowed
    );
    assert_eq!(
        launch_home_may_multiplex(Some("default"), true, true),
        MultiplexVerdict::Allowed
    );
    let downgrade = launch_home_may_multiplex(Some("foo"), true, false);
    let MultiplexVerdict::Downgrade { reason } = downgrade else {
        panic!("expected a downgrade, got {downgrade:?}");
    };
    assert!(reason.contains("profile 'foo'"), "{reason}");
    assert!(
        reason.contains("only the default profile runs the multiplexer"),
        "{reason}"
    );
    assert_eq!(
        launch_home_may_multiplex(Some("foo"), true, true),
        MultiplexVerdict::Fatal {
            exit_reason: "multiplex_requires_default_profile"
        }
    );
    assert_eq!(
        launch_home_may_multiplex(Some("foo"), false, false),
        MultiplexVerdict::Fatal {
            exit_reason: "multiplex_requires_default_profile"
        }
    );
}

// TIER: config verdict — a profile a plugin runs elsewhere is refused with
// EX_CONFIG, before config is read, and with the plugin's message printed.
// PARITY: test_start_gateway_exits_78_before_reading_config (30-47) and
// test_an_unmarked_profile_passes_the_refusal (94-98).
#[test]
fn run_elsewhere_profile_is_refused_with_ex_config() {
    assert!(refuse_profile_run_elsewhere(None).is_ok());
    let message = "'ops' backend is run by plugin sandbox-plugin";
    let refusal = refuse_profile_run_elsewhere(Some(message)).expect_err("refused");
    assert_eq!(refusal.exit_code, GATEWAY_FATAL_CONFIG_EXIT_CODE);
    assert_eq!(refusal.exit_code, 78);
    assert!(refusal.message.contains("'ops'"), "{}", refusal.message);
    assert!(
        refusal.message.contains("sandbox-plugin"),
        "{}",
        refusal.message
    );
}

// TIER: unit — an external cron registry must count the ticked launch profile
// and the profiles run elsewhere, by name, as one union.
// PARITY: test_marked_siblings_keep_the_gateway_off_an_external_cron_registry
// (upstream lines 50-91).
#[test]
fn cron_registry_counts_ticked_and_elsewhere_profiles_once() {
    assert_eq!(cron_registry_profile_count(&["default"], &[]), 1);
    assert_eq!(cron_registry_profile_count(&["ops"], &["default"]), 2);
    assert_eq!(
        cron_registry_profile_count(&["ops"], &["default", "ops"]),
        2
    );
}

// TIER: unit — a browse reconcile holds the gateway lock only for its bounded
// budget; boot waits that out with a two-second margin.
// PARITY: `_browse_reconcile_reserve_wait_s` (lines 670-677) and the BUDGET
// constant observed at persistence/core/admin.py:26.
#[test]
fn browse_reserve_wait_outlasts_the_reconcile_budget() {
    assert_eq!(BROWSE_RECONCILE_BUDGET_S, 3.0);
    assert_eq!(
        BROWSE_RECONCILE_RESERVE_WAIT_S,
        BROWSE_RECONCILE_BUDGET_S + 2.0
    );
    assert_eq!(BROWSE_RECONCILE_RESERVE_WAIT_S, 5.0);
}

// TIER: unit — only placeholder terminal.cwd values are resolved at startup;
// an explicit cwd is left alone and an unresolvable one is unset.
// PARITY: `_start_gateway_resolve_terminal_cwd` (lines 650-667).
#[test]
fn terminal_cwd_placeholders_are_resolved_at_startup() {
    assert_eq!(
        resolve_terminal_cwd_decision("", "local", Some("/host/repo"), false, "/home/user"),
        TerminalCwdDecision::Set("/host/repo".to_owned())
    );
    assert_eq!(
        resolve_terminal_cwd_decision("auto", "", None, false, "/home/user"),
        TerminalCwdDecision::Set("/home/user".to_owned())
    );
    assert_eq!(
        resolve_terminal_cwd_decision("auto", "docker", Some("/host/repo"), false, "/home/user"),
        TerminalCwdDecision::Unset
    );
    assert_eq!(
        resolve_terminal_cwd_decision("auto", "docker", Some("/host/repo"), true, "/home/user"),
        TerminalCwdDecision::Set("/host/repo".to_owned())
    );
    assert_eq!(
        resolve_terminal_cwd_decision("/explicit/work", "docker", None, false, "/home/user"),
        TerminalCwdDecision::Keep
    );
}

// TIER: signal policy — planned takeovers and stops drain cleanly, while an
// unmarked SIGTERM marks an unplanned shutdown for the exit verdict.
// PARITY: `_start_gateway_make_shutdown_signal_handler` (lines 232-278) and
// test_signal_initiated_shutdown_persists_running_not_stopped (299-319).
#[test]
fn shutdown_signal_classification_distinguishes_takeover_stop_and_crash() {
    let crash = classify_shutdown_signal(ShutdownSignal::Sigterm, false, false, false);
    assert!(!crash.planned_takeover && !crash.planned_stop);
    assert!(crash.signal_initiated);
    assert!(crash.stop_requested_by_signal);
    assert_eq!(crash.log_message, "— initiating shutdown");

    let sigint = classify_shutdown_signal(ShutdownSignal::Sigint, false, false, false);
    assert!(sigint.planned_stop && !sigint.signal_initiated);
    assert_eq!(
        sigint.log_message,
        "as a planned gateway stop — exiting cleanly"
    );

    let marker = classify_shutdown_signal(ShutdownSignal::Sigterm, false, true, false);
    assert!(marker.planned_stop);

    let remembered = classify_shutdown_signal(ShutdownSignal::Sigterm, false, false, true);
    assert!(remembered.planned_stop);

    let takeover = classify_shutdown_signal(ShutdownSignal::Sigterm, true, true, true);
    assert!(takeover.planned_takeover);
    assert!(!takeover.planned_stop && !takeover.signal_initiated);
    assert!(!takeover.stop_requested_by_signal);
    assert_eq!(
        takeover.log_message,
        "as a planned --replace takeover — exiting cleanly"
    );
}

// TIER: exit verdict — a refused/adopted clean start exits true, an explicit
// fatal code propagates, and a stop before running mode uses the resolved verdict.
// PARITY: test_refused_startup_keeps_startup_failed_and_crash_recovery (9-30)
// and `_start_gateway_run_runner` lines 810-838.
#[test]
fn runner_start_verdicts_preserve_explicit_exit_codes() {
    assert_eq!(
        runner_start_verdict(false, true, true, None, true),
        RunnerVerdict::Early(false)
    );
    assert_eq!(
        runner_start_verdict(true, true, true, None, true),
        RunnerVerdict::Early(true)
    );
    assert_eq!(
        runner_start_verdict(true, true, true, Some(78), true),
        RunnerVerdict::Fatal(78)
    );
    assert_eq!(
        runner_start_verdict(true, false, false, None, false),
        RunnerVerdict::Early(false)
    );
    assert_eq!(
        runner_start_verdict(true, false, true, None, true),
        RunnerVerdict::Continue
    );
}
