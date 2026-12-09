//! Parity tests for `cron/suggestion_catalog.py` @ a6d60ed and
//! `tests/cron/test_suggestions.py::TestCatalog`.
//!
//! The catalog is data plus one seeding loop. These tests pin the four
//! ready-to-run job specs, key-filtered idempotent seeding, the injectable
//! `add_fn` seam, and the rule that no prompt bakes in an absolute script path.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use hermes_cron::suggestion_catalog::{
    classify_items_script_path, seed_catalog_suggestions, CatalogEntry, SuggestionRequest, CATALOG,
};
use serde_json::{json, Value};

fn key(entry: &CatalogEntry) -> &str {
    &entry.key
}

#[test]
fn catalog_has_the_four_curated_starter_automations() {
    let keys: Vec<&str> = CATALOG.iter().map(key).collect();
    assert_eq!(
        keys,
        [
            "catalog:daily-briefing",
            "catalog:important-mail-monitor",
            "catalog:weekly-review",
            "catalog:standup-reminder"
        ]
    );
    let schedules: Vec<&str> = CATALOG
        .iter()
        .map(|entry| entry.job_spec["schedule"].as_str().unwrap())
        .collect();
    assert_eq!(
        schedules,
        ["0 8 * * *", "every 30m", "0 18 * * 0", "0 9 * * 1-5"]
    );
    for entry in CATALOG.iter() {
        assert!(!entry.title.is_empty() && !entry.description.is_empty());
        assert_eq!(entry.job_spec["deliver"], json!("origin"));
        assert_eq!(entry.job_spec["name"], json!(entry.title));
        assert!(
            entry.job_spec["prompt"]
                .as_str()
                .unwrap()
                .trim()
                .len()
                > 40,
            "{} prompt must be self-contained",
            entry.key
        );
    }
}

#[test]
fn seeding_registers_every_entry_with_catalog_source_and_copy_of_spec() {
    let seen = RefCell::new(Vec::new());
    let created = seed_catalog_suggestions(
        |request: &SuggestionRequest| {
            seen.borrow_mut().push(request.clone());
            Some(json!({
                "id": "rec".to_owned(),
                "dedup_key": request.dedup_key.clone(),
            }))
        },
        None,
    );

    assert_eq!(created.len(), CATALOG.len());
    let seen = seen.borrow();
    assert_eq!(seen.len(), CATALOG.len());
    for (request, entry) in seen.iter().zip(CATALOG.iter()) {
        assert_eq!(request.source, "catalog");
        assert_eq!(request.dedup_key, entry.key);
        assert_eq!(request.title, entry.title);
        assert_eq!(request.description, entry.description);
        assert_eq!(request.job_spec, entry.job_spec);
    }
}

#[test]
fn seeding_honors_key_filter_and_skips_records_the_store_refuses() {
    let seen = RefCell::new(Vec::new());
    let created = seed_catalog_suggestions(
        |request: &SuggestionRequest| {
            seen.borrow_mut().push(request.dedup_key.clone());
            if request.dedup_key == "catalog:weekly-review" {
                None // already pending or dismissed: store refuses it
            } else {
                Some(json!({"dedup_key": request.dedup_key.clone()}))
            }
        },
        Some(&["catalog:daily-briefing", "catalog:weekly-review"]),
    );

    assert_eq!(seen.borrow().as_slice(), &[
        "catalog:daily-briefing".to_owned(),
        "catalog:weekly-review".to_owned()
    ]);
    assert_eq!(
        created,
        vec![json!({"dedup_key": "catalog:daily-briefing".to_owned()})]
    );
}

#[test]
fn seeding_with_unknown_keys_creates_nothing() {
    let created = seed_catalog_suggestions(
        |_request: &SuggestionRequest| Some(json!({"id": "never"})),
        Some(&["catalog:not-a-real-key"]),
    );
    assert!(created.is_empty());
}

#[test]
fn the_spec_handed_to_the_store_is_a_copy() {
    let created = seed_catalog_suggestions(
        |request: &SuggestionRequest| {
            let mut spec = request.job_spec.clone();
            spec.insert("name".to_owned(), json!("changed by store"));
            Some(json!({"job_spec": spec}))
        },
        Some(&["catalog:daily-briefing"]),
    );
    assert_eq!(
        created[0]["job_spec"]["name"],
        json!("changed by store".to_owned())
    );
    assert_eq!(CATALOG[0].job_spec["name"], json!("Daily briefing".to_owned()));
}

#[test]
fn no_prompt_bakes_in_an_absolute_script_path() {
    let base = Path::new("/tmp/hermes-agent");
    let script: PathBuf = classify_items_script_path(base);
    assert_eq!(
        script,
        Path::new("/tmp/hermes-agent/scripts/classify_items.py")
    );
    for entry in CATALOG.iter() {
        let prompt = entry.job_spec["prompt"].as_str().unwrap();
        assert!(!prompt.contains(script.to_str().unwrap()), "{}", entry.key);
        assert!(!prompt.contains("/tmp/"), "{}", entry.key);
    }
    let mail = CATALOG
        .iter()
        .find(|entry| entry.key == "catalog:important-mail-monitor")
        .unwrap();
    let prompt = mail.job_spec["prompt"].as_str().unwrap();
    assert!(prompt.contains("python3 -m cron.scripts.classify_items"));
    assert!(prompt.contains("[SILENT]"));
}
