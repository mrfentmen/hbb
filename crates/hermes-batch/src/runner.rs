//! Batch runner (vibe.md V1, tasks 11–20): sequential and bounded-parallel
//! execution over a [`Batch`] with an injected [`ItemExecutor`].
//!
//! Contract:
//! - Results come back in input order, one [`ItemResult`] per item.
//! - `parallelism = 1` runs strictly one item at a time.
//! - [`CancelToken`] is cooperative: executors poll it; the runner stops
//!   scheduling on cancel and marks in-flight items `Cancelled`.
//! - A [`RunnerError::Fatal`] stops scheduling; unstarted items stay
//!   `Queued`; in-flight items finish and are recorded.
//! - Per-item timeout marks the item `Failed` with a timeout reason; the
//!   late result of an abandoned item is discarded.
//! - The total budget stops scheduling and marks in-flight items
//!   `Cancelled` once it expires; the cancel token is set so cooperative
//!   executors stop too.
//! - `resume_completed` ids are marked `Done` without executing (their real
//!   results live in the earlier run).

use crate::{Batch, BatchItem, ItemResult, JobId, JobState, Usage};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Poll interval that keeps cancel/budget checks responsive when no
/// deadline is armed.
const POLL: Duration = Duration::from_millis(100);

/// Cooperative cancellation shared between the caller, the runner, and
/// executors (vibe.md V1 task 14).
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    /// Request cancellation of the run.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

/// Errors surfaced while running one item.
#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    #[error("item {id} failed: {message}")]
    Failed { id: String, message: String },
    /// Stops the run: no further items are scheduled (task 15).
    #[error("fatal: {0}")]
    Fatal(String),
}

/// Executes one batch item. Production impls call the real agent; test
/// impls live under `#[cfg(test)]` only.
pub trait ItemExecutor: Send + Sync {
    /// Run one item to completion. Poll `cancel` between steps; a cancelled
    /// or budget-exhausted run discards late results.
    fn execute(&self, item: &BatchItem, cancel: &CancelToken)
        -> Result<Option<Usage>, RunnerError>;
}

/// Runner configuration (vibe.md V1 tasks 11, 12, 17, 18).
#[derive(Debug, Clone)]
pub struct RunConfig {
    /// Concurrent items; `1` = sequential. Values below 1 are clamped to 1.
    pub parallelism: usize,
    /// Per-item wall-clock limit.
    pub item_timeout: Option<Duration>,
    /// Total wall-clock budget for the whole run.
    pub budget: Option<Duration>,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            parallelism: 1,
            item_timeout: None,
            budget: None,
        }
    }
}

/// Outcome of one [`run_batch`] call.
#[derive(Debug, Clone)]
pub struct RunReport {
    /// One result per item, in input order.
    pub results: Vec<ItemResult>,
    /// True when the caller requested cancellation.
    pub cancelled: bool,
    /// True when the budget expired before all items ran.
    pub budget_exhausted: bool,
    /// Fatal error message when the run stopped early (task 15).
    pub fatal: Option<String>,
}

/// Counting semaphore for bounded parallelism (std-only).
struct Semaphore {
    count: Mutex<usize>,
    cv: Condvar,
}

impl Semaphore {
    fn new(permits: usize) -> Self {
        Self {
            count: Mutex::new(permits),
            cv: Condvar::new(),
        }
    }

    /// Acquire a permit, polling `stop` between waits. Returns false when
    /// `stop` turns true first.
    fn acquire(&self, stop: &dyn Fn() -> bool) -> bool {
        loop {
            if stop() {
                return false;
            }
            let mut count = self.count.lock().unwrap();
            if *count > 0 {
                *count -= 1;
                return true;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(count, Duration::from_millis(25))
                .unwrap();
            drop(guard);
        }
    }

    fn release(&self) {
        *self.count.lock().unwrap() += 1;
        self.cv.notify_one();
    }
}

/// Run every item in `batch` through `executor`.
///
/// `cancel` stops scheduling and marks in-flight items `Cancelled` (task 14).
/// `resume_completed` ids are marked [`JobState::Done`] without executing
/// (task 20). `on_progress` is called with `(resolved, total)` after each
/// item resolves (task 16).
pub fn run_batch(
    batch: &Batch,
    executor: &dyn ItemExecutor,
    config: &RunConfig,
    cancel: &CancelToken,
    resume_completed: &[JobId],
    on_progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> RunReport {
    let start = Instant::now();
    let budget_deadline = config.budget.map(|d| start + d);
    let parallelism = config.parallelism.max(1);
    let total = batch.len();

    let resumed: std::collections::HashSet<String> = resume_completed
        .iter()
        .map(|id| id.as_str().to_string())
        .collect();
    let mut results: Vec<ItemResult> = batch
        .items()
        .iter()
        .map(|item| ItemResult {
            id: item.id.clone(),
            state: if resumed.contains(item.id.as_str()) {
                JobState::Done
            } else {
                JobState::Queued
            },
            error: None,
            usage: None,
        })
        .collect();

    let semaphore = Arc::new(Semaphore::new(parallelism));
    let (tx, rx) = mpsc::channel::<(usize, Result<Option<Usage>, RunnerError>)>();
    // Indices whose result must be discarded (timed out, cancelled, or
    // abandoned on budget expiry).
    let abandoned: Arc<Mutex<std::collections::HashSet<usize>>> =
        Arc::new(Mutex::new(std::collections::HashSet::new()));
    // Per-item deadlines, only tracked when item_timeout is set.
    let deadlines: Arc<Mutex<HashMap<usize, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    // Items dispatched but not yet resolved or abandoned.
    let in_flight: Arc<Mutex<std::collections::HashSet<usize>>> =
        Arc::new(Mutex::new(std::collections::HashSet::new()));
    let fatal: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stop_scheduling = Arc::new(AtomicBool::new(false));
    // Set when the coordinator stops accepting results; the dispatcher
    // stops spawning after this.
    let coordinator_done = Arc::new(AtomicBool::new(false));
    // Set by the dispatcher when its walk over items is done.
    let dispatch_done = Arc::new(AtomicBool::new(false));
    let resolved = Arc::new(AtomicUsize::new(0));

    let items: Vec<BatchItem> = batch.items().to_vec();
    let mut cancelled = false;
    let mut budget_exhausted = false;

    std::thread::scope(|scope| {
        // Dispatcher: walk items in order, spawn one worker per item behind
        // the semaphore. Runs on its own thread so the coordinator on the
        // calling thread can make progress and flip `cancel` while the
        // dispatcher waits on the semaphore.
        {
            let items = items.clone();
            let resumed = resumed.clone();
            let resolved = resolved.clone();
            let stop_scheduling = stop_scheduling.clone();
            let coordinator_done = coordinator_done.clone();
            let cancel = cancel.clone();
            let deadlines = deadlines.clone();
            let in_flight = in_flight.clone();
            let semaphore = semaphore.clone();
            let dispatch_done = dispatch_done.clone();
            scope.spawn(move || {
                'dispatch: {
                    for (idx, item) in items.iter().enumerate() {
                        if resumed.contains(item.id.as_str()) {
                            let n = resolved.fetch_add(1, Ordering::SeqCst) + 1;
                            if let Some(cb) = on_progress {
                                cb(n, total);
                            }
                            continue;
                        }
                        let budget_hit = || {
                            budget_deadline
                                .map(|d| Instant::now() >= d)
                                .unwrap_or(false)
                        };
                        let stop = || {
                            coordinator_done.load(Ordering::SeqCst)
                                || cancel.is_cancelled()
                                || stop_scheduling.load(Ordering::SeqCst)
                                || budget_hit()
                        };
                        if !semaphore.acquire(&stop) {
                            break 'dispatch;
                        }
                        if stop() {
                            semaphore.release();
                            break 'dispatch;
                        }
                        in_flight.lock().unwrap().insert(idx);
                        if let Some(timeout) = config.item_timeout {
                            deadlines
                                .lock()
                                .unwrap()
                                .insert(idx, Instant::now() + timeout);
                        }
                        let item = item.clone();
                        let tx = tx.clone();
                        let semaphore = semaphore.clone();
                        let cancel = cancel.clone();
                        scope.spawn(move || {
                            let result = executor.execute(&item, &cancel);
                            semaphore.release();
                            let _ = tx.send((idx, result));
                        });
                    }
                }
                dispatch_done.store(true, Ordering::SeqCst);
            });
        }

        // Coordinator: collect results until every dispatched item resolves
        // or is abandoned. Runs on the calling thread.
        loop {
            let budget_hit = budget_deadline
                .map(|d| Instant::now() >= d)
                .unwrap_or(false);
            if cancel.is_cancelled() || budget_hit {
                // Mark everything still in flight cancelled; late results
                // are discarded. The budget path also flips the token so
                // cooperative executors stop.
                if budget_hit {
                    cancel.cancel();
                    budget_exhausted = true;
                } else {
                    cancelled = true;
                }
                let pending: Vec<usize> = in_flight.lock().unwrap().iter().copied().collect();
                for idx in pending {
                    results[idx].state = JobState::Cancelled;
                    abandoned.lock().unwrap().insert(idx);
                }
                deadlines.lock().unwrap().clear();
                in_flight.lock().unwrap().clear();
                coordinator_done.store(true, Ordering::SeqCst);
                break;
            }
            if in_flight.lock().unwrap().is_empty() && dispatch_done.load(Ordering::SeqCst) {
                coordinator_done.store(true, Ordering::SeqCst);
                break;
            }
            let poll = {
                let next_deadline = deadlines.lock().unwrap().values().copied().min();
                let until_deadline =
                    next_deadline.map(|d| d.saturating_duration_since(Instant::now()));
                let until_budget =
                    budget_deadline.map(|d| d.saturating_duration_since(Instant::now()));
                let p = match (until_deadline, until_budget) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                };
                p.unwrap_or(POLL).min(POLL)
            };
            match rx.recv_timeout(poll) {
                Ok((idx, result)) => {
                    // A result queued after the budget deadline must not be applied:
                    // recv_timeout can return it instead of the expiry on a busy host, which
                    // would flip an item already due for cancellation back to Done. External
                    // cancellation is different: work that finished before the flip stays Done.
                    if budget_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        continue;
                    }
                    let expired = deadlines
                        .lock()
                        .unwrap()
                        .get(&idx)
                        .is_some_and(|deadline| *deadline <= Instant::now());
                    in_flight.lock().unwrap().remove(&idx);
                    deadlines.lock().unwrap().remove(&idx);
                    if abandoned.lock().unwrap().contains(&idx) {
                        continue;
                    }
                    // A late result must not flip a timed-out item back to Done.
                    let result = if expired {
                        Err(RunnerError::Failed {
                            id: items[idx].id.to_string(),
                            message: "timed out".to_string(),
                        })
                    } else {
                        result
                    };
                    match result {
                        Ok(usage) => {
                            results[idx].state = JobState::Done;
                            results[idx].usage = usage;
                        }
                        Err(RunnerError::Failed { message, .. }) => {
                            results[idx].state = JobState::Failed;
                            results[idx].error = Some(message);
                        }
                        Err(RunnerError::Fatal(message)) => {
                            results[idx].state = JobState::Failed;
                            results[idx].error = Some(message.clone());
                            *fatal.lock().unwrap() = Some(message);
                            stop_scheduling.store(true, Ordering::SeqCst);
                        }
                    }
                    let n = resolved.fetch_add(1, Ordering::SeqCst) + 1;
                    if let Some(cb) = on_progress {
                        cb(n, total);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Sweep items whose per-item deadline passed.
                    let now = Instant::now();
                    let expired: Vec<usize> = deadlines
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(_, deadline)| **deadline <= now)
                        .map(|(idx, _)| *idx)
                        .collect();
                    for idx in expired {
                        deadlines.lock().unwrap().remove(&idx);
                        abandoned.lock().unwrap().insert(idx);
                        in_flight.lock().unwrap().remove(&idx);
                        results[idx].state = JobState::Failed;
                        results[idx].error = Some("timed out".to_string());
                        let n = resolved.fetch_add(1, Ordering::SeqCst) + 1;
                        if let Some(cb) = on_progress {
                            cb(n, total);
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    coordinator_done.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
    });

    let report = RunReport {
        results,
        cancelled,
        budget_exhausted,
        fatal: fatal.lock().unwrap().clone(),
    };
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Executes a canned closure per item.
    struct FnExecutor<F>(F)
    where
        F: Fn(&BatchItem, &CancelToken) -> Result<Option<Usage>, RunnerError> + Send + Sync;

    impl<F> ItemExecutor for FnExecutor<F>
    where
        F: Fn(&BatchItem, &CancelToken) -> Result<Option<Usage>, RunnerError> + Send + Sync,
    {
        fn execute(
            &self,
            item: &BatchItem,
            cancel: &CancelToken,
        ) -> Result<Option<Usage>, RunnerError> {
            (self.0)(item, cancel)
        }
    }

    fn batch(n: usize) -> Batch {
        let items = (0..n)
            .map(|i| BatchItem {
                id: JobId::try_new(format!("j{i}")).unwrap(),
                prompt: format!("p{i}"),
            })
            .collect();
        Batch::from_items(items).unwrap()
    }

    #[test]
    fn sequential_runs_in_order() {
        let seen = Mutex::new(Vec::new());
        let b = batch(3);
        let report = run_batch(
            &b,
            &FnExecutor(|item, _| {
                seen.lock().unwrap().push(item.id.to_string());
                Ok(Some(Usage {
                    input_tokens: 1,
                    output_tokens: 2,
                }))
            }),
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        assert_eq!(seen.into_inner().unwrap(), vec!["j0", "j1", "j2"]);
        assert!(report.results.iter().all(|r| r.state == JobState::Done));
        assert_eq!(
            report.results[0].usage,
            Some(Usage {
                input_tokens: 1,
                output_tokens: 2
            })
        );
        assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
    }

    #[test]
    fn bounded_parallel_preserves_order_and_cap() {
        let current = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let c = current.clone();
        let m = max_seen.clone();
        let b = batch(6);
        let report = run_batch(
            &b,
            &FnExecutor(move |_item, _| {
                let now = c.fetch_add(1, Ordering::SeqCst) + 1;
                m.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(30));
                c.fetch_sub(1, Ordering::SeqCst);
                Ok(None)
            }),
            &RunConfig {
                parallelism: 2,
                ..Default::default()
            },
            &CancelToken::new(),
            &[],
            None,
        );
        assert!(max_seen.load(Ordering::SeqCst) <= 2);
        assert_eq!(report.results[0].id.as_str(), "j0");
        assert!(report.results.iter().all(|r| r.state == JobState::Done));
    }

    #[test]
    fn failure_is_recorded_others_continue() {
        let b = batch(3);
        let report = run_batch(
            &b,
            &FnExecutor(|item, _| {
                if item.id.as_str() == "j1" {
                    Err(RunnerError::Failed {
                        id: item.id.to_string(),
                        message: "boom".into(),
                    })
                } else {
                    Ok(None)
                }
            }),
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        assert_eq!(report.results[1].state, JobState::Failed);
        assert_eq!(report.results[1].error.as_deref(), Some("boom"));
        assert_eq!(report.results[0].state, JobState::Done);
        assert_eq!(report.results[2].state, JobState::Done);
    }

    #[test]
    fn cancel_stops_scheduling_and_marks_rest() {
        let b = batch(4);
        let cancel = CancelToken::new();
        let handle = cancel.clone();
        let report = run_batch(
            &b,
            &FnExecutor(|item, cancel| {
                if item.id.as_str() == "j0" {
                    std::thread::sleep(Duration::from_millis(20));
                    return Ok(None);
                }
                // Later items park until cancelled.
                let deadline = Instant::now() + Duration::from_secs(2);
                while !cancel.is_cancelled() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "saw cancel".into(),
                })
            }),
            &RunConfig::default(),
            &cancel,
            &[],
            Some(
                &(move |resolved, _total: usize| {
                    if resolved == 1 {
                        handle.cancel();
                    }
                }),
            ),
        );
        assert!(report.cancelled);
        assert_eq!(report.results[0].state, JobState::Done);
        assert!(report.results[1..]
            .iter()
            .all(|r| r.state == JobState::Queued || r.state == JobState::Cancelled));
    }

    #[test]
    fn timeout_marks_item_failed() {
        let b = batch(2);
        let report = run_batch(
            &b,
            &FnExecutor(|item, _| {
                if item.id.as_str() == "j0" {
                    std::thread::sleep(Duration::from_millis(400));
                }
                Ok(None)
            }),
            &RunConfig {
                parallelism: 2,
                item_timeout: Some(Duration::from_millis(50)),
                ..Default::default()
            },
            &CancelToken::new(),
            &[],
            None,
        );
        assert_eq!(report.results[0].state, JobState::Failed);
        assert_eq!(report.results[0].error.as_deref(), Some("timed out"));
        assert_eq!(report.results[1].state, JobState::Done);
    }

    #[test]
    fn late_result_after_deadline_is_timed_out() {
        // A descheduled coordinator can receive a late result before its
        // sweep; the deadline still decides the outcome.
        let b = batch(2);
        let report = run_batch(
            &b,
            &FnExecutor(|item, _| {
                if item.id.as_str() == "j1" {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Ok(None)
            }),
            &RunConfig {
                parallelism: 2,
                item_timeout: Some(Duration::from_millis(50)),
                ..Default::default()
            },
            &CancelToken::new(),
            &[],
            Some(&|_, _| std::thread::sleep(Duration::from_millis(500))),
        );
        assert_eq!(report.results[0].state, JobState::Done);
        assert_eq!(report.results[1].state, JobState::Failed);
        assert_eq!(report.results[1].error.as_deref(), Some("timed out"));
    }

    #[test]
    fn fatal_stops_scheduling() {
        // j2 runs long enough to hold the only permit while the fatal is
        // processed; j3 must never start after it.
        let b = batch(4);
        let report = run_batch(
            &b,
            &FnExecutor(|item, _| {
                if item.id.as_str() == "j2" {
                    std::thread::sleep(Duration::from_millis(150));
                }
                if item.id.as_str() == "j1" {
                    return Err(RunnerError::Fatal("corrupt state".into()));
                }
                Ok(None)
            }),
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        assert_eq!(report.fatal.as_deref(), Some("corrupt state"));
        assert_eq!(report.results[0].state, JobState::Done);
        assert_eq!(report.results[1].state, JobState::Failed);
        assert_eq!(report.results[3].state, JobState::Queued);
    }

    #[test]
    fn budget_stops_run() {
        let b = batch(3);
        let report = run_batch(
            &b,
            &FnExecutor(|_, _| {
                std::thread::sleep(Duration::from_millis(200));
                Ok(None)
            }),
            &RunConfig {
                budget: Some(Duration::from_millis(50)),
                ..Default::default()
            },
            &CancelToken::new(),
            &[],
            None,
        );
        assert!(report.budget_exhausted);
        assert!(report.results[1..]
            .iter()
            .all(|r| r.state == JobState::Queued || r.state == JobState::Cancelled));
    }

    #[test]
    fn progress_reports_resolved_counts() {
        let seen = Mutex::new(Vec::new());
        let b = batch(3);
        let report = run_batch(
            &b,
            &FnExecutor(|_, _| Ok(None)),
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            Some(&|resolved, total| seen.lock().unwrap().push((resolved, total))),
        );
        assert_eq!(*seen.lock().unwrap().last().unwrap(), (3, 3));
        assert!(report.results.iter().all(|r| r.state == JobState::Done));
    }

    #[test]
    fn resume_marks_completed_without_executing() {
        let executed = Mutex::new(Vec::new());
        let b = batch(3);
        let report = run_batch(
            &b,
            &FnExecutor(|item, _| {
                executed.lock().unwrap().push(item.id.to_string());
                Ok(None)
            }),
            &RunConfig::default(),
            &CancelToken::new(),
            &[JobId::try_new("j0").unwrap()],
            None,
        );
        assert_eq!(*executed.lock().unwrap(), vec!["j1", "j2"]);
        assert_eq!(report.results[0].state, JobState::Done);
        assert_eq!(report.results[0].usage, None);
        assert_eq!(report.results[1].state, JobState::Done);
    }
}
