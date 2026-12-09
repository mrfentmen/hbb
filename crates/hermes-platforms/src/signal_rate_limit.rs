//! Signal attachment rate-limit scheduler (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/signal/signal_rate_limit.py`. One process-wide token bucket models
//! the per-account attachment limit signal-cli/Signal-Server enforce. `acquire(n)` waits until `n`
//! tokens are available, `report_rpc_duration` deducts tokens for the completed send (no refill is
//! credited for the upload window), and `feedback` empties the bucket and calibrates the refill
//! rate from the server's per-token Retry-After after a 429.
//!
//! Divergence: upstream is `async`/`asyncio.Lock`; this crate is blocking and uses a FIFO ticket
//! lock with the lock released across the wait, so sessions sharing one scheduler still get FIFO
//! fairness. Upstream's injected `time.monotonic`/`asyncio.sleep` become `clock`/`sleep` closures
//! (system implementations by default) for deterministic tests. There is no logger here, so
//! callers own pacing notices; wait labels use upstream's English catalog (`"{count}s"`,
//! `"{count} min"`) and Retry-After HTTP-date strings are not parsed (signal-cli sends numbers).

use std::fmt;
use std::sync::{Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use thiserror::Error;

/// Upstream `SIGNAL_MAX_ATTACHMENTS_PER_MSG`.
pub const SIGNAL_MAX_ATTACHMENTS_PER_MSG: usize = 32;
/// Upstream `SIGNAL_RATE_LIMIT_BUCKET_CAPACITY`.
pub const SIGNAL_RATE_LIMIT_BUCKET_CAPACITY: f64 = 50.0;
/// Upstream `SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER` (seconds per token pre-0.14.3).
pub const SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER: f64 = 4.0;
/// Upstream `SIGNAL_RATE_LIMIT_MAX_ATTEMPTS`: initial try plus one retry.
pub const SIGNAL_RATE_LIMIT_MAX_ATTEMPTS: usize = 2;
/// Upstream `SIGNAL_BATCH_PACING_NOTICE_THRESHOLD` (seconds).
pub const SIGNAL_BATCH_PACING_NOTICE_THRESHOLD: f64 = 10.0;
/// Upstream `SIGNAL_RPC_ERROR_RATELIMIT`: signal-cli JSON-RPC `RateLimitException` code.
pub const SIGNAL_RPC_ERROR_RATELIMIT: i64 = -5;

/// signal-cli rate-limit response; `retry_after` is the per-token Retry-After when the server gave one.
#[derive(Debug, Clone, PartialEq, Error)]
#[error("{message}")]
pub struct SignalRateLimitError {
    pub message: String,
    pub retry_after: Option<f64>,
}

impl SignalRateLimitError {
    pub fn new(message: impl Into<String>, retry_after: Option<f64>) -> Self {
        Self {
            message: message.into(),
            retry_after,
        }
    }
}

/// A request that cannot be served by this bucket (more tokens than its capacity).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SignalSchedulerError(String);

/// `error.data.response.results[*].retryAfterSeconds` (max), else "Retry after N seconds"
/// from the message (libsignal-net's RetryLaterException leaking through an attachment error).
pub fn extract_retry_after_seconds(err: &Value) -> Option<f64> {
    let candidates: Vec<f64> = err
        .pointer("/data/response/results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|result| {
            let value = result.get("retryAfterSeconds")?;
            if truthy(value) {
                parse_retry_after_seconds(value)
            } else {
                None
            }
        })
        .collect();
    if !candidates.is_empty() {
        return Some(candidates.into_iter().fold(f64::NEG_INFINITY, f64::max));
    }
    retry_after_from_message(&error_message(err))
}

/// True for signal-cli's typed rate-limit code, legacy `[429]`/`RateLimitException` text, or
/// libsignal-net's "Retry after N seconds" / `RetryLaterException` in an attachment error.
pub fn is_signal_rate_limit_error(err: &Value) -> bool {
    if err.get("code").and_then(Value::as_i64) == Some(SIGNAL_RPC_ERROR_RATELIMIT) {
        return true;
    }
    let message = error_message(err);
    let lower = message.to_ascii_lowercase();
    message.contains("[429]")
        || ["ratelimit", "retrylaterexception", "retry after"]
            .iter()
            .any(|needle| lower.contains(needle))
}

/// Upstream `t("platform.signal.wait_seconds"/"wait_minutes")` with the English catalog.
pub fn format_wait(seconds: f64) -> String {
    let seconds = seconds.max(0.0);
    if seconds < 90.0 {
        format!("{}s", py_round_int(seconds))
    } else {
        format!("{} min", py_round_int(seconds / 60.0).max(1))
    }
}

/// HTTP timeout for a Signal `send`: attachments upload serially, so 5s each with a 60s floor.
pub fn signal_send_timeout(num_attachments: i64) -> f64 {
    if num_attachments <= 0 {
        30.0
    } else {
        60.0_f64.max(5.0 * num_attachments as f64)
    }
}

/// Mutable half of the bucket; guarded by [`FairLock`] so acquire/deduct/feedback serialize.
#[derive(Clone, Copy)]
struct BucketState {
    tokens: f64,
    refill_rate: f64,
    last_refill: f64,
}

/// FIFO ticket lock. The lock is held only for bucket math, never across `sleep`, matching
/// `asyncio.Lock` fairness across sessions sharing one process-wide scheduler.
struct FairLock<T> {
    inner: Mutex<FairValue<T>>,
    ready: Condvar,
}

struct FairValue<T> {
    value: T,
    next: u64,
    serving: u64,
}

impl<T> FairLock<T> {
    fn new(value: T) -> Self {
        Self {
            inner: Mutex::new(FairValue {
                value,
                next: 0,
                serving: 0,
            }),
            ready: Condvar::new(),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut guard = self.inner.lock().unwrap();
        let ticket = guard.next;
        guard.next += 1;
        while guard.serving != ticket {
            guard = self.ready.wait(guard).unwrap();
        }
        let result = f(&mut guard.value);
        guard.serving += 1;
        self.ready.notify_all();
        result
    }

    /// Read without joining the FIFO queue: upstream `estimate_wait`/`state` are lock-free.
    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let guard = self.inner.lock().unwrap();
        f(&guard.value)
    }
}

/// Process-wide bucket. Constructor seams take monotonic seconds and a blocking wait so tests can
/// advance a fake clock without real sleeps.
pub struct SignalAttachmentScheduler {
    capacity: f64,
    bucket: FairLock<BucketState>,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    sleep: Box<dyn Fn(f64) + Send + Sync>,
}

impl fmt::Debug for SignalAttachmentScheduler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalAttachmentScheduler")
            .field("capacity", &self.capacity)
            .field("refill_rate", &self.refill_rate())
            .field("tokens", &self.available_tokens())
            .finish()
    }
}

impl Default for SignalAttachmentScheduler {
    fn default() -> Self {
        Self::new(
            SIGNAL_RATE_LIMIT_BUCKET_CAPACITY,
            SIGNAL_RATE_LIMIT_DEFAULT_RETRY_AFTER,
        )
    }
}

impl SignalAttachmentScheduler {
    pub fn new(capacity: f64, default_retry_after: f64) -> Self {
        Self::with_clock(capacity, default_retry_after, system_monotonic, |seconds| {
            if seconds > 0.0 {
                thread::sleep(Duration::from_secs_f64(seconds));
            }
        })
    }

    pub fn with_clock<F, S>(capacity: f64, default_retry_after: f64, clock: F, sleep: S) -> Self
    where
        F: Fn() -> f64 + Send + Sync + 'static,
        S: Fn(f64) + Send + Sync + 'static,
    {
        Self {
            capacity,
            bucket: FairLock::new(BucketState {
                tokens: capacity,
                refill_rate: 1.0 / default_retry_after,
                last_refill: clock(),
            }),
            clock: Box::new(clock),
            sleep: Box::new(sleep),
        }
    }

    fn projected(&self, state: &BucketState, now: f64) -> f64 {
        let elapsed = now - state.last_refill;
        if elapsed > 0.0 && state.tokens < self.capacity {
            self.capacity
                .min(state.tokens + elapsed * state.refill_rate)
        } else {
            state.tokens
        }
    }

    fn refill(&self, state: &mut BucketState) {
        let now = (self.clock)();
        state.tokens = self.projected(state, now);
        state.last_refill = now;
    }

    /// Tokens the bucket would hold now, without advancing `last_refill`.
    pub fn available_tokens(&self) -> f64 {
        self.bucket
            .read(|state| self.projected(state, (self.clock)()))
    }

    /// Current refill rate in tokens/second.
    pub fn refill_rate(&self) -> f64 {
        self.bucket.read(|state| state.refill_rate)
    }

    /// Seconds until `n` tokens would be available (informational, race-tolerant).
    pub fn estimate_wait(&self, n: usize) -> f64 {
        self.bucket.read(|state| {
            let deficit = n as f64 - self.projected(state, (self.clock)());
            if deficit <= 0.0 {
                0.0
            } else {
                deficit / state.refill_rate
            }
        })
    }

    /// Wait until `n` tokens are available and return seconds slept. Does **not** deduct tokens.
    pub fn acquire(&self, n: usize) -> Result<f64, SignalSchedulerError> {
        if n == 0 {
            return Ok(0.0);
        }
        if n as f64 > self.capacity {
            return Err(SignalSchedulerError(format!(
                "Signal scheduler was called requesting {n} tokens (max is {:?})",
                self.capacity
            )));
        }
        let mut total_slept = 0.0;
        loop {
            let wait = self.bucket.with(|state| {
                self.refill(state);
                if state.tokens >= n as f64 {
                    return Ok(None);
                }
                Ok::<_, SignalSchedulerError>(Some((n as f64 - state.tokens) / state.refill_rate))
            })?;
            let Some(wait) = wait else {
                return Ok(total_slept);
            };
            (self.sleep)(wait);
            total_slept += wait;
        }
    }

    /// Deduct tokens for a completed send RPC. No refill is credited for the upload window.
    pub fn report_rpc_duration(&self, _rpc_duration: f64, n_attachments: usize) {
        if n_attachments == 0 {
            return;
        }
        self.bucket.with(|state| {
            state.tokens = (state.tokens - n_attachments as f64).max(0.0);
            state.last_refill = (self.clock)();
        });
    }

    /// Apply a 429: empty the bucket and, when the server gave a per-token Retry-After, calibrate
    /// the refill rate from it. `n_attempted` is kept for upstream call-site parity.
    pub fn feedback(&self, retry_after: Option<f64>, _n_attempted: usize) {
        self.bucket.with(|state| {
            if let Some(retry_after) = retry_after.filter(|seconds| *seconds > 0.0) {
                let new_rate = 1.0 / retry_after;
                if new_rate != state.refill_rate {
                    state.refill_rate = new_rate;
                }
            }
            state.tokens = 0.0;
            state.last_refill = (self.clock)();
        });
    }

    /// Read-only diagnostics, rounded as upstream rounds them.
    pub fn state(&self) -> SchedulerState {
        self.bucket.read(|bucket| {
            let refill_seconds = if bucket.refill_rate > 0.0 {
                1.0 / bucket.refill_rate
            } else {
                f64::INFINITY
            };
            SchedulerState {
                tokens: round_to(self.projected(bucket, (self.clock)()), 1),
                capacity: self.capacity as usize,
                refill_rate: round_to(bucket.refill_rate, 4),
                refill_seconds_per_token: round_to(refill_seconds, 1),
            }
        })
    }
}

/// Upstream `state()` dict, as a struct with the same field names and rounding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchedulerState {
    pub tokens: f64,
    pub capacity: usize,
    pub refill_rate: f64,
    pub refill_seconds_per_token: f64,
}

static SCHEDULER: OnceLock<Mutex<Option<std::sync::Arc<SignalAttachmentScheduler>>>> =
    OnceLock::new();

fn slot() -> &'static Mutex<Option<std::sync::Arc<SignalAttachmentScheduler>>> {
    SCHEDULER.get_or_init(|| Mutex::new(None))
}

/// The lazy process-wide scheduler upstream `get_scheduler()` returns.
pub fn get_scheduler() -> std::sync::Arc<SignalAttachmentScheduler> {
    let mut guard = slot().lock().unwrap();
    if guard.is_none() {
        *guard = Some(std::sync::Arc::new(SignalAttachmentScheduler::default()));
    }
    std::sync::Arc::clone(guard.as_ref().unwrap())
}

/// Drop the cached scheduler so the next `get_scheduler()` builds a fresh one (upstream test seam).
pub fn reset_scheduler() {
    *slot().lock().unwrap() = None;
}

fn system_monotonic() -> f64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn parse_retry_after_seconds(value: &Value) -> Option<f64> {
    match value {
        Value::Null | Value::Bool(_) | Value::Array(_) => None,
        Value::Number(number) => number.as_f64().map(|seconds| seconds.max(0.0)),
        Value::String(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .map(|seconds| seconds.max(0.0)),
        Value::Object(map) => map
            .get("Retry-After")
            .or_else(|| map.get("retry-after"))
            .and_then(parse_retry_after_seconds),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map(|n| n != 0.0).unwrap_or(true),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn error_message(err: &Value) -> String {
    match err.get("message") {
        Some(message) => python_str(message),
        None if err.is_object() => String::new(),
        None => python_str(err),
    }
}

fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn retry_after_from_message(message: &str) -> Option<f64> {
    let lower = message.to_ascii_lowercase();
    let needle = "retry after ";
    let mut offset = 0;
    while let Some(found) = lower[offset..].find(needle) {
        let start = offset + found + needle.len();
        let rest = &message[start..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            let mut end = digits;
            if rest.as_bytes().get(end) == Some(&b'.') {
                let fraction = rest[end + 1..]
                    .bytes()
                    .take_while(u8::is_ascii_digit)
                    .count();
                if fraction > 0 {
                    end += 1 + fraction;
                }
            }
            if rest[end..]
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("second")
            {
                return rest[..end]
                    .parse::<f64>()
                    .ok()
                    .map(|seconds| seconds.max(0.0));
            }
        }
        offset = start;
    }
    None
}

fn py_round_int(value: f64) -> i64 {
    value.round_ties_even() as i64
}

fn round_to(value: f64, places: i32) -> f64 {
    let factor = 10.0_f64.powi(places);
    (value * factor).round_ties_even() / factor
}
