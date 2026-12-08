//! Rust parity test for `agent/sleep_clock.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (the consumers are
//! the stall watchdogs), so the tests derive from the module source: the
//! wall-gap arithmetic, the interval subtraction, the 5-second noise gate,
//! and the once-per-interval cadence. The wall clock is the injected
//! `Instant` — a jump past one interval is exactly the slept case.

use hermes_agent::sleep_clock::SleepWatch;
use std::time::{Duration, Instant};

// TIER: unit — a normal check inside the interval: no sleep reported.
// PARITY: agent/sleep_clock.py lines 53-57 (the gap < threshold)
#[test]
fn regular_checks_report_no_sleep() {
    let mut watch = SleepWatch::new(Duration::from_secs(30));
    let start = Instant::now();
    assert_eq!(watch.slept(start + Duration::from_secs(25)), 0.0);
    assert_eq!(watch.slept(start + Duration::from_secs(55)), 0.0);
}

// TIER: unit — a jump far past one interval = the machine slept: the wall
// time past the interval is reported (the 30s interval + 300s jump = 270s).
// PARITY: agent/sleep_clock.py lines 53-57 (the gap >= threshold)
#[test]
fn a_wall_gap_past_the_interval_reports_the_sleep() {
    let mut watch = SleepWatch::new(Duration::from_secs(30));
    let start = Instant::now();
    assert_eq!(
        watch.slept(start + Duration::from_secs(330)),
        300.0
    );
    // The anchor moved: the next normal check reports nothing.
    assert_eq!(watch.slept(start + Duration::from_secs(355)), 0.0);
}

// TIER: unit — gaps under five seconds are scheduling noise: even past the
// interval, a sub-threshold gap stays 0.0.
// PARITY: agent/sleep_clock.py lines 46-47, 56-57 (the threshold gate)
#[test]
fn sub_threshold_gaps_do_not_count() {
    let mut watch = SleepWatch::new(Duration::from_secs(10));
    let start = Instant::now();
    // 13s elapsed - 10s interval = 3s gap: under the 5s threshold.
    assert_eq!(watch.slept(start + Duration::from_secs(13)), 0.0);
    // 20s elapsed since the last check - 10s = 10s gap: reported.
    assert_eq!(watch.slept(start + Duration::from_secs(33)), 10.0);
}

// TIER: unit — a sequence of checks: each interval's gap is measured from the
// previous check, not the anchor.
// PARITY: agent/sleep_clock.py lines 55-57 (self._wall = wall)
#[test]
fn each_check_anchors_the_next() {
    let mut watch = SleepWatch::new(Duration::from_secs(60));
    let start = Instant::now();
    assert_eq!(watch.slept(start + Duration::from_secs(600)), 540.0);
    assert_eq!(watch.slept(start + Duration::from_secs(630)), 0.0);
    assert_eq!(watch.slept(start + Duration::from_secs(1300)), 610.0);
}
