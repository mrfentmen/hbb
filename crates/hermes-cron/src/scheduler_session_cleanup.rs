//! Owner-handle cleanup for cron fires, including gates that never construct an agent.
//! Port of `cron/scheduler_session_cleanup.py` (pinned upstream `a6d60ed`,
//! 58 LOC) with the session-store, finalizer and worker-future boundaries
//! expressed as traits.
//!
//! A suppressed admission owns a pre-committed session row but never acquires
//! or closes a lent store. The row must end before cosmetic writes: a timeout
//! disables the shared bounded proxy, so a stalled title must not prevent the
//! lifecycle write. A live worker owns teardown instead of the calling thread.
//!
//! Divergences (RULES §2): upstream imports `_finalize_cron_session`,
//! `_teardown_cron_agent` and `_BoundedCronSessionDB` from the still-unported
//! `cron/scheduler.py`; this module injects those boundaries through traits
//! instead of stubbing them. `next_title_in_lineage` is part of the session
//! trait so duplicate-title recovery keeps upstream semantics.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use chrono::{DateTime, Local};
use log::debug;

/// Failure of a bounded session-repository write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionWriteError {
    /// Unique-title collision; retry through `next_title_in_lineage`.
    DuplicateTitle,
    /// Any other failure; contained by the suppressed cleanup path.
    Other(String),
}

impl std::fmt::Display for SessionWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateTitle => formatter.write_str("duplicate session title"),
            Self::Other(message) => formatter.write_str(message),
        }
    }
}

/// The session repository a cron fire writes through.
pub trait CronSessions: Send + Sync {
    fn end(&self, session_id: &str, reason: &str) -> Result<(), SessionWriteError>;
    fn set_title(&self, session_id: &str, title: &str) -> Result<(), SessionWriteError>;
    fn update_cwd(&self, session_id: &str, cwd: &str) -> Result<(), SessionWriteError>;
    fn next_title_in_lineage(&self, _base: &str) -> Option<String> {
        None
    }
}

/// A persistence handle that can lend its session repository.
pub trait CronSessionStore: Send + Sync {
    fn sessions(&self) -> &dyn CronSessions;
}

/// An ephemeral cron agent whose async resources can be released.
pub trait CronAgent: Send + Sync {
    fn close(&self);
}

/// Bound cron run scope; `exit` runs before final teardown.
pub trait RunScope: Send + Sync {
    fn exit(&self);
    fn workdir(&self) -> Option<&str> {
        None
    }
}

/// Finalize a normal or deferred cron session (`_finalize_cron_session`).
pub trait CronSessionFinalizer: Send + Sync {
    fn finalize(
        &self,
        session_db: &dyn CronSessionStore,
        job_id: &str,
        job_name: &str,
        session_id: &str,
        workdir: Option<&str>,
    );
}

/// A worker future whose completion owns deferred teardown.
pub trait WorkerFuture {
    fn is_done(&self) -> bool;
    fn add_done_callback(&mut self, callback: Box<dyn FnOnce() + Send + 'static>);
}

/// The admission's lent store; the guard never acquires or closes it.
#[derive(Clone)]
pub struct OwnerExecution {
    pub persistence: Arc<dyn CronSessionStore>,
}

/// Clock used by the cosmetic title stamp (`_hermes_now`).
pub type NowFn = fn() -> DateTime<Local>;

/// Shared trait objects captured by deferred teardown callbacks.
pub type SharedAgent = Arc<dyn CronAgent>;
pub type SharedFinalizer = Arc<dyn CronSessionFinalizer>;

/// All collaborators of one `finish_cron_run` decision.
pub struct FinishCronRun<'a> {
    pub job_id: &'a str,
    pub job_name: &'a str,
    pub session_id: &'a str,
    pub job_workdir: Option<&'a str>,
    pub owner_execution: Option<&'a OwnerExecution>,
    pub scope: Option<&'a dyn RunScope>,
    pub session_db: Option<Arc<dyn CronSessionStore>>,
    pub agent: Option<SharedAgent>,
    pub worker_future: Option<&'a mut dyn WorkerFuture>,
    pub defer_agent_teardown: Option<&'a mut Vec<SharedAgent>>,
    pub finalizer: SharedFinalizer,
    pub now: NowFn,
}

/// Default wall clock used when the caller does not inject one.
pub fn local_now() -> DateTime<Local> {
    Local::now()
}

fn session_title_base(job_name: &str, job_id: &str) -> String {
    let collapsed: String = job_name.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(60).collect();
    let title = truncated.trim();
    if title.is_empty() {
        format!("cron {job_id}")
    } else {
        title.to_owned()
    }
}

fn set_cron_session_title(
    sessions: &dyn CronSessions,
    session_id: &str,
    base_title: &str,
) -> Result<Option<String>, SessionWriteError> {
    if session_id.is_empty() {
        return Ok(None);
    }
    let title = base_title.trim();
    if title.is_empty() {
        return Ok(None);
    }
    match sessions.set_title(session_id, title) {
        Ok(()) => Ok(Some(title.to_owned())),
        Err(SessionWriteError::DuplicateTitle) => {
            let Some(next) = sessions.next_title_in_lineage(title) else {
                return Err(SessionWriteError::DuplicateTitle);
            };
            if next.is_empty() || next == title {
                return Err(SessionWriteError::DuplicateTitle);
            }
            sessions.set_title(session_id, &next)?;
            Ok(Some(next))
        }
        Err(error) => Err(error),
    }
}

fn suppressed_cleanup_result(
    persistence: &dyn CronSessionStore,
    job_id: &str,
    job_name: &str,
    session_id: &str,
    workdir: Option<&str>,
    now: NowFn,
) -> Result<(), SessionWriteError> {
    let sessions = persistence.sessions();
    sessions.end(session_id, "cron_suppressed")?;
    let title = session_title_base(job_name, job_id);
    let stamped = format!("{title} · {}", now().format("%b %d %H:%M"));
    set_cron_session_title(sessions, session_id, &stamped)?;
    let workdir = workdir.unwrap_or("").trim();
    if !workdir.is_empty() {
        sessions.update_cwd(session_id, workdir)?;
    }
    Ok(())
}

/// End a suppressed admission row without acquiring, releasing or closing its
/// lent store. The lifecycle write happens before cosmetic writes and every
/// failure is contained.
pub fn end_suppressed_cron_session(
    persistence: &dyn CronSessionStore,
    job_id: &str,
    job_name: &str,
    session_id: &str,
    workdir: Option<&str>,
    now: NowFn,
) {
    if let Err(error) =
        suppressed_cleanup_result(persistence, job_id, job_name, session_id, workdir, now)
    {
        debug!("Job '{job_id}': suppressed session cleanup failed: {error}");
    }
}

fn teardown_agent(agent: Option<SharedAgent>, defer: Option<&mut Vec<SharedAgent>>) {
    let Some(agent) = agent else {
        return;
    };
    match defer {
        None => agent.close(),
        Some(list) => list.push(agent),
    }
}

/// One cleanup decision: a live worker owns teardown, otherwise finalize this
/// fire now. `scope.exit()` always runs before the cleanup block.
pub fn finish_cron_run(params: FinishCronRun<'_>) {
    let FinishCronRun {
        job_id,
        job_name,
        session_id,
        job_workdir,
        owner_execution,
        scope,
        session_db,
        mut agent,
        worker_future,
        defer_agent_teardown,
        finalizer,
        now,
    } = params;

    let scope_workdir = scope.and_then(RunScope::workdir);
    let mut deferred = false;
    match worker_future {
        Some(future) if !future.is_done() => {
            let db = session_db.clone();
            let callback_agent = agent.take();
            let callback_finalizer = Arc::clone(&finalizer);
            let owned_job_id = job_id.to_owned();
            let owned_job_name = job_name.to_owned();
            let owned_session_id = session_id.to_owned();
            let owned_workdir = scope_workdir.map(ToOwned::to_owned);
            future.add_done_callback(Box::new(move || {
                if let Some(db) = db {
                    callback_finalizer.finalize(
                        db.as_ref(),
                        &owned_job_id,
                        &owned_job_name,
                        &owned_session_id,
                        owned_workdir.as_deref(),
                    );
                }
                if let Some(agent) = callback_agent {
                    agent.close();
                }
            }));
            deferred = true;
        }
        _ => {}
    }

    let exit_result = scope.map(|scope| panic::catch_unwind(AssertUnwindSafe(|| scope.exit())));

    if !deferred {
        if let Some(db) = session_db {
            finalizer.finalize(db.as_ref(), job_id, job_name, session_id, scope_workdir);
        } else if let Some(owner) = owner_execution {
            end_suppressed_cron_session(
                owner.persistence.as_ref(),
                job_id,
                job_name,
                session_id,
                job_workdir,
                now,
            );
        }
        teardown_agent(agent, defer_agent_teardown);
    }

    if let Some(Err(payload)) = exit_result {
        panic::resume_unwind(payload);
    }
}
