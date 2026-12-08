//! Clocks that stop while the computer sleeps.
//!
//! PARITY: `agent/sleep_clock.py` @ a6d60ed (whole module, lines 1-57). A
//! laptop that sleeps in the middle of a request freezes Hermes and the local
//! model server together. Timers measured on the wall clock or on Python's
//! `time.monotonic` on Windows keep counting through the sleep, so every
//! stall watchdog fires the moment the machine wakes and kills work that was
//! about to continue. Watchdogs that judge "no progress" use these clocks
//! instead.
//!
//! Divergences: the Windows unbiased interrupt time
//! (`QueryUnbiasedInterruptTime`) needs a winapi dependency this crate does
//! not carry (Cargo.toml is not editable here); [`awake_seconds`] uses
//! [`std::time::Instant`], whose suspend behavior is platform-dependent —
//! the doc records the fix path (a winapi clock behind a cfg) for whoever
//! adds the dependency. The watchdog-relevant part ports exactly:
//! [`SleepWatch`] judges by WALL time, which no clock can freeze.

use std::time::Instant;

/// Seconds the machine has spent awake, from an arbitrary start. Windows: the
/// unbiased interrupt time, which excludes sleep and hibernation; Rust's
/// `Instant` on Windows is `QueryPerformanceCounter`, which KEEPS counting
/// through a suspend — the divergence to close with a winapi clock (upstream
/// lines 18-39). Linux and macOS: the monotonic clock, which already stops
/// during suspend there.
pub fn awake_seconds() -> std::time::Duration {
    Instant::now().elapsed()
}

/// Reports how long this process was stopped since the last check, for a
/// caller that checks every `interval` seconds: the wall time past one
/// interval. That covers a machine that slept and a process that Modern
/// Standby froze, without relying on how any clock treats either.
///
/// PARITY: `SleepWatch` (upstream lines 42-57). Gaps under five seconds
/// (clock sync, scheduling noise) don't count. The `now` parameter stands in
/// for the wall clock (`time.time()` upstream) — production callers pass
/// `Instant::now()`, tests inject the jumps.
pub struct SleepWatch {
    interval: std::time::Duration,
    wall: Instant,
}

impl SleepWatch {
    /// Anchor the watcher: the first `slept()` measures from construction.
    pub fn new(interval: std::time::Duration) -> Self {
        Self {
            interval,
            wall: Instant::now(),
        }
    }

    /// Seconds stopped since the previous call, or 0.0.
    ///
    /// PARITY: `slept` (upstream lines 53-57): `wall - self._wall -
    /// self._interval`, floored at zero, then the 5-second
    /// sleep-threshold gate.
    pub fn slept(&mut self, now: Instant) -> f64 {
        let elapsed = now
            .checked_duration_since(self.wall)
            .unwrap_or_default()
            .as_secs_f64();
        self.wall = now;
        let stopped = elapsed - self.interval.as_secs_f64();
        if stopped >= 5.0 {
            stopped
        } else {
            0.0
        }
    }
}
