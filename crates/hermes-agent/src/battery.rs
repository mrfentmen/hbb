//! System-battery read-out for the CLI/TUI status bar.
//!
//! PARITY: `agent/battery.py` @ a6d60ed (whole module, lines 1-102).
//!
//! Everything degrades to unavailable (no battery / read failure) so callers
//! render unconditionally. [`read_battery`] memoises for a few seconds; the
//! status bar repaints on every keystroke.
//!
//! TRANSLATION NOTES:
//! - Upstream reads via `psutil.sensors_battery()` (any OS, aggregated
//!   percent). Rust has no psutil dependency (no new dependencies per scope),
//!   so Linux reads `/sys/class/power_supply`: first readable `BAT*`
//!   `capacity` for percent, `AC*`/`ADP*` `online` (else `BAT*` `status`) for
//!   plugged. Non-Linux returns [`UNAVAILABLE`].
//! - DIVERGENCE: multiple batteries report the first readable capacity;
//!   psutil aggregates. Non-Linux hosts always report unavailable; upstream
//!   reports a reading there when psutil can.
//! - `time.monotonic()` becomes `std::time::Instant`; the module-global
//!   `_cache` becomes a `Mutex`-guarded static (`threading` has no direct
//!   equivalent; poison is recovered, never panics).

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// One reading: `percent` clamped 0-100; `plugged` is `None` when the
/// platform cannot tell.
///
/// PARITY: `BatteryStatus` (upstream lines 16-25). `charging` is a method
/// here (Rust has no properties).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryStatus {
    /// PARITY: `available` (upstream line 19).
    pub available: bool,
    /// PARITY: `percent` (upstream line 20), clamped 0-100.
    pub percent: Option<i32>,
    /// PARITY: `plugged` (upstream line 21), `None` when unknown.
    pub plugged: Option<bool>,
}

impl BatteryStatus {
    /// PARITY: `charging` (upstream lines 24-25) — `bool(self.plugged)`.
    pub fn charging(&self) -> bool {
        self.plugged.unwrap_or(false)
    }
}

/// PARITY: `UNAVAILABLE` (upstream line 28).
pub const UNAVAILABLE: BatteryStatus = BatteryStatus {
    available: false,
    percent: None,
    plugged: None,
};

/// PARITY: `CATEGORY_GOOD` (upstream line 31).
pub const CATEGORY_GOOD: &str = "good";
/// PARITY: `CATEGORY_WARN` (upstream line 32).
pub const CATEGORY_WARN: &str = "warn";
/// PARITY: `CATEGORY_BAD` (upstream line 33).
pub const CATEGORY_BAD: &str = "bad";
/// PARITY: `CATEGORY_CRITICAL` (upstream line 34).
pub const CATEGORY_CRITICAL: &str = "critical";
/// PARITY: `CATEGORY_DIM` (upstream line 35).
pub const CATEGORY_DIM: &str = "dim";
/// PARITY: bolt while charging (upstream line 95, `\u26a1`).
pub const GLYPH_CHARGING: &str = "\u{26a1}";
/// PARITY: battery otherwise (upstream line 95, `\U0001f50b`).
pub const GLYPH_BATTERY: &str = "\u{1f50b}";

/// PARITY: `_CACHE_TTL_SECONDS = 8.0` (upstream line 40).
const CACHE_TTL: Duration = Duration::from_secs(8);

/// PARITY: `_cache` (upstream line 41).
static CACHE: LazyLock<Mutex<Option<(Instant, BatteryStatus)>>> =
    LazyLock::new(|| Mutex::new(None));

/// Clamp a raw percent reading to 0-100 (`round` then bound).
///
/// PARITY: the `max(0, min(100, round(float(raw_percent))))` arm (upstream
/// lines 57-60); unparseable input maps to `None` at the parse site,
/// non-finite floats map to `None` here (psutil never yields them).
pub fn normalize_percent(raw: f64) -> Option<i32> {
    if !raw.is_finite() {
        return None;
    }
    Some(raw.round().clamp(0.0, 100.0) as i32)
}

#[cfg(target_os = "linux")]
fn read_host_battery() -> Option<BatteryStatus> {
    use std::fs;

    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    let mut has_battery = false;
    let mut percent: Option<i32> = None;
    let mut ac_online: Option<bool> = None;
    let mut status_plugged: Option<bool> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("BAT") {
            has_battery = true;
            if percent.is_none() {
                if let Ok(text) = fs::read_to_string(entry.path().join("capacity")) {
                    if let Ok(raw) = text.trim().parse::<f64>() {
                        percent = normalize_percent(raw);
                    }
                }
            }
            if status_plugged.is_none() {
                if let Ok(text) = fs::read_to_string(entry.path().join("status")) {
                    match text.trim() {
                        "Charging" | "Full" => status_plugged = Some(true),
                        "Discharging" => status_plugged = Some(false),
                        _ => {}
                    }
                }
            }
        } else if ac_online != Some(true) {
            if let Ok(text) = fs::read_to_string(entry.path().join("online")) {
                match text.trim() {
                    "1" => ac_online = Some(true),
                    "0" => {
                        if ac_online.is_none() {
                            ac_online = Some(false);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if !has_battery {
        return None;
    }
    Some(BatteryStatus {
        available: true,
        percent,
        plugged: ac_online.or(status_plugged),
    })
}

#[cfg(not(target_os = "linux"))]
fn read_host_battery() -> Option<BatteryStatus> {
    None
}

/// PARITY: `_read_battery_uncached` (upstream lines 44-62) — any failure or
/// missing battery degrades to [`UNAVAILABLE`].
fn read_battery_uncached() -> BatteryStatus {
    read_host_battery().unwrap_or(UNAVAILABLE)
}

/// Return the current battery status (cached for a few seconds).
///
/// PARITY: `read_battery` (upstream lines 65-72). A bypassed read still
/// refreshes the cache.
pub fn read_battery(use_cache: bool) -> BatteryStatus {
    if use_cache {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((stamped, status)) = *guard {
            if stamped.elapsed() < CACHE_TTL {
                return status;
            }
        }
    }
    let status = read_battery_uncached();
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((Instant::now(), status));
    status
}

/// Drop the memoised reading (used by tests).
///
/// PARITY: `clear_cache` (upstream lines 75-78).
pub fn clear_cache() {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Bucket a reading into a colour category: good/warn/bad/critical/dim.
///
/// PARITY: `battery_category` (upstream lines 81-90). Bounds are inclusive,
/// first match wins: ≤10 critical, ≤20 bad, ≤50 warn, else good. Charging
/// (on AC) is never low.
pub fn battery_category(status: &BatteryStatus) -> &'static str {
    if !status.available || status.percent.is_none() {
        return CATEGORY_DIM;
    }
    if status.charging() {
        return CATEGORY_GOOD;
    }
    let percent = status.percent.unwrap_or(0);
    if percent <= 10 {
        CATEGORY_CRITICAL
    } else if percent <= 20 {
        CATEGORY_BAD
    } else if percent <= 50 {
        CATEGORY_WARN
    } else {
        CATEGORY_GOOD
    }
}

/// Leading glyph: a bolt while charging, else a battery.
///
/// PARITY: `battery_glyph` (upstream lines 93-95).
pub fn battery_glyph(status: &BatteryStatus) -> &'static str {
    if status.charging() {
        GLYPH_CHARGING
    } else {
        GLYPH_BATTERY
    }
}

/// Compact label like `🔋 82%` / `⚡ 82%` (empty if N/A).
///
/// PARITY: `format_battery` (upstream lines 98-102).
pub fn format_battery(status: &BatteryStatus) -> String {
    match status.percent {
        Some(percent) if status.available => {
            format!("{} {percent}%", battery_glyph(status))
        }
        _ => String::new(),
    }
}
