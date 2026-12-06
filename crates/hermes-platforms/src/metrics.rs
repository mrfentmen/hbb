//! Delivery metrics for platform connectors (V8 task 93).
//!
//! Privacy rule: only counters and latencies live here — no message content
//! is ever accepted or stored, so a snapshot (or its `Debug` output) can
//! never carry payload text.
//!
//! All recorder methods take `&self` and are lock-free; share one instance
//! across threads (e.g. via `Arc`). `snapshot()` reads the counters one by
//! one, so under concurrent recording it is an approximation — fine for
//! observability, not for accounting.

use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

/// Delivery outcome counters plus send-latency totals (V8 task 93).
///
/// Counters are independent: a single delivery may bump several of them
/// (for example `record_retry` on the way to `record_sent` or
/// `record_dead_lettered`).
#[derive(Debug, Default)]
pub struct DeliveryMetrics {
    /// Delivery attempts that ended in success.
    sent: AtomicU64,
    /// Delivery attempts that failed outright.
    failed: AtomicU64,
    /// Attempts rejected by a remote rate limiter.
    rate_limited: AtomicU64,
    /// Retries performed after a failed or rate-limited attempt.
    retries: AtomicU64,
    /// Running sum of per-message send latencies, in milliseconds.
    total_latency_ms: AtomicU64,
    /// Highest single send latency observed so far, in milliseconds.
    max_latency_ms: AtomicU64,
    /// Messages given up on and moved to the dead-letter queue.
    dead_lettered: AtomicU64,
}

impl DeliveryMetrics {
    /// Record one successful send with its latency in milliseconds.
    pub fn record_sent(&self, latency_ms: u64) {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.total_latency_ms
            .fetch_add(latency_ms, Ordering::Relaxed);
        self.max_latency_ms.fetch_max(latency_ms, Ordering::Relaxed);
    }

    /// Record one failed delivery attempt (message not delivered).
    pub fn record_failed(&self) {
        self.failed.fetch_add(1, Ordering::Relaxed);
    }

    /// Record one delivery attempt rejected by a remote rate limiter.
    pub fn record_rate_limited(&self) {
        self.rate_limited.fetch_add(1, Ordering::Relaxed);
    }

    /// Record one retry of a previously failed or rate-limited delivery.
    pub fn record_retry(&self) {
        self.retries.fetch_add(1, Ordering::Relaxed);
    }

    /// Record one message moved to the dead-letter queue.
    pub fn record_dead_lettered(&self) {
        self.dead_lettered.fetch_add(1, Ordering::Relaxed);
    }

    /// Point-in-time copy of every counter, plus the derived average send
    /// latency (`total_latency_ms / sent`, 0 until the first send).
    pub fn snapshot(&self) -> MetricsSnapshot {
        let sent = self.sent.load(Ordering::Relaxed);
        let failed = self.failed.load(Ordering::Relaxed);
        let rate_limited = self.rate_limited.load(Ordering::Relaxed);
        let retries = self.retries.load(Ordering::Relaxed);
        let dead_lettered = self.dead_lettered.load(Ordering::Relaxed);
        let total_latency_ms = self.total_latency_ms.load(Ordering::Relaxed);
        let max_latency_ms = self.max_latency_ms.load(Ordering::Relaxed);
        let avg_latency_ms = if sent == 0 {
            0
        } else {
            total_latency_ms / sent
        };
        MetricsSnapshot {
            sent,
            failed,
            rate_limited,
            retries,
            dead_lettered,
            total_latency_ms,
            max_latency_ms,
            avg_latency_ms,
        }
    }
}

/// Immutable point-in-time view of [`DeliveryMetrics`].
///
/// Counts only — no message content, per the privacy rule in V8 task 93.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MetricsSnapshot {
    /// Successful deliveries.
    pub sent: u64,
    /// Delivery attempts that failed outright.
    pub failed: u64,
    /// Attempts rejected by a remote rate limiter.
    pub rate_limited: u64,
    /// Retries performed after a failed or rate-limited attempt.
    pub retries: u64,
    /// Messages given up on and moved to the dead-letter queue.
    pub dead_lettered: u64,
    /// `total_latency_ms / sent`; 0 until the first send is recorded.
    pub avg_latency_ms: u64,
    /// Running sum of per-message send latencies, in milliseconds.
    pub total_latency_ms: u64,
    /// Highest single send latency observed so far, in milliseconds.
    pub max_latency_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_sequence_counts_and_average_latency() {
        let m = DeliveryMetrics::default();
        m.record_sent(10);
        m.record_sent(30);
        m.record_failed();
        m.record_rate_limited();
        m.record_retry();
        m.record_dead_lettered();

        let s = m.snapshot();
        assert_eq!(s.sent, 2);
        assert_eq!(s.failed, 1);
        assert_eq!(s.rate_limited, 1);
        assert_eq!(s.retries, 1);
        assert_eq!(s.dead_lettered, 1);
        assert_eq!(s.total_latency_ms, 40);
        assert_eq!(s.max_latency_ms, 30);
        assert_eq!(s.avg_latency_ms, 20);
    }

    #[test]
    fn empty_metrics_are_all_zero() {
        let s = DeliveryMetrics::default().snapshot();
        assert_eq!(s.sent, 0);
        assert_eq!(s.failed, 0);
        assert_eq!(s.rate_limited, 0);
        assert_eq!(s.retries, 0);
        assert_eq!(s.dead_lettered, 0);
        assert_eq!(s.total_latency_ms, 0);
        assert_eq!(s.max_latency_ms, 0);
        assert_eq!(s.avg_latency_ms, 0);
    }

    #[test]
    fn concurrent_recording_loses_no_counts() {
        let m = std::sync::Arc::new(DeliveryMetrics::default());
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let m = std::sync::Arc::clone(&m);
                std::thread::spawn(move || {
                    for i in 0..100u64 {
                        m.record_sent(i);
                        if i % 10 == 0 {
                            m.record_rate_limited();
                        }
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("recorder thread panicked");
        }
        let s = m.snapshot();
        assert_eq!(s.sent, 800);
        assert_eq!(s.rate_limited, 80);
    }

    #[test]
    fn debug_output_never_contains_payload_text() {
        let m = DeliveryMetrics::default();
        m.record_sent(10);
        m.record_failed();
        let dump = format!("{:?}", m).to_ascii_lowercase();
        for leak in ["message", "payload", "content", "body", "secret"] {
            assert!(!dump.contains(leak), "Debug output leaked {leak:?}");
        }
    }
}
