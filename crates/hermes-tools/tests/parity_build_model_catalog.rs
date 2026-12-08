//! Parity oracles for `scripts/build_model_catalog.py` @ a6d60ed (116 LOC).
//!
//! Upstream has no dedicated `tests/scripts/test_build_model_catalog.py`;
//! the observable contract is `_openrouter_entry`, `_nous_entry`,
//! `build_catalog()`, and `main()` (makedirs + `json.dump(indent=2)` +
//! trailing newline + `Wrote <path>` / `  <provider>: N models` prints).
//! Lists below are small fixtures standing in for `OPENROUTER_MODELS` and
//! `_PROVIDER_MODELS["nous"]`; the silent-default id is the upstream
//! `PREFERRED_SILENT_DEFAULT_MODEL`.

use std::path::PathBuf;

use hermes_tools::build_model_catalog::{
    build_catalog, current_updated_at, nous_entry, openrouter_entry,
    provider_model_count, report_lines, serialize_catalog, write_catalog_file,
    CATALOG_DOCS, CATALOG_SOURCE, CATALOG_VERSION, NOUS_DISPLAY_NAME,
    NOUS_NOTE, OPENROUTER_DISPLAY_NAME, OPENROUTER_NOTE,
    PREFERRED_SILENT_DEFAULT_MODEL, RELATIVE_OUTPUT_PATH,
};

const UPDATED_AT: &str = "2026-01-02T03:04:05Z";

#[test]
fn openrouter_default_entry_sets_default_flag() {
    let entry = openrouter_entry(
        PREFERRED_SILENT_DEFAULT_MODEL,
        "default",
        PREFERRED_SILENT_DEFAULT_MODEL,
    );
    assert_eq!(
        entry.get("id").and_then(|v| v.as_str()),
        Some(PREFERRED_SILENT_DEFAULT_MODEL)
    );
    assert_eq!(
        entry.get("description").and_then(|v| v.as_str()),
        Some("default")
    );
    assert_eq!(entry.get("default"), Some(&serde_json::Value::Bool(true)));
}

#[test]
fn openrouter_default_entry_falls_back_to_default_description() {
    // `desc or "default"`: empty description becomes "default".
    let entry = openrouter_entry(
        PREFERRED_SILENT_DEFAULT_MODEL,
        "",
        PREFERRED_SILENT_DEFAULT_MODEL,
    );
    assert_eq!(
        entry.get("description").and_then(|v| v.as_str()),
        Some("default")
    );
    assert_eq!(entry.get("default"), Some(&serde_json::Value::Bool(true)));
}

#[test]
fn openrouter_non_default_entry_has_no_default_flag() {
    let entry = openrouter_entry("openai/gpt-6-astra", "", PREFERRED_SILENT_DEFAULT_MODEL);
    assert_eq!(
        entry.get("description").and_then(|v| v.as_str()),
        Some("")
    );
    assert!(entry.get("default").is_none());
}

#[test]
fn nous_entries_carry_no_description() {
    let entry = nous_entry("some-model", PREFERRED_SILENT_DEFAULT_MODEL);
    assert_eq!(
        entry.get("id").and_then(|v| v.as_str()),
        Some("some-model")
    );
    assert!(entry.get("description").is_none());
    assert!(entry.get("default").is_none());

    let entry = nous_entry(
        PREFERRED_SILENT_DEFAULT_MODEL,
        PREFERRED_SILENT_DEFAULT_MODEL,
    );
    assert_eq!(entry.get("default"), Some(&serde_json::Value::Bool(true)));
    assert!(entry.get("description").is_none());
}

#[test]
fn build_catalog_shape_matches_upstream() {
    let catalog = build_catalog(
        &[(PREFERRED_SILENT_DEFAULT_MODEL, "default"), ("openai/gpt-6-astra", "")],
        &["other-model", PREFERRED_SILENT_DEFAULT_MODEL],
        PREFERRED_SILENT_DEFAULT_MODEL,
        UPDATED_AT,
    );
    assert_eq!(
        catalog.get("version").and_then(|v| v.as_u64()),
        Some(u64::from(CATALOG_VERSION))
    );
    assert_eq!(
        catalog.get("updated_at").and_then(|v| v.as_str()),
        Some(UPDATED_AT)
    );
    assert_eq!(
        catalog
            .get("metadata")
            .and_then(|v| v.get("source"))
            .and_then(|v| v.as_str()),
        Some(CATALOG_SOURCE)
    );
    assert_eq!(
        catalog
            .get("metadata")
            .and_then(|v| v.get("docs"))
            .and_then(|v| v.as_str()),
        Some(CATALOG_DOCS)
    );
    let openrouter = catalog
        .get("providers")
        .and_then(|v| v.get("openrouter"))
        .expect("openrouter block");
    assert_eq!(
        openrouter
            .get("metadata")
            .and_then(|v| v.get("display_name"))
            .and_then(|v| v.as_str()),
        Some(OPENROUTER_DISPLAY_NAME)
    );
    assert_eq!(
        openrouter
            .get("metadata")
            .and_then(|v| v.get("note"))
            .and_then(|v| v.as_str()),
        Some(OPENROUTER_NOTE)
    );
    assert_eq!(
        openrouter
            .get("models")
            .and_then(|v| v.as_array())
            .map(std::vec::Vec::len),
        Some(2)
    );
    let nous = catalog
        .get("providers")
        .and_then(|v| v.get("nous"))
        .expect("nous block");
    assert_eq!(
        nous.get("metadata")
            .and_then(|v| v.get("display_name"))
            .and_then(|v| v.as_str()),
        Some(NOUS_DISPLAY_NAME)
    );
    assert_eq!(
        nous.get("metadata")
            .and_then(|v| v.get("note"))
            .and_then(|v| v.as_str()),
        Some(NOUS_NOTE)
    );
    // Default flag lands on the silent-default id in both providers.
    let defaults: Vec<&str> = nous
        .get("models")
        .and_then(|v| v.as_array())
        .expect("nous models")
        .iter()
        .filter(|m| m.get("default") == Some(&serde_json::Value::Bool(true)))
        .filter_map(|m| m.get("id").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(defaults, vec![PREFERRED_SILENT_DEFAULT_MODEL]);
    assert_eq!(provider_model_count(&catalog, "openrouter"), Some(2));
    assert_eq!(provider_model_count(&catalog, "nous"), Some(2));
    assert_eq!(provider_model_count(&catalog, "missing"), None);
}

#[test]
fn serialize_ends_with_newline_and_pretty_version() {
    let catalog = build_catalog(&[], &[], PREFERRED_SILENT_DEFAULT_MODEL, UPDATED_AT);
    let text = serialize_catalog(&catalog);
    assert!(text.ends_with('\n'));
    assert!(text.contains("\"version\": 1"));
    // Round-trips through serde_json.
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(parsed, catalog);
}

#[test]
fn write_creates_parent_dirs_and_report_lines_match_main() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("website/static/api/model-catalog.json");
    let catalog = build_catalog(
        &[("a/b", "free")],
        &["c/d"],
        PREFERRED_SILENT_DEFAULT_MODEL,
        UPDATED_AT,
    );
    write_catalog_file(&path, &catalog).expect("write");
    let text = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(text, serialize_catalog(&catalog));
    let lines = report_lines(&path, &catalog);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], format!("Wrote {}", path.display()));
    assert_eq!(lines[1], "  openrouter: 1 models".to_string());
    assert_eq!(lines[2], "  nous: 1 models".to_string());
}

#[test]
fn output_path_and_timestamp_shape_match_upstream() {
    assert_eq!(
        PathBuf::from(RELATIVE_OUTPUT_PATH),
        PathBuf::from("website/static/api/model-catalog.json")
    );
    let now = current_updated_at();
    assert!(now.ends_with('Z'));
    assert_eq!(now.len(), 20);
    assert!(now.contains('T'));
}
