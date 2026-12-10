//! Automation Blueprint parity: catalog, slot validation, renderers and fill.
//!
//! PARITY: `cron/blueprint_catalog.py` @ a6d60ed and
//! `tests/cron/test_blueprint_catalog.py` @ a6d60ed. Tier 1 pins observable
//! behavior (schedules, errors, rendered surfaces, create_job spec). Tier 2
//! pins the docs-generator shape and the attached-skill regression.
//! Plugin-contributed entries are out of scope until `cron.blueprint_plugins`
//! is ported; no plugin lookup is stubbed here.

use chrono::{Datelike, NaiveDate};
use hermes_cron::blueprint_catalog::{
    blueprint_catalog_entry, blueprint_deeplink, blueprint_form_schema, blueprint_slash_command,
    catalog, fill_blueprint, get_blueprint, AutomationBlueprint, BlueprintSlot,
};
use hermes_cron::CronExpr;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::str::FromStr;

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn blueprint(key: &str) -> AutomationBlueprint {
    get_blueprint(key).unwrap_or_else(|| panic!("missing built-in blueprint {key}"))
}

// --- Tier 1: catalog and slot validation -----------------------------------------------------

#[test]
fn bad_slot_type_rejected() {
    let err = BlueprintSlot::new("x", "bogus", "X").unwrap_err();
    assert_eq!(err.message(), "unknown slot type 'bogus' (slot x)");
}

#[test]
fn builtins_are_lookupable_and_plugin_keys_are_not_invented() {
    assert!(get_blueprint("morning-brief").is_some());
    assert!(get_blueprint("does-not-exist").is_none());
    assert!(get_blueprint("teamtools:morning-brief").is_none());
}

// --- Tier 1: schedule resolution -------------------------------------------------------------

#[test]
fn time_to_cron() {
    let spec = fill_blueprint(&blueprint("morning-brief"), &values(&[("time", "08:30")]), None)
        .unwrap();
    assert_eq!(spec["schedule"], json!("30 8 * * *"));
    // Single-digit hours lose the leading zero, as upstream `int()` does.
    let spec = fill_blueprint(&blueprint("morning-brief"), &values(&[("time", "9:05")]), None)
        .unwrap();
    assert_eq!(spec["schedule"], json!("5 9 * * *"));
}

#[test]
fn interval_schedule() {
    let spec = fill_blueprint(
        &blueprint("important-mail"),
        &values(&[
            ("interval_min", "15"),
            ("criteria", "x"),
            ("deliver", "origin"),
        ]),
        None,
    )
    .unwrap();
    assert_eq!(spec["schedule"], json!("*/15 * * * *"));
}

#[test]
fn day_to_dow() {
    let spec = fill_blueprint(
        &blueprint("weekly-review"),
        &values(&[("time", "18:00"), ("day", "sunday"), ("deliver", "origin")]),
        None,
    )
    .unwrap();
    assert_eq!(spec["schedule"], json!("0 18 * * 0"));
}

#[test]
fn weekday_preset_to_dow() {
    let spec = fill_blueprint(
        &blueprint("custom-reminder"),
        &values(&[
            ("what", "stretch"),
            ("time", "14:00"),
            ("recurrence", "weekdays"),
            ("deliver", "origin"),
        ]),
        None,
    )
    .unwrap();
    assert_eq!(spec["schedule"], json!("0 14 * * 1-5"));
    // No recurrence/day slot in the values: the `{dow}` falls back to `*`.
    let spec = fill_blueprint(&blueprint("custom-reminder"), &BTreeMap::new(), None).unwrap();
    assert_eq!(spec["schedule"], json!("0 14 * * *"));
}

// --- Tier 1: validation ----------------------------------------------------------------------

#[test]
fn invalid_time_rejected() {
    let err = fill_blueprint(
        &blueprint("morning-brief"),
        &values(&[("time", "25:99")]),
        None,
    )
    .unwrap_err();
    assert_eq!(err.message(), "invalid time '25:99' — use HH:MM (24h)");
    let err = fill_blueprint(
        &blueprint("morning-brief"),
        &values(&[("time", "08:7")]),
        None,
    )
    .unwrap_err();
    assert_eq!(err.message(), "invalid time '08:7' — use HH:MM (24h)");
}

#[test]
fn missing_required_value_names_slot() {
    let err = fill_blueprint(&blueprint("morning-brief"), &BTreeMap::new(), None).unwrap_err();
    assert_eq!(err.message(), "missing required value: time (What time?)");
}

#[test]
fn deliver_slot_accepts_any_platform() {
    // `deliver` is a non-strict enum: its options are suggestions, the real set depends on the
    // user's configured gateways and is validated downstream by the cron scheduler.
    let spec = fill_blueprint(
        &blueprint("morning-brief"),
        &values(&[("time", "08:00"), ("deliver", "slack")]),
        None,
    )
    .unwrap();
    assert_eq!(spec["deliver"], json!("slack"));
}

#[test]
fn strict_enum_rejects_unlisted_value() {
    let err = fill_blueprint(
        &blueprint("weekly-review"),
        &values(&[("day", "someday")]),
        None,
    )
    .unwrap_err();
    assert_eq!(
        err.message(),
        "day='someday' not allowed — one of sunday, monday, friday, saturday"
    );
}

#[test]
fn unknown_slot_name_rejected() {
    // A typo'd slot must NOT silently create a job with the default value.
    let err = fill_blueprint(
        &blueprint("morning-brief"),
        &values(&[("tiem", "07:15")]),
        None,
    )
    .unwrap_err();
    assert_eq!(err.message(), "unknown slot: tiem — valid: time, deliver");
    let err = fill_blueprint(
        &blueprint("morning-brief"),
        &values(&[("tiem", "07:15"), ("timee", "07:15")]),
        None,
    )
    .unwrap_err();
    assert!(err.message().starts_with("unknown slots: timee, tiem — valid: "));
}

#[test]
fn invalid_interval_rejected() {
    let err = fill_blueprint(
        &blueprint("important-mail"),
        &values(&[("interval_min", "0"), ("criteria", "x")]),
        None,
    )
    .unwrap_err();
    assert_eq!(err.message(), "invalid interval '0' — minutes as a positive integer");
}

#[test]
fn hydration_hourly_step_actually_fires_at_chosen_cadence() {
    // Regression: a minute-field step (*/90) silently wraps to hourly. The hour-field step form
    // must produce the cadence the user picked.
    let spec = fill_blueprint(
        &blueprint("hydration-move"),
        &values(&[("interval_hours", "2")]),
        None,
    )
    .unwrap();
    assert_eq!(spec["schedule"], json!("0 9-17/2 * * 1-5"));
    let expr = CronExpr::from_str(spec["schedule"].as_str().unwrap()).unwrap();
    let mut current = NaiveDate::from_ymd_opt(2026, 6, 10)
        .unwrap()
        .and_hms_opt(8, 0, 0)
        .unwrap();
    for _ in 0..3 {
        let next = expr.next_after(current).expect("next nudge");
        assert_eq!((next - current).num_seconds(), 7200, "schedule: {spec:?}");
        assert_eq!(next.weekday().num_days_from_sunday(), 3, "still Wednesday");
        current = next;
    }
}

#[test]
fn text_slot_renders_into_prompt() {
    let spec = fill_blueprint(
        &blueprint("important-mail"),
        &values(&[
            ("interval_min", "30"),
            ("criteria", "from my CEO"),
            ("deliver", "origin"),
        ]),
        None,
    )
    .unwrap();
    assert!(spec["prompt"].as_str().unwrap().contains("from my CEO"));
}

#[test]
fn origin_threads_through() {
    let origin = json!({"platform": "telegram", "chat_id": "9"});
    let spec = fill_blueprint(
        &blueprint("morning-brief"),
        &values(&[("time", "08:00")]),
        Some(origin.clone()),
    )
    .unwrap();
    assert_eq!(spec["origin"], origin);
}

#[test]
fn create_job_spec_carries_title_and_skills_only_when_present() {
    let spec = fill_blueprint(&blueprint("morning-brief"), &values(&[("time", "08:30")]), None)
        .unwrap();
    assert_eq!(spec["name"], json!("Morning briefing"));
    assert!(spec["prompt"].as_str().unwrap().len() > 100);
    assert!(!spec.contains_key("skills"));
    assert!(!spec.contains_key("origin"));

    let spec = fill_blueprint(
        &blueprint("price-watch"),
        &values(&[("interval_h", "3")]),
        None,
    )
    .unwrap();
    assert_eq!(spec["skills"], json!(["product-price-monitor"]));
    assert_eq!(spec["schedule"], json!("0 */3 * * *"));
}

#[test]
fn free_text_schedule_slot_passes_through() {
    let custom = AutomationBlueprint::new(
        "custom",
        "Custom",
        "test blueprint",
        "general",
        "{minute} {hour} * * *",
        "Do {thing}",
    )
    .with_slots(vec![
        BlueprintSlot::new("schedule", "text", "Schedule?")
            .unwrap()
            .optional(),
        BlueprintSlot::new("thing", "text", "Thing")
            .unwrap()
            .with_default("nothing"),
    ]);
    let spec = fill_blueprint(&custom, &values(&[("schedule", "0 3 * * *")]), None).unwrap();
    assert_eq!(spec["schedule"], json!("0 3 * * *"));
    assert_eq!(spec["deliver"], json!("origin"));
}

// --- Tier 1: renderers -----------------------------------------------------------------------

#[test]
fn deeplink_shape() {
    let overrides = values(&[("time", "07:15")]);
    let url = blueprint_deeplink(&blueprint("morning-brief"), Some(&overrides));
    assert!(url.starts_with("hermes://blueprint/morning-brief?"));
    assert!(url.contains("time=07"));
    assert_eq!(url, "hermes://blueprint/morning-brief?time=07%3A15&deliver=origin");
}

#[test]
fn slash_command_uses_defaults_and_quotes_text() {
    let defaults = blueprint_slash_command(&blueprint("morning-brief"), None);
    assert_eq!(defaults, "/blueprint morning-brief time=08:00 deliver=origin");
    let overrides = blueprint_slash_command(
        &blueprint("morning-brief"),
        Some(&values(&[("time", "07:15"), ("deliver", "slack")])),
    );
    assert_eq!(overrides, "/blueprint morning-brief time=07:15 deliver=slack");
    let meal = blueprint_slash_command(&blueprint("meal-plan"), None);
    assert!(meal.contains("diet=\"no restrictions\""));
    assert!(meal.contains("meals=\"dinner only\""));
}

#[test]
fn form_schema_describes_every_slot() {
    let schema = blueprint_form_schema(&blueprint("morning-brief"));
    assert_eq!(schema["key"], json!("morning-brief"));
    assert_eq!(schema["title"], json!("Morning briefing"));
    assert_eq!(schema["tags"], json!(["daily", "briefing"]));
    let fields = schema["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0]["name"], json!("time"));
    assert_eq!(fields[0]["type"], json!("time"));
    assert_eq!(fields[0]["default"], json!("08:00"));
    assert_eq!(fields[1]["name"], json!("deliver"));
    assert_eq!(fields[1]["strict"], json!(false));
    assert_eq!(fields[1]["options"], json!(["origin", "local", "telegram", "discord", "email"]));
}

// --- Tier 2: docs-generator shape and attached-skill regression ------------------------------

#[test]
fn docs_generator_emits_valid_index() {
    let all = catalog();
    let index: Vec<Value> = all.iter().map(blueprint_catalog_entry).collect();
    assert_eq!(index.len(), all.len());
    let encoded = serde_json::to_string(&index).unwrap();
    assert!(encoded.starts_with('['));
    for entry in &index {
        assert!(entry.get("command").is_some() && entry.get("appUrl").is_some());
        assert_eq!(entry["source"], json!("builtin"));
        assert!(entry["plugin"].is_null());
        assert!(entry["schedule"].as_str().unwrap().contains('*'));
    }
}

#[test]
fn catalog_entry_humanizes_schedules() {
    let human = |key: &str| blueprint_catalog_entry(&blueprint(key))["scheduleHuman"].clone();
    assert_eq!(human("morning-brief"), json!("daily at 08:00"));
    assert_eq!(human("important-mail"), json!("every 30 minutes"));
    assert_eq!(human("hydration-move"), json!("weekdays, every hour"));
    assert_eq!(human("workday-start"), json!("weekdays at 09:00"));
    assert_eq!(human("custom-reminder"), json!("everyday at 14:00"));
    assert_eq!(human("weekly-review"), json!("sunday at 18:00"));
}

#[test]
fn builtins_attach_only_setup_free_skills() {
    // Upstream regression: a built-in that attaches a skill needing credentials makes cron
    // preflight refuse the job for anyone who has not set that skill up. The morning briefing
    // deliberately has no skill; the four ticks that do attach skills are setup-free.
    assert!(blueprint("morning-brief").skills.is_empty());
    let all = catalog();
    let attached: Vec<&str> = all
        .iter()
        .filter(|entry| !entry.skills.is_empty())
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(
        attached,
        vec![
            "important-mail",
            "weekly-review",
            "price-watch",
            "competitor-watch",
        ]
    );
    let needs_setup = all.iter().any(|entry| {
        entry.skills.iter().any(|skill| skill == "google-workspace")
    });
    assert!(!needs_setup);
}
