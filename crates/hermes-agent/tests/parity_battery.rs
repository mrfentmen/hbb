//! Rust parity test for `agent/battery.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream `tests/agent/test_battery.py` covers cache
//! behaviour (via a fake `psutil` module swap) and the category thresholds.
//! The fake-module swap has no Rust equivalent, so caching is verified
//! through the real clock: a bypassed read refreshes the cache and an
//! immediate cached read returns it. Glyph, label, unavailable-shape, and
//! percent-clamp cases derive from the module source (no dedicated upstream
//! file covers them).

use hermes_agent::battery::{
    BatteryStatus, UNAVAILABLE, battery_category, battery_glyph, clear_cache, format_battery,
    normalize_percent, read_battery,
};

fn live(percent: i32, plugged: bool) -> BatteryStatus {
    BatteryStatus {
        available: true,
        percent: Some(percent),
        plugged: Some(plugged),
    }
}

// TIER: unit — 1:1 port of upstream test_battery_category_thresholds,
// including the AC-power override (5% plugged still reads good).
// PARITY: agent/battery.py lines 81-90.
#[test]
fn category_thresholds_match_upstream_buckets() {
    let cases: [(i32, bool, &str); 10] = [
        (100, false, "good"),
        (51, false, "good"),
        (50, false, "warn"),
        (21, false, "warn"),
        (20, false, "bad"),
        (11, false, "bad"),
        (10, false, "critical"),
        (1, false, "critical"),
        (5, true, "good"),
        (0, true, "good"),
    ];
    for (percent, plugged, expected) in cases {
        assert_eq!(
            battery_category(&live(percent, plugged)),
            expected,
            "percent={percent} plugged={plugged}"
        );
    }
}

// TIER: unit — unavailable or percent-less readings carry the dim category.
// PARITY: agent/battery.py lines 83-84.
#[test]
fn missing_reading_is_dim() {
    assert_eq!(battery_category(&UNAVAILABLE), "dim");
    assert_eq!(
        battery_category(&BatteryStatus {
            available: true,
            percent: None,
            plugged: Some(false),
        }),
        "dim"
    );
    assert_eq!(
        battery_category(&BatteryStatus {
            available: false,
            percent: Some(80),
            plugged: Some(false),
        }),
        "dim"
    );
}

// TIER: unit — charging flag mirrors bool(plugged): None and false are off.
// PARITY: agent/battery.py lines 24-25.
#[test]
fn charging_is_true_only_when_plugged() {
    assert!(!UNAVAILABLE.charging());
    assert!(
        !BatteryStatus {
            available: true,
            percent: Some(80),
            plugged: None,
        }
        .charging()
    );
    assert!(!live(80, false).charging());
    assert!(live(5, true).charging());
}

// TIER: unit — bolt while charging, battery otherwise (exact codepoints).
// PARITY: agent/battery.py lines 93-95.
#[test]
fn glyph_is_bolt_only_while_charging() {
    assert_eq!(battery_glyph(&live(82, true)), "\u{26a1}");
    assert_eq!(battery_glyph(&live(82, false)), "\u{1f50b}");
    assert_eq!(battery_glyph(&UNAVAILABLE), "\u{1f50b}");
}

// TIER: unit — compact label, empty when N/A.
// PARITY: agent/battery.py lines 98-102.
#[test]
fn label_is_empty_when_unavailable() {
    assert_eq!(format_battery(&UNAVAILABLE), "");
    assert_eq!(
        format_battery(&BatteryStatus {
            available: true,
            percent: None,
            plugged: Some(false),
        }),
        ""
    );
    assert_eq!(format_battery(&live(82, false)), "\u{1f50b} 82%");
    assert_eq!(format_battery(&live(82, true)), "\u{26a1} 82%");
}

// TIER: unit — UNAVAILABLE carries the full unavailable shape.
// PARITY: agent/battery.py line 28.
#[test]
fn unavailable_constant_shape() {
    assert!(!UNAVAILABLE.available);
    assert_eq!(UNAVAILABLE.percent, None);
    assert_eq!(UNAVAILABLE.plugged, None);
    assert!(!UNAVAILABLE.charging());
    assert_eq!(battery_category(&UNAVAILABLE), "dim");
    assert_eq!(format_battery(&UNAVAILABLE), "");
}

// TIER: unit — raw percent rounds then clamps to 0-100; non-finite is None.
// PARITY: agent/battery.py lines 57-60.
#[test]
fn percent_rounds_then_clamps() {
    assert_eq!(normalize_percent(82.4), Some(82));
    assert_eq!(normalize_percent(82.6), Some(83));
    assert_eq!(normalize_percent(150.0), Some(100));
    assert_eq!(normalize_percent(-3.2), Some(0));
    assert_eq!(normalize_percent(0.0), Some(0));
    assert_eq!(normalize_percent(100.0), Some(100));
    assert_eq!(normalize_percent(f64::NAN), None);
    assert_eq!(normalize_percent(f64::INFINITY), None);
}

// TIER: integration — cached read hits, bypassed read refreshes the cache.
// Upstream swaps a fake psutil; Rust has no module swap, so this verifies
// the same contract through the real clock: two immediate cached reads
// agree, and a bypassed read is what the next cached read returns.
// PARITY: agent/battery.py lines 65-72.
#[test]
fn cache_hit_returns_the_memoised_reading() {
    clear_cache();
    let first = read_battery(true);
    let second = read_battery(true);
    assert_eq!(first, second, "immediate cached read must repeat");
    let fresh = read_battery(false);
    assert_eq!(
        read_battery(true),
        fresh,
        "bypassed read refreshes the cache"
    );
    clear_cache();
}

// TIER: integration — a fresh read always holds the module shape: either
// unavailable, or available with an in-range (or unknown) percent.
// PARITY: agent/battery.py lines 44-62 (degrade-to-unavailable contract).
#[test]
fn fresh_read_always_holds_the_module_shape() {
    clear_cache();
    let status = read_battery(false);
    if !status.available {
        assert_eq!(status, UNAVAILABLE);
    } else if let Some(percent) = status.percent {
        assert!((0..=100).contains(&percent), "percent={percent}");
    }
    clear_cache();
}
