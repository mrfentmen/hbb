//! Bounded retry for transient provider failures.
//!
//! The schedule is a pure function (`RetryPolicy::delay`) so tests
//! assert exact waits without sleeping; `run_with_retry` is the
//! production driver that sleeps between attempts. Only transient
//! errors retry (see `ProviderError::is_transient`): auth, payment,
//! context, and model failures return on the first attempt. A
//! provider's `Retry-After` is a floor on the wait, and the total
//! waited time is bounded, so a rate-limit sequence can never
//! become a tight retry loop.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::contract::ProviderError;

/// Attempt bound and wait schedule for one provider call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total tries, including the first. 1 means no retries.
    pub max_attempts: u32,
    /// Wait after the first failure; doubles per failure.
    pub base_delay: Duration,
    /// Cap on the computed backoff (a provider's `Retry-After`
    /// may exceed it; the provider's instruction wins).
    pub max_delay: Duration,
    /// Cap on the sum of all waits for one call.
    pub max_total_wait: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(30),
            max_total_wait: Duration::from_secs(90),
        }
    }
}

impl RetryPolicy {
    /// The wait before the next attempt, after `failure` failures
    /// (1-based). `jitter` is a fraction in [0, 1] scaling the
    /// backoff between half and full. Returns `None` when the
    /// attempt bound is reached.
    pub fn delay(&self, failure: u32, error: &ProviderError, jitter: f64) -> Option<Duration> {
        if failure >= self.max_attempts {
            return None;
        }
        let shift = failure.saturating_sub(1).min(16);
        let backoff = self
            .base_delay
            .checked_mul(1u32 << shift)
            .map(|delay| delay.min(self.max_delay))
            .unwrap_or(self.max_delay);
        let jittered = backoff.mul_f64(0.5 + 0.5 * jitter.clamp(0.0, 1.0));
        let wait = match error {
            ProviderError::RateLimit {
                retry_after: Some(retry_after),
                ..
            } => (*retry_after).max(jittered),
            _ => jittered,
        };
        Some(wait)
    }
}

/// A jitter fraction in [0, 1) from the system clock. Not
/// cryptographic; it only spreads retries out.
fn jitter_fraction() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let mut state = nanos ^ (std::process::id() as u64).rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15;
    // xorshift64*
    state ^= state >> 12;
    state ^= state << 25;
    state ^= state >> 27;
    let value = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
    (value >> 11) as f64 / (1u64 << 53) as f64
}

/// Run `operation`, retrying transient failures on `policy`'s
/// schedule. Returns the first success, the first non-transient
/// failure, or the last failure once the attempt bound or the
/// total wait bound is reached.
pub fn run_with_retry<T>(
    policy: &RetryPolicy,
    mut operation: impl FnMut() -> Result<T, ProviderError>,
) -> Result<T, ProviderError> {
    let mut waited = Duration::ZERO;
    let mut failures = 0;
    loop {
        match operation() {
            Ok(value) => return Ok(value),
            Err(error) => {
                if !error.is_transient() {
                    return Err(error);
                }
                failures += 1;
                let Some(wait) = policy.delay(failures, &error, jitter_fraction()) else {
                    return Err(error);
                };
                if waited + wait > policy.max_total_wait {
                    return Err(error);
                }
                waited += wait;
                std::thread::sleep(wait);
            }
        }
    }
}
