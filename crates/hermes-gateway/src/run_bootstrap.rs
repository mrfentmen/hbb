//! Gateway process startup decisions.
//!
//! PARITY: `gateway/run_bootstrap.py` @ a6d60ed. Upstream behavior tests:
//! `tests/gateway/test_multiplex_requires_default_profile.py`,
//! `tests/gateway/test_gateway_profile_run_elsewhere.py`,
//! `tests/gateway/test_stop_path_preload.py` and the signal/verdict cases in
//! `tests/gateway/test_gateway_shutdown.py`.
//!
//! The upstream module orchestrates real imports, PID files, sockets and an
//! asyncio loop. Those live in the gateway runtime lane; their fresh results
//! arrive here as data or caller-supplied functions. This module owns the
//! decisions that are observable without them: which imports a stop needs,
//! the multiplex verdict, the run-elsewhere refusal, terminal-cwd resolution,
//! the reservation window and shutdown-signal classification.

use crate::cwd_placeholder::{resolve_placeholder_terminal_cwd, CWD_PLACEHOLDERS};

/// `GATEWAY_FATAL_CONFIG_EXIT_CODE` (`gateway/restart.py:17`).
pub const GATEWAY_FATAL_CONFIG_EXIT_CODE: i32 = 78;
/// `BROWSE_RECONCILE_BUDGET_S` (`persistence/core/admin.py:26`).
pub const BROWSE_RECONCILE_BUDGET_S: f64 = 3.0;
/// `_browse_reconcile_reserve_wait_s` (lines 670-677): budget plus margin for
/// lock publication and the drift probes.
pub const BROWSE_RECONCILE_RESERVE_WAIT_S: f64 = BROWSE_RECONCILE_BUDGET_S + 2.0;

/// `STOP_PATH_MODULES` (lines 41-55). Boot imports these so a stop after an
/// in-place upgrade reads them from memory instead of a newer file on disk.
pub const STOP_PATH_MODULES: &[&str] = &[
    "cron.jobs",
    "cron.scheduler",
    "gateway.config_loader",
    "gateway.drain_control",
    "gateway.host_rendezvous",
    "gateway.lifecycle_ledger",
    "gateway.restart_loop_guard",
    "gateway.restart_notice",
    "gateway.restart_watcher_env",
    "gateway.restart_when_idle",
    "gateway.run_api",
    "gateway.session_acp_lifecycle",
    "gateway.session_hosted_service",
    "gateway.session_llm_oneshot",
    "gateway.shutdown_flush",
    "gateway.status",
    "gateway.stuck_loop_counts",
    "hermes_cli._launchers",
    "hermes_cli.nous_auth_keepalive",
    "hermes_cli.observability.shared_metrics_process",
    "persistence_assembly",
    "agent.subagents.background",
    "browser.session_lifecycle",
    "terminal_backends.environment",
    "terminal_backends.local",
    "terminal_backends.process_registry",
    "terminal_backends.lifecycle",
    "agent.subagents.resumable",
    "persistence.sqlite.services",
    "browser.session",
    "browser.session_cloud",
    "browser.launcher",
    "tui_gateway.launch_profile_policy",
    "hermes_cli.update_pause_record",
    "hermes_cli.plugins_session_env",
    "agent.terminal_env_registry",
];

/// `preload_stop_path_modules` (lines 58-65): a failing module is reported at
/// boot and skipped; the stop imports it again then. `import_module` is the
/// caller's real importer, so no module is stubbed here.
pub fn stop_path_preload_failures<F>(modules: &[&str], import_module: F) -> Vec<String>
where
    F: Fn(&str) -> Result<(), String>,
{
    modules
        .iter()
        .filter_map(|name| import_module(name).err().map(|_| (*name).to_owned()))
        .collect()
}

/// `_launch_home_may_multiplex` (lines 574-611). Only the default profile runs
/// the multiplexer; an implicit flag on a named launch is downgraded in place,
/// an explicit one is a config verdict that must exit before any replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiplexVerdict {
    Allowed,
    Downgrade { reason: String },
    Fatal { exit_reason: &'static str },
}

pub fn launch_home_may_multiplex(
    profile_name: Option<&str>,
    config_present: bool,
    explicit_flag: bool,
) -> MultiplexVerdict {
    match profile_name {
        None | Some("default") => MultiplexVerdict::Allowed,
        Some(name) => {
            if config_present && !explicit_flag {
                return MultiplexVerdict::Downgrade {
                    reason: format!(
                        "profile '{name}' launched the gateway, and only the default profile runs the multiplexer (start it with `hermes gateway run` from the default profile to serve every profile)"
                    ),
                };
            }
            MultiplexVerdict::Fatal {
                exit_reason: "multiplex_requires_default_profile",
            }
        }
    }
}

/// `_refuse_profile_run_elsewhere` (lines 635-647): a profile whose backend a
/// plugin runs elsewhere must refuse before its config is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatalRefusal {
    pub exit_code: i32,
    pub message: String,
}

pub fn refuse_profile_run_elsewhere(message: Option<&str>) -> Result<(), FatalRefusal> {
    match message {
        None => Ok(()),
        Some(message) => Err(FatalRefusal {
            exit_code: GATEWAY_FATAL_CONFIG_EXIT_CODE,
            message: message.to_owned(),
        }),
    }
}

/// `_cron_registry_profile_count` (lines 445-455): an external provider owns
/// one unscoped registry, so profiles a plugin runs elsewhere count even when
/// this gateway does not tick them. Union by name.
pub fn cron_registry_profile_count(ticked: &[&str], listed: &[&str]) -> usize {
    ticked
        .iter()
        .chain(listed)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// `_start_gateway_resolve_terminal_cwd` (lines 650-667): messaging-only
/// placeholders belong to startup. Reuses the crate's own resolver instead of
/// re-deriving its grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalCwdDecision {
    Keep,
    Unset,
    Set(String),
}

pub fn resolve_terminal_cwd_decision(
    configured_cwd: &str,
    terminal_backend: &str,
    messaging_cwd: Option<&str>,
    docker_mount_cwd_to_workspace: bool,
    home_fallback: &str,
) -> TerminalCwdDecision {
    if !configured_cwd.is_empty() && !CWD_PLACEHOLDERS.contains(&configured_cwd) {
        return TerminalCwdDecision::Keep;
    }
    let resolved = resolve_placeholder_terminal_cwd(
        configured_cwd,
        terminal_backend,
        messaging_cwd,
        docker_mount_cwd_to_workspace,
        home_fallback,
    );
    match resolved {
        None => TerminalCwdDecision::Unset,
        Some(cwd) => TerminalCwdDecision::Set(cwd),
    }
}

/// The signal a planned stop watches (lines 211-279).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownSignal {
    Sigint,
    Sigterm,
}

/// `_start_gateway_make_shutdown_signal_handler`'s classification (lines
/// 232-278): a takeover marker wins; SIGINT is always planned; a remembered
/// planned stop covers the race where the marker is consumed before the
/// CLI's SIGTERM arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownDecision {
    pub planned_takeover: bool,
    pub planned_stop: bool,
    pub signal_initiated: bool,
    pub stop_requested_by_signal: bool,
    pub log_message: &'static str,
}

pub fn classify_shutdown_signal(
    signal: ShutdownSignal,
    takeover_marker: bool,
    planned_stop_marker: bool,
    planned_stop_seen: bool,
) -> ShutdownDecision {
    let planned_takeover = takeover_marker;
    let mut planned_stop =
        signal == ShutdownSignal::Sigint || (!planned_takeover && planned_stop_marker);
    if !planned_stop && planned_stop_seen && !planned_takeover {
        planned_stop = true;
    }
    let signal_initiated = !planned_takeover && !planned_stop;
    let log_message = if planned_takeover {
        "as a planned --replace takeover — exiting cleanly"
    } else if planned_stop {
        "as a planned gateway stop — exiting cleanly"
    } else {
        "— initiating shutdown"
    };
    ShutdownDecision {
        planned_takeover,
        planned_stop,
        signal_initiated,
        stop_requested_by_signal: !planned_takeover,
        log_message,
    }
}

/// `_start_gateway_run_runner`'s early exit verdict (lines 795-838).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerVerdict {
    /// Continue into cron and the running state.
    Continue,
    /// Exit with the upstream boolean verdict.
    Early(bool),
    /// An explicit config exit code must propagate (s6 maps 78 to 125).
    Fatal(i32),
}

pub fn runner_start_verdict(
    start_succeeded: bool,
    should_exit_cleanly: bool,
    running: bool,
    exit_code: Option<i32>,
    resolved_verdict: bool,
) -> RunnerVerdict {
    if !start_succeeded {
        return RunnerVerdict::Early(false);
    }
    if should_exit_cleanly {
        return match exit_code {
            Some(code) => RunnerVerdict::Fatal(code),
            None => RunnerVerdict::Early(true),
        };
    }
    if !running {
        // Upstream awaits the shutdown and resolves the verdict there; the
        // caller supplies that resolved verdict as data.
        return RunnerVerdict::Early(resolved_verdict);
    }
    RunnerVerdict::Continue
}
