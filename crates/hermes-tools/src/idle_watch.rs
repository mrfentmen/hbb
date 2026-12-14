//! One idle check for a Bot Desktop screen, ported from
//! `bots/desktop/idle_watch.py` @ a6d60ed (via the
//! `tools/bot_desktop/idle_watch.py` shim, which only forwards there).
//!
//! The screen outlives the gateway that started it, so `launcher.sh` runs one
//! check per loop iteration and sleeps the printed delay: no interpreter stays
//! resident between checks. This module ports the portable scheduling half:
//! [`next_check_in`] (when the launcher should run the next check) and
//! [`own_launcher`] (which screen the check may stop). The process half —
//! `main()` (calls `runtime.stop_if_idle`, prints the delay, exits) and the
//! `setsid` self-detach — stays with the launcher/runtime layer and is not
//! reimplemented here.
//!
//! DOCUMENTED DIVERGENCE: upstream `next_check_in` calls `math.ceil` on the
//! raw value, so a non-finite `limit` (`inf`, or `1e308` minutes in seconds)
//! raises `OverflowError`. Upstream never hits that because
//! `runtime.idle_stop_seconds()` normalizes such windows to `0.0` first. Here
//! a non-finite `limit` returns the off delay directly (fail-safe re-read
//! instead of a crash); every finite input matches upstream exactly.

/// Default idle window in minutes (`runtime.DEFAULT_IDLE_STOP_MINUTES`).
pub const DEFAULT_IDLE_STOP_MINUTES: u64 = 30;

/// Seconds between setting re-reads while the auto-stop is off.
pub const OFF_DELAY_S: u64 = DEFAULT_IDLE_STOP_MINUTES * 60;

/// The gateway watcher's cadence; a window shorter than that is checked at
/// its own length (`idle_watch._MIN_DELAY_S`).
pub const MIN_DELAY_S: f64 = 30.0;

/// Whole seconds until the screen could next be due: when the window runs out
/// at the current idle age, or a full window later while something (a human
/// holding it) keeps it past that. With the auto-stop off (`limit <= 0`) the
/// setting is re-read every default window.
pub fn next_check_in(limit: f64, idle: Option<f64>) -> u64 {
    if !limit.is_finite() || limit <= 0.0 {
        return OFF_DELAY_S;
    }
    let idle = idle.unwrap_or(0.0);
    let wait = if idle < limit {
        limit - idle
    } else {
        limit
    };
    wait.max(MIN_DELAY_S.min(limit)).ceil() as u64
}

/// `(pid, create_time)` of the launcher that ran this check (its pid is the
/// one argument), so the check stops only that screen and never a replacement
/// started while it waited on `start.lock`. A launcher already gone gets an
/// identity nothing matches (`-1.0`); a missing or non-numeric argument keeps
/// nothing (`None`).
///
/// `create_time` is the `runtime._create_time` seam (psutil lookup in Python):
/// the caller passes the real lookup; this function applies the
/// `None -> -1.0` rule.
pub fn own_launcher(argv: &[String], create_time: impl Fn(i64) -> Option<f64>) -> Option<(i64, f64)> {
    let pid_s = argv.first().map(String::as_str).unwrap_or("");
    if pid_s.is_empty() || !pid_s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid: i64 = pid_s.parse().ok()?;
    Some((pid, create_time(pid).unwrap_or(-1.0)))
}
