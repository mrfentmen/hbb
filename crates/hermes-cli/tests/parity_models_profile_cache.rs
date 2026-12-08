//! Rust parity tests for `hermes_cli.models_profile_cache` @ a6d60ed.
//!
//! No dedicated upstream test file at the pin; these cases pin launch-slot
//! reads, routed cold defaults, per-home isolation, and attribute isolation.

use hermes_cli::models_profile_cache::ProfileSlots;
use serde_json::json;

#[test]
fn launch_slot_reads_and_writes_without_override() {
    let mut slots = ProfileSlots::default();
    assert_eq!(slots.get("curated", json!([]), None, "ignored"), None);
    slots.set("curated", json!([1, 2]), None, "ignored");
    assert_eq!(
        slots.get("curated", json!([]), None, "ignored"),
        Some(json!([1, 2]))
    );
}

#[test]
fn routed_profile_starts_cold_at_the_default() {
    let slots = ProfileSlots::default();
    assert_eq!(
        slots.get("catalog", json!("cold"), Some("/home"), "home"),
        Some(json!("cold"))
    );
}

#[test]
fn routed_writes_do_not_leak_between_homes_or_to_launch() {
    let mut slots = ProfileSlots::default();
    slots.set("catalog", json!("launch"), None, "ignored");
    slots.set("catalog", json!("h1"), Some("/h1"), "h1");

    assert_eq!(
        slots.get("catalog", json!("cold"), None, "ignored"),
        Some(json!("launch"))
    );
    assert_eq!(
        slots.get("catalog", json!("cold"), Some("/h1"), "h1"),
        Some(json!("h1"))
    );
    assert_eq!(
        slots.get("catalog", json!("cold"), Some("/h2"), "h2"),
        Some(json!("cold"))
    );
}

#[test]
fn attributes_are_isolated_within_one_home() {
    let mut slots = ProfileSlots::default();
    slots.set("models", json!(["m1"]), Some("/h1"), "h1");
    assert_eq!(
        slots.get("reasoning", json!("cold"), Some("/h1"), "h1"),
        Some(json!("cold"))
    );
    assert_eq!(
        slots.get("models", json!("cold"), Some("/h1"), "h1"),
        Some(json!(["m1"]))
    );
}
