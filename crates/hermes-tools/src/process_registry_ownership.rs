//! Which local background jobs die with their owner, for ProcessRegistry
//! (process_identity layer 4).
//!
//! PARITY: `terminal_backends/process_registry_ownership.py` @ a6d60ed (101
//! lines). A local job's process group goes to the owner-death supervisor
//! while the job runs, so the job dies with this process however this process
//! dies (SIGKILL, OOM, crash): lifecycle sweeps only run while we are alive.
//! The one group a session covers is [`JobOwnership::owned_pgid`]; clearing it
//! on release is what stops a recycled pgid from being unregistered on
//! somebody else's behalf.
//!
//! Divergences, each at a seam the Python module imports rather than defines:
//! - `ProcessOwnershipMixin` becomes the free functions below over an explicit
//!   [`JobOwnership`] (the session fields `self` mutates) plus an
//!   [`OwnershipHost`] implementing the imported host operations. The adopting
//!   registry supplies the host; no Python import, pipe, PTY, or systemd
//!   primitive is faked here.
//! - `is_worker_process`, `_is_supervised_gateway_process`, `_IS_WINDOWS`,
//!   `own_process_groups`, `release_process_groups`, `spawn_owned`, and
//!   `_stop_systemd_unit` are host queries/calls on [`OwnershipHost`].
//! - `_terminate_host_pid` is the host's identity-checked signal path; there
//!   is deliberately no raw `killpg` here (a recycled pgid must not be
//!   tree-killed).
//! - Python's `_owned_pgid_lock` is replaced by exclusive `&mut JobOwnership`
//!   access; a shared registry wraps that state in its own mutex.
//! - Python's `with suppress(Exception)` around teardown/terminate/wait
//!   becomes ignored `io::Result`s; a failed scope teardown still skips
//!   termination, as upstream does.

use std::io;
use std::time::Duration;

/// Upstream `proc.wait(timeout=5)` in `_reap_untracked`.
pub const REAP_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

/// The session fields this mixin mutates: `session._owned_pgid` and
/// `session.systemd_unit`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct JobOwnership {
    /// `session._owned_pgid`: the one group covered by the supervisor.
    pub owned_pgid: Option<u32>,
    /// `session.systemd_unit`: the scope that must travel with a handoff.
    pub systemd_unit: String,
}

/// A spawned job, as the mixin sees a `Popen` / PTY process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnedProcess {
    /// `proc.pid`, also the process-group leader for an owned spawn.
    pub pid: u32,
    /// `proc._hermes_scope_unit`: the transient scope created at spawn.
    pub scope_unit: String,
    /// `proc._hermes_owned_pgid`: a group a foreground owner still holds.
    pub owned_pgid: Option<u32>,
}

/// Host operations the Python module imports. The registry implementing this
/// trait owns the real supervisor, process spawns, and systemd scopes.
pub trait OwnershipHost {
    /// `terminal_backends.process_registry._IS_WINDOWS` (layer 3 owns Windows).
    fn is_windows(&self) -> bool;
    /// `agent.runtime_session_store.is_worker_process()`.
    fn is_worker_process(&self) -> bool;
    /// `gateway.systemd_scope._is_supervised_gateway_process()`.
    fn is_supervised_gateway_process(&self) -> bool;
    /// `hermes_cli.process_identity.spawn_owned` with purpose
    /// `"terminal-background"`.
    fn spawn_owned(&self, argv: &[String]) -> io::Result<SpawnedProcess>;
    /// `subprocess.Popen(argv, start_new_session=True, **popen_kwargs)`.
    fn spawn_detached(&self, argv: &[String]) -> io::Result<SpawnedProcess>;
    /// `hermes_cli.process_identity.own_process_groups(pgids)`.
    fn own_process_groups(&self, pgids: &[u32]);
    /// `hermes_cli.process_identity.release_process_groups(pgids)`.
    fn release_process_groups(&self, pgids: &[u32]);
    /// `gateway.systemd_scope._stop_systemd_unit(unit)`.
    fn stop_systemd_unit(&self, unit: &str) -> io::Result<()>;
    /// Subclass `_terminate_host_pid(pid, host_start_time)`: revalidates the
    /// kernel start time captured at spawn before signalling.
    fn terminate_host_pid(&self, pid: u32, host_start_time: u64) -> io::Result<()>;
    /// `proc.wait(timeout=5)`.
    fn wait_process(&self, pid: u32, timeout: Duration) -> io::Result<()>;
}

/// Upstream `_owns_job(persist_on_release)`. Jobs that must outlive the agent
/// are not owned: explicitly persisted jobs (#41225), every job of a
/// checkpoint-recovering host, a managed worker (the next turn re-adopts its
/// jobs), a supervised gateway, and Windows (layer-3 job object covers it).
/// Foreground commands are owned everywhere else.
pub fn owns_job(
    host: &dyn OwnershipHost,
    persist_on_release: bool,
    jobs_outlive_host: bool,
) -> bool {
    !host.is_windows()
        && !persist_on_release
        && !jobs_outlive_host
        && !host.is_worker_process()
        && !host.is_supervised_gateway_process()
}

/// Upstream `_spawn_job`: a pipe job starts in its own session and, when
/// owned, goes straight to the owner-death supervisor. A detached spawn keeps
/// no `_owned_pgid` on the session.
pub fn spawn_job(
    host: &dyn OwnershipHost,
    session: &mut JobOwnership,
    argv: &[String],
    persist_on_release: bool,
    jobs_outlive_host: bool,
) -> io::Result<SpawnedProcess> {
    if owns_job(host, persist_on_release, jobs_outlive_host) {
        let proc = host.spawn_owned(argv)?;
        session.owned_pgid = Some(proc.pid);
        Ok(proc)
    } else {
        host.spawn_detached(argv)
    }
}

/// Upstream `_own_pty_job`: the PTY child leads its own session and group
/// (`pty.fork`), so a hangup alone would miss `nohup`/trap-HUP servers.
pub fn own_pty_job(
    host: &dyn OwnershipHost,
    session: &mut JobOwnership,
    pid: u32,
    persist_on_release: bool,
    jobs_outlive_host: bool,
) {
    if owns_job(host, persist_on_release, jobs_outlive_host) {
        host.own_process_groups(&[pid]);
        session.owned_pgid = Some(pid);
    }
}

/// Upstream `_take_handoff_group`: a foreground command yielding to
/// background hands its supervised group to the job. The scope unit always
/// travels with it; an unowned job releases the group instead.
pub fn take_handoff_group(
    host: &dyn OwnershipHost,
    session: &mut JobOwnership,
    proc: &mut SpawnedProcess,
    jobs_outlive_host: bool,
) {
    session.systemd_unit = proc.scope_unit.clone();
    if let Some(pgid) = proc.owned_pgid.take() {
        if owns_job(host, false, jobs_outlive_host) {
            session.owned_pgid = Some(pgid);
        } else {
            host.release_process_groups(&[pgid]);
        }
    }
}

/// Upstream `_return_handoff_group`: the handoff failed, so the foreground
/// wait resumes and must own the group again until its own completion
/// releases it.
pub fn return_handoff_group(
    host: &dyn OwnershipHost,
    session: &mut JobOwnership,
    proc: &mut SpawnedProcess,
    owned_pgid: Option<u32>,
) {
    session.owned_pgid = None;
    if let Some(pgid) = owned_pgid {
        host.own_process_groups(&[pgid]);
        proc.owned_pgid = Some(pgid);
    }
}

/// Upstream `_release_job_group`: the job's own process ended; stop covering
/// its group. Anything it left behind on purpose (`server &`) is no longer
/// this job's. Idempotent when no group is held.
pub fn release_job_group(host: &dyn OwnershipHost, session: &mut JobOwnership) {
    if let Some(pgid) = session.owned_pgid.take() {
        host.release_process_groups(&[pgid]);
    }
}

/// Upstream `_reap_untracked`: post-spawn setup failed, so kill the orphaned
/// subprocess before it leaks untracked. Scope teardown is authoritative for
/// the worker cgroup; identity-checked termination is the fallback. Errors in
/// teardown, termination, and wait are suppressed; the group is released
/// regardless.
pub fn reap_untracked(
    host: &dyn OwnershipHost,
    session: &mut JobOwnership,
    proc: &SpawnedProcess,
    host_start_time: u64,
) {
    let teardown = if session.systemd_unit.is_empty() {
        Ok(())
    } else {
        host.stop_systemd_unit(&session.systemd_unit)
    };
    if teardown.is_ok() {
        let _ = host.terminate_host_pid(proc.pid, host_start_time);
    }
    let _ = host.wait_process(proc.pid, REAP_WAIT_TIMEOUT);
    release_job_group(host, session);
}
