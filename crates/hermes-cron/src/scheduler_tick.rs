//! In-process tick admission and dispatch, ported from
//! `cron/scheduler_tick.py` @ a6d60ed (contract §63,
//! `verification/cron-contract.md:163-172`). Job execution itself stays in
//! the runtime supplied by the caller, as it does upstream in `scheduler.py`.
//!
//! Upstream behavior tests read for this port:
//! `tests/cron/test_cron_tick_stale_yield.py` (yield before lock),
//! `tests/cron/test_idle_tick_config_skip.py` (idle sweep),
//! `tests/cron/test_due_scan_save_failure.py` (unwritable store),
//! `tests/cron/test_estop.py`, `tests/cron/test_parallel_pool.py`,
//! `tests/cron/test_retirement_dispatch.py`, `tests/cron/test_tick_without_gateway.py`.
//!
//! Divergences (RULES §2): upstream reaches process-global scheduler modules
//! for the lock fd, store, health state, estop, gateway probes and thread
//! pool. Those surfaces are not ported yet, so this module takes one
//! `TickRuntime` supplied by the caller: every decision, ordering, early
//! return and error classification stays here; only the real I/O lives in
//! the caller. No default runtime exists — a fake in production would be
//! mock code. `can_dispatch` is a runtime method; an absent gate returns
//! `true`. Python `OSError.errno` arrives as `std::io::Error` and is
//! classified by `is_unwritable_errno` using POSIX errno values.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// `_YIELD_LOG_INTERVAL_SECONDS` (`cron/scheduler_tick.py:14`): log the
/// stale-code yield at most once per episode (per skew reason).
pub const YIELD_LOG_INTERVAL_SECONDS: f64 = 3600.0;

/// Exact text of the error-level log from `_log_tick_yield_once`
/// (`cron/scheduler_tick.py:25-29`); `%s` is replaced by the skew reason.
pub const YIELD_LOG_MESSAGE: &str = "Cron tick yielded: this process is running stale code (%s) and a fresher gateway owns the runtime lock — jobs will fire from that process. Restart this one to reclaim its ticks.";

/// `_should_yield_tick_to_fresh_gateway`'s `(boot, disk)` result
/// (`cron/scheduler.py:222-257`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSkew {
    pub boot_rev: String,
    pub disk_rev: String,
}

impl CodeSkew {
    /// The `f"boot={_skew[0]} disk={_skew[1]}"` reason from `:115`.
    pub fn reason(&self) -> String {
        format!("boot={} disk={}", self.boot_rev, self.disk_rev)
    }
}

/// The `_last_yield_log` dict (`cron/scheduler_tick.py:15`): one log per
/// skew episode, reset when the reason changes or an hour elapses.
#[derive(Debug, Default)]
pub struct YieldLogState {
    last_reason: Option<String>,
    last_at: Option<f64>,
}

impl YieldLogState {
    /// `_log_tick_yield_once`'s condition (`:24`). The first call always
    /// logs: upstream's missing reason (`None`) never equals a real reason.
    pub fn should_log(&self, reason: &str, now: f64) -> bool {
        match (&self.last_reason, self.last_at) {
            (Some(last), Some(at)) => last != reason || now - at >= YIELD_LOG_INTERVAL_SECONDS,
            _ => true,
        }
    }

    /// The unconditional `_last_yield_log = {...}` write at `:30`.
    pub fn record(&mut self, reason: String, now: f64) {
        self.last_reason = Some(reason);
        self.last_at = Some(now);
    }
}

/// Logger levels used by the tick paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Error => "ERROR",
        };
        f.write_str(name)
    }
}

/// Write sites that degrade the store instead of failing the tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreSite {
    Lock,
    Advance,
}

/// `store_health.UNWRITABLE_ERRNOS` (`cron/store_health.py:29`): EROFS,
/// EACCES, EPERM, ENOSPC, EDQUOT. Other errnos (EMFILE/ENFILE) stay errors
/// (`cron/scheduler_tick.py:64`).
pub fn is_unwritable_errno(errno: i32) -> bool {
    #[cfg(target_os = "macos")]
    const EDQUOT_ERRNO: i32 = 69;
    #[cfg(not(target_os = "macos"))]
    const EDQUOT_ERRNO: i32 = 122;

    matches!(errno, 30 | 13 | 1 | 28 | EDQUOT_ERRNO)
}

/// Why a tick ended without dispatching jobs. `Yielded` must be recorded as
/// a failed tick by the caller (`tests/cron/test_cron_tick_stale_yield.py`).
#[derive(Debug, Error)]
pub enum TickFailure {
    #[error(
        "Cron tick yielded to a fresh gateway process (stale code: booted on {boot_rev}, disk is at {disk_rev})"
    )]
    Yielded { boot_rev: String, disk_rev: String },
    #[error("cron tick I/O failure at {site}: {error}")]
    Io {
        site: &'static str,
        #[source]
        error: io::Error,
    },
}

/// Result of one submitted job future (`future.result()` at `:200-205`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobResult {
    Ok,
    Failed(String),
}

/// `tick(verbose, adapters, loop, sync, *, can_dispatch, headless)` options
/// (`:33-34`). Adapters and loop belong to the runtime: jobs are executed
/// there, not by this orchestration layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickOptions {
    pub verbose: bool,
    pub headless: bool,
    pub sync: bool,
}

impl Default for TickOptions {
    fn default() -> Self {
        Self {
            verbose: true,
            headless: false,
            sync: true,
        }
    }
}

/// Everything the tick touches outside its own decision tree. The caller
/// binds the profile scope (home, secrets, terminal) before calling `tick`;
/// this trait never guesses a process-global value.
pub trait TickRuntime {
    /// Real job row passed through to dispatch and the headless gate.
    type Job;
    /// Opaque tick-lock handle, released on every exit path.
    type Lock;
    /// Opaque submitted future.
    type JobHandle;

    /// `run_elsewhere_for_home(get_hermes_home())` (`:42`): a plugin owns
    /// this profile's backend and ticks this store itself.
    fn runs_elsewhere(&self) -> bool;

    /// `retirement.work()` admission (`:47-51`). `end` must follow even
    /// when admission is denied, as the Python context manager does.
    fn admission_begin(&mut self) -> bool;
    fn admission_end(&mut self);

    /// `_should_yield_tick_to_fresh_gateway()` (`:113`), fail-open `None`.
    fn code_skew(&self) -> Option<CodeSkew>;
    /// `time.monotonic()` used by the yield-log throttle.
    fn monotonic_now(&self) -> f64;
    /// The caller owns the module-global `_last_yield_log`.
    fn yield_log_state(&mut self) -> &mut YieldLogState;
    fn log(&mut self, level: LogLevel, message: String);
    /// `strftime('%H:%M:%S')` of `_hermes_now()` for the two INFO lines.
    fn now_hms(&self) -> String;

    /// `lock_dir, lock_file = _sched._get_lock_paths()` (`:58`).
    fn tick_lock_paths(&self) -> (PathBuf, PathBuf);
    /// `_sched._ensure_cron_dir(lock_dir)` (`:59`): failure is a failed
    /// tick, not a degraded store.
    fn ensure_cron_dir(&mut self, dir: &Path) -> Result<(), io::Error>;
    fn acquire_tick_lock(&mut self, file: &Path) -> Result<Self::Lock, io::Error>;
    fn release_tick_lock(&mut self, lock: Self::Lock);

    /// `store_health.note_unwritable(...)` (`:65`, `:79`).
    fn note_unwritable(
        &mut self,
        error: &io::Error,
        consequence: String,
        site: StoreSite,
        skipped: &[&Self::Job],
    );
    fn sweep_mcp_orphans(&mut self);

    fn is_paused(&mut self) -> bool;
    fn can_dispatch(&self) -> bool;
    fn reconcile_pending(&mut self, allow_connect: bool);
    fn drain_legacy_pending(&mut self) -> Result<(), String>;
    fn reap_dead_owners(&mut self);
    fn worktree_maintenance(&mut self) -> Result<(), String>;

    fn get_due_jobs(&mut self) -> Vec<Self::Job>;
    fn sweep_stale_inflight(&mut self, due_jobs: &[Self::Job]);
    fn refuse_agent_jobs_without_gateway(&mut self, due_jobs: Vec<Self::Job>) -> Vec<Self::Job>;
    fn recheck_idle(&mut self);
    fn dispatch_blocked(&self, due_jobs: &[Self::Job]) -> bool;

    fn job_id(&self, job: &Self::Job) -> String;
    fn is_recurring(&self, job: &Self::Job) -> bool;
    fn advance_next_runs(&mut self, ids: &[String]) -> Result<(), io::Error>;

    fn max_parallel_workers(&self) -> Option<usize>;
    /// `_submit_with_guard`: `None` means the job was already running.
    fn submit_job(&mut self, job: Self::Job, max_workers: Option<usize>)
        -> Option<Self::JobHandle>;
    /// Futures in completion order, as `as_completed` yields them.
    fn join_jobs(&mut self, handles: Vec<Self::JobHandle>) -> Vec<JobResult>;
    fn sweep_orphans_when_all_done(&mut self, handles: Vec<Self::JobHandle>);
}

/// `tick()` (`:33-52`): the admission guard spans scan, advance and submit.
pub fn tick<R: TickRuntime>(rt: &mut R, options: TickOptions) -> Result<u64, TickFailure> {
    if rt.runs_elsewhere() {
        return Ok(0);
    }
    if !rt.admission_begin() {
        rt.admission_end();
        return Ok(0);
    }
    let result = tick_admitted(rt, options);
    rt.admission_end();
    result
}

/// `_tick_admitted` (`:100-121`): the stale-code gate runs BEFORE the lock
/// race, and the lock is released on every path below.
fn tick_admitted<R: TickRuntime>(rt: &mut R, options: TickOptions) -> Result<u64, TickFailure> {
    if let Some(skew) = rt.code_skew() {
        let reason = skew.reason();
        let now = rt.monotonic_now();
        let (log, boot_rev, disk_rev) = {
            let gate = rt.yield_log_state();
            let log = gate.should_log(&reason, now);
            gate.record(reason.clone(), now);
            (log, skew.boot_rev, skew.disk_rev)
        };
        if log {
            rt.log(LogLevel::Error, YIELD_LOG_MESSAGE.replace("%s", &reason));
        }
        return Err(TickFailure::Yielded { boot_rev, disk_rev });
    }

    let (lock_dir, lock_file) = rt.tick_lock_paths();
    rt.ensure_cron_dir(&lock_dir)
        .map_err(|error| TickFailure::Io {
            site: "tick lock dir",
            error,
        })?;

    let lock = match rt.acquire_tick_lock(&lock_file) {
        Ok(lock) => lock,
        Err(error) if is_unwritable_errno(error.raw_os_error().unwrap_or(0)) => {
            rt.note_unwritable(
                &error,
                "tick lock unavailable".to_owned(),
                StoreSite::Lock,
                &[],
            );
            rt.sweep_mcp_orphans();
            return Ok(0);
        }
        Err(error) => {
            return Err(TickFailure::Io {
                site: "tick lock",
                error,
            })
        }
    };

    let result = tick_under_lock(rt, options);
    rt.release_tick_lock(lock);
    result
}

/// The body of `_tick_admitted` from `:123` to `:210`.
fn tick_under_lock<R: TickRuntime>(rt: &mut R, options: TickOptions) -> Result<u64, TickFailure> {
    if rt.is_paused() {
        return Ok(0);
    }
    if !rt.can_dispatch() {
        rt.log(
            LogLevel::Debug,
            "Cron dispatch paused while gateway drains existing work".to_owned(),
        );
        return Ok(0);
    }

    rt.reconcile_pending(!options.headless);
    if let Err(message) = rt.drain_legacy_pending() {
        rt.log(
            LogLevel::Warning,
            format!("Legacy Bot Chat pending drain failed: {message}"),
        );
    }
    rt.reap_dead_owners();
    if let Err(message) = rt.worktree_maintenance() {
        rt.log(
            LogLevel::Debug,
            format!("Worktree maintenance dispatch failed: {message}"),
        );
    }

    let mut due_jobs = rt.get_due_jobs();
    rt.sweep_stale_inflight(&due_jobs);
    if options.headless {
        due_jobs = rt.refuse_agent_jobs_without_gateway(due_jobs);
    }

    if due_jobs.is_empty() {
        if options.verbose {
            let hms = rt.now_hms();
            rt.log(LogLevel::Info, format!("{hms} - No jobs due"));
        }
        rt.recheck_idle();
        rt.sweep_mcp_orphans();
        return Ok(0);
    }

    if rt.dispatch_blocked(&due_jobs) {
        rt.sweep_mcp_orphans();
        return Ok(0);
    }

    if options.verbose {
        let hms = rt.now_hms();
        rt.log(
            LogLevel::Info,
            format!("{hms} - {} job(s) due", due_jobs.len()),
        );
    }

    // Advance before any run: a crash mid-dispatch must not re-fire the slot.
    let ids: Vec<String> = due_jobs.iter().map(|job| rt.job_id(job)).collect();
    if let Err(error) = rt.advance_next_runs(&ids) {
        let mut skipped = Vec::new();
        for job in &due_jobs {
            if rt.is_recurring(job) {
                skipped.push(job);
            }
        }
        rt.note_unwritable(
            &error,
            format!("skipped {} recurring job(s)", skipped.len()),
            StoreSite::Advance,
            &skipped,
        );
        due_jobs.retain(|job| !rt.is_recurring(job));
    }
    if due_jobs.is_empty() {
        rt.sweep_mcp_orphans();
        return Ok(0);
    }

    let max_workers = rt.max_parallel_workers();
    if options.verbose {
        let workers = max_workers.map_or_else(|| "unbounded".to_owned(), |n| n.to_string());
        rt.log(
            LogLevel::Info,
            format!(
                "Running {} job(s) in parallel (max_workers={workers})",
                due_jobs.len()
            ),
        );
    }

    let mut handles = Vec::with_capacity(due_jobs.len());
    for job in due_jobs {
        if let Some(handle) = rt.submit_job(job, max_workers) {
            handles.push(handle);
        }
    }

    if options.sync {
        let mut executed = 0u64;
        for result in rt.join_jobs(handles) {
            match result {
                JobResult::Ok => executed += 1,
                JobResult::Failed(message) => {
                    rt.log(
                        LogLevel::Error,
                        format!("Cron job future failed: {message}"),
                    );
                }
            }
        }
        rt.sweep_mcp_orphans();
        Ok(executed)
    } else {
        let executed = handles.len() as u64;
        rt.sweep_orphans_when_all_done(handles);
        Ok(executed)
    }
}
