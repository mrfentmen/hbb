//! Restart-safe external-worker adoption retry and the never-adopted handoff
//! failure (`cron/scheduler_adoption.py` @ a6d60ed). Upstream behavior tests:
//! `tests/cron/test_worker_adoption_contention.py`.
//!
//! The fenced `claimed` -> `running` CAS stays the only ownership authority.
//! Only SQLITE_BUSY / SQLITE_LOCKED are retried; a CAS refusal (`None`, the row
//! another process recovered) is final, so a retry can never double-adopt.
//! The budget starts at this worker's first attempt, not the gateway's ack
//! window: adoption may finish late and still run the occurrence.
//!
//! Divergence (RULES §2): this crate does not own the executions ledger, so
//! the CAS is injected as a closure and the row is a JSON value until that
//! package lands. The retry policy and failure contract are the upstream ones.

use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use thiserror::Error;

/// `cron/executions.py:34` — the ledger's busy timeout and one adoption grace.
pub const HANDOFF_ADOPTION_GRACE_SECONDS: f64 = 30.0;
/// `_MAX_BACKOFF_SECONDS` — cap on a single pause between attempts.
pub const MAX_BACKOFF_SECONDS: f64 = 2.0;
/// Primary SQLite result codes (`sqlite3.SQLITE_BUSY` / `SQLITE_LOCKED`).
pub const SQLITE_BUSY: i32 = 5;
pub const SQLITE_LOCKED: i32 = 6;

/// The `sqlite3.OperationalError` shape: message plus `sqlite_errorcode`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct SqliteOperationalError {
    pub code: i32,
    pub message: String,
}

impl SqliteOperationalError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn is_contention(&self) -> bool {
        is_contention(self.code)
    }
}

/// `_is_contention` — SQLite extended codes carry the primary code in the low
/// byte, so `SQLITE_LOCKED | (1 << 8)` is still contention.
pub fn is_contention(sqlite_errorcode: i32) -> bool {
    matches!(sqlite_errorcode & 0xFF, SQLITE_BUSY | SQLITE_LOCKED)
}

/// One equal-jitter pause: `min(0.25 * 2^attempt, 2s)` scaled into
/// `[step / 2, step)`. `jitter` is a fraction in [0, 1).
pub fn retry_pause(attempt: u32, jitter: f64) -> f64 {
    let step = (0.25 * 2_f64.powi(attempt.min(20) as i32)).min(MAX_BACKOFF_SECONDS);
    step * (0.5 + 0.5 * jitter.clamp(0.0, 1.0))
}

/// Monotonic time, sleep and jitter seams. Tests supply a fake clock so the
/// budget boundary is checked without sleeping.
pub trait AdoptionClock {
    fn monotonic(&self) -> f64;
    fn sleep(&self, seconds: f64);
    /// A fraction in [0, 1), used as `random.uniform` is upstream.
    fn jitter(&self) -> f64;
}

/// Production clock. Jitter is a random-seeded hash, not cryptographic; it
/// only keeps workers spawned on one tick from retrying in lockstep.
pub struct SystemAdoptionClock;

static ORIGIN: OnceLock<Instant> = OnceLock::new();

impl AdoptionClock for SystemAdoptionClock {
    fn monotonic(&self) -> f64 {
        ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64()
    }

    fn sleep(&self, seconds: f64) {
        std::thread::sleep(Duration::from_secs_f64(seconds.max(0.0)));
    }

    fn jitter(&self) -> f64 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        let mut state = nanos ^ (std::process::id() as u64).rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let value = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (value >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// `adopt_with_retry` with an injected clock and grace, for behavior tests
/// and a worker whose retry budget differs from the ledger's default.
pub fn adopt_with_retry_with<T>(
    execution_id: &str,
    grace_seconds: f64,
    clock: &impl AdoptionClock,
    mut adopt: impl FnMut() -> Result<T, SqliteOperationalError>,
) -> Result<T, SqliteOperationalError> {
    let budget_ends = clock.monotonic() + grace_seconds;
    let mut attempt = 0_u32;
    loop {
        match adopt() {
            Ok(record) => return Ok(record),
            Err(error) if !error.is_contention() => return Err(error),
            Err(error) => {
                let pause = retry_pause(attempt, clock.jitter());
                if clock.monotonic() + pause >= budget_ends {
                    return Err(error);
                }
                if attempt == 0 {
                    log::warn!(
                        target: "cron.scheduler",
                        "Cron external worker: adopting execution {execution_id} hit SQLite contention ({error}); retrying for up to {grace_seconds:.0}s"
                    );
                }
                attempt += 1;
                clock.sleep(pause);
            }
        }
    }
}

/// `adopt_with_retry`: retry the adoption CAS through transient SQLite writer
/// contention for one handoff grace. Any other error surfaces at once; the
/// last contention error is returned unchanged when the budget runs out.
pub fn adopt_with_retry<T>(
    execution_id: &str,
    adopt: impl FnMut() -> Result<T, SqliteOperationalError>,
) -> Result<T, SqliteOperationalError> {
    adopt_with_retry_with(
        execution_id,
        HANDOFF_ADOPTION_GRACE_SECONDS,
        &SystemAdoptionClock,
        adopt,
    )
}

/// `WorkerNeverAdoptedError` — the row still held the gateway's pending
/// handoff when the worker exited, so no attempt ever started.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct WorkerNeverAdoptedError(pub String);

/// `raise_if_never_adopted`: hand a dead worker's failure back to the
/// dispatcher when it never won the adoption CAS. Elapsed time cannot tell
/// "never started" from "died mid-run"; the ledger row can.
pub fn raise_if_never_adopted(
    record: Option<&Value>,
    returncode: i32,
    stderr_tail: &str,
) -> Result<(), WorkerNeverAdoptedError> {
    let claimed = record
        .and_then(|record| record.get("status"))
        .and_then(Value::as_str)
        == Some("claimed");
    let pending = match record.and_then(|record| record.get("handoff_pending")) {
        Some(Value::Bool(value)) => *value,
        // SQLite stores the flag as an integer; Python treats 1 as truthy.
        Some(Value::Number(value)) => value.as_i64().unwrap_or(0) != 0,
        _ => false,
    };
    if claimed && pending {
        return Err(WorkerNeverAdoptedError(format!(
            "cron external worker exited before ownership acknowledgement (exit {returncode}){stderr_tail}"
        )));
    }
    Ok(())
}
