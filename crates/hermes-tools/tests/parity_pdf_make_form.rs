//! Parity oracles for `skills/productivity/pdf/scripts/pdf_make_form.py` @ a6d60ed.
//!
//! Mirrors upstream `skills/productivity/pdf/tests/test_pdf_skill.py`
//! (`FORM_SPEC`, `test_make_form_lists_all_fields`) plus the module's own
//! edge arms (`_page_size`, page-count widening, skipped radio/unknown
//! type, missing `name`/`entry_box`). Upstream runs the script end to end
//! with reportlab + pypdf; here the std-only writer is the subject, so
//! assertions read the emitted PDF bytes directly.
//!
//! `src/lib.rs` is owned by another lane, so this test includes the source
//! directly instead of editing it.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/pdf_make_form.rs"]
mod pdf_make_form;

use std::path::PathBuf;

use serde_json::json;

use pdf_make_form::{
    build_form, build_form_from_file, page_size, summary_json, BuildSummary,
};

fn out(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.push(format!("pmf_{n}_{name}"));
    dir
}

fn form_spec() -> serde_json::Value {
    json!({
        "title": "Example Intake Form",
        "page_size": "A4",
        "fields": [
            {"name": "surname", "type": "text", "page": 1, "label": "Surname",
             "label_box": [72, 700, 150, 714], "entry_box": [160, 696, 400, 716]},
            {"name": "agree", "type": "checkbox", "page": 1, "label": "I agree",
             "label_box": [72, 660, 150, 674], "entry_box": [160, 658, 176, 674]},
            {"name": "color", "type": "radio", "page": 1, "label": "Color",
             "label_box": [72, 620, 150, 634], "entry_box": [160, 616, 400, 636],
             "options": ["red", "blue"], "value": "blue"},
            {"name": "size", "type": "dropdown", "page": 1, "label": "Size",
             "label_box": [72, 580, 150, 594], "entry_box": [160, 576, 300, 596],
             "options": ["small", "large"], "value": "small"},
        ],
    })
}

fn read_bytes(path: &std::path::Path) -> Vec<u8> {
    std::fs::read(path).expect("read built pdf")
}

fn as_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

// Upstream `_page_size`: missing -> A4.
#[test]
fn default_page_size_is_a4() {
    let (w, h) = page_size(&json!({}));
    assert!((w - 595.2755905511812).abs() < 0.01, "w={w}");
    assert!((h - 841.8897637795276).abs() < 0.01, "h={h}");
}

// Upstream `_page_size`: "letter" in any case -> letter.
#[test]
fn letter_page_size_is_case_insensitive() {
    for tag in ["letter", "Letter", "LETTER"] {
        let (w, h) = page_size(&json!({"page_size": tag}));
        assert_eq!((w, h), (612.0, 792.0), "tag={tag}");
    }
}

// Upstream `_page_size`: `[w, h]` list wins, including numeric strings.
#[test]
fn custom_page_size_list_wins() {
    let (w, h) = page_size(&json!({"page_size": [100, 200]}));
    assert_eq!((w, h), (100.0, 200.0));
    let (w, h) = page_size(&json!({"page_size": ["300", "400"]}));
    assert_eq!((w, h), (300.0, 400.0));
}

// Upstream `built_form`: four fields are created.
#[test]
fn build_creates_all_four_fields() {
    let spec = form_spec();
    let path = out("form.pdf");
    let summary = build_form(&spec, &path).expect("build");
    assert_eq!(summary.pages, 1);
    assert_eq!(summary.fields.len(), 4);
    assert!(summary.warnings.is_empty());
    let names: Vec<&str> = summary.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["surname", "agree", "color", "size"]);
}

// Upstream `test_make_form_lists_all_fields`: field names, types, options,
// pre-selected radio, labels on the page, and the stdout payload shape.
#[test]
fn built_pdf_carries_names_types_options_and_labels() {
    let spec = form_spec();
    let path = out("listed.pdf");
    let summary = build_form(&spec, &path).expect("build");
    assert_eq!(summary.pages, 1);
    let bytes = read_bytes(&path);
    let text = as_text(&bytes);
    assert!(text.starts_with("%PDF-"), "missing pdf header");
    assert!(text.contains("/AcroForm"), "missing AcroForm");
    assert!(text.contains("/NeedAppearances true"), "missing NeedAppearances");
    for name in ["surname", "agree", "color", "size"] {
        assert!(text.contains(name), "missing field {name}");
    }
    // One widget kind per upstream acroForm call.
    assert!(text.contains("/FT /Tx"), "text field missing");
    assert!(text.contains("/FT /Btn"), "button field missing");
    assert!(text.contains("/FT /Ch"), "choice field missing");
    // Radio options and the pre-selected value; dropdown options + value.
    assert!(text.contains("red") && text.contains("blue"), "radio options missing");
    assert!(text.contains("small") && text.contains("large"), "choice options missing");
    // Labels are drawn on the page, not just stored in widgets.
    assert!(text.contains("Surname") && text.contains("Size"), "labels missing");
    // Upstream stdout payload is exactly output/pages/fields.
    let payload = summary_json(&summary);
    assert_eq!(payload["output"], json!(path.to_string_lossy()));
    assert_eq!(payload["pages"], json!(1));
    assert_eq!(payload["fields"].as_array().unwrap().len(), 4);
    assert!(payload.get("warnings").is_none(), "payload must match upstream keys");
    let _ = std::fs::remove_file(&path);
}

// Upstream radio arm: `/blue` pre-selected; choice arm: `small` default.
#[test]
fn radio_preselect_and_choice_default_are_stored() {
    let spec = form_spec();
    let path = out("values.pdf");
    build_form(&spec, &path).expect("build");
    let text = as_text(&read_bytes(&path));
    assert!(text.contains("/blue"), "selected radio value missing");
    assert!(text.contains("(small)"), "choice default missing");
    let _ = std::fs::remove_file(&path);
}

// Upstream page loop: `page_count` widens to the highest referenced page and
// trailing pages with no fields still exist.
#[test]
fn page_count_widens_to_highest_field_page() {
    let spec = json!({
        "page_count": 1,
        "fields": [
            {"name": "a", "type": "text", "page": 1, "entry_box": [10, 10, 100, 30]},
            {"name": "b", "type": "text", "page": 3, "entry_box": [10, 10, 100, 30]},
        ],
    });
    let path = out("wide.pdf");
    let summary = build_form(&spec, &path).expect("build");
    assert_eq!(summary.pages, 3);
    let text = as_text(&read_bytes(&path));
    assert!(text.contains("/Count 3"), "expected 3 page objects");
    let _ = std::fs::remove_file(&path);
}

// Upstream skip arms: radio without options and unknown types warn on
// stderr and are left out of `created`.
#[test]
fn radio_without_options_and_unknown_type_are_skipped_with_warnings() {
    let spec = json!({
        "fields": [
            {"name": "empty", "type": "radio", "page": 1, "entry_box": [10, 10, 100, 30]},
            {"name": "mystery", "type": "frob", "page": 1, "entry_box": [10, 40, 100, 60]},
            {"name": "kept", "type": "text", "page": 1, "entry_box": [10, 70, 100, 90]},
        ],
    });
    let path = out("skipped.pdf");
    let summary = build_form(&spec, &path).expect("build");
    assert_eq!(summary.fields.len(), 1);
    assert_eq!(summary.fields[0].name, "kept");
    assert_eq!(summary.warnings.len(), 2);
    assert!(summary.warnings[0].contains("empty"), "radio warning missing");
    assert!(summary.warnings[1].contains("mystery"), "unknown-type warning missing");
    let text = as_text(&read_bytes(&path));
    assert!(!text.contains("(empty)"), "skipped radio leaked");
    assert!(!text.contains("(mystery)"), "skipped type leaked");
    let _ = std::fs::remove_file(&path);
}

// Upstream checkbox arm: checked maps to /Yes, unchecked to /Off.
#[test]
fn checkbox_state_maps_to_yes_or_off() {
    let spec = json!({
        "fields": [
            {"name": "on", "type": "checkbox", "page": 1,
             "entry_box": [10, 10, 22, 22], "checked": true},
            {"name": "off", "type": "checkbox", "page": 1,
             "entry_box": [10, 40, 22, 52]},
        ],
    });
    let path = out("check.pdf");
    build_form(&spec, &path).expect("build");
    let text = as_text(&read_bytes(&path));
    assert!(text.contains("/Yes"), "checked box missing /Yes");
    assert!(text.contains("/Off"), "unchecked box missing /Off");
    let _ = std::fs::remove_file(&path);
}

// Missing `name` / `entry_box` are spec errors (upstream raises KeyError).
#[test]
fn missing_name_or_entry_box_is_a_spec_error() {
    let dir = out("err.pdf");
    let bad_name = json!({"fields": [{"type": "text", "entry_box": [0, 0, 10, 10]}]});
    assert!(build_form(&bad_name, &dir).is_err(), "name must be required");
    let bad_box = json!({"fields": [{"name": "x", "type": "text"}]});
    assert!(build_form(&bad_box, &dir).is_err(), "entry_box must be required");
}

// Upstream `main` I/O half: spec file in, PDF + summary out; title lands in
// the Info dict like `c.setTitle`.
#[test]
fn file_roundtrip_writes_pdf_and_reports_summary() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let spec_path = dir.path().join("spec.json");
    let out_path = dir.path().join("titled.pdf");
    std::fs::write(&spec_path, serde_json::to_string(&form_spec()).unwrap()).unwrap();
    let summary: BuildSummary =
        build_form_from_file(&spec_path, &out_path).expect("file build");
    assert_eq!(summary.pages, 1);
    assert_eq!(summary.fields.len(), 4);
    let text = as_text(&read_bytes(&out_path));
    assert!(text.contains("Example Intake Form"), "title missing from Info");
    assert!(text.contains("%%EOF"), "missing EOF marker");
}
